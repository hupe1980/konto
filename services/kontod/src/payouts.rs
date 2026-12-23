//! Payouts: where an account's credit goes, and the runs that pay it.
//!
//! A payout account is entered by the holder (signed in within 15 minutes) or a clerk and
//! verified by another clerk, so no single person can redirect money. A run is reviewed,
//! then confirmed: it pays every account whose open credit exceeds its open debits and whose
//! payout account is verified, books one transfer each and keeps a pain.001 file built
//! from the stored run, so the same run yields the same bytes. The bank's outcome comes
//! back per transfer; a returned transfer is booked back as an open credit.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use konto_core::{
    AccountId, Canon, Digest, Refusal, RefusalKind, Review, ReviewId, day, format_eur,
};
use konto_ledger::MAX_PAYOUTS;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;

use crate::auth::{Caller, Payer, Settings};
use crate::emit::{Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::profiles::outcome::{self, Direction, Movement};
use crate::routes::Body;
use crate::settings::{iban, masked, recent};
use crate::state::{AppState, Command, payees};
use crate::store::{PayoutAccount, PayoutRow, RunRow};

/// A SEPA name has at most 70 characters (`Cdtr/Nm`).
const MAX_NAME: usize = 70;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

/// A holder's name a transfer carries: letters, digits, spaces and the SEPA punctuation,
/// at most 70 characters once German letters are spelt out (`ü` → `ue`).
fn sepa_name(text: &str) -> Result<String, Problem> {
    let text = text.trim();
    let allowed = |c: char| c.is_alphanumeric() || c == ' ' || "/-?:().,'+".contains(c);
    let spelt = sepa::transliterate(text, sepa::Transliteration::German);
    if text.is_empty()
        || !text.chars().all(allowed)
        || spelt.chars().count() > MAX_NAME
        || !sepa::is_sepa_text(&spelt)
    {
        return Err(refused(
            RefusalKind::InvalidText,
            format!(
                "Der Kontoinhaber (name) hat 1 bis {MAX_NAME} Zeichen: Buchstaben, Ziffern, Leerzeichen und / - ? : ( ) . , ' +."
            ),
        ));
    }
    Ok(text.to_owned())
}

/// The digest a run binds: a re-entered or re-verified account makes the review stale.
fn revision(account: &PayoutAccount) -> Digest {
    let mut c = Canon::new("konto/payout-account/v1");
    c.u64(u64::try_from(account.seq).unwrap_or_default())
        .text(&account.iban)
        .text(&account.name)
        .text(account.verified_by.as_deref().unwrap_or_default());
    c.digest()
}

/// The payout account as the caller may see it.
pub(crate) fn view(account: Option<&PayoutAccount>, clerk: bool) -> Value {
    account.map_or(Value::Null, |a| {
        let mut out = json!({
            "iban": if clerk { a.iban.clone() } else { masked(&a.iban) },
            "name": a.name,
            "verified": a.verified.is_some(),
        });
        if clerk {
            out["revision"] = json!(a.seq);
            out["entered_by"] = json!(a.entered_by);
            out["verified_by"] = json!(a.verified_by);
        }
        out
    })
}

/// The body of `PUT /v1/accounts/{account}/payout-account`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entered {
    iban: String,
    name: String,
}

async fn answer(state: &AppState, caller: &Caller, account: &AccountId) -> Result<Value, Problem> {
    let current = state
        .store
        .payout_account(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?;
    Ok(json!({
        "account": account,
        "payout_account": view(current.as_ref(), caller.customer.is_none()),
    }))
}

/// `PUT /v1/accounts/{account}/payout-account`: where credit is paid; unverified until a
/// second person confirms it.
pub(crate) async fn put(
    State(state): State<AppState>,
    Settings(caller): Settings,
    Path(account): Path<AccountId>,
    headers: HeaderMap,
    Body(body): Body<Entered>,
) -> Result<Response, Problem> {
    caller.manages(&state.policy, &account)?;
    recent(&state, &caller)?;
    let _unchanged = crate::settings::unchanged(&state, &caller, &account, &headers).await?;
    let iban = iban(&body.iban)?;
    let name = sepa_name(&body.name)?;
    let creditor = caller.creditor.as_str();
    let current = state
        .store
        .payout_account(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    if !current
        .as_ref()
        .is_some_and(|c| c.iban == iban && c.name == name)
    {
        let change = json!({ "payout_account": { "iban": iban, "name": name } }).to_string();
        state
            .store
            .put_payout_account(
                creditor,
                account.as_str(),
                Some((&iban, &name)),
                (&caller.actor, state.now().unix_timestamp()),
                &change,
            )
            .await
            .map_err(|e| db(&e))?;
    }
    settled(&state, &caller, &account).await
}

/// The payout account after a change, tagged with the account's settings, which it is part of.
async fn settled(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<Response, Problem> {
    let tag = crate::conditional::etag(&crate::settings::view(state, caller, account).await?);
    let mut response = Json(answer(state, caller, account).await?).into_response();
    if let Ok(value) = header::HeaderValue::from_str(&tag) {
        response.headers_mut().insert(header::ETAG, value);
    }
    Ok(response)
}

/// `DELETE /v1/accounts/{account}/payout-account`: no more payouts to it.
pub(crate) async fn end(
    State(state): State<AppState>,
    Settings(caller): Settings,
    Path(account): Path<AccountId>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    caller.manages(&state.policy, &account)?;
    recent(&state, &caller)?;
    let _unchanged = crate::settings::unchanged(&state, &caller, &account, &headers).await?;
    let creditor = caller.creditor.as_str();
    if state
        .store
        .payout_account(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .is_some()
    {
        state
            .store
            .put_payout_account(
                creditor,
                account.as_str(),
                None,
                (&caller.actor, state.now().unix_timestamp()),
                r#"{"payout_account":null}"#,
            )
            .await
            .map_err(|e| db(&e))?;
    }
    settled(&state, &caller, &account).await
}

/// The body of a verification: the revision the clerk checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Verification {
    revision: i64,
}

/// `POST /v1/accounts/{account}/payout-account/verification`: a second clerk confirms the
/// revision they checked against the holder's evidence.
pub(crate) async fn verify(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(account): Path<AccountId>,
    Body(body): Body<Verification>,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let current = state
        .store
        .payout_account(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let Some(current) = current.filter(|c| c.seq == body.revision) else {
        return Err(refused(
            RefusalKind::PayoutAccountUnverified,
            format!(
                "Stand {} des Auszahlungskontos von {account} ist nicht mehr aktuell; bitte neu laden.",
                body.revision
            ),
        ));
    };
    if current.verified_by.is_some() {
        return Ok(Json(answer(&state, &caller, &account).await?));
    }
    if current.entered_by == caller.actor {
        return Err(refused(
            RefusalKind::FourEyes,
            "Ein Auszahlungskonto prüft eine andere Person als die, die es erfasst hat.",
        ));
    }
    state
        .store
        .verify_payout_account(
            creditor,
            account.as_str(),
            current.seq,
            (&caller.actor, state.now().unix_timestamp()),
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(answer(&state, &caller, &account).await?))
}

/// The body of a run's review and confirmation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunBody {
    #[serde(with = "day")]
    on: Date,
    #[serde(with = "day")]
    execution: Date,
    #[serde(default)]
    review: Option<Review>,
}

struct Selected {
    run: ReviewId,
    paid: Vec<(AccountId, PayoutAccount, Decimal)>,
    skipped: Vec<Value>,
    more: bool,
}

/// Who a run pays now: every account with credit to pay, in id order, at most
/// [`MAX_PAYOUTS`]; the run id is derived from what it pays.
async fn select(
    state: &AppState,
    caller: &Caller,
    books: &konto_ledger::Books,
    body: &RunBody,
) -> Result<Selected, Problem> {
    if body.execution < body.on {
        return Err(refused(
            RefusalKind::InvalidPeriod,
            "Der Ausführungstag liegt vor dem Buchungstag.",
        ));
    }
    let creditor = caller.creditor.as_str();
    let mut paid = Vec::new();
    let mut skipped = Vec::new();
    let mut more = false;
    for account in state
        .store
        .holder_accounts(creditor)
        .await
        .map_err(|e| db(&e))?
    {
        let account = AccountId::new(account)?;
        let Some(amount) = books.payable(&account)? else {
            continue;
        };
        let target = state
            .store
            .payout_account(creditor, account.as_str())
            .await
            .map_err(|e| db(&e))?;
        let reason = match &target {
            None => Some("no_account"),
            Some(t) if t.verified.is_none() => Some("unverified"),
            Some(_) => None,
        };
        match (reason, target) {
            (Some(reason), _) => skipped.push(json!({
                "account": account,
                "amount": amount.to_string(),
                "amount_de": format_eur(amount),
                "reason": reason,
            })),
            (None, Some(_)) if paid.len() == MAX_PAYOUTS => more = true,
            (None, Some(target)) => paid.push((account, target, amount)),
            (None, None) => {}
        }
    }
    let mut c = Canon::new("konto/payout-run/v1");
    c.date(body.on).date(body.execution).len(paid.len());
    for (account, target, _) in &paid {
        c.text(account.as_str()).digest_value(&revision(target));
    }
    let hex = c.digest().to_string();
    let run = ReviewId::new(format!(
        "PO{}{}",
        day::format(body.on).replace('-', ""),
        hex.get(hex.len().saturating_sub(12)..).unwrap_or_default()
    ))?;
    Ok(Selected {
        run,
        paid,
        skipped,
        more,
    })
}

fn stored_payees(paid: &[(AccountId, PayoutAccount, Decimal)]) -> Vec<(AccountId, Digest)> {
    paid.iter()
        .map(|(account, target, _)| (account.clone(), revision(target)))
        .collect()
}

fn remittance(payout: &konto_ledger::Payout) -> String {
    let text = if payout.bills.is_empty() {
        format!("Guthaben {}", payout.account)
    } else {
        format!("Gutschrift {}", payout.bills.join(", "))
    };
    text.chars().take(140).collect()
}

/// `POST /v1/payouts/review`: what a run would pay, and who it skips and why.
pub(crate) async fn review(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Body(body): Body<RunBody>,
) -> Result<Json<Value>, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let selected = select(&state, &caller, &tenant.books, &body).await?;
    let payees = payees(&stored_payees(&selected.paid));
    let (review, planned) = if payees.is_empty() {
        (None, vec![])
    } else {
        let (review, planned) = tenant.books.review_payouts(
            &state.key,
            selected.run.clone(),
            &caller.actor,
            body.on,
            &payees,
        )?;
        (Some(review), planned)
    };
    let total: Decimal = planned.iter().map(|p| p.amount).sum();
    let payouts: Vec<Value> = planned
        .iter()
        .zip(&selected.paid)
        .map(|(p, (_, target, _))| {
            json!({
                "id": p.id,
                "account": p.account,
                "amount": p.amount.to_string(),
                "amount_de": format_eur(p.amount),
                "iban": target.iban,
                "name": target.name,
                "remittance": remittance(p),
            })
        })
        .collect();
    Ok(Json(json!({
        "run": selected.run.as_str(),
        "on": day::format(body.on),
        "execution": day::format(body.execution),
        "payouts": payouts,
        "count": payouts.len(),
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

fn iso_date(date: Date) -> Result<sepa::IsoDate, Problem> {
    day::format(date).parse().map_err(|_| Problem::Internal)
}

/// The pain.001.001.09 file of a run, built only from what the run stores.
fn transfer_file(
    seller: &konto_bill::Seller,
    run: &RunRow,
    payouts: &[PayoutRow],
) -> Result<String, Problem> {
    let created: sepa::IsoDateTime = run.created.parse().map_err(|_| Problem::Internal)?;
    let execution = iso_date(day::parse(&run.execution).ok_or(Problem::Internal)?)?;
    let debtor: sepa::Iban = seller.iban.parse().map_err(|_| Problem::Internal)?;
    let mut group = sepa::CreditTransferGroup::new(&seller.name, &debtor, execution);
    for p in payouts {
        let iban: sepa::Iban = p.iban.parse().map_err(|_| Problem::Internal)?;
        let cents: Decimal =
            p.amount.parse::<Decimal>().map_err(|_| Problem::Internal)? * Decimal::ONE_HUNDRED;
        let cents = i64::try_from(cents.trunc().mantissa()).map_err(|_| Problem::Internal)?;
        group = group.add_entry(
            sepa::CreditTransferEntry::new(&p.name, iban, cents, &p.id)
                .with_description(&p.remittance),
        );
    }
    sepa::Pain001Builder::new(&seller.name, &run.id, created)
        .add_group(group)
        .build()
        .map_err(|e| {
            tracing::error!("pain.001: {e}");
            Problem::Internal
        })
}

/// Why a confirmation no longer matches its review: a reviewed account whose payout account
/// is now unverified or gone says so, anything else is stale.
fn mismatch(review: &Review, selected: &Selected) -> Problem {
    let reviewed = |account: &Value| {
        review.reads.iter().any(|r| {
            account
                .as_str()
                .is_some_and(|a| r.id.starts_with(&format!("item:{a}:")))
        })
    };
    if let Some(skipped) = selected.skipped.iter().find(|s| reviewed(&s["account"])) {
        return refused(
            RefusalKind::PayoutAccountUnverified,
            format!(
                "Das Auszahlungskonto von {} hat sich seit der Prüfung geändert und ist nicht geprüft.",
                skipped["account"].as_str().unwrap_or_default()
            ),
        );
    }
    refused(
        RefusalKind::StaleEvidence,
        "Seit der Prüfung haben sich Guthaben oder Auszahlungskonten geändert; bitte neu prüfen.",
    )
}

/// `POST /v1/payouts`: confirm a reviewed run; books it and keeps its transfer file.
pub(crate) async fn confirm(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Body(body): Body<RunBody>,
) -> Result<Response, Problem> {
    let review = body.review.clone().ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Die Prüfung (review) fehlt.".into(),
        )
    })?;
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?
        .clone();
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    if let Some(answer) = crate::idempotency::confirmed_before(
        &state,
        &review,
        (&caller.actor, "payout"),
        "Dieser Auszahlungslauf ist bereits bestätigt.",
    )
    .await?
    {
        return Ok(answer);
    }
    let selected = select(&state, &caller, &tenant.books, &body).await?;
    if selected.run != review.id {
        return Err(mismatch(&review, &selected));
    }
    let stored = stored_payees(&selected.paid);
    let head = tenant.books.head();
    let paid = match tenant.books.confirm_payouts(
        &state.key,
        &review,
        &caller.actor,
        body.on,
        &payees(&stored),
        false,
    ) {
        Ok(paid) => paid,
        Err(refusal) => {
            if tenant.books.head() != head {
                state.rebuild(&caller.creditor, &mut tenant).await?;
            }
            return Err(refusal.into());
        }
    };
    let rows = payout_rows(review.id.as_str(), &paid, &selected.paid);
    let total: Decimal = paid.iter().map(|p| p.amount).sum();
    let mut run = RunRow {
        id: review.id.as_str().to_owned(),
        on_date: day::format(body.on),
        execution: day::format(body.execution),
        created: created(&state),
        confirmed_by: caller.actor.clone(),
        count: i64::try_from(rows.len()).unwrap_or(i64::MAX),
        total: total.to_string(),
        file: String::new(),
    };
    run.file = transfer_file(&seller, &run, &rows)?;
    let command = Command::Payout {
        on: body.on,
        payees: stored,
        review: review.clone(),
    };
    let answer = run_json(&run, &rows);
    let transmission =
        crate::transmissions::opened(&state, &caller, &run.id, "pain.001", &run.file);
    let confirmed = confirmed(&state, &caller, &run, body.execution)?;
    let mut events = outcome::set_offs(
        &state,
        &Fact::by(&caller, &run.id),
        &tenant.books,
        (
            "payout",
            rows.iter().map(|r| (r.account.as_str(), r.id.as_str())),
        ),
        body.on,
    )?;
    events.insert(0, confirmed);
    let kept = crate::idempotency::used(&review, &caller.actor, "payout", answer.to_string());
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.review = Some(kept);
                w.transmission = transmission;
                w.payout_run = Some((run, rows));
                w.events = events;
            },
        )
        .await?;
    Ok(Json(answer).into_response())
}

/// The run's transfers as stored, each to the verified account it was reviewed with.
fn payout_rows(
    run: &str,
    paid: &[konto_ledger::Payout],
    selected: &[(AccountId, PayoutAccount, Decimal)],
) -> Vec<PayoutRow> {
    paid.iter()
        .zip(selected)
        .map(|(p, (_, target, _))| PayoutRow {
            id: p.id.clone(),
            run: run.to_owned(),
            account: p.account.to_string(),
            amount: p.amount.to_string(),
            iban: target.iban.clone(),
            name: target.name.clone(),
            remittance: remittance(p),
            state: "booked".into(),
            outcome_on: None,
            outcome_by: None,
            reason: None,
        })
        .collect()
}

/// A confirmed run, for the operator: its id, size and execution date, never an amount.
fn confirmed(
    state: &AppState,
    caller: &Caller,
    run: &RunRow,
    execution: Date,
) -> Result<konto_service::outbox::Outgoing, Problem> {
    Fact::by(caller, &run.id).own(
        state,
        &konto_events::payout::Confirmed {
            creditor: caller.creditor.to_string(),
            run: run.id.clone(),
            count: u32::try_from(run.count).unwrap_or(u32::MAX),
            execution,
        },
        to(&[OPERATOR]),
    )
}

fn payout_json(p: &PayoutRow) -> Value {
    let amount: Decimal = p.amount.parse().unwrap_or_default();
    let mut out = serde_json::to_value(p).unwrap_or(Value::Null);
    out["amount_de"] = json!(format_eur(amount));
    out
}

fn run_json(run: &RunRow, payouts: &[PayoutRow]) -> Value {
    let total: Decimal = run.total.parse().unwrap_or_default();
    let mut out = serde_json::to_value(run).unwrap_or(Value::Null);
    out["total_de"] = json!(format_eur(total));
    out["payouts"] = payouts.iter().map(payout_json).collect();
    out["file"] = json!(format!("/v1/payout-runs/{}/pain.001", run.id));
    out
}

async fn stored_run(state: &AppState, caller: &Caller, id: &str) -> Result<RunRow, Problem> {
    state
        .store
        .payout_run(caller.creditor.as_str(), id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Auszahlungslauf {id}")))
}

/// `GET /v1/payout-runs/{run}`.
pub(crate) async fn run(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let run = stored_run(&state, &caller, &id).await?;
    let payouts = state
        .store
        .payouts(caller.creditor.as_str(), (Some(&run.id), None))
        .await
        .map_err(|e| db(&e))?;
    let mut out = run_json(&run, &payouts);
    out["transmission"] = crate::transmissions::of_run(&state, &caller, &run.id).await?;
    Ok(Json(out))
}

/// `GET /v1/payout-runs/{run}/pain.001`: the file for the bank.
pub(crate) async fn file(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
) -> Result<Response, Problem> {
    let run = stored_run(&state, &caller, &id).await?;
    let name = format!("attachment; filename=\"{}.pain.001.xml\"", run.id);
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

/// The query of `GET /v1/payouts`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PayoutQuery {
    account: Option<AccountId>,
}

/// `GET /v1/payouts?account=`: the transfers, of one account or all.
pub(crate) async fn list(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Query(query): Query<PayoutQuery>,
) -> Result<Json<Value>, Problem> {
    let payouts = state
        .store
        .payouts(
            caller.creditor.as_str(),
            (None, query.account.as_ref().map(AccountId::as_str)),
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({
        "payouts": payouts.iter().map(payout_json).collect::<Vec<_>>()
    })))
}

async fn payout_of(state: &AppState, creditor: &str, id: &str) -> Result<PayoutRow, Problem> {
    state
        .store
        .payout(creditor, id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Auszahlung {id}")))
}

/// What the bank did with a transfer.
#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    /// Credited to the payee.
    Executed,
    /// Sent back.
    Returned,
}

/// Book a returned transfer back as an open credit, with the bank line that reported it,
/// if any.
pub(crate) async fn book_return(
    state: &AppState,
    caller: &Caller,
    payout: &PayoutRow,
    on: Date,
    reason: Option<String>,
    line: Option<crate::store::LineRow>,
) -> Result<(), Problem> {
    let creditor = caller.creditor.as_str();
    let account = AccountId::new(payout.account.clone())?;
    let amount: Decimal = payout.amount.parse().map_err(|_| Problem::Internal)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    tenant
        .books
        .return_payout(&payout.id, &account, amount, on)?;
    let command = Command::PayoutReturn {
        payout: payout.id.clone(),
        account,
        amount,
        on,
    };
    let fact = Fact::by(caller, &payout.id);
    let mut events = vec![fact.own(
        state,
        &konto_events::payout::Returned {
            creditor: creditor.to_owned(),
            account: payout.account.clone(),
            payout: payout.id.clone(),
            run: payout.run.clone(),
            on,
        },
        to(&[OPERATOR]),
    )?];
    // The bank's code when the clerk entered one, else `NARR`: the reason was given as text.
    let code = reason
        .as_deref()
        .filter(|r| {
            r.len() == 4
                && r.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
        .unwrap_or("NARR");
    let owed_again = tenant.books.payout_shares(&payout.id);
    events.extend(
        Movement {
            account: &payout.account,
            payment: &payout.id,
            state: outcome::State::Returned,
            direction: Some(Direction::Out),
            on,
            amount,
            contract: None,
            rf_reference: None,
            reason: Some(code),
            shares: &owed_again,
        }
        .emit(state, &fact)?,
    );
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.payout_return = Some((payout.id.clone(), day::format(on), reason));
                w.bank_line = line;
                w.events = events;
            },
        )
        .await
}

/// Record that the bank executed a transfer, as a file or a clerk reports it; false when it
/// is not `booked`.
pub(crate) async fn executed(
    state: &AppState,
    caller: &Caller,
    payout: &PayoutRow,
    on: Date,
) -> Result<bool, Problem> {
    let creditor = caller.creditor.as_str();
    let fact = Fact::by(caller, &payout.id);
    let mut events = vec![fact.own(
        state,
        &konto_events::payout::Executed {
            creditor: creditor.to_owned(),
            account: payout.account.clone(),
            payout: payout.id.clone(),
            run: payout.run.clone(),
            on,
        },
        to(&[OPERATOR]),
    )?];
    let paid = {
        let tenant = state.tenant(&caller.creditor).await?;
        let tenant = tenant.lock().await;
        tenant.books.payout_shares(&payout.id)
    };
    events.extend(
        Movement {
            account: &payout.account,
            payment: &payout.id,
            state: outcome::State::PaidOut,
            direction: Some(Direction::Out),
            on,
            amount: payout.amount.parse().map_err(|_| Problem::Internal)?,
            contract: None,
            rf_reference: None,
            reason: None,
            shares: &paid,
        }
        .emit(state, &fact)?,
    );
    state
        .store
        .payout_executed(
            creditor,
            &payout.id,
            &day::format(on),
            (&caller.actor, state.now().unix_timestamp()),
            &events,
        )
        .await
        .map_err(|e| db(&e))
}

/// The body of `POST /v1/payouts/{id}/outcome`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutcomeBody {
    state: Outcome,
    #[serde(with = "day")]
    on: Date,
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /v1/payouts/{id}/outcome`: executed, or returned (booked back as an open credit).
/// The same outcome again is answered as it stands.
pub(crate) async fn outcome(
    State(state): State<AppState>,
    Payer(caller): Payer,
    Path(id): Path<String>,
    Body(body): Body<OutcomeBody>,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let payout = payout_of(&state, creditor, &id).await?;
    let on = day::format(body.on);
    let settled = |p: &PayoutRow| {
        refused(
            RefusalKind::StaleEvidence,
            format!(
                "Die Auszahlung {} ist bereits als {} erfasst.",
                p.id,
                if p.state == "returned" {
                    "zurückgekommen"
                } else {
                    "ausgeführt"
                }
            ),
        )
    };
    match body.state {
        Outcome::Executed => {
            if payout.state == "executed" && payout.outcome_on.as_deref() == Some(on.as_str()) {
                return Ok(Json(payout_json(&payout)));
            }
            if !executed(&state, &caller, &payout, body.on).await? {
                return Err(settled(&payout));
            }
        }
        Outcome::Returned => {
            if payout.state == "returned" {
                return if payout.outcome_on.as_deref() == Some(on.as_str()) {
                    Ok(Json(payout_json(&payout)))
                } else {
                    Err(settled(&payout))
                };
            }
            if let Some(reason) = &body.reason {
                crate::access::name(reason)?;
            }
            book_return(&state, &caller, &payout, body.on, body.reason.clone(), None).await?;
        }
    }
    Ok(Json(payout_json(&payout_of(&state, creditor, &id).await?)))
}
