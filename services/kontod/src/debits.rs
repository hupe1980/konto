//! SEPA direct debit runs.
//!
//! The bill is the pre-notification: it names the mandate, the creditor id, the amount and
//! the earliest day of collection [EPC016-06 2025 v1.1, §4.3.4 PT-04.02]. A run therefore
//! collects only items of bills that name the account's current mandate and were issued at
//! least `KONTO_PRENOTIFICATION_DAYS` before the collection day, less the account's open
//! credits. The collection day is a TARGET business day after the run's day and at most 14
//! calendar days ahead [EPC016-06 2025 v1.1, §4.3.4]. A run is reviewed, then confirmed: it
//! books each debit on the collection day and keeps a pain.008 file built from the stored
//! run, so the same run yields the same bytes. A mandate collects `FRST` until a debit under
//! it was not rejected, `RCUR` after [EPC016-06 2025 v1.1, §4.8.7 AT-M006].

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use konto_bill::Bill;
use konto_core::{
    AccountId, Canon, Digest, Refusal, RefusalKind, Review, ReviewId, day, ends_mandate,
    format_date_de, format_eur, reason_label,
};
use konto_events::MandateState;
use konto_ledger::{Cleared, Debtor, MAX_DEBITS};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use time::{Date, Duration};

use crate::auth::{Caller, Payer};
use crate::emit::{Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::{AppState, Command};
use crate::store::{DebitOutcome, DebitRow, DebitRunRow, LineRow, Mandate, MandateEnd};

/// The furthest a collection day lies ahead of the run [EPC016-06 2025 v1.1, §4.3.4].
const MAX_AHEAD: i64 = 14;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

/// The body of a run's review and confirmation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunBody {
    /// The run's day: today on kontod's clock, never the caller's, so the lead time to the
    /// collection cannot be shortened by naming an earlier day.
    #[serde(skip, default = "epoch")]
    on: Date,
    #[serde(with = "day")]
    collection: Date,
    #[serde(default)]
    review: Option<Review>,
}

fn epoch() -> Date {
    Date::MIN
}

/// One account a run debits.
struct Planned {
    mandate: Mandate,
    sequence: &'static str,
    debtor: Debtor,
}

struct Selected {
    run: ReviewId,
    planned: Vec<Planned>,
    skipped: Vec<Value>,
    more: bool,
}

/// The digest a run binds per account: a new mandate, a new IBAN or the first debit going
/// through makes the review stale.
fn revision(mandate: &Mandate, sequence: &str) -> Digest {
    let mut c = Canon::new("konto/mandate/v1");
    c.text(&mandate.reference)
        .text(&mandate.iban)
        .text(&mandate.account_holder)
        .text(&mandate.signed)
        .text(sequence);
    c.digest()
}

/// Whether `day` is a TARGET business day, on sepa's calendar.
fn is_target_day(day: Date) -> bool {
    sepa::IsoDate::try_from(day).is_ok_and(sepa::IsoDate::is_target_day)
}

/// The first TARGET business day after `day`.
fn next_target_day(day: Date) -> Date {
    sepa::IsoDate::try_from(day)
        .ok()
        .and_then(|d| d.next_target_day().ok())
        .and_then(|d| Date::try_from(d).ok())
        .unwrap_or(day)
}

/// The collection day must be a TARGET business day after the run's day and at most 14 days
/// ahead; the refusal names the first day that is.
fn check_collection(on: Date, collection: Date) -> Result<(), Problem> {
    let earliest = next_target_day(on);
    if is_target_day(collection)
        && collection >= earliest
        && collection <= on + Duration::days(MAX_AHEAD)
    {
        return Ok(());
    }
    let next = if collection < earliest {
        earliest
    } else {
        next_target_day(collection - Duration::days(1))
    };
    let next = if next > on + Duration::days(MAX_AHEAD) {
        earliest
    } else {
        next
    };
    Err(Problem::Refused(
        Refusal::new(
            RefusalKind::NotATargetDay,
            format!(
                "Der {} ist als Einzugstag nicht möglich; der nächste mögliche Tag ist der {}.",
                format_date_de(collection),
                format_date_de(next)
            ),
        )
        .about(day::format(next)),
    ))
}

/// The account's bills naming `mandate`, konto's own and those sealed elsewhere, split into those issued early enough to
/// announce a collection on `collection` and the rest.
async fn bills_naming(
    state: &AppState,
    creditor: &str,
    mandate: &Mandate,
    collection: Date,
) -> Result<(Vec<String>, Vec<String>), Problem> {
    let latest = collection - Duration::days(i64::from(state.prenotification));
    let mut announced = Vec::new();
    let mut late = Vec::new();
    for body in state
        .store
        .bills_of(creditor, &mandate.account)
        .await
        .map_err(|e| db(&e))?
    {
        let bill: Bill = serde_json::from_str(&body).map_err(|_| Problem::Internal)?;
        let Some(number) = bill.number() else {
            continue;
        };
        if bill.request.buyer.mandate.as_deref() != Some(mandate.reference.as_str()) {
            continue;
        }
        if bill.request.issue_date <= latest {
            announced.push(number.to_string());
        } else {
            late.push(number.to_string());
        }
    }
    for (number, issued) in state
        .store
        .receivables_naming(creditor, &mandate.account, &mandate.reference)
        .await
        .map_err(|e| db(&e))?
    {
        if day::parse(&issued).ok_or(Problem::Internal)? <= latest {
            announced.push(number);
        } else {
            late.push(number);
        }
    }
    Ok((announced, late))
}

/// What a run debits now: every account with a current mandate and an announced amount, in
/// account order, at most [`MAX_DEBITS`]; the run id is derived from what it debits.
async fn select(
    state: &AppState,
    caller: &Caller,
    books: &konto_ledger::Books,
    body: &RunBody,
) -> Result<Selected, Problem> {
    check_collection(body.on, body.collection)?;
    let creditor = caller.creditor.as_str();
    let mut planned = Vec::new();
    let mut skipped = Vec::new();
    let mut more = false;
    for mandate in state
        .store
        .current_mandates(creditor)
        .await
        .map_err(|e| db(&e))?
    {
        let account = AccountId::new(mandate.account.clone())?;
        if books.has_returned(&account)? {
            let open: Decimal = books
                .items(&account)?
                .iter()
                .filter(|i| i.side == konto_ledger::Side::Debit)
                .map(|i| i.open)
                .sum();
            skipped.push(json!({
                "account": account,
                "amount": open.to_string(),
                "amount_de": format_eur(open),
                "reason": "returned",
                "note": "Eine Lastschrift kam zurück; erst nach Klärung wieder einziehen.",
            }));
            continue;
        }
        let (announced, late) = bills_naming(state, creditor, &mandate, body.collection).await?;
        let all: Vec<String> = announced.iter().chain(&late).cloned().collect();
        let Some(open) = books.collectable(&account, &all, body.collection)? else {
            continue;
        };
        if books
            .collectable(&account, &announced, body.collection)?
            .is_none()
        {
            skipped.push(json!({
                "account": account,
                "amount": open.to_string(),
                "amount_de": format_eur(open),
                "reason": "not_announced",
                "note": format!(
                    "Die Rechnung kam weniger als {} Tage vor dem Einzugstag; sie kündigt diesen Einzug nicht an.",
                    state.prenotification
                ),
            }));
            continue;
        }
        if planned.len() == MAX_DEBITS {
            more = true;
            continue;
        }
        let used = state
            .store
            .mandate_used(creditor, &mandate.reference)
            .await
            .map_err(|e| db(&e))?;
        let sequence = if used { "RCUR" } else { "FRST" };
        planned.push(Planned {
            debtor: Debtor {
                account,
                revision: revision(&mandate, sequence),
                bills: announced,
            },
            mandate,
            sequence,
        });
    }
    let mut c = Canon::new("konto/debit-run/v1");
    c.date(body.on).date(body.collection).len(planned.len());
    for p in &planned {
        c.text(p.debtor.account.as_str())
            .digest_value(&p.debtor.revision)
            .len(p.debtor.bills.len());
        for bill in &p.debtor.bills {
            c.text(bill);
        }
    }
    let hex = c.digest().to_string();
    let run = ReviewId::new(format!(
        "DD{}{}",
        day::format(body.on).replace('-', ""),
        hex.get(hex.len().saturating_sub(12)..).unwrap_or_default()
    ))?;
    Ok(Selected {
        run,
        planned,
        skipped,
        more,
    })
}

fn debtors(planned: &[Planned]) -> Vec<Debtor> {
    planned.iter().map(|p| p.debtor.clone()).collect()
}

fn remittance(debit: &konto_ledger::Debit) -> String {
    let text = match debit.bills.as_slice() {
        [one] => format!("Rechnung {one}"),
        many => format!("Rechnungen {}", many.join(", ")),
    };
    text.chars().take(140).collect()
}

fn creditor_id(seller: &konto_bill::Seller) -> Result<sepa::CreditorId, Problem> {
    seller
        .creditor_id
        .as_deref()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| {
            refused(
                RefusalKind::DirectDebitUnavailable,
                "Für Lastschriften fehlt die Gläubiger-ID im Rechnungssteller-Profil.",
            )
        })
}

fn seller(state: &AppState, caller: &Caller) -> Result<konto_bill::Seller, Problem> {
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?
        .clone();
    creditor_id(&seller)?;
    Ok(seller)
}

/// `POST /v1/debits/review`: what a run would collect, and whom it skips and why.
pub(crate) async fn review(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Body(mut body): Body<RunBody>,
) -> Result<Json<Value>, Problem> {
    body.on = state.today();
    seller(&state, &caller)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let selected = select(&state, &caller, &tenant.books, &body).await?;
    let stored = debtors(&selected.planned);
    let (review, planned) = if stored.is_empty() {
        (None, vec![])
    } else {
        let (review, planned) = tenant.books.review_collections(
            &state.key,
            selected.run.clone(),
            &caller.actor,
            (body.on, body.collection),
            &stored,
        )?;
        (Some(review), planned)
    };
    let total: Decimal = planned.iter().map(|d| d.amount).sum();
    let debits: Vec<Value> = planned
        .iter()
        .zip(&selected.planned)
        .map(|(d, p)| {
            json!({
                "id": d.id,
                "account": d.account,
                "amount": d.amount.to_string(),
                "amount_de": format_eur(d.amount),
                "mandate": p.mandate.reference,
                "sequence": p.sequence,
                "iban": p.mandate.iban,
                "name": p.mandate.account_holder,
                "bills": d.bills,
                "remittance": remittance(d),
            })
        })
        .collect();
    Ok(Json(json!({
        "run": selected.run.as_str(),
        "on": day::format(body.on),
        "collection": day::format(body.collection),
        "collection_de": format_date_de(body.collection),
        "debits": debits,
        "count": debits.len(),
        "total": total.to_string(),
        "total_de": format_eur(total),
        "skipped": selected.skipped,
        "more": selected.more,
        "review": review,
    })))
}

fn created(state: &AppState) -> String {
    let now = state.now();
    format!(
        "{}T{:02}:{:02}:{:02}",
        day::format(now.date()),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn cents(amount: &str) -> Result<i64, Problem> {
    let cents = amount.parse::<Decimal>().map_err(|_| Problem::Internal)? * Decimal::ONE_HUNDRED;
    i64::try_from(cents.trunc().mantissa()).map_err(|_| Problem::Internal)
}

fn sepa_text(text: &str) -> String {
    sepa::transliterate(text, sepa::Transliteration::German).into_owned()
}

/// The pain.008.001.08 file of a run, built only from what the run stores.
fn collection_file(
    seller: &konto_bill::Seller,
    run: &DebitRunRow,
    debits: &[DebitRow],
) -> Result<String, Problem> {
    collection(seller, run, debits)?.build().map_err(|e| {
        tracing::error!("pain.008: {e}");
        Problem::Internal
    })
}

/// The id of a run's payment information block, which the bank quotes back.
pub(crate) fn block_id(run: &str, sequence: &str) -> String {
    format!("{run}-{sequence}")
}

/// The run as sepa will write it: one payment information block per sequence type.
fn collection(
    seller: &konto_bill::Seller,
    run: &DebitRunRow,
    debits: &[DebitRow],
) -> Result<sepa::Pain008Builder, Problem> {
    let created: sepa::IsoDateTime = run.created.parse().map_err(|_| Problem::Internal)?;
    let collection: sepa::IsoDate = run.collection.parse().map_err(|_| Problem::Internal)?;
    let iban: sepa::Iban = seller.iban.parse().map_err(|_| Problem::Internal)?;
    let id = creditor_id(seller)?;
    let mut builder = sepa::Pain008Builder::new(sepa_text(&seller.name), &run.id, created);
    for (sequence, code) in [
        (sepa::SequenceType::Frst, "FRST"),
        (sepa::SequenceType::Rcur, "RCUR"),
    ] {
        let mut group =
            sepa::DirectDebitGroup::new(&sepa_text(&seller.name), &iban, &id, collection)
                .with_payment_info_id(block_id(&run.id, code))
                .with_sequence_type(sequence);
        let mut any = false;
        for d in debits.iter().filter(|d| d.sequence == code) {
            let debtor: sepa::Iban = d.iban.parse().map_err(|_| Problem::Internal)?;
            let signed: sepa::IsoDate = d.signed.parse().map_err(|_| Problem::Internal)?;
            group = group.add_entry(
                sepa::DirectDebitEntry::new(
                    &d.mandate,
                    signed,
                    sepa_text(&d.name),
                    debtor,
                    cents(&d.amount)?,
                    &d.id,
                )
                .with_description(sepa_text(&d.remittance)),
            );
            any = true;
        }
        if any {
            builder = builder.add_group(group);
        }
    }
    Ok(builder)
}

/// The rows a confirmed run stores, one per booked debit.
fn debit_rows(
    run: &str,
    booked: &[konto_ledger::Debit],
    planned: &[Planned],
) -> Result<Vec<DebitRow>, Problem> {
    booked
        .iter()
        .zip(planned)
        .map(|(d, p)| {
            Ok(DebitRow {
                id: d.id.clone(),
                run: run.to_owned(),
                account: d.account.to_string(),
                mandate: p.mandate.reference.clone(),
                signed: p.mandate.signed.clone(),
                sequence: p.sequence.to_owned(),
                amount: d.amount.to_string(),
                iban: p.mandate.iban.clone(),
                name: p.mandate.account_holder.clone(),
                remittance: remittance(d),
                cleared: serde_json::to_string(&d.cleared).map_err(|_| Problem::Internal)?,
                state: "booked".into(),
                outcome_on: None,
                reason: None,
                fee: None,
            })
        })
        .collect()
}

/// `POST /v1/debits`: confirm a reviewed run; books its debits and keeps its file.
pub(crate) async fn confirm(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Body(mut body): Body<RunBody>,
) -> Result<Response, Problem> {
    body.on = state.today();
    let review = body.review.clone().ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Die Prüfung (review) fehlt.".into(),
        )
    })?;
    let seller = seller(&state, &caller)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    if let Some(answer) = crate::idempotency::confirmed_before(
        &state,
        &review,
        (&caller.actor, "collect"),
        "Dieser Lastschriftlauf ist bereits bestätigt.",
    )
    .await?
    {
        return Ok(answer);
    }
    let selected = select(&state, &caller, &tenant.books, &body).await?;
    if selected.run != review.id {
        return Err(refused(
            RefusalKind::StaleEvidence,
            "Seit der Prüfung haben sich offene Posten, Rechnungen oder Mandate geändert; bitte neu prüfen.",
        ));
    }
    let stored = debtors(&selected.planned);
    let head = tenant.books.head();
    let booked = match tenant.books.confirm_collections(
        &state.key,
        &review,
        &caller.actor,
        (body.on, body.collection),
        &stored,
    ) {
        Ok(booked) => booked,
        Err(refusal) => {
            if tenant.books.head() != head {
                state.rebuild(&caller.creditor, &mut tenant).await?;
            }
            return Err(refusal.into());
        }
    };
    let rows = debit_rows(review.id.as_str(), &booked, &selected.planned)?;
    let total: Decimal = booked.iter().map(|d| d.amount).sum();
    let mut run = DebitRunRow {
        id: review.id.as_str().to_owned(),
        on_date: day::format(body.on),
        collection: day::format(body.collection),
        created: created(&state),
        confirmed_by: caller.actor.clone(),
        count: i64::try_from(rows.len()).unwrap_or(i64::MAX),
        total: total.to_string(),
        file: String::new(),
    };
    run.file = collection_file(&seller, &run, &rows)?;
    let command = Command::Collect {
        on: body.on,
        collection: body.collection,
        debtors: stored,
        review: review.clone(),
    };
    let answer = run_json(&run, &rows);
    let transmission =
        crate::transmissions::opened(&state, &caller, &run.id, "pain.008", &run.file);
    let confirmed = confirmed(&state, &caller, &run, body.collection)?;
    let mut events = crate::profiles::outcome::set_offs(
        &state,
        &Fact::by(&caller, &run.id),
        &tenant.books,
        (
            "debit",
            booked.iter().map(|d| (d.account.as_str(), d.id.as_str())),
        ),
        body.collection,
    )?;
    events.insert(0, confirmed);
    let kept = crate::idempotency::used(&review, &caller.actor, "collect", answer.to_string());
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.review = Some(kept);
                w.transmission = transmission;
                w.debit_run = Some((run, rows));
                w.events = events;
            },
        )
        .await?;
    Ok(Json(answer).into_response())
}

/// A confirmed run, for the operator: its id, size and collection day, never an amount.
fn confirmed(
    state: &AppState,
    caller: &Caller,
    run: &DebitRunRow,
    collection: Date,
) -> Result<konto_service::outbox::Outgoing, Problem> {
    Fact::by(caller, &run.id).own(
        state,
        &konto_events::debit::Confirmed {
            creditor: caller.creditor.to_string(),
            run: run.id.clone(),
            count: u32::try_from(run.count).unwrap_or(u32::MAX),
            collection,
        },
        to(&[OPERATOR]),
    )
}

fn cleared_items(debit: &DebitRow) -> Result<Vec<Cleared>, Problem> {
    serde_json::from_str(&debit.cleared).map_err(|_| Problem::Internal)
}

pub(crate) fn debit_json(d: &DebitRow) -> Value {
    let amount: Decimal = d.amount.parse().unwrap_or_default();
    let mut out = serde_json::to_value(d).unwrap_or(Value::Null);
    out["amount_de"] = json!(format_eur(amount));
    if let Some(code) = &d.reason {
        out["reason_de"] = json!(reason_label(code));
    }
    if let Some(fee) = d.fee.as_deref().and_then(|f| f.parse::<Decimal>().ok()) {
        out["fee_de"] = json!(format_eur(fee));
    }
    out
}

fn run_json(run: &DebitRunRow, debits: &[DebitRow]) -> Value {
    let total: Decimal = run.total.parse().unwrap_or_default();
    let mut out = serde_json::to_value(run).unwrap_or(Value::Null);
    out["total_de"] = json!(format_eur(total));
    out["debits"] = debits.iter().map(debit_json).collect();
    out["file"] = json!(format!("/v1/debit-runs/{}/pain.008", run.id));
    out
}

async fn stored_run(state: &AppState, caller: &Caller, id: &str) -> Result<DebitRunRow, Problem> {
    state
        .store
        .debit_run(caller.creditor.as_str(), id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Lastschriftlauf {id}")))
}

/// `GET /v1/debit-runs/{run}`.
pub(crate) async fn run(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let run = stored_run(&state, &caller, &id).await?;
    let debits = state
        .store
        .debits(caller.creditor.as_str(), (Some(&run.id), None))
        .await
        .map_err(|e| db(&e))?;
    let lines = state
        .store
        .run_lines(caller.creditor.as_str(), &run.id)
        .await
        .map_err(|e| db(&e))?;
    let mut out = run_json(&run, &debits);
    out["bank"] = bank(&run, &debits, &lines, state.today());
    out["transmission"] = crate::transmissions::of_run(&state, &caller, &run.id).await?;
    Ok(Json(out))
}

/// What the bank says of a run, so nobody submits its file twice after a crash: `booked`
/// once a statement books it as a batch or books every debit, `pending` until two TARGET
/// days after the collection day, `unconfirmed` after.
fn bank(run: &DebitRunRow, debits: &[DebitRow], lines: &[(String, String)], today: Date) -> Value {
    let batch = lines.iter().find(|(target, _)| target.starts_with("run:"));
    let each = debits.iter().all(|d| {
        lines
            .iter()
            .any(|(target, _)| target.strip_prefix("debit:") == Some(d.id.as_str()))
    });
    let booked = batch
        .or_else(|| (each && !debits.is_empty()).then(|| lines.last()).flatten())
        .and_then(|(_, on)| day::parse(on));
    if let Some(on) = booked {
        return json!({
            "state": "booked",
            "on": day::format(on),
            "bank_de": format!("vom Kreditinstitut gebucht am {}", format_date_de(on)),
        });
    }
    let Some(collection) = day::parse(&run.collection) else {
        return json!({ "state": "pending" });
    };
    let due = next_target_day(next_target_day(collection));
    if today <= due {
        json!({ "state": "pending", "bank_de": "noch nicht auf dem Kontoauszug" })
    } else {
        json!({
            "state": "unconfirmed",
            "since": day::format(due),
            "bank_de": format!("seit {} von der Bank nicht bestätigt", format_date_de(due)),
        })
    }
}

/// `GET /v1/debit-runs/{run}/pain.008`: the file for the bank.
pub(crate) async fn file(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
) -> Result<Response, Problem> {
    let run = stored_run(&state, &caller, &id).await?;
    let name = format!("attachment; filename=\"{}.pain.008.xml\"", run.id);
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".to_owned(),
            ),
            (header::CONTENT_DISPOSITION, name),
        ],
        run.file,
    )
        .into_response())
}

/// The query of `GET /v1/debits`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DebitQuery {
    account: Option<AccountId>,
}

/// `GET /v1/debits?account=`: the debits, of one account or all.
pub(crate) async fn list(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Query(query): Query<DebitQuery>,
) -> Result<Json<Value>, Problem> {
    let debits = state
        .store
        .debits(
            caller.creditor.as_str(),
            (None, query.account.as_ref().map(AccountId::as_str)),
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({
        "debits": debits.iter().map(debit_json).collect::<Vec<_>>()
    })))
}

/// A reason code as ISO 20022 lists them: four capital letters or digits.
pub(crate) fn reason_code(code: &str) -> Result<String, Problem> {
    let code = code.trim().to_ascii_uppercase();
    if code.len() == 4 && code.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(code)
    } else {
        Err(refused(
            RefusalKind::InvalidText,
            "Der Rückgabegrund (reason) ist ein Code aus vier Zeichen, etwa AM04.",
        ))
    }
}

/// What the bank did with a debit, as one of the bank's files or a clerk reports it.
pub(crate) struct Outcome<'a> {
    /// `rejected` (pain.002) or `returned` (camt, or a clerk).
    pub state: &'static str,
    /// The day.
    pub on: Date,
    /// The reason code.
    pub code: &'a str,
    /// The bank's fee.
    pub fee: Decimal,
}

/// Book a debit's return: its items open again with the reason, the fee as an item of its
/// own; with the bank line that reported it, if any. A debit returned before answers as it
/// stands.
pub(crate) async fn book_return(
    state: &AppState,
    caller: &Caller,
    debit: &DebitRow,
    outcome: &Outcome<'_>,
    line: Option<LineRow>,
) -> Result<(), Problem> {
    let account = AccountId::new(debit.account.clone())?;
    let cleared = cleared_items(debit)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let head = tenant.books.head();
    if let Err(refusal) = tenant.books.return_debit(
        &debit.id,
        &account,
        &cleared,
        (outcome.fee, outcome.code),
        outcome.on,
    ) {
        if tenant.books.head() != head {
            state.rebuild(&caller.creditor, &mut tenant).await?;
        }
        return Err(refusal.into());
    }
    let command_account = account.clone();
    let command = Command::DebitReturn {
        debit: debit.id.clone(),
        account,
        cleared,
        fee: outcome.fee,
        code: outcome.code.to_owned(),
        on: outcome.on,
    };
    let returned = Fact::by(caller, &debit.id).own(
        state,
        &konto_events::debit::Returned {
            creditor: caller.creditor.to_string(),
            account: debit.account.clone(),
            debit: debit.id.clone(),
            reason: outcome.code.to_owned(),
            on: outcome.on,
        },
        to(&[OPERATOR]),
    )?;
    let mut events = vec![returned];
    // A reason that makes the mandate unusable ends it here, unless the customer already
    // replaced it: the next run must not collect from a closed account.
    let mut end = None;
    if ends_mandate(outcome.code) {
        let current = state
            .store
            .mandate(caller.creditor.as_str(), &debit.account)
            .await
            .map_err(|e| db(&e))?;
        if current.is_some_and(|m| m.reference == debit.mandate) {
            events.push(crate::settings::changed(
                state,
                (caller, &command_account),
                &debit.mandate,
                MandateState::Ended,
            )?);
            end = Some(MandateEnd {
                account: debit.account.clone(),
                reference: debit.mandate.clone(),
                debit: debit.id.clone(),
                reason: outcome.code.to_owned(),
            });
        }
    }
    let recorded = DebitOutcome {
        id: debit.id.clone(),
        state: outcome.state,
        on: day::format(outcome.on),
        reason: outcome.code.to_owned(),
        fee: outcome.fee.to_string(),
    };
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.debit_outcome = Some(recorded);
                w.bank_line = line;
                w.mandate_end = end;
                w.events = events;
            },
        )
        .await
}

/// The body of `POST /v1/debits/{id}/return`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReturnBody {
    #[serde(with = "day")]
    on: Date,
    reason: String,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    fee: Option<Decimal>,
}

/// `POST /v1/debits/{id}/return`: the bank returned a debit outside a file it sent; its
/// items open again and the bank's fee is charged as damages [BGB § 280 Abs. 1].
pub(crate) async fn returned(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
    Body(body): Body<ReturnBody>,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let code = reason_code(&body.reason)?;
    let fee = body.fee.unwrap_or_default();
    if fee < Decimal::ZERO || fee.scale() > 2 {
        return Err(refused(
            RefusalKind::InvalidAmount,
            "Die Rücklastschriftgebühr (fee) ist ein Betrag ab 0,00 € in Cent.",
        ));
    }
    let debit = debit_of(&state, creditor, &id).await?;
    if debit.state != "booked" {
        return if debit.outcome_on.as_deref() == Some(day::format(body.on).as_str())
            && debit.reason.as_deref() == Some(code.as_str())
        {
            Ok(Json(debit_json(&debit)))
        } else {
            Err(refused(
                RefusalKind::StaleEvidence,
                format!("Die Lastschrift {id} ist bereits als zurückgegeben erfasst."),
            ))
        };
    }
    let outcome = Outcome {
        state: "returned",
        on: body.on,
        code: &code,
        fee,
    };
    book_return(&state, &caller, &debit, &outcome, None).await?;
    Ok(Json(debit_json(&debit_of(&state, creditor, &id).await?)))
}

async fn debit_of(state: &AppState, creditor: &str, id: &str) -> Result<DebitRow, Problem> {
    state
        .store
        .debit(creditor, id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Lastschrift {id}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Date {
        day::parse(text).unwrap()
    }

    #[test]
    fn a_collection_day_is_a_target_day_within_fourteen_days() {
        // Thursday 16.12.2027: Friday 17.12. is the first day; 25. and 26.12. are closed.
        assert!(check_collection(d("2027-12-16"), d("2027-12-17")).is_ok());
        assert!(check_collection(d("2027-12-16"), d("2027-12-16")).is_err());
        assert!(check_collection(d("2027-12-16"), d("2027-12-31")).is_err());
        let Err(Problem::Refused(r)) = check_collection(d("2027-12-20"), d("2027-12-25")) else {
            panic!("Christmas is no TARGET day");
        };
        assert_eq!(r.kind, RefusalKind::NotATargetDay);
        assert_eq!(r.subject.as_deref(), Some("2027-12-27"));
    }

    fn debit(id: &str, sequence: &str, amount: &str) -> DebitRow {
        DebitRow {
            id: id.into(),
            run: "DD-1".into(),
            account: "VK-1".into(),
            mandate: format!("M-{id}"),
            signed: "2026-11-02".into(),
            sequence: sequence.into(),
            amount: amount.into(),
            iban: "DE02120300000000202051".into(),
            name: "Erika Müller".into(),
            remittance: "Rechnung R-1".into(),
            cleared: "[]".into(),
            state: "booked".into(),
            outcome_on: None,
            reason: None,
            fee: None,
        }
    }

    #[test]
    fn a_run_is_one_block_per_sequence_type_on_its_collection_day() {
        let seller: konto_bill::Seller = serde_json::from_str(r#"{"name":"Stadtwerke Süd","address":{"lines":["Werkstraße 1"],"post_code":"12345","city":"Musterstadt","country":"DE"},"tax_number":"123/456/78901","contact":{"name":"Service","phone":"+49 30 1","email":"s@sw.de"},"electronic_address":"r@sw.de","iban":"DE89370400440532013000","creditor_id":"DE98ZZZ09999999999"}"#).unwrap();
        let run = DebitRunRow {
            id: "DD-1".into(),
            on_date: "2027-03-01".into(),
            collection: "2027-03-03".into(),
            created: "2027-03-01T09:00:00".into(),
            confirmed_by: "clerk:anna".into(),
            count: 3,
            total: "230.00".into(),
            file: String::new(),
        };
        let debits = [
            debit("a", "RCUR", "100.00"),
            debit("b", "FRST", "80.00"),
            debit("c", "RCUR", "50.00"),
        ];
        let built = collection(&seller, &run, &debits).unwrap();
        let groups = built.groups();
        assert_eq!(groups.len(), 2);
        let read: Vec<_> = groups
            .iter()
            .map(|g| {
                (
                    g.payment_info_id().unwrap().to_owned(),
                    g.sequence_type(),
                    g.collection_date().to_string(),
                    g.entry_count(),
                    g.total_ct(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (
                    "DD-1-FRST".into(),
                    sepa::SequenceType::Frst,
                    "2027-03-03".into(),
                    1,
                    8_000
                ),
                (
                    "DD-1-RCUR".into(),
                    sepa::SequenceType::Rcur,
                    "2027-03-03".into(),
                    2,
                    15_000
                ),
            ]
        );
        assert_eq!((built.message_id(), built.total_ct()), ("DD-1", 23_000));
        // The names go to the bank in the Latin set SEPA allows.
        assert_eq!(built.initiating_party(), "Stadtwerke Sued");
        assert!(collection_file(&seller, &run, &debits).is_ok());
    }
}
