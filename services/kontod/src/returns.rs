//! Payments taken back: a transfer the bank returned, or a payment a clerk booked by mistake.
//! What the payment settled is owed again, and the engine of its contract hears of it.

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use konto_core::{PaymentId, Refusal, RefusalKind};
use konto_ledger::BookedPayment;
use serde::Deserialize;
use time::Date;

use crate::auth::{Caller, Ledger};
use crate::emit::Fact;
use crate::problem::Problem;
use crate::profiles::outcome::{self, Direction, Movement};
use crate::routes::{Body, db};
use crate::state::{AppState, Command};
use crate::store::LineRow;

/// Take back the payment `id` for `reason` (the bank's code, or `NARR` with a clerk's words)
/// on `on`, with the bank line that accounts for it. Taken back already, it answers what is.
pub(crate) async fn book(
    state: &AppState,
    caller: &Caller,
    id: &PaymentId,
    (code, text, on): (&str, Option<&str>, Date),
    line: Option<LineRow>,
) -> Result<(BookedPayment, bool), Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let payment = tenant
        .books
        .payment(id)?
        .ok_or_else(|| Problem::NotFound(format!("Keine Zahlung {id}.")))?;
    if payment.returned.is_some() {
        return Ok((payment, true));
    }
    let head = tenant.books.head();
    if let Err(refusal) = tenant.books.return_payment(id, (code, text), on) {
        if tenant.books.head() != head {
            state.rebuild(&caller.creditor, &mut tenant).await?;
        }
        return Err(refusal.into());
    }
    let fact = Fact::by(caller, id.as_str());
    let mut events = vec![fact.own(
        state,
        &konto_events::payment::Returned {
            creditor: caller.creditor.to_string(),
            account: payment.account.to_string(),
            payment: id.to_string(),
            contract: payment.contract.as_ref().map(ToString::to_string),
            reason: code.to_owned(),
            on,
        },
        crate::emit::to(&[crate::emit::OPERATOR]),
    )?];
    let owed_again = tenant.books.returned_shares(id);
    events.extend(
        Movement {
            account: payment.account.as_str(),
            payment: id.as_str(),
            state: outcome::State::Returned,
            direction: Some(Direction::In),
            on,
            amount: payment.amount,
            contract: payment.contract.as_ref(),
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
            &Command::PaymentReturn {
                payment: id.clone(),
                code: code.to_owned(),
                text: text.map(str::to_owned),
                on,
            },
            |w| {
                w.bank_line = line;
                w.events = events;
            },
        )
        .await?;
    let payment = tenant.books.payment(id)?.ok_or(Problem::Internal)?;
    Ok((payment, false))
}

/// The payments still standing that the outgoing `line` may take back: same amount, and the
/// same end-to-end id or, with `by_iban`, the same IBAN.
pub(crate) async fn candidates(
    state: &AppState,
    caller: &Caller,
    line: &LineRow,
    by_iban: bool,
) -> Result<Vec<(PaymentId, BookedPayment)>, Problem> {
    let iban = line.iban.as_deref().filter(|_| by_iban);
    if line.end_to_end.is_none() && iban.is_none() {
        return Ok(Vec::new());
    }
    let lines = state
        .store
        .returnable(
            caller.creditor.as_str(),
            (line.end_to_end.as_deref(), iban),
            &line.amount,
        )
        .await
        .map_err(|e| db(&e))?;
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let mut found = Vec::new();
    for paid in lines {
        let Some(id) = paid
            .target
            .as_deref()
            .and_then(|t| t.strip_prefix("payment:"))
        else {
            continue;
        };
        let id = PaymentId::new(id)?;
        if let Some(payment) = tenant.books.payment(&id)?
            && payment.returned.is_none()
        {
            found.push((id, payment));
        }
    }
    Ok(found)
}

/// The body of `POST /v1/payments/{id}/return`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Take {
    reason: String,
}

/// `POST /v1/payments/{id}/return`: a clerk takes back a payment booked by mistake. A
/// transfer from the bank is open again, to be assigned anew.
pub(crate) async fn take_back(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(id): Path<PaymentId>,
    Body(body): Body<Take>,
) -> Result<Response, Problem> {
    let reason = body.reason.trim();
    if reason.is_empty() || reason.chars().count() > 120 || reason.chars().any(char::is_control) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::ReasonMissing,
            "Der Grund (reason) hat 1 bis 120 Zeichen.",
        )));
    }
    let target = format!("payment:{id}");
    let line = state
        .store
        .line_of(caller.creditor.as_str(), &target)
        .await
        .map_err(|e| db(&e))?
        .map(|mut line| {
            line.state = "open".into();
            line.target = None;
            line.account = None;
            line.rule = None;
            line.note = Some(format!("Zahlung {id} zurückgenommen: {reason}"));
            line.decided_by = Some(caller.actor.clone());
            line
        });
    let reopened = line.as_ref().map(|l| l.id.clone());
    let (payment, replayed) = book(
        &state,
        &caller,
        &id,
        ("NARR", Some(reason), state.today()),
        line,
    )
    .await?;
    let mut view = crate::earmarks::view(&id, &payment);
    if let Some(line) = reopened.filter(|_| !replayed) {
        view["line"] = line.into();
    }
    Ok(crate::idempotency::marked(
        Json(view).into_response(),
        replayed,
    ))
}
