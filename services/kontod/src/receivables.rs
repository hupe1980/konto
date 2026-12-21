//! Invoices another system numbered and sealed, booked so konto can collect them.
//!
//! The issuer sends the document and keeps it; konto holds its number and digest, and what
//! is owed per contract. From then on the invoice is an open item like any other: payments
//! find it by its number, it is dunned, debited when it named the mandate, and handed over
//! to the general ledger.

use axum::Json;
use axum::extract::State;
use axum::response::Response;
use konto_core::{Refusal, RefusalKind, day};
use konto_ledger::{Posted, Receivable, Side};
use rust_decimal::Decimal;
use serde_json::json;

use crate::auth::{Caller, Producer};
use crate::problem::Problem;
use crate::routes::{Body, db};
use crate::state::{AppState, Command};
use crate::store::ReceivableRow;

/// How often a booking is decided when other instances keep booking first.
const MAX_ATTEMPTS: u32 = 8;

/// `POST /v1/receivables`: book one invoice or its cancellation; the same one again is
/// answered as booked.
pub(crate) async fn receive(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Body(receivable): Body<Receivable>,
) -> Result<Response, Problem> {
    receivable.check()?;
    if let Some(engine) = &caller.engine {
        for item in &receivable.items {
            crate::profiles::owned(engine, item.contract.as_str())?;
        }
    }
    // Another instance may book first; the books are then read again and the invoice, which
    // did not go stale itself, is decided on them once more. Each lost race is another
    // booking done, so the attempts only bound how long one request may wait.
    let mut attempts = 1;
    let (posted, open) = loop {
        match book(&state, &caller, &receivable).await {
            Err(Problem::Refused(r))
                if r.kind == RefusalKind::StaleEvidence && attempts < MAX_ATTEMPTS =>
            {
                attempts += 1;
            }
            done => break done?,
        }
    };
    // Also on a repeat: a crash may have come between the booking and the lifting.
    if receivable.gross < Decimal::ZERO {
        crate::suspension::lift(
            &state,
            &caller.creditor,
            &receivable.account,
            receivable.issue_date,
        )
        .await?;
    }
    Ok(crate::idempotency::marked(
        Json(json!({
            "number": receivable.number,
            "entry": posted.entry.to_string(),
            "replayed": posted.replayed,
            "open": open.to_string(),
            "open_de": crate::desk::open_de(open),
        })),
        posted.replayed,
    ))
}

/// Book `receivable` and answer what is open of it; negative is a credit it left.
async fn book(
    state: &AppState,
    caller: &Caller,
    receivable: &Receivable,
) -> Result<(Posted, Decimal), Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let number = receivable.number.as_str();
    if !tenant.books.is_elsewhere(number) {
        own_series(state, caller, number).await?;
    }
    let head = tenant.books.head();
    let posted = match tenant.books.post_receivable(receivable) {
        Ok(posted) => posted,
        Err(refusal) => {
            if tenant.books.head() != head {
                state.rebuild(&caller.creditor, &mut tenant).await?;
            }
            return Err(refusal.into());
        }
    };
    if !posted.replayed {
        let row = ReceivableRow {
            number: receivable.number.clone(),
            account: receivable.account.to_string(),
            issued: day::format(receivable.issue_date),
            mandate: receivable.mandate.clone(),
            cancels: receivable.cancels.clone(),
            engine: caller.engine.clone(),
        };
        state
            .commit(
                &caller.creditor,
                &caller.actor,
                &mut tenant,
                &Command::Receivable {
                    receivable: receivable.clone(),
                },
                |w| w.receivable = Some(row),
            )
            .await?;
    }
    let open = tenant
        .books
        .items(&receivable.account)?
        .iter()
        .filter(|i| i.bill.as_deref() == Some(number) && !i.fee)
        .map(|i| match i.side {
            Side::Debit => i.open,
            Side::Credit => -i.open,
        })
        .sum();
    Ok((posted, open))
}

/// Refuse a number in a series konto numbers itself, also one it has not reached yet: konto
/// could never seal under it, and the series would have a hole.
async fn own_series(state: &AppState, caller: &Caller, number: &str) -> Result<(), Problem> {
    let Some((series, _)) = number
        .rsplit_once('-')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    else {
        return Ok(());
    };
    let last = state
        .store
        .last_number(caller.creditor.as_str(), series)
        .await
        .map_err(|e| db(&e))?;
    if last == 0 {
        return Ok(());
    }
    Err(Problem::Refused(
        Refusal::new(
            RefusalKind::DuplicateId,
            format!("Den Nummernkreis {series} vergibt konto; die Rechnung {number} braucht eine Nummer aus einem eigenen."),
        )
        .about(number),
    ))
}
