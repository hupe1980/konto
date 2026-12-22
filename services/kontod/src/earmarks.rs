//! Payments that belong to one contract: a prepaid top-up, a deposit.
//!
//! An engine registers the ISO 11649 reference a contract is paid under. A transfer that
//! carries it is booked for that contract, whoever paid it from whatever account, and settles
//! that contract only until the engine or a clerk releases it. The engine reads what became
//! of each payment for its own contracts, and of no other.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use konto_core::{
    AccountId, ContractRef, PaymentId, Refusal, RefusalKind, day, format_date_de, format_eur,
    reason_label,
};
use konto_ledger::BookedPayment;
use konto_service::outbox::Outgoing;
use sepa::RfReference;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Caller, Earmarker};
use crate::config::Role;
use crate::emit::{self, Fact, OPERATOR};
use crate::problem::Problem;
use crate::profiles::outcome::{self, Direction, Movement};
use crate::routes::{Body, db};
use crate::state::{AppState, Command};
use crate::store::ReferenceRow;

/// The `booked` outcome of a payment made for a contract, for that contract's engine.
pub(crate) fn booked(
    state: &AppState,
    fact: &Fact<'_>,
    payment: &konto_bill::PaymentReceived,
    rf_reference: Option<&str>,
) -> Result<Vec<Outgoing>, Problem> {
    let Some(contract) = &payment.contract else {
        return Ok(Vec::new());
    };
    Movement {
        account: payment.account.as_str(),
        payment: payment.id.as_str(),
        state: outcome::State::Booked,
        direction: Some(Direction::In),
        on: payment.date,
        amount: payment.amount,
        contract: Some(contract),
        rf_reference,
        reason: None,
        shares: &[],
    }
    .emit(state, fact)
}

/// Refuse a contract another engine owns; a clerk acts for every engine.
fn own(caller: &Caller, contract: &str) -> Result<(), Refusal> {
    if caller.role == Role::Clerk {
        return Ok(());
    }
    crate::profiles::owned(caller.engine.as_deref().unwrap_or_default(), contract)
}

fn reference(text: &str) -> Result<RfReference, Problem> {
    text.parse().map_err(|_| {
        Problem::Refused(
            Refusal::new(
                RefusalKind::InvalidId,
                "Eine Zahlungsreferenz ist eine RF-Referenz nach ISO 11649 mit gültigen Prüfziffern, etwa RF18539007547034.",
            )
            .about(text.chars().take(35).collect::<String>()),
        )
    })
}

/// The body of `PUT /v1/payment-references/{reference}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registration {
    account: AccountId,
    contract: ContractRef,
}

/// `PUT /v1/payment-references/{reference}`: payments under it are for the contract. The same
/// again is a replay; a reference is never moved to another contract, since customers keep it.
pub(crate) async fn register(
    State(state): State<AppState>,
    Earmarker(caller): Earmarker,
    Path(text): Path<String>,
    Body(body): Body<Registration>,
) -> Result<Json<Value>, Problem> {
    let reference = reference(&text)?;
    own(&caller, body.contract.as_str())?;
    if !crate::bank::known(&state, &caller, body.account.as_str()).await? {
        return Err(Problem::NotFound(format!("Vertragskonto {}", body.account)));
    }
    let row = ReferenceRow {
        reference: reference.as_str().to_owned(),
        account: body.account.to_string(),
        contract: body.contract.to_string(),
    };
    let creditor = caller.creditor.as_str();
    let new = state
        .store
        .put_payment_reference(creditor, &row, state.now().unix_timestamp())
        .await
        .map_err(|e| db(&e))?;
    if !new
        && state
            .store
            .payment_reference(creditor, &row.reference)
            .await
            .map_err(|e| db(&e))?
            .is_some_and(|stored| stored != row)
    {
        return Err(Problem::Refused(
            Refusal::new(
                RefusalKind::DuplicateId,
                format!("Die Zahlungsreferenz {reference} gehört bereits zu einem anderen Vertrag oder Konto."),
            )
            .about(row.reference),
        ));
    }
    Ok(Json(json!({
        "reference": row.reference,
        "reference_de": reference.to_string(),
        "account": row.account,
        "contract": row.contract,
        "replayed": !new,
    })))
}

/// `DELETE /v1/payment-references/{reference}`: later payments under it are for no contract.
pub(crate) async fn forget(
    State(state): State<AppState>,
    Earmarker(caller): Earmarker,
    Path(text): Path<String>,
) -> Result<StatusCode, Problem> {
    let reference = reference(&text)?;
    let unknown = || Problem::NotFound(format!("Keine Zahlungsreferenz {reference}."));
    let creditor = caller.creditor.as_str();
    let row = state
        .store
        .payment_reference(creditor, reference.as_str())
        .await
        .map_err(|e| db(&e))?
        .filter(|r| own(&caller, &r.contract).is_ok())
        .ok_or_else(unknown)?;
    if state
        .store
        .delete_payment_reference(creditor, &row.reference)
        .await
        .map_err(|e| db(&e))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(unknown())
    }
}

pub(crate) fn view(id: &PaymentId, p: &BookedPayment) -> Value {
    let mut out = json!({
        "payment": id,
        "account": p.account,
        "contract": p.contract,
        "date": day::format(p.date),
        "amount": p.amount.to_string(),
        "amount_de": format_eur(p.amount),
        "open": p.open.to_string(),
        "open_de": format_eur(p.open),
        "reserved": p.contract.is_some() && !p.released && p.returned.is_none(),
    });
    if let Some(r) = &p.returned {
        out["returned"] = json!({
            "on": day::format(r.on),
            "on_de": format_date_de(r.on),
            "reason": r.code,
            "reason_de": r.text.clone().unwrap_or_else(|| reason_label(&r.code)),
        });
    }
    out
}

/// The booked payment, for a clerk or the engine of its contract. To another engine it does
/// not exist.
fn readable(
    books: &konto_ledger::Books,
    caller: &Caller,
    id: &PaymentId,
) -> Result<BookedPayment, Problem> {
    books
        .payment(id)?
        .filter(|p| {
            caller.role == Role::Clerk
                || p.contract
                    .as_ref()
                    .is_some_and(|c| own(caller, c.as_str()).is_ok())
        })
        .ok_or_else(|| Problem::NotFound(format!("Keine Zahlung {id}.")))
}

/// `GET /v1/payments/{id}`: what was received, what of it is still open, and whether that is
/// kept for its contract.
pub(crate) async fn read(
    State(state): State<AppState>,
    Earmarker(caller): Earmarker,
    Path(id): Path<PaymentId>,
) -> Result<Json<Value>, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let payment = readable(&tenant.books, &caller, &id)?;
    Ok(Json(view(&id, &payment)))
}

/// `POST /v1/payments/{id}/release`: what is left of the payment is no longer kept for its
/// contract, so it settles anything open and is paid out as credit. Again it is a replay.
pub(crate) async fn release(
    State(state): State<AppState>,
    Earmarker(caller): Earmarker,
    Path(id): Path<PaymentId>,
) -> Result<Response, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let payment = readable(&tenant.books, &caller, &id)?;
    let contract = payment.contract.clone();
    let released = tenant.books.release(&id)?;
    if released {
        let on = state.today();
        let fact = Fact::by(&caller, id.as_str());
        let mut events = vec![
            fact.own(
                &state,
                &konto_events::payment::Released {
                    creditor: caller.creditor.to_string(),
                    account: payment.account.to_string(),
                    payment: id.to_string(),
                    contract: contract
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    on,
                },
                emit::to(&[OPERATOR]),
            )?,
        ];
        events.extend(
            Movement {
                account: payment.account.as_str(),
                payment: id.as_str(),
                state: outcome::State::Released,
                direction: Some(Direction::In),
                on,
                amount: payment.amount,
                contract: contract.as_ref(),
                rf_reference: None,
                reason: None,
                shares: &[],
            }
            .emit(&state, &fact)?,
        );
        state
            .commit(
                &caller.creditor,
                &caller.actor,
                &mut tenant,
                &Command::Release {
                    payment: id.clone(),
                    on,
                },
                |w| w.events = events,
            )
            .await?;
    }
    let payment = readable(&tenant.books, &caller, &id)?;
    Ok(crate::idempotency::marked(
        Json(view(&id, &payment)).into_response(),
        !released,
    ))
}
