//! The evidence behind a charge: taken from its producer under the digest the charge carries,
//! and handed to whoever may read the bill, with everything the same check needs again.

use axum::Json;
use axum::extract::{Path, State};
use konto_bill::{Bill, Charge, Evidence, Previous, explain};
use konto_core::{ChargeId, Refusal, RefusalKind, jcs};
use serde_json::{Value, json};

use crate::auth::{Caller, Producer, Reader};
use crate::problem::Problem;
use crate::profiles::{line_id, to_producer};
use crate::routes::{Body, db, sealed_bill};
use crate::state::AppState;

/// The largest evidence document, in bytes: a year of quarter hours with four factors.
pub const MAX_DOCUMENT: usize = 4 * 1024 * 1024;

/// The zone whose days a trace is checked against.
const ZONE: &str = "Europe/Berlin";

fn unknown(charge: &ChargeId) -> Problem {
    Problem::NotFound(format!("Keine Position {charge}."))
}

async fn charge_of(
    state: &AppState,
    creditor: &str,
    id: &ChargeId,
) -> Result<Option<(Charge, Option<String>, String)>, Problem> {
    let Some(row) = state
        .store
        .charge_with_zone(creditor, id.as_str())
        .await
        .map_err(|e| db(&e))?
    else {
        return Ok(None);
    };
    let charge = serde_json::from_str(&row.body).map_err(|_| Problem::Internal)?;
    Ok(Some((charge, row.bill, row.zone)))
}

async fn document_of(
    state: &AppState,
    creditor: &str,
    id: &ChargeId,
) -> Result<Option<Value>, Problem> {
    state
        .store
        .evidence(creditor, id.as_str())
        .await
        .map_err(|e| db(&e))?
        .map(|text| serde_json::from_str(&text).map_err(|_| Problem::Internal))
        .transpose()
}

/// The reference of what the correction `charge` follows: its line for the first position,
/// else the stored correction of the line at the position before.
async fn previous_of(
    state: &AppState,
    creditor: &str,
    charge: &Charge,
) -> Result<Option<ChargeId>, Problem> {
    let (Some(line), Some(position)) = (&charge.corrects, charge.position) else {
        return Ok(None);
    };
    if position == 1 {
        return Ok(Some(line.clone()));
    }
    let stored = state
        .store
        .line(creditor, line.as_str())
        .await
        .map_err(|e| db(&e))?;
    let before = stored
        .iter()
        .map(|body| serde_json::from_str::<Charge>(body).map_err(|_| Problem::Internal))
        .find(|c| c.as_ref().is_ok_and(|c| c.position == Some(position - 1)))
        .transpose()?;
    Ok(before.map(|c| c.id))
}

/// `PUT /v1/charges/{charge}/evidence`: the producer's document for a charge it delivered,
/// under the producer's own reference; a clerk names konto's id of the line.
pub(crate) async fn put(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Path(reference): Path<String>,
    Body(document): Body<Value>,
) -> Result<Json<Value>, Problem> {
    let engine = caller.engine.as_deref();
    let id = match engine {
        Some(engine) => line_id(Some(engine), &reference)?,
        None => ChargeId::new(reference.as_str())?,
    };
    keep(&state, &caller, (&id, &reference), document)
        .await
        .map_err(|problem| match problem {
            Problem::Refused(r) => Problem::Refused(to_producer(engine, r)),
            other => other,
        })
}

/// Check and store `document` for the line `id`, which its sender calls `reference`.
async fn keep(
    state: &AppState,
    caller: &Caller,
    (id, reference): (&ChargeId, &str),
    document: Value,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let (charge, _, zone) = charge_of(state, creditor, id)
        .await?
        .ok_or_else(|| unknown(id))?;
    if zone != ZONE {
        return Err(Problem::Refused(
            Refusal::new(
                RefusalKind::EvidenceInvalid,
                format!("Ein Nachweis rechnet in deutscher Ortszeit ({ZONE}), die Position {id} in {zone}."),
            )
            .about(id.as_str()),
        ));
    }
    let previous = match previous_of(state, creditor, &charge).await? {
        Some(id) => charge_of(state, creditor, &id)
            .await?
            .map(|(charge, _, _)| charge)
            .zip(document_of(state, creditor, &id).await?),
        None => None,
    };
    let explanation = explain(
        &charge,
        &document,
        previous
            .as_ref()
            .map(|(charge, document)| (charge, document)),
    )?;
    let stored = state
        .store
        .put_evidence(
            creditor,
            id.as_str(),
            charge.account.as_str(),
            &jcs::canonical(&document)?,
        )
        .await
        .map_err(|e| db(&e))?;
    // An erased account's bills stay for the books; what its customer used does not return.
    let replayed = stored.ok_or_else(|| {
        Problem::NotFound(format!(
            "Das Vertragskonto der Position {id} ist gelöscht; ein Nachweis wird nicht mehr angenommen."
        ))
    })?;
    Ok(Json(json!({
        "charge": reference,
        "intervals": explanation.intervals,
        "changed": explanation.changed,
        "message": explanation.message,
        "replayed": replayed,
    })))
}

/// `GET /v1/bills/{number}/evidence/{charge}`: what `konto_bill::explain_line` checks a
/// line of the bill with.
pub(crate) async fn read(
    State(state): State<AppState>,
    Reader(caller): Reader,
    Path((number, id)): Path<(String, ChargeId)>,
) -> Result<Json<Evidence>, Problem> {
    let bill = sealed_bill(&state, &caller, &number).await?;
    let creditor = caller.creditor.as_str();
    let charge = bill
        .request
        .charges
        .iter()
        .find(|c| c.id == id)
        .ok_or_else(|| unknown(&id))?;
    let none = || Problem::NotFound(format!("Zur Position {id} liegt kein Nachweis vor."));
    let document = document_of(&state, creditor, &id).await?.ok_or_else(none)?;
    let previous = match previous_of(&state, creditor, charge).await? {
        None => None,
        Some(old) => {
            let (_, on, _) = charge_of(&state, creditor, &old).await?.ok_or_else(none)?;
            let body = state
                .store
                .bill(creditor, &on.ok_or_else(none)?)
                .await
                .map_err(|e| db(&e))?
                .ok_or(Problem::Internal)?;
            Some(Previous {
                bill: serde_json::from_str::<Bill>(&body).map_err(|_| Problem::Internal)?,
                document: document_of(&state, creditor, &old)
                    .await?
                    .ok_or_else(none)?,
            })
        }
    };
    Ok(Json(Evidence { document, previous }))
}
