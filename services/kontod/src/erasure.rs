//! Erasure, with konto as the emitter of `erasure@1`: a clerk erases an account's personal
//! data that no law requires konto to keep, konto names every engine contract the account
//! had so the engines erase theirs, and collects their confirmations.

use std::collections::BTreeSet;

use crate::profiles::erasure::{Confirmation, Erased, document};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use konto_bill::{Bill, Charge};
use konto_core::{AccountId, Refusal, RefusalKind};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::access::{hex, random, stamp};
use crate::auth::{Producer, Steward, unknown_account};
use crate::emit::{self, Fact, OPERATOR};
use crate::problem::Problem;
use crate::profiles::catalogue::ACCOUNT_ERASED;
use crate::routes::Body;
use crate::state::AppState;
use crate::store::Erasure;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

/// The body of an erasure.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EraseBody {
    /// `request`, `retention-ended`, `consent-withdrawn`, `objection`, `order` or `other`.
    basis: String,
    /// The data subject's request, where one caused it.
    #[serde(default)]
    client_reference: Option<String>,
}

/// The contracts the engines named for `account`: in a holder statement or by a payment
/// reference.
pub(crate) async fn known_contracts(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    account: &AccountId,
) -> Result<BTreeSet<String>, Problem> {
    let (creditor, account) = (creditor.as_str(), account.as_str());
    let stated = state
        .store
        .stated_contracts(creditor, account)
        .await
        .map_err(|e| db(&e))?;
    let mut contracts: BTreeSet<String> = state
        .store
        .referenced_contracts(creditor, account)
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .collect();
    for list in &stated {
        contracts.extend(serde_json::from_str::<Vec<String>>(list).map_err(|_| Problem::Internal)?);
    }
    Ok(contracts)
}

/// `POST /v1/accounts/{account}/erasure`: erase, and answer the `erasure@1` to emit.
pub(crate) async fn erase(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(account): Path<AccountId>,
    Body(body): Body<EraseBody>,
) -> Result<(StatusCode, Json<Value>), Problem> {
    let creditor = caller.creditor.as_str();
    let charges = state
        .store
        .charges_ever(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let holder = state
        .store
        .holder(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    if charges.is_empty() && holder.is_none() {
        return Err(unknown_account(&account));
    }
    let mut contracts = BTreeSet::new();
    for text in &charges {
        let charge: Charge = serde_json::from_str(text).map_err(|_| Problem::Internal)?;
        contracts.insert(charge.contract.to_string());
    }
    contracts.extend(known_contracts(&state, &caller.creditor, &account).await?);
    let last_bill_year = state
        .store
        .bills_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .iter()
        .filter_map(|b| serde_json::from_str::<Bill>(b).ok())
        .map(|b| b.request.issue_date.year())
        .max();
    let last_booking_year = {
        let tenant = state.tenant(&caller.creditor).await?;
        let tenant = tenant.lock().await;
        tenant
            .books
            .statement(&account)
            .ok()
            .and_then(|s| s.lines.iter().map(|l| l.date.year()).max())
    };
    let id = hex(&random::<16>()?);
    let at = state.now().unix_timestamp();
    let doc = document(&Erased {
        account: account.as_str(),
        contracts,
        basis: &body.basis,
        client_reference: body.client_reference.as_deref(),
        erased_at: stamp(at),
        last_bill_year,
        last_booking_year,
        confirm_to: state
            .public_url
            .as_ref()
            .map(|base| format!("{base}/v1/erasures/{id}/confirmations")),
    })?;
    let erasure = Erasure {
        id: id.clone(),
        account: account.to_string(),
        document: doc.to_string(),
        at,
    };
    // The operator and every engine that ever held a site of the account erase their copies.
    let mut engines: Vec<String> = state
        .store
        .bindings_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .map(|b| emit::engine(&b.engine))
        .collect();
    engines.sort_unstable();
    engines.dedup();
    let mut audience = vec![OPERATOR.to_owned()];
    audience.extend(engines);
    let erased =
        Fact::by(&caller, &id).role(&state, &ACCOUNT_ERASED, &doc, (&id, None), audience)?;
    state
        .store
        .erase(creditor, &erasure, &[erased])
        .await
        .map_err(|e| db(&e))?;
    crate::sites::revoke_all(&state, &caller, &account).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "document": doc })),
    ))
}

/// `POST /v1/erasures/{id}/confirmations`: an engine confirms it erased its copies.
pub(crate) async fn confirm(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Path(id): Path<String>,
    Body(body): Body<Value>,
) -> Result<StatusCode, Problem> {
    let creditor = caller.creditor.as_str();
    if state
        .store
        .erasure(creditor, &id)
        .await
        .map_err(|e| db(&e))?
        .is_none()
    {
        return Err(Problem::NotFound(format!("Keine Löschung {id}.")));
    }
    let confirmation: Confirmation = serde_json::from_value(body.clone()).map_err(|e| {
        Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            format!("Keine Bestätigung nach erasure@1: {e}."),
        ))
    })?;
    confirmation.check(&id)?;
    state
        .store
        .confirm_erasure(
            creditor,
            (
                &id,
                &confirmation.consumer,
                &body.to_string(),
                state.now().unix_timestamp(),
            ),
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/erasures/{id}`: the erasure and the confirmations received.
pub(crate) async fn read(
    State(state): State<AppState>,
    Steward(caller): Steward,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let (doc, confirmations) = state
        .store
        .erasure(caller.creditor.as_str(), &id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Keine Löschung {id}.")))?;
    let parse = |t: &str| serde_json::from_str::<Value>(t).map_err(|_| Problem::Internal);
    Ok(Json(json!({
        "id": id,
        "document": parse(&doc)?,
        "confirmations": confirmations.iter().map(|c| parse(c)).collect::<Result<Vec<_>, _>>()?,
    })))
}
