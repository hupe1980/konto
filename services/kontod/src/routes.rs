//! The HTTP routes. Every `/v1` route acts for the caller's creditor only.

use std::collections::{BTreeMap, BTreeSet};

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Path, Query, Request, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use konto_bill::{
    Bill, BillRequest, Buyer, Charge, InvoiceNumber, Line, MAX_SECTIONS, PaymentReceived,
    PrecedingInvoice, Scope, Section, Verdict, assemble, confirm_seal, nothing_to_bill, preview,
    recompute, review_seal,
};
use konto_collect::{AccountCase, ClaimState, ContractCase, Letters, assess};
use konto_core::{
    AccountId, ChargeId, Confirmation, Digest, PaymentId, Period, Refusal, RefusalKind, Review,
    ReviewId, day, day_list, format_date_de,
};
use konto_ledger::{Allocation, Item, Purpose, Side};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::Date;

use crate::auth::{Caller, Collector, Courier, Documents, Ledger, Producer, Reader, Sealer};
use crate::emit::{Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::profiles::Context;
use crate::profiles::rated::{Rated, RatedCharge};
use crate::profiles::terms::TermsDocument;
use crate::state::{AppState, Command, Tenant};

use crate::store::{BillRow, ChargeError, ChargeRow, Delivery};

/// Every route the service mounts, as `(method, path)`. The published contract lists exactly these.
pub const ROUTES: [(&str, &str); 113] = [
    ("GET", "/health"),
    ("GET", "/.well-known/security.txt"),
    ("GET", "/security.txt"),
    ("GET", "/.well-known/api-catalog"),
    ("GET", "/v1/legal"),
    ("GET", "/openapi.json"),
    ("POST", "/v1/charges"),
    ("PUT", "/v1/charges/{charge}/evidence"),
    ("POST", "/v1/sections"),
    ("POST", "/v1/bills/preview"),
    ("GET", "/v1/bills/{number}"),
    ("GET", "/v1/bills/{number}/document"),
    ("GET", "/v1/bills/{number}/evidence/{charge}"),
    ("POST", "/v1/accounts/{account}/erasure"),
    ("GET", "/v1/erasures/{id}"),
    ("POST", "/v1/erasures/{id}/confirmations"),
    ("GET", "/v1/bills/{number}/xrechnung"),
    ("GET", "/v1/bills/{number}/html"),
    ("GET", "/v1/bills/{number}/pdf"),
    ("GET", "/v1/deliveries"),
    ("POST", "/v1/deliveries/{number}/sent"),
    ("POST", "/v1/deliveries/{number}/failed"),
    ("POST", "/v1/deliveries/{number}/requeue"),
    ("POST", "/v1/payments"),
    ("GET", "/v1/payments/{id}"),
    ("POST", "/v1/payments/{id}/release"),
    ("POST", "/v1/payments/{id}/return"),
    ("PUT", "/v1/payment-references/{reference}"),
    ("DELETE", "/v1/payment-references/{reference}"),
    ("POST", "/v1/receivables"),
    ("GET", "/v1/accounts/{account}/charges"),
    ("GET", "/v1/accounts/{account}/holder"),
    ("POST", "/v1/accounts/{account}/holder"),
    ("PUT", "/v1/accounts/{account}/holder"),
    ("POST", "/v1/accounts/{account}/bills/preview"),
    ("POST", "/v1/accounts/{account}/bills/review"),
    ("POST", "/v1/accounts/{account}/bills/confirm"),
    ("POST", "/v1/accounts/{account}/allocations/review"),
    ("POST", "/v1/accounts/{account}/allocations/confirm"),
    ("GET", "/v1/accounts/{account}/items"),
    ("GET", "/v1/accounts/{account}/statement"),
    ("GET", "/v1/accounts/{account}/overview"),
    ("POST", "/v1/accounts/{account}/collections/assess"),
    ("POST", "/v1/accounts/{account}/invitations"),
    ("GET", "/v1/accounts/{account}/access"),
    ("DELETE", "/v1/accounts/{account}/access/{id}"),
    ("DELETE", "/v1/passkeys/{id}"),
    ("DELETE", "/v1/identities/{id}"),
    ("GET", "/v1/accounts/{account}/settings"),
    ("PUT", "/v1/accounts/{account}/payment"),
    ("PUT", "/v1/accounts/{account}/delivery"),
    ("GET", "/v1/signin"),
    ("POST", "/v1/signin"),
    ("POST", "/v1/signin/oidc"),
    ("GET", "/v1/signin/oidc/callback"),
    ("POST", "/v1/signin/finish"),
    ("POST", "/v1/signin/register"),
    ("POST", "/v1/signin/register/finish"),
    ("POST", "/v1/signout"),
    ("GET", "/v1/me"),
    ("GET", "/v1/staff"),
    ("POST", "/v1/staff/invitations"),
    ("DELETE", "/v1/staff/{id}"),
    ("GET", "/v1/search"),
    ("GET", "/v1/worklist"),
    ("POST", "/v1/me/invitations"),
    ("GET", "/v1/me/delegations"),
    ("POST", "/v1/me/delegations"),
    ("DELETE", "/v1/me/delegations/{id}"),
    ("POST", "/v1/events"),
    ("GET", "/v1/accounts/{account}/suspensions"),
    ("POST", "/v1/accounts/{account}/suspensions/proposal"),
    ("POST", "/v1/accounts/{account}/suspensions/decision"),
    ("GET", "/v1/orders"),
    ("POST", "/v1/sites"),
    ("GET", "/v1/sites"),
    ("DELETE", "/v1/sites/{id}"),
    ("GET", "/v1/orders/claims"),
    ("PUT", "/v1/accounts/{account}/payout-account"),
    ("DELETE", "/v1/accounts/{account}/payout-account"),
    ("POST", "/v1/accounts/{account}/payout-account/verification"),
    ("POST", "/v1/payouts/review"),
    ("POST", "/v1/payouts"),
    ("GET", "/v1/payouts"),
    ("POST", "/v1/payouts/{id}/outcome"),
    ("GET", "/v1/payout-runs/{run}"),
    ("GET", "/v1/payout-runs/{run}/pain.001"),
    ("POST", "/v1/bank/files"),
    ("GET", "/v1/bank/outbox"),
    ("GET", "/v1/bank/outbox/{run}"),
    ("POST", "/v1/bank/outbox/{run}/claim"),
    ("POST", "/v1/bank/outbox/{run}/sent"),
    ("POST", "/v1/bank/outbox/{run}/failed"),
    ("POST", "/v1/bank/outbox/{run}/requeue"),
    ("GET", "/v1/bank/lines"),
    ("POST", "/v1/bank/lines/{id}/assign"),
    ("POST", "/v1/bank/lines/{id}/dismiss"),
    ("POST", "/v1/debits/review"),
    ("POST", "/v1/debits"),
    ("GET", "/v1/debits"),
    ("POST", "/v1/debits/{id}/return"),
    ("GET", "/v1/debit-runs/{run}"),
    ("GET", "/v1/debit-runs/{run}/pain.008"),
    ("POST", "/v1/ledger/handovers"),
    ("GET", "/v1/ledger/handovers"),
    ("GET", "/v1/ledger/handovers/{number}"),
    ("POST", "/v1/ledger/handovers/{number}/outcome"),
    ("GET", "/v1/ledger/handovers/{number}/datev/{month}"),
    ("GET", "/v1/ledger/months/{month}"),
    ("POST", "/v1/ledger/imports"),
    ("GET", "/v1/feed"),
    ("GET", "/v1/subscriptions"),
    ("GET", "/v1/event-types"),
];

/// The routes that take no bearer token or session: a sign-in is how a customer gets one,
/// and an event is signed by its sender's webhook key instead.
pub const PUBLIC: [&str; 9] = [
    "/v1/events",
    "/v1/legal",
    "/v1/event-types",
    "/v1/signin",
    "/v1/signin/oidc",
    "/v1/signin/oidc/callback",
    "/v1/signin/finish",
    "/v1/signin/register",
    "/v1/signin/register/finish",
];

/// A JSON body whose rejection is a problem document.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Problem;

    async fn from_request(req: Request, state: &S) -> Result<Self, Problem> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(JsonRejection::BytesRejection(_)) => Err(Problem::Refused(Refusal::new(
                RefusalKind::TooLarge,
                "Die Anfrage ist zu groß (höchstens 16 MiB, ein Nachweis 4 MiB).",
            ))),
            Err(rejection) => Err(Problem::Rejected(rejection.status(), rejection.body_text())),
        }
    }
}

fn foreign(caller: &Caller, creditor: &konto_core::CreditorId) -> Result<(), Problem> {
    if &caller.creditor == creditor {
        Ok(())
    } else {
        Err(Problem::Refused(Refusal::new(
            RefusalKind::ForeignInput,
            format!(
                "Dieser Zugang handelt für {}, nicht für {creditor}.",
                caller.creditor
            ),
        )))
    }
}

fn confirmation(c: Confirmation) -> Problem {
    match c {
        Confirmation::Accepted => Problem::Internal,
        Confirmation::Stale => Problem::Refused(Refusal::new(
            RefusalKind::StaleEvidence,
            "Seit der Prüfung hat sich etwas geändert; bitte neu prüfen.",
        )),
        Confirmation::Refused(kind) => Problem::Refused(Refusal::new(kind, kind.hint_de())),
    }
}

pub(crate) fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

/// `GET /health`.
pub(crate) async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// `GET /openapi.json`: the published contract.
pub(crate) async fn openapi() -> Response {
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        include_str!("../openapi.json"),
    )
        .into_response()
}

/// `POST /v1/bills/preview`.
pub(crate) async fn bill_preview(
    Producer(caller): Producer,
    Body(request): Body<BillRequest>,
) -> Result<Json<Bill>, Problem> {
    foreign(&caller, &request.creditor)?;
    Ok(Json(preview(&request)?))
}

/// `GET /v1/bills/{number}`: the bill with its German title, its recompute verdict, its
/// `bill@1` digest and the lines whose evidence can be read.
pub(crate) async fn bill_read(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(number): Path<String>,
) -> Result<Json<Value>, Problem> {
    let bill = sealed_bill(&state, &caller, &number).await?;
    let digest = crate::profiles::digest(&bill_document(&state, &caller, &bill).await?)?;
    let verdict = recompute(&bill);
    let message = verdict.message_de();
    let matches = verdict == Verdict::Matches;
    let evidence = state
        .store
        .evidenced(caller.creditor.as_str(), &number)
        .await
        .map_err(|e| db(&e))?;
    let title = konto_render::title(&bill);
    Ok(Json(json!({
        "bill": bill, "title": title, "digest": digest, "evidence": evidence,
        "verdict": verdict, "matches": matches, "message": message,
        "einvoice": einvoice(&bill), "labels": konto_render::labels(&bill),
    })))
}

/// The e-invoice a sealed bill is, with the sentence its documents print.
#[must_use]
pub fn einvoice(bill: &Bill) -> Value {
    let profile = konto_render::einvoice_profile(bill);
    json!({
        "profile": profile.profile, "specification": profile.specification,
        "syntaxes": profile.syntaxes, "embedded_in_pdf": profile.embedded_in_pdf,
        "text": profile.sentence(),
    })
}

/// `GET /v1/bills/{number}/document`: the sealed bill as the umbrella's `bill@1`.
pub(crate) async fn bill_profile_document(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(number): Path<String>,
) -> Result<Json<Value>, Problem> {
    let bill = sealed_bill(&state, &caller, &number).await?;
    Ok(Json(bill_document(&state, &caller, &bill).await?))
}

/// The `bill@1` document of a sealed bill, with the zone and section digests recorded at
/// sealing.
async fn bill_document(state: &AppState, caller: &Caller, bill: &Bill) -> Result<Value, Problem> {
    let number = bill.number().ok_or(Problem::Internal)?.to_string();
    let context = state
        .store
        .bill_context(caller.creditor.as_str(), &number)
        .await
        .map_err(|e| db(&e))?
        .ok_or(Problem::Internal)?;
    let context: Context = serde_json::from_str(&context).unwrap_or_default();
    Ok(crate::profiles::document(bill, &context)?)
}

/// `POST /v1/payments`.
pub(crate) async fn payment(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Body(payment): Body<PaymentReceived>,
) -> Result<Response, Problem> {
    foreign(&caller, &payment.creditor)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let posted = tenant.books.receive(&payment)?;
    if !posted.replayed {
        let payment_json = serde_json::to_string(&payment).map_err(|_| Problem::Internal)?;
        let fact = Fact::by(&caller, payment.id.as_str());
        let mut events = vec![fact.own(
            &state,
            &konto_events::payment::Booked {
                creditor: caller.creditor.to_string(),
                account: payment.account.to_string(),
                payment: payment.id.to_string(),
                value_date: payment.date,
                contract: payment.contract.as_ref().map(ToString::to_string),
            },
            to(&[OPERATOR]),
        )?];
        events.extend(crate::earmarks::booked(&state, &fact, &payment, None)?);
        state
            .commit(
                &caller.creditor,
                &caller.actor,
                &mut tenant,
                &Command::Receive {
                    payment: payment.clone(),
                },
                |w| {
                    w.payment = Some((
                        payment.id.to_string(),
                        payment.account.to_string(),
                        payment_json,
                    ));
                    w.events = events;
                },
            )
            .await?;
    }
    // The tenant's lock is released first: lifting reads the books again.
    drop(tenant);
    crate::suspension::lift(&state, &caller.creditor, &payment.account, payment.date).await?;
    Ok(crate::idempotency::marked(
        Json(json!({ "entry": posted.entry.to_string(), "replayed": posted.replayed })),
        posted.replayed,
    ))
}

/// The body of an allocation review or confirmation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AllocationBody {
    payment: PaymentId,
    #[serde(default)]
    purpose: Option<Purpose>,
    #[serde(with = "day")]
    on: Date,
    #[serde(default)]
    review: Option<Review>,
}

fn allocation_json(allocation: &Allocation) -> Value {
    json!({ "allocation": allocation, "summary": allocation.summary_de() })
}

/// `POST /v1/accounts/{account}/allocations/review`.
pub(crate) async fn allocation_review(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(account): Path<AccountId>,
    Body(body): Body<AllocationBody>,
) -> Result<Json<Value>, Problem> {
    let purpose = body.purpose.unwrap_or(Purpose::None);
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let id = ReviewId::new(format!(
        "alloc-{}",
        &Digest::of(
            format!(
                "{account}\u{0}{}\u{0}{}",
                body.payment,
                day::format(body.on)
            )
            .as_bytes()
        )
        .to_string()[..32]
    ))?;
    let (review, allocation) = tenant.books.review_allocation(
        &state.key,
        id,
        &caller.actor,
        &account,
        &body.payment,
        &purpose,
        body.on,
    )?;
    let mut answer = allocation_json(&allocation);
    answer["review"] = serde_json::to_value(&review).map_err(|_| Problem::Internal)?;
    Ok(Json(answer))
}

/// `POST /v1/accounts/{account}/allocations/confirm`.
pub(crate) async fn allocation_confirm(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(account): Path<AccountId>,
    Body(body): Body<AllocationBody>,
) -> Result<Response, Problem> {
    let purpose = body.purpose.unwrap_or(Purpose::None);
    let review = body.review.ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Die Prüfung (review) fehlt.".into(),
        )
    })?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    if let Some(answer) = crate::idempotency::confirmed_before(
        &state,
        &review,
        (&caller.actor, "allocate"),
        "Diese Zuordnung ist bereits bestätigt.",
    )
    .await?
    {
        drop(tenant);
        // A crash may have come between the commit and lifting the account's suspensions.
        crate::suspension::lift(&state, &caller.creditor, &account, body.on).await?;
        return Ok(answer);
    }
    let allocation = tenant.books.confirm_allocation(
        &state.key,
        &review,
        &caller.actor,
        &account,
        &body.payment,
        &purpose,
        body.on,
        false,
    )?;
    let answer = allocation_json(&allocation);
    let command = Command::Allocate {
        account: account.clone(),
        payment: body.payment,
        purpose,
        on: body.on,
        review: review.clone(),
    };
    let kept = crate::idempotency::used(&review, &caller.actor, "allocate", answer.to_string());
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.review = Some(kept);
            },
        )
        .await?;
    drop(tenant);
    crate::suspension::lift(&state, &caller.creditor, &account, body.on).await?;
    Ok(Json(answer).into_response())
}

#[derive(Serialize)]
struct ItemView {
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    bill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    payment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contract: Option<String>,
    #[serde(with = "day")]
    due: Date,
    side: &'static str,
    original: String,
    open: String,
}

impl From<Item> for ItemView {
    fn from(i: Item) -> Self {
        Self {
            key: i.key,
            bill: i.bill,
            payment: i.payment.map(|p| p.to_string()),
            contract: i.contract.map(|c| c.to_string()),
            due: i.due,
            side: if i.side == Side::Debit {
                "debit"
            } else {
                "credit"
            },
            original: i.original.to_string(),
            open: i.open.to_string(),
        }
    }
}

/// `GET /v1/accounts/{account}/items`.
pub(crate) async fn items(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    caller.scope(&state.policy, &account)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let items: Vec<ItemView> = tenant
        .books
        .items(&account)?
        .into_iter()
        .map(ItemView::from)
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// `GET /v1/accounts/{account}/statement`.
pub(crate) async fn statement(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    caller.scope(&state.policy, &account)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let statement = tenant.books.statement(&account)?;
    Ok(Json(
        json!({ "statement": statement, "text": statement.render_de() }),
    ))
}

/// What is open on an account: `{amount, text_de, due, hint_de}`, the announced debit or
/// the last return with a `notice` the customer reads first, and the statement. `holder`
/// (the holder, a clerk or a token) may see the payer's IBAN; a delegate never does.
pub(crate) async fn open_on(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    account: &AccountId,
    holder: bool,
) -> Result<(Value, konto_ledger::Statement), Problem> {
    let (statement, due, returned, standing) = {
        let tenant = state.tenant(creditor).await?;
        let tenant = tenant.lock().await;
        let due = tenant
            .books
            .items(account)?
            .into_iter()
            .filter(|i| i.side == Side::Debit && i.open > rust_decimal::Decimal::ZERO)
            .map(|i| i.due)
            .min();
        let returned = tenant.books.has_returned(account)?;
        (
            tenant.books.statement(account)?,
            due,
            returned,
            tenant.books.standing(account)?,
        )
    };
    // What a contract's own payment is kept for lowers nothing else the customer owes; a
    // credit its terms keep from being set off is paid out beside what is owed.
    let balance = standing.balance();
    let owed = balance > rust_decimal::Decimal::ZERO;
    let payout = (owed && standing.credit > rust_decimal::Decimal::ZERO).then(|| {
        json!({
            "amount": standing.credit.to_string(),
            "amount_de": konto_core::format_eur(standing.credit),
            "text_de": "Wird ausgezahlt, nicht mit dem offenen Betrag verrechnet.",
        })
    });
    let due = due.filter(|_| owed);
    let mut open = json!({
        "amount": balance.to_string(),
        "text_de": konto_ledger::balance_de(balance),
        "due": due.map(day::format),
        "hint_de": due.map_or_else(
            || "Sie müssen nichts zahlen.".to_owned(),
            |d| format!("fällig am {}", konto_core::format_date_de(d)),
        ),
        "reserved": reserved(state, creditor, standing.kept).await?,
        "payout": payout,
        "debit": null,
        "returned": null,
        "notice": null,
    });
    let store = &state.store;
    // Once the customer has settled what came back, the return is history, not a notice.
    if returned
        && owed
        && let Some((debit, on, reason, fee)) = store
            .last_return(creditor.as_str(), account.as_str())
            .await
            .map_err(|e| db(&e))?
    {
        let seller = state.sellers.get(creditor).ok_or(Problem::Internal)?;
        let (view, notice) = returned_view(seller, account, balance, &debit, &on, &reason, &fee);
        open["returned"] = view;
        open["notice"] = notice;
    } else if let Some((collection, amount, iban)) = store
        .announced_debit(
            creditor.as_str(),
            account.as_str(),
            &day::format(state.today()),
        )
        .await
        .map_err(|e| db(&e))?
    {
        let collection_de = day::parse(&collection)
            .map(konto_core::format_date_de)
            .unwrap_or(collection.clone());
        let amount: rust_decimal::Decimal = amount.parse().unwrap_or_default();
        let amount_de = konto_core::format_eur(amount);
        let from = if holder {
            format!(" von {}", crate::settings::masked(&iban))
        } else {
            String::new()
        };
        let text = format!("Wird am {collection_de}{from} abgebucht: {amount_de}.");
        open["debit"] = json!({
            "collection": collection,
            "collection_de": collection_de,
            "amount": amount.to_string(),
            "amount_de": amount_de,
            "iban": holder.then(|| crate::settings::masked(&iban)),
        });
        open["hint_de"] = json!(text);
        open["notice"] = json!({ "status": "info", "text_de": text });
    }
    Ok((open, statement))
}

/// How a contract's section is titled, once its engine delivered one.
async fn section_title(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    contract: &str,
) -> Result<Option<String>, Problem> {
    let sections = state
        .store
        .sections_of(creditor.as_str(), contract)
        .await
        .map_err(|e| db(&e))?;
    Ok(sections
        .first()
        .and_then(|(_, body, _)| serde_json::from_str::<Section>(body).ok())
        .map(|s| s.title))
}

/// The payments kept for single contracts, each named by its contract's section: „Mobilfunk“.
async fn reserved(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    kept: Vec<konto_ledger::Kept>,
) -> Result<Vec<Value>, Problem> {
    let mut out = Vec::with_capacity(kept.len());
    for k in kept {
        let title = section_title(state, creditor, k.contract.as_str()).await?;
        out.push(json!({
            "payment": k.payment,
            "contract": k.contract,
            "title": title,
            "amount": k.amount.to_string(),
            "amount_de": konto_core::format_eur(k.amount),
            "on": day::format(k.on),
            "on_de": format_date_de(k.on),
        }));
    }
    Ok(out)
}

/// A returned debit as the account shows it while it is open, and the critical notice
/// that says what came back, why, what the bank charged and how to settle it.
fn returned_view(
    seller: &konto_bill::Seller,
    account: &AccountId,
    closing: rust_decimal::Decimal,
    debit: &str,
    on: &str,
    reason: &str,
    fee: &str,
) -> (Value, Value) {
    let on_de = day::parse(on).map_or_else(|| on.to_owned(), konto_core::format_date_de);
    let fee: rust_decimal::Decimal = fee.parse().unwrap_or_default();
    let iban = crate::access::grouped(&seller.iban);
    let charged = if fee > rust_decimal::Decimal::ZERO {
        format!(" Die Bank berechnet dafür {}.", konto_core::format_eur(fee))
    } else {
        String::new()
    };
    let text = format!(
        "Die Lastschrift kam am {on_de} zurück: {}.{charged} Bitte überweisen Sie {} an {} auf {iban}, Verwendungszweck {account}.",
        konto_core::reason_de(reason).unwrap_or("die Bank nannte keinen bekannten Grund"),
        konto_core::format_eur(closing),
        seller.name
    );
    (
        json!({
            "debit": debit,
            "on": on,
            "on_de": on_de,
            "reason": reason,
            "reason_de": konto_core::reason_label(reason),
            "fee": fee.to_string(),
            "fee_de": konto_core::format_eur(fee),
            "transfer": { "iban": iban, "name": seller.name, "reference": account },
        }),
        json!({ "status": "critical", "text_de": text }),
    )
}

/// `GET /v1/accounts/{account}/overview`: the account screen in one answer: what is open
/// and by when, the last bill and what changed against the one before, the Verlauf.
pub(crate) async fn overview(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    caller.scope(&state.policy, &account)?;
    let holder = caller.customer.as_ref().is_none_or(|c| {
        c.grants
            .iter()
            .any(|g| g.holder && g.account == account && g.creditor == caller.creditor)
    });
    let (open, statement) = open_on(&state, &caller.creditor, &account, holder).await?;
    let bills = parse::<Bill>(
        &state
            .store
            .bills_of(caller.creditor.as_str(), account.as_str())
            .await
            .map_err(|e| db(&e))?,
    )?;
    let last_bill = bills.last().map(|bill| {
        let previous = bills.len().checked_sub(2).and_then(|i| bills.get(i));
        // Bills of another period length or other sections are not comparable: no sentence.
        let change = previous
            .and_then(|p| konto_bill::variance(p, bill).ok())
            .map(|v| v.summary_de());
        json!({
            "number": bill.number().map(ToString::to_string),
            "title_de": konto_render::title(bill),
            "issue_date": day::format(bill.request.issue_date),
            "due_date": day::format(bill.request.due_date),
            "period": bill.request.period,
            "gross": bill.computed.gross_total.to_string(),
            "payable": bill.computed.payable.to_string(),
            "change_de": change,
        })
    });
    let mut timeline = statement.lines;
    timeline.reverse();
    Ok(Json(json!({
        "account": account,
        "open": open,
        "last_bill": last_bill,
        "timeline": timeline,
    })))
}

/// The body of a collections assessment.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssessBody {
    contracts: Vec<ContractInput>,
    #[serde(default, with = "day_list")]
    holidays: Vec<Date>,
    #[serde(with = "day")]
    on: Date,
    #[serde(default)]
    disputes: BTreeMap<String, ClaimState>,
}

/// One contract to assess: the engine's `collection-terms@1`, or the contract whose stored
/// terms apply, and what konto records.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContractInput {
    #[serde(default)]
    terms: Option<TermsDocument>,
    #[serde(default)]
    contract: Option<konto_core::ContractRef>,
    #[serde(default)]
    letters: Letters,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    monthly_instalment: Option<rust_decimal::Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    expected_annual: Option<rust_decimal::Decimal>,
}

/// `POST /v1/accounts/{account}/collections/assess`.
pub(crate) async fn collections(
    State(state): State<AppState>,
    Collector(caller): Collector,
    Path(account): Path<AccountId>,
    Body(body): Body<AssessBody>,
) -> Result<Json<Value>, Problem> {
    let mut contracts = Vec::with_capacity(body.contracts.len());
    for c in body.contracts {
        let terms = match (c.terms, c.contract) {
            (Some(document), _) => document.to_terms()?,
            (None, Some(contract)) => {
                crate::suspension::stored_terms(&state, caller.creditor.as_str(), &contract).await?
            }
            (None, None) => {
                return Err(Problem::Rejected(
                    axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                    "Jeder Vertrag nennt seine Bedingungen (terms) oder den Vertrag (contract)."
                        .into(),
                ));
            }
        };
        contracts.push(ContractCase {
            terms,
            letters: c.letters,
            monthly_instalment: c.monthly_instalment,
            expected_annual: c.expected_annual,
        });
    }
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let claims = tenant.books.claims(&account, &body.disputes)?;
    let case = AccountCase {
        account,
        creditor: caller.creditor.clone(),
        contracts,
        claims,
        holidays: body.holidays,
    };
    let assessment = assess(&case, body.on)?;
    Ok(Json(
        serde_json::to_value(&assessment).map_err(|_| Problem::Internal)?,
    ))
}

/// At most this many charges per delivery.
pub const MAX_CHARGES: usize = 1_000;

/// The body of a charge delivery.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Charges {
    /// The account the charges are for, where a document does not name its own.
    #[serde(default)]
    account: Option<AccountId>,
    charges: Vec<RatedCharge>,
}

/// `POST /v1/charges`: a producer delivers `rated-charge@1` documents.
pub(crate) async fn deliver_charges(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Body(body): Body<Charges>,
) -> Result<Json<Value>, Problem> {
    if body.charges.len() > MAX_CHARGES {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::TooLarge,
            format!("Eine Lieferung darf höchstens {MAX_CHARGES} Positionen enthalten."),
        )));
    }
    let (received, replayed) = store_charges(
        &state,
        (&caller.creditor, caller.engine.as_deref()),
        body.account.as_ref(),
        &body.charges,
    )
    .await?;
    Ok(Json(json!({ "received": received, "replayed": replayed })))
}

/// Map, check and store delivered `rated-charge@1` documents, all or none: the REST route's
/// and the event inbox's one way in. Answers `(received, replayed)`.
pub(crate) async fn store_charges(
    state: &AppState,
    (creditor, engine): (&konto_core::CreditorId, Option<&str>),
    account: Option<&AccountId>,
    delivered: &[RatedCharge],
) -> Result<(usize, usize), Problem> {
    store_lines(state, (creditor, engine), account, delivered)
        .await
        .map_err(|problem| match problem {
            Problem::Refused(r) => Problem::Refused(crate::profiles::to_producer(engine, r)),
            other => other,
        })
}

async fn store_lines(
    state: &AppState,
    (creditor, engine): (&konto_core::CreditorId, Option<&str>),
    account: Option<&AccountId>,
    delivered: &[RatedCharge],
) -> Result<(usize, usize), Problem> {
    let mut charges = Vec::with_capacity(delivered.len());
    let mut zones = Vec::with_capacity(delivered.len());
    for rated in delivered {
        // A line rated under a contract names its engine's contract only.
        if let Some(engine) = engine
            && crate::profiles::contract_owner(&rated.source_reference).is_some()
        {
            crate::profiles::owned(engine, &rated.source_reference)
                .map_err(|r| Problem::Refused(r.about(rated.client_reference.clone())))?;
        }
        let resolved = match engine {
            Some(engine) => feed_in_account(state, (creditor, engine), account, rated).await?,
            None => None,
        };
        let Rated { charge, zone } =
            rated.to_charge(resolved.as_ref().or(account), creditor.clone(), engine)?;
        charge.validate()?;
        charges.push(charge);
        zones.push(zone);
    }
    check_corrections(state, creditor, &mut charges).await?;
    let mut rows = Vec::with_capacity(charges.len());
    for (charge, zone) in charges.iter().zip(zones) {
        rows.push(ChargeRow {
            reference: charge.id.to_string(),
            account: charge.account.to_string(),
            body: serde_json::to_string(charge).map_err(|_| Problem::Internal)?,
            zone,
            correction: charge
                .corrects
                .as_ref()
                .zip(charge.position)
                .map(|(line, position)| (line.to_string(), i64::from(position))),
            engine: engine.map(str::to_owned),
        });
    }
    match state.store.put_charges(creditor.as_str(), &rows).await {
        Ok(counts) => Ok(counts),
        Err(ChargeError::Changed(reference)) => Err(Problem::Refused(
            Refusal::new(
                RefusalKind::DuplicateId,
                format!("Die Position {reference} ist bereits mit anderem Inhalt geliefert; eine Korrektur ist eine neue Position."),
            )
            .about(reference),
        )),
        Err(ChargeError::Conflict(reference)) => Err(Problem::Refused(
            Refusal::new(
                RefusalKind::CorrectionConflict,
                format!("Eine andere Lieferung hat zugleich dieselbe Position korrigiert wie {reference}; aus dieser Lieferung wurde nichts gespeichert."),
            )
            .about(reference),
        )),
        Err(ChargeError::Database(e)) => Err(db(&e)),
    }
}

/// The generator account a charge of a feed-in site books to: the one account of the
/// engine's active feed-in bindings for the charge's contract or site. A charge naming an
/// account must agree with them; one naming none must find exactly one.
async fn feed_in_account(
    state: &AppState,
    (creditor, engine): (&konto_core::CreditorId, &str),
    delivered_for: Option<&AccountId>,
    rated: &RatedCharge,
) -> Result<Option<AccountId>, Problem> {
    let named = rated
        .account
        .as_deref()
        .or(delivered_for.map(AccountId::as_str));
    let bindings = state
        .store
        .bindings_matching(creditor.as_str(), engine, &rated.source_reference)
        .await
        .map_err(|e| db(&e))?;
    let mut feed_in: Vec<&str> = bindings
        .iter()
        .filter(|b| b.purpose == crate::sites::Purpose::FeedIn.as_str())
        .map(|b| b.account.as_str())
        .collect();
    feed_in.dedup();
    let reference = &rated.source_reference;
    let unresolved = |why: String| {
        Problem::Refused(
            Refusal::new(RefusalKind::AccountUnresolved, why).about(rated.client_reference.clone()),
        )
    };
    match (named, feed_in.as_slice()) {
        (Some(named), []) => Ok(Some(AccountId::new(named)?)),
        (Some(named), [one]) if *one == named => Ok(Some(AccountId::new(named)?)),
        (Some(named), _) => Err(unresolved(format!(
            "Die Position nennt {named}; die Einspeisestelle {reference} ist an {} gebunden.",
            feed_in.join(", ")
        ))),
        (None, [one]) => Ok(Some(AccountId::new(*one)?)),
        (None, []) if bindings.is_empty() => Err(unresolved(format!(
            "Die Position nennt kein Konto, und {reference} ist an kein Konto gebunden."
        ))),
        (None, []) => Err(unresolved(format!(
            "Die Position nennt kein Konto; {reference} ist nur als Bezugsstelle gebunden, nicht als Einspeisestelle."
        ))),
        (None, _) => Err(unresolved(format!(
            "Die Position nennt kein Konto; {reference} ist als Einspeisestelle an mehrere Konten gebunden ({}).",
            feed_in.join(", ")
        ))),
    }
}

/// A correction names a line konto received for the same creditor and account, in the store
/// or in the same delivery, and keeps its VAT. Each takes the next position of its line, in
/// delivery order after the stored ones, and [`Line`] decides whether it is the Storno or
/// refuses it. A charge already stored is a replay and keeps what was decided then, also
/// when it is found only in its line: an identical delivery running at the same time may
/// commit between the two reads.
async fn check_corrections(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    charges: &mut [Charge],
) -> Result<(), Problem> {
    let creditor = creditor.as_str();
    let stored = |body: &str| serde_json::from_str::<Charge>(body).map_err(|_| Problem::Internal);
    let mut lines: BTreeMap<ChargeId, (Charge, Line)> = BTreeMap::new();
    let mut in_lines: BTreeMap<ChargeId, Charge> = BTreeMap::new();
    for at in 0..charges.len() {
        let Some(corrects) = charges[at].corrects.clone() else {
            continue;
        };
        let id = charges[at].id.clone();
        if let Some((_, body, _)) = state
            .store
            .charge(creditor, id.as_str())
            .await
            .map_err(|e| db(&e))?
        {
            let before = stored(&body)?;
            (charges[at].position, charges[at].reversal) = (before.position, before.reversal);
            continue;
        }
        if !lines.contains_key(&corrects) {
            let old = match charges.iter().find(|c| c.id == corrects) {
                Some(c) => Some(c.clone()),
                None => match state
                    .store
                    .charge(creditor, corrects.as_str())
                    .await
                    .map_err(|e| db(&e))?
                {
                    Some((_, body, _)) => Some(stored(&body)?),
                    None => None,
                },
            };
            let Some(old) = old.filter(|c| c.account == charges[at].account) else {
                return Err(Problem::Refused(
                    Refusal::new(
                        RefusalKind::CorrectionUnknown,
                        format!(
                            "Die Korrektur {id} nennt die Position {corrects}, die für {} nicht geliefert wurde.",
                            charges[at].account
                        ),
                    )
                    .about(id.as_str()),
                ));
            };
            let mut line = Line::of(&old);
            for body in state
                .store
                .line(creditor, corrects.as_str())
                .await
                .map_err(|e| db(&e))?
            {
                let before = stored(&body)?;
                line.apply(&before).map_err(|_| Problem::Internal)?;
                in_lines.insert(before.id.clone(), before);
            }
            lines.insert(corrects.clone(), (old, line));
        }
        if let Some(before) = in_lines.get(&id) {
            (charges[at].position, charges[at].reversal) = (before.position, before.reversal);
            continue;
        }
        let (old, line) = lines.get_mut(&corrects).ok_or(Problem::Internal)?;
        if old.vat != charges[at].vat {
            return Err(Problem::Refused(
                Refusal::new(
                    RefusalKind::CorrectionVatChanged,
                    format!("Die Korrektur {id} hat eine andere Umsatzsteuer als die Position {corrects}."),
                )
                .about(id.as_str()),
            ));
        }
        let step = line.apply(&charges[at]).map_err(Problem::Refused)?;
        (charges[at].position, charges[at].reversal) = (Some(step.position), step.storno);
    }
    Ok(())
}

/// The body of a section delivery.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sections {
    sections: Vec<Value>,
}

/// `POST /v1/sections`: a producer delivers `bill-section@1` documents, one per contract.
pub(crate) async fn sections(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Body(body): Body<Sections>,
) -> Result<Json<Value>, Problem> {
    if body.sections.len() > MAX_SECTIONS {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::TooLarge,
            format!("Höchstens {MAX_SECTIONS} Abschnitte je Lieferung."),
        )));
    }
    let rows = body
        .sections
        .iter()
        .map(|document| {
            let received = crate::profiles::section::receive(document)?;
            if let Some(engine) = caller.engine.as_deref() {
                received.owned_by(engine)?;
            }
            Ok((
                received.contract.to_string(),
                received.section.key.to_string(),
                serde_json::to_string(&received.section).map_err(|_| Problem::Internal)?,
                received.digest,
            ))
        })
        .collect::<Result<Vec<_>, Problem>>()?;
    state
        .store
        .put_sections(caller.creditor.as_str(), &rows)
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({ "stored": rows.len() })))
}

/// `GET /v1/accounts/{account}/charges`: the inbox, charges not yet billed, and the same as
/// lines to read: the earliest end first, each with its net and all of them summed. Beside
/// them the account's contracts, one of which a clerk may assign a payment to.
pub(crate) async fn inbox(
    State(state): State<AppState>,
    Sealer(caller): Sealer,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    let rows = state
        .store
        .open_charges(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let bodies: Vec<String> = rows.into_iter().map(|(body, _)| body).collect();
    let charges = parse::<Charge>(&bodies)?;
    let mut lines = charges
        .iter()
        .map(Unbilled::of)
        .collect::<Result<Vec<_>, _>>()?;
    lines.sort_by(|a, b| (a.end, &a.charge).cmp(&(b.end, &b.charge)));
    let net: rust_decimal::Decimal = lines.iter().map(|l| l.net).sum();
    let mut contracts = crate::erasure::known_contracts(&state, &caller.creditor, &account).await?;
    contracts.extend(charges.iter().map(|c| c.contract.to_string()));
    let mut named = Vec::with_capacity(contracts.len());
    for contract in contracts {
        let title = section_title(&state, &caller.creditor, &contract).await?;
        named.push(json!({ "contract": contract, "title": title }));
    }
    Ok(Json(json!({
        "charges": charges,
        "contracts": named,
        "lines": lines,
        "net": net.to_string(),
        "net_de": konto_core::format_eur(net),
    })))
}

fn parse<T: DeserializeOwned>(bodies: &[String]) -> Result<Vec<T>, Problem> {
    bodies
        .iter()
        .map(|b| {
            serde_json::from_str(b).map_err(|e| {
                tracing::error!("stored row unreadable: {e}");
                Problem::Internal
            })
        })
        .collect()
}

/// What a bill for an account covers.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BillPeriod {
    #[serde(default)]
    series: Option<String>,
    #[serde(default)]
    number: Option<InvoiceNumber>,
    period: Period,
    /// The first day after the last service taken: later than the period's end to bill
    /// charges in advance.
    #[serde(default, with = "konto_core::day_option")]
    charges_end: Option<Date>,
    #[serde(with = "day")]
    issue_date: Date,
    #[serde(with = "day")]
    due_date: Date,
    #[serde(default)]
    review: Option<Review>,
    /// Which charges: `taxed` or `out_of_scope`; by default the taxed ones while any are open.
    #[serde(default)]
    scope: Option<Scope>,
}

/// Charges of the other scope that wait in the period for their own document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Waiting {
    scope: Scope,
    count: usize,
}

/// A charge not billed yet, as a person reads it. In a preview or review it is one whose
/// service ends after what the bill takes: a later bill or a later `charges_end` takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Unbilled {
    charge: ChargeId,
    contract: konto_core::ContractRef,
    description: String,
    #[serde(with = "day")]
    start: Date,
    #[serde(with = "day")]
    end: Date,
    #[serde(with = "rust_decimal::serde::str")]
    net: rust_decimal::Decimal,
    net_de: String,
    /// The end price as people read it, where the charge states one.
    #[serde(skip_serializing_if = "Option::is_none")]
    gross_de: Option<String>,
}

impl Unbilled {
    fn of(charge: &Charge) -> Result<Self, Refusal> {
        let net = charge.net()?;
        Ok(Self {
            charge: charge.id.clone(),
            contract: charge.contract.clone(),
            description: charge.description.clone(),
            start: charge.period.start(),
            end: charge.period.end(),
            net,
            net_de: konto_core::format_eur(net),
            gross_de: charge
                .tax_included
                .then(|| charge.stated().map(konto_core::format_eur))
                .transpose()?,
        })
    }
}

/// What a bill is assembled from, and what waits for another document.
struct Assembled {
    request: BillRequest,
    channel: Channel,
    context: Context,
    waiting: Option<Waiting>,
    later: Vec<Unbilled>,
}

/// What the inbox makes for a period.
enum Draft {
    Bill(Box<Assembled>),
    /// No charge to bill: why, and what waits instead.
    Nothing {
        refusal: Refusal,
        waiting: Option<Waiting>,
        later: Vec<Unbilled>,
    },
}

impl Draft {
    /// The bill, for a step that needs one.
    fn bill(self) -> Result<Assembled, Refusal> {
        match self {
            Self::Bill(bill) => Ok(*bill),
            Self::Nothing { refusal, .. } => Err(refusal),
        }
    }
}

/// The account's bill request for a period, from the inbox, the sections and the payments
/// with an open amount in the books.
async fn assembled(
    state: &AppState,
    caller: &Caller,
    tenant: &Tenant,
    account: &AccountId,
    body: &BillPeriod,
) -> Result<Draft, Problem> {
    let creditor = caller.creditor.as_str();
    let rows = state
        .store
        .open_charges(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let mut all = Vec::with_capacity(rows.len());
    for (body_json, zone) in rows {
        let charge: Charge = serde_json::from_str(&body_json).map_err(|_| Problem::Internal)?;
        all.push((charge, zone));
    }
    let until = body.charges_end.unwrap_or(body.period.end());
    let mut later = all
        .iter()
        .filter(|(c, _)| !c.billable_until(until))
        .map(|(c, _)| Unbilled::of(c))
        .collect::<Result<Vec<_>, _>>()?;
    later.sort_by(|a, b| (a.end, &a.charge).cmp(&(b.end, &b.charge)));
    let in_period = |scope: Scope| {
        all.iter()
            .filter(move |(c, _)| c.billable_until(until) && Scope::of(&c.vat) == scope)
    };
    let scope = body
        .scope
        .unwrap_or(if in_period(Scope::Taxed).next().is_some() {
            Scope::Taxed
        } else {
            Scope::OutOfScope
        });
    let other = match scope {
        Scope::Taxed => Scope::OutOfScope,
        Scope::OutOfScope => Scope::Taxed,
    };
    let waiting = Some(Waiting {
        scope: other,
        count: in_period(other).count(),
    })
    .filter(|w| w.count > 0);
    if in_period(scope).next().is_none() {
        let refusal = nothing_yet(nothing_to_bill(account, until), &later);
        return Ok(Draft::Nothing {
            refusal,
            waiting,
            later,
        });
    }
    let zones: BTreeSet<String> = in_period(scope).map(|(_, z)| z.clone()).collect();
    let charges: Vec<Charge> = all
        .iter()
        .filter(|(c, _)| Scope::of(&c.vat) == scope)
        .map(|(c, _)| c.clone())
        .collect();
    let preceding = preceding(state, creditor, &charges, until).await?;
    let (sections, section_digests) = sections_for(state, creditor, &charges, until).await?;
    let zone = match zones.len() {
        0 | 1 => zones.into_iter().next().unwrap_or_default(),
        _ => {
            return Err(Problem::Refused(Refusal::new(
                RefusalKind::InvalidPeriod,
                format!("Die Positionen für {account} sind in verschiedenen Zeitzonen bewertet."),
            )));
        }
    };
    let self_billing = self_billing(state, creditor, account).await?;
    let payments = if self_billing.is_some() {
        Vec::new()
    } else {
        open_payments(state, tenant, creditor, account).await?
    };
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?;
    let (buyer, channel) = buyer_of(state, creditor, account).await?;
    let mut request = assemble(
        account,
        &caller.creditor,
        (body.period, body.charges_end),
        body.issue_date,
        body.due_date,
        (seller, &buyer),
        &charges,
        &sections,
        &payments,
        (scope, &preceding),
    )?;
    request.self_billing = self_billing;
    cap_earmarked(&mut request)?;
    Ok(Draft::Bill(Box::new(Assembled {
        request,
        channel,
        context: Context {
            zone,
            section_digests,
        },
        waiting,
        later,
    })))
}

/// A payment made for one contract pays what that contract owes on this bill and no more; the
/// rest stays kept for it. Left out where the contract owes nothing.
fn cap_earmarked(request: &mut BillRequest) -> Result<(), Problem> {
    if request.payments.iter().all(|p| p.contract.is_none()) {
        return Ok(());
    }
    let payments = std::mem::take(&mut request.payments);
    let mut owed: BTreeMap<konto_core::ContractRef, rust_decimal::Decimal> =
        konto_ledger::bill_items(&preview(request)?)?
            .into_iter()
            .map(|item| (item.contract, item.gross))
            .collect();
    request.payments = payments
        .into_iter()
        .filter_map(|p| {
            let Some(contract) = &p.contract else {
                return Some(p);
            };
            let left = owed.get_mut(contract)?;
            let part = p.amount.min(*left);
            if part <= rust_decimal::Decimal::ZERO {
                return None;
            }
            *left -= part;
            Some(p.part(part))
        })
        .collect();
    Ok(())
}

/// An empty bill's refusal, saying what waits and which `charges_end` takes it.
fn nothing_yet(refusal: Refusal, later: &[Unbilled]) -> Refusal {
    let Some(next) = later.first() else {
        return refusal;
    };
    let waiting = match later.len() {
        1 => "Eine Position endet später".to_owned(),
        n => format!("{n} Positionen enden später"),
    };
    let last = next.end.previous_day().unwrap_or(next.end);
    Refusal::new(
        refusal.kind,
        format!(
            "{} {waiting}, die nächste ({}) am {}: mit charges_end {} wird sie im Voraus abgerechnet.",
            refusal.message,
            next.charge,
            format_date_de(last),
            day::format(next.end)
        ),
    )
    .about(next.charge.as_str())
}

/// The account's payments with an open amount. What earlier bills left of an instalment comes
/// with the tax they left of it, so no tax is deducted twice [UStG § 14 Abs. 5 Satz 2].
async fn open_payments(
    state: &AppState,
    tenant: &Tenant,
    creditor: &str,
    account: &AccountId,
) -> Result<Vec<PaymentReceived>, Problem> {
    let open: BTreeMap<String, (rust_decimal::Decimal, Option<konto_core::ContractRef>)> = tenant
        .books
        .items(account)?
        .into_iter()
        .filter(|i| i.side == Side::Credit)
        .filter_map(|i| Some((i.payment?.to_string(), (i.open, i.earmark))))
        .collect();
    let mut stated: BTreeMap<String, rust_decimal::Decimal> = BTreeMap::new();
    let mut payments: Vec<PaymentReceived> = parse::<PaymentReceived>(
        &state
            .store
            .payments(creditor, account.as_str())
            .await
            .map_err(|e| db(&e))?,
    )?
    .into_iter()
    .filter_map(|mut p| {
        let (open, earmark) = open.get(p.id.as_str())?;
        if let Some(tax) = p.tax {
            stated.insert(p.id.to_string(), tax);
        }
        p.contract.clone_from(earmark);
        Some(p.part(*open))
    })
    .collect();
    if payments.iter().all(|p| p.tax.is_none()) {
        return Ok(payments);
    }
    let bills = state
        .store
        .bills_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let mut deducted: BTreeMap<String, rust_decimal::Decimal> = BTreeMap::new();
    for payment in parse::<Bill>(&bills)?
        .into_iter()
        .flat_map(|b| b.request.payments)
    {
        *deducted.entry(payment.id.to_string()).or_default() += payment.tax.unwrap_or_default();
    }
    for payment in &mut payments {
        let id = payment.id.as_str();
        if let (Some(part), Some(stated), Some(before)) =
            (payment.tax, stated.get(id), deducted.get(id))
        {
            payment.tax =
                Some(part.min(stated - before)).filter(|t| *t > rust_decimal::Decimal::ZERO);
        }
    }
    Ok(payments)
}

/// For an account of feed-in sites, the Gutschrift's agreement with the verified payout
/// account as payee; `None` for any other account.
async fn self_billing(
    state: &AppState,
    creditor: &str,
    account: &AccountId,
) -> Result<Option<konto_bill::SelfBilling>, Problem> {
    let feed_in = state
        .store
        .bindings_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .iter()
        .any(|b| b.revoked_at.is_none() && b.purpose == crate::sites::Purpose::FeedIn.as_str());
    if !feed_in {
        return Ok(None);
    }
    let missing =
        |why: String| Problem::Refused(Refusal::new(RefusalKind::SelfBillingMissing, why));
    let agreement: Agreement = state
        .store
        .self_billing(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .and_then(|a| serde_json::from_str(&a).ok())
        .ok_or_else(|| {
            missing(format!(
                "{account} speist ein; für die Gutschrift fehlt die Vereinbarung des Erzeugers (PUT /v1/accounts/{account}/holder, self_billing)."
            ))
        })?;
    let payout = state
        .store
        .payout_account(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .filter(|p| p.verified.is_some())
        .ok_or_else(|| {
            missing(format!(
                "{account} speist ein; für die Gutschrift fehlt ein geprüftes Auszahlungskonto."
            ))
        })?;
    Ok(Some(agreement.with_payee(payout.iban)))
}

/// The account's holder as the bill's buyer, with the mandate current at sealing, and how
/// bills reach them.
async fn buyer_of(
    state: &AppState,
    creditor: &str,
    account: &AccountId,
) -> Result<(Buyer, Channel), Problem> {
    let (holder, channel) = crate::holders::current(state, creditor, account)
        .await?
        .ok_or_else(|| {
            Problem::Refused(Refusal::new(
                RefusalKind::HolderMissing,
                format!("Für {account} ist kein Rechnungsempfänger hinterlegt (PUT /v1/accounts/{account}/holder)."),
            ))
        })?;
    let mut buyer: Buyer = serde_json::from_str(&holder).map_err(|_| Problem::Internal)?;
    let channel: Channel = serde_json::from_str(&channel).map_err(|_| Problem::Internal)?;
    // The mandate is konto's own record; the bill takes the one current at sealing.
    let mandate = state
        .store
        .mandate(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    buyer.mandate = mandate.as_ref().map(|m| m.reference.clone());
    buyer.iban = mandate.map(|m| m.iban);
    Ok((buyer, channel))
}

/// The earlier bills that the corrections taken until `until` correct, each once, in the order first
/// named, with their issue dates and the corrected charges of each (EN 16931 BG-3). A
/// correction whose charge is still open is billed with it and names no bill.
async fn preceding(
    state: &AppState,
    creditor: &str,
    charges: &[Charge],
    until: Date,
) -> Result<Vec<PrecedingInvoice>, Problem> {
    let mut out: Vec<PrecedingInvoice> = Vec::new();
    for corrects in charges
        .iter()
        .filter(|c| c.billable_until(until))
        .filter_map(|c| c.corrects.as_ref())
    {
        let Some((_, _, Some(number))) = state
            .store
            .charge(creditor, corrects.as_str())
            .await
            .map_err(|e| db(&e))?
        else {
            continue;
        };
        let body = state
            .store
            .bill(creditor, &number)
            .await
            .map_err(|e| db(&e))?
            .ok_or(Problem::Internal)?;
        let bill: Bill = serde_json::from_str(&body).map_err(|_| Problem::Internal)?;
        let number = bill.number().cloned().ok_or(Problem::Internal)?;
        match out.iter_mut().find(|p| p.number == number) {
            Some(p) => {
                if let Err(at) = p.charges.binary_search(corrects) {
                    p.charges.insert(at, corrects.clone());
                }
            }
            None => out.push(PrecedingInvoice {
                number,
                issue_date: bill.request.issue_date,
                charges: vec![corrects.clone()],
            }),
        }
    }
    Ok(out)
}

/// The sections the charges taken until `until` name, each from the contract its charges came
/// from, with their `bill-section@1` digests by key. One key from two contracts is refused:
/// the producer gives each contract's section its own key.
async fn sections_for(
    state: &AppState,
    creditor: &str,
    charges: &[Charge],
    until: Date,
) -> Result<(Vec<Section>, BTreeMap<String, String>), Problem> {
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for charge in charges.iter().filter(|c| c.billable_until(until)) {
        wanted
            .entry(charge.section.as_str())
            .or_default()
            .insert(charge.contract.as_str());
    }
    let mut sections = Vec::new();
    let mut digests = BTreeMap::new();
    let contracts: BTreeSet<&str> = wanted.values().flatten().copied().collect();
    for contract in contracts {
        for (key, body, digest) in state
            .store
            .sections_of(creditor, contract)
            .await
            .map_err(|e| db(&e))?
        {
            if !wanted
                .get(key.as_str())
                .is_some_and(|c| c.contains(contract))
            {
                continue;
            }
            if digests.insert(key.clone(), digest).is_some() {
                return Err(Problem::Refused(
                    Refusal::new(
                        RefusalKind::DuplicateId,
                        format!("Der Abschnitt {key} kommt von zwei Verträgen; jeder Vertrag braucht einen eigenen Abschnitt."),
                    )
                    .about(key),
                ));
            }
            sections.push(serde_json::from_str(&body).map_err(|_| Problem::Internal)?);
        }
    }
    Ok((sections, digests))
}

fn series(body: &BillPeriod) -> Result<&str, Problem> {
    body.series.as_deref().ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Der Nummernkreis (series) fehlt.".into(),
        )
    })
}

/// `POST /v1/accounts/{account}/bills/preview`: the next document for a period, from the
/// inbox, and what waits for another. With nothing to bill, `bill` is null and `message` says
/// so.
pub(crate) async fn account_preview(
    State(state): State<AppState>,
    Sealer(caller): Sealer,
    Path(account): Path<AccountId>,
    Body(body): Body<BillPeriod>,
) -> Result<Json<Value>, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    Ok(Json(
        match assembled(&state, &caller, &tenant, &account, &body).await? {
            Draft::Bill(a) => {
                json!({ "bill": preview(&a.request)?, "waiting": a.waiting, "later": a.later })
            }
            Draft::Nothing {
                refusal,
                waiting,
                later,
            } => {
                json!({ "bill": null, "message": refusal.message, "waiting": waiting, "later": later })
            }
        },
    ))
}

/// `POST /v1/accounts/{account}/bills/review`: the next number and the bill the inbox makes.
pub(crate) async fn account_review(
    State(state): State<AppState>,
    Sealer(caller): Sealer,
    Path(account): Path<AccountId>,
    Body(body): Body<BillPeriod>,
) -> Result<Json<Value>, Problem> {
    let series = series(&body)?;
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let Assembled {
        request,
        waiting,
        later,
        ..
    } = assembled(&state, &caller, &tenant, &account, &body)
        .await?
        .bill()?;
    let last = state
        .store
        .last_number(caller.creditor.as_str(), series)
        .await
        .map_err(|e| db(&e))?;
    let number = InvoiceNumber {
        series: series.to_owned(),
        sequence: last + 1,
    };
    let previous = (last > 0).then(|| InvoiceNumber {
        series: series.to_owned(),
        sequence: last,
    });
    // One review id per number and request: reviewing the same inbox twice gives the same id.
    let request_bytes = serde_json::to_vec(&request).map_err(|_| Problem::Internal)?;
    let id = ReviewId::new(format!(
        "seal-{number}-{}",
        &Digest::of(&request_bytes).to_string()[..16]
    ))?;
    let (review, bill) = review_seal(
        &state.key,
        id,
        &caller.actor,
        &request,
        number.clone(),
        previous.as_ref(),
    )?;
    Ok(Json(
        json!({ "number": number, "review": review, "bill": bill, "waiting": waiting, "later": later }),
    ))
}

/// `POST /v1/accounts/{account}/bills/confirm`: re-assemble, seal, store, book and take the
/// charges from the inbox, in one transaction.
pub(crate) async fn account_confirm(
    State(state): State<AppState>,
    Sealer(caller): Sealer,
    Path(account): Path<AccountId>,
    Body(body): Body<BillPeriod>,
) -> Result<Response, Problem> {
    let series = series(&body)?.to_owned();
    let (Some(number), Some(review)) = (body.number.clone(), body.review.clone()) else {
        return Err(Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Nummer (number) und Prüfung (review) fehlen.".into(),
        ));
    };
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    if let Some(answer) = crate::idempotency::confirmed_before(
        &state,
        &review,
        (&caller.actor, "seal"),
        "Diese Prüfung wurde bereits bestätigt; die Rechnung ist ausgestellt.",
    )
    .await?
    {
        return Ok(answer);
    }
    let last = state
        .store
        .last_number(caller.creditor.as_str(), &series)
        .await
        .map_err(|e| db(&e))?;
    let refuse_stale =
        |why: String| Problem::Refused(Refusal::new(RefusalKind::StaleEvidence, why));
    if number.series != series || number.sequence != last + 1 {
        return Err(refuse_stale(format!(
            "Die Nummer {number} ist nicht mehr die nächste; bitte neu prüfen."
        )));
    }
    let previous = (last > 0).then(|| InvoiceNumber {
        series: series.clone(),
        sequence: last,
    });
    let Assembled {
        request,
        channel,
        context,
        ..
    } = assembled(&state, &caller, &tenant, &account, &body)
        .await?
        .bill()
        .map_err(|_| refuse_stale("Die Positionen der Prüfung sind nicht mehr offen.".into()))?;
    let bill = match confirm_seal(
        &state.key,
        &review,
        &caller.actor,
        &request,
        number.clone(),
        previous.as_ref(),
        false,
    ) {
        Ok(bill) => bill,
        // The number and actor were checked above, so another request means the inbox changed.
        Err(Confirmation::Refused(RefusalKind::ReviewForOtherRequest))
            if review.actor == caller.actor =>
        {
            return Err(refuse_stale("Seit der Prüfung haben sich Positionen oder Abschnitte geändert; bitte neu prüfen.".into()));
        }
        Err(other) => return Err(confirmation(other)),
    };
    tenant.books.post_bill(&bill)?;
    let command = Command::Seal {
        bill: Box::new(bill.clone()),
        review: review.clone(),
    };
    let row = bill_row(&bill, &context, &account)?;
    let references = request.charges.iter().map(|c| c.id.to_string()).collect();
    let sealed = sealed(&state, &caller, (&bill, &context), (&number, &account))?;
    let outcome = serde_json::to_string(&bill).map_err(|_| Problem::Internal)?;
    let kept = crate::idempotency::used(&review, &caller.actor, "seal", outcome);
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| {
                w.series = Some((series.clone(), last, last + 1));
                w.bill = Some(row);
                w.review = Some(kept);
                w.billed = Some((number.to_string(), references));
                w.delivery = Some(delivery_of(&bill, &account, &channel));
                w.events = vec![sealed];
            },
        )
        .await?;
    Ok(Json(bill).into_response())
}

/// How a holder receives bills. Electronic transmission needs the recipient's consent
/// [UStG § 14 Abs. 1 Satz 5]; without a recorded channel, bills go by post.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "channel", rename_all = "lowercase")]
pub(crate) enum Channel {
    /// On paper.
    #[default]
    Post,
    /// To the buyer's electronic address, with the date the holder agreed.
    Email {
        /// When the holder agreed to electronic bills.
        #[serde(with = "day")]
        consent: Date,
    },
    /// Over PEPPOL to the buyer's participant, as an XRechnung in UBL.
    Peppol,
}

/// A holder's self-billing agreement [UStG § 14 Abs. 2 Satz 5], kept with the holder; the
/// payee IBAN joins it at sealing from the verified payout account.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Agreement {
    #[serde(with = "day")]
    agreed_on: Date,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tax_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    small_business_id: Option<String>,
}

impl Agreement {
    pub(crate) fn with_payee(self, payee_iban: String) -> konto_bill::SelfBilling {
        konto_bill::SelfBilling {
            agreed_on: self.agreed_on,
            tax_number: self.tax_number,
            vat_id: self.vat_id,
            small_business_id: self.small_business_id,
            payee_iban,
        }
    }
}

/// The buyer's postal address, one line each.
pub(crate) fn postal(buyer: &Buyer) -> String {
    let a = &buyer.address;
    let mut lines = vec![buyer.name.clone()];
    lines.extend(a.lines.iter().cloned());
    lines.push(format!("{} {}", a.post_code, a.city));
    if a.country != "DE" {
        lines.push(a.country.clone());
    }
    lines.join("\n")
}

/// The delivery a sealed bill gets: over PEPPOL to a participant, by e-mail when the holder
/// agreed (a business needs no consent) and has an address, otherwise by post. Every PDF
/// carries the EN 16931 XML; a public buyer reached by e-mail gets the XRechnung itself.
fn delivery_of(bill: &Bill, account: &AccountId, channel: &Channel) -> Delivery {
    let buyer = &bill.request.buyer;
    let notice = konto_render::notice(bill);
    let (channel, address) = match (channel, &buyer.peppol_id, &buyer.electronic_address) {
        (Channel::Peppol, Some(participant), _) => ("peppol", participant.clone()),
        (Channel::Email { .. }, _, Some(address)) => ("email", address.clone()),
        (_, _, Some(address)) if buyer.business && buyer.address.country == "DE" => {
            ("email", address.clone())
        }
        _ => ("post", postal(buyer)),
    };
    let document = match channel {
        "peppol" => "xrechnung-ubl",
        "email" if buyer.leitweg_id.is_some() => "xrechnung",
        _ => "pdf",
    };
    Delivery {
        number: bill.number().map(ToString::to_string).unwrap_or_default(),
        account: account.to_string(),
        channel: channel.to_owned(),
        address,
        document: document.to_owned(),
        subject: notice.subject,
        text: notice.text,
        status: "pending".to_owned(),
        reference: None,
        reason: None,
    }
}

/// A sealed bill as stored, with what its `bill@1` document needs.
fn bill_row(bill: &Bill, context: &Context, account: &AccountId) -> Result<BillRow, Problem> {
    Ok(BillRow {
        number: bill
            .number()
            .map(ToString::to_string)
            .ok_or(Problem::Internal)?,
        account: account.to_string(),
        digest: bill.digest.to_string(),
        body: serde_json::to_string(bill).map_err(|_| Problem::Internal)?,
        context: serde_json::to_string(context).map_err(|_| Problem::Internal)?,
    })
}

/// A sealed bill as `bill@1`, for the operator's own systems only.
fn sealed(
    state: &AppState,
    caller: &Caller,
    (bill, context): (&Bill, &Context),
    (number, account): (&InvoiceNumber, &AccountId),
) -> Result<konto_service::outbox::Outgoing, Problem> {
    let number = number.to_string();
    Fact::by(caller, &number).role(
        state,
        &crate::profiles::catalogue::BILL_SEALED,
        &crate::profiles::document(bill, context)?,
        (&number, Some(account.as_str())),
        to(&[OPERATOR]),
    )
}

pub(crate) async fn sealed_bill(
    state: &AppState,
    caller: &Caller,
    number: &str,
) -> Result<Bill, Problem> {
    caller.chosen()?;
    let body = state
        .store
        .bill(caller.creditor.as_str(), number)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Keine Rechnung {number}.")))?;
    let bill: Bill = serde_json::from_str(&body).map_err(|_| Problem::Internal)?;
    // A bill outside a customer's grants answers exactly like a number that does not exist;
    // a token's route was decided by its action at the creditor.
    if caller.customer.is_some() && !caller.reads(&state.policy, &bill.request.account) {
        return Err(Problem::NotFound(format!("Keine Rechnung {number}.")));
    }
    Ok(bill)
}

/// The syntax of an XRechnung download.
#[derive(Deserialize)]
pub(crate) struct XmlQuery {
    #[serde(default)]
    syntax: Option<String>,
}

/// `GET /v1/bills/{number}/xrechnung?syntax=cii|ubl`: the e-invoice, valid XRechnung 3.0.
pub(crate) async fn xrechnung(
    State(state): State<AppState>,
    Documents(caller): Documents,
    Path(number): Path<String>,
    Query(query): Query<XmlQuery>,
) -> Result<Response, Problem> {
    let syntax = match query.syntax.as_deref().unwrap_or("cii") {
        "cii" => konto_render::Syntax::Cii,
        "ubl" => konto_render::Syntax::Ubl,
        other => {
            return Err(Problem::Rejected(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                format!("Unbekannte Syntax {other}; cii oder ubl."),
            ));
        }
    };
    let bill = sealed_bill(&state, &caller, &number).await?;
    let xml = konto_render::xrechnung(&bill, syntax)?;
    let file = format!(
        "attachment; filename=\"{}-{}.xml\"",
        number.replace(['"', '\\'], ""),
        if konto_render::is_xrechnung(&bill) {
            "xrechnung"
        } else {
            "en16931"
        }
    );
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".to_owned(),
            ),
            (header::CONTENT_DISPOSITION, file),
        ],
        xml,
    )
        .into_response())
}

/// No script, no foreign resources, no framing: the bill is a document, not an app.
const BILL_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// `GET /v1/bills/{number}/html`: the bill a person reads.
pub(crate) async fn bill_html(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path(number): Path<String>,
) -> Result<Response, Problem> {
    let bill = sealed_bill(&state, &caller, &number).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, BILL_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        konto_render::html(&bill, None),
    )
        .into_response())
}

/// `GET /v1/bills/{number}/pdf`: the bill as PDF/A-3b and PDF/UA-1 with its XRechnung
/// embedded. Typesetting runs off the async workers.
pub(crate) async fn bill_pdf(
    State(state): State<AppState>,
    Documents(caller): Documents,
    Path(number): Path<String>,
) -> Result<Response, Problem> {
    let bill = sealed_bill(&state, &caller, &number).await?;
    let bytes = tokio::task::spawn_blocking(move || konto_render::pdf(&bill, None))
        .await
        .map_err(|_| Problem::Internal)??;
    let file = format!(
        "attachment; filename=\"{}.pdf\"",
        number.replace(['"', '\\'], "")
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (header::CONTENT_DISPOSITION, file),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

/// The status a delivery list asks for.
#[derive(Deserialize)]
pub(crate) struct DeliveryQuery {
    #[serde(default)]
    status: Option<String>,
}

/// At most this many deliveries per list; the courier asks again after sending them.
const DELIVERY_PAGE: u64 = 500;

/// `GET /v1/deliveries?status=pending|sent|failed`: oldest first, pending by default.
pub(crate) async fn deliveries(
    State(state): State<AppState>,
    Courier(caller): Courier,
    Query(query): Query<DeliveryQuery>,
) -> Result<Json<Value>, Problem> {
    let status = query.status.as_deref().unwrap_or("pending");
    if !["pending", "sent", "failed"].contains(&status) {
        return Err(Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!("Unbekannter Status {status}; pending, sent oder failed."),
        ));
    }
    let list = state
        .store
        .deliveries(caller.creditor.as_str(), status, DELIVERY_PAGE)
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({ "deliveries": list })))
}

/// The body of a sent report.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sent {
    reference: String,
}

/// The body of a failure report.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Failed {
    reason: String,
}

/// The body of a requeue.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requeue {
    #[serde(default)]
    channel: Option<String>,
}

fn note(what: &str, text: &str, max: usize) -> Result<(), Problem> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            format!("{what}: 1 bis {max} Zeichen ohne Steuerzeichen."),
        )));
    }
    Ok(())
}

fn settled(number: &str, status: &str) -> Problem {
    Problem::Refused(Refusal::new(
        RefusalKind::DeliverySettled,
        format!("Die Zustellung von {number} ist bereits {status}."),
    ))
}

/// Move a delivery from `from` to `next`; the identical report again is a replay.
async fn advance(
    state: &AppState,
    caller: &Caller,
    number: &str,
    from: &str,
    change: impl FnOnce(&mut Delivery),
) -> Result<Json<Delivery>, Problem> {
    let creditor = caller.creditor.as_str();
    let current = state
        .store
        .delivery(creditor, number)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Keine Zustellung für {number}.")))?;
    let mut next = current.clone();
    change(&mut next);
    if current == next {
        return Ok(Json(current));
    }
    if current.status != from {
        return Err(settled(number, &current.status));
    }
    let mut events = Vec::new();
    if next.status == "sent" {
        events.push(Fact::by(caller, number).own(
            state,
            &konto_events::bill::Delivered {
                creditor: creditor.to_owned(),
                account: next.account.clone(),
                bill: number.to_owned(),
                channel: match next.channel.as_str() {
                    "post" => konto_events::Channel::Post,
                    "peppol" => konto_events::Channel::Peppol,
                    _ => konto_events::Channel::Email,
                },
                on: state.now().date(),
            },
            to(&[OPERATOR]),
        )?);
    }
    if state
        .store
        .move_delivery(
            creditor,
            number,
            from,
            &next,
            (&events, state.now().unix_timestamp()),
        )
        .await
        .map_err(|e| db(&e))?
    {
        return Ok(Json(next));
    }
    // Another report won between the read and the write.
    match state
        .store
        .delivery(creditor, number)
        .await
        .map_err(|e| db(&e))?
    {
        Some(now) if now == next => Ok(Json(now)),
        Some(now) => Err(settled(number, &now.status)),
        None => Err(Problem::Internal),
    }
}

/// `POST /v1/deliveries/{number}/sent`: the courier sent it, under its own reference.
pub(crate) async fn delivery_sent(
    State(state): State<AppState>,
    Courier(caller): Courier,
    Path(number): Path<String>,
    Body(body): Body<Sent>,
) -> Result<Json<Delivery>, Problem> {
    note("Die Referenz", &body.reference, 200)?;
    advance(&state, &caller, &number, "pending", |d| {
        "sent".clone_into(&mut d.status);
        d.reference = Some(body.reference);
    })
    .await
}

/// `POST /v1/deliveries/{number}/failed`: the courier could not deliver it, and why.
pub(crate) async fn delivery_failed(
    State(state): State<AppState>,
    Courier(caller): Courier,
    Path(number): Path<String>,
    Body(body): Body<Failed>,
) -> Result<Json<Delivery>, Problem> {
    note("Der Grund", &body.reason, 500)?;
    advance(&state, &caller, &number, "pending", |d| {
        "failed".clone_into(&mut d.status);
        d.reason = Some(body.reason);
    })
    .await
}

/// `POST /v1/deliveries/{number}/requeue`: a clerk sends a failed delivery again, by post
/// when asked.
pub(crate) async fn delivery_requeue(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(number): Path<String>,
    Body(body): Body<Requeue>,
) -> Result<Json<Delivery>, Problem> {
    let post = match body.channel.as_deref() {
        None => None,
        Some("post") => {
            let buyer = sealed_bill(&state, &caller, &number).await?.request.buyer;
            // A business in Germany receives the e-invoice, never paper alone [UStG § 14 Abs. 2
            // Satz 2 Nr. 1].
            if buyer.business && buyer.address.country == "DE" {
                return Err(Problem::Refused(Refusal::new(
                    RefusalKind::EinvoiceRouteMissing,
                    format!(
                        "Rechnung {number} geht an ein Unternehmen und bleibt elektronisch: die Adresse beim Rechnungsempfänger korrigieren und erneut senden."
                    ),
                )));
            }
            Some(postal(&buyer))
        }
        Some(other) => {
            return Err(Problem::Rejected(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                format!("Kanal {other}: erneut nur per post oder unverändert."),
            ));
        }
    };
    let current = state
        .store
        .delivery(caller.creditor.as_str(), &number)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Keine Zustellung für {number}.")))?;
    if current.status != "failed" {
        return Err(settled(&number, &current.status));
    }
    advance(&state, &caller, &number, "failed", |d| {
        "pending".clone_into(&mut d.status);
        d.reason = None;
        if let Some(address) = post {
            "post".clone_into(&mut d.channel);
            d.address = address;
            "pdf".clone_into(&mut d.document);
        }
    })
    .await
}
