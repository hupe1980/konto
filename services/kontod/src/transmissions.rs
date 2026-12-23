//! The bank outbox: confirmed runs on their way to the bank.
//!
//! The bank channel (ebicsd, role `bank`) claims an open run before it sends a byte, then
//! reports it `sent`, `refused` or `uncertain`. A run claimed and never reported stays
//! `sending`, which ebicsd reports `uncertain` when it starts again; the bank's customer
//! protocol settles an uncertain run as `sent` or `refused`. Only a clerk puts a run
//! back in the outbox, so nothing is sent twice unless a person decided it after checking
//! with the bank. A run enters the outbox by itself only when it is confirmed while a bank
//! channel is configured for its creditor: runs from before were taken to the bank by hand.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use konto_core::{Digest, Refusal, RefusalKind, day, format_date_de, format_eur, local};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Digest as _;

use crate::auth::{Banker, Caller};
use crate::config::Role;
use crate::problem::Problem;
use crate::routes::{Body, db};
use crate::state::AppState;
use crate::store::{Opened, Step, Transmission};

/// The states a transmission can be in.
const STATES: [&str; 5] = ["open", "sending", "sent", "uncertain", "refused"];

/// The longest reason or note.
const MAX_REASON: usize = 500;

/// The transmission a run is confirmed with, when a bank channel serves its creditor.
pub(crate) fn opened(
    state: &AppState,
    caller: &Caller,
    run: &str,
    kind: &'static str,
    file: &str,
) -> Option<Opened> {
    state
        .tokens
        .iter()
        .any(|(_, t)| t.role == Role::Bank && t.creditor == caller.creditor)
        .then(|| Opened {
            run: run.to_owned(),
            kind,
            digest: Digest::of(file.as_bytes()).to_string(),
        })
}

/// What the bank holds of a run, in a German sentence.
pub(crate) fn sentence(t: &Transmission) -> String {
    let on = format_date_de(local::german_date(t.updated));
    let order = t.order_id.as_deref().map(|o| format!(", Auftrag {o}"));
    let reason = t
        .reason
        .as_deref()
        .map(|r| format!(": {}", r.trim_end_matches('.')))
        .unwrap_or_default();
    match t.state.as_str() {
        "open" => "wartet auf die Übermittlung an die Bank".to_owned(),
        "sending" => format!("wird seit {on} an die Bank übermittelt"),
        "sent" => match order {
            Some(order) => format!("am {on} an die Bank übermittelt{order}{reason}"),
            None => format!("am {on} als an die Bank übermittelt gemeldet{reason}"),
        },
        "uncertain" => format!(
            "Übermittlung am {on} ungewiss{}{reason}; erst bei der Bank prüfen, dann als übermittelt melden oder erneut senden",
            order.unwrap_or_default()
        ),
        _ => format!("am {on} von der Bank abgelehnt{reason}"),
    }
}

/// A transmission as the API shows it.
pub(crate) fn view(t: &Transmission) -> Value {
    let mut out = serde_json::to_value(t).unwrap_or(Value::Null);
    out["total_de"] = json!(format_eur(t.total.parse::<Decimal>().unwrap_or_default()));
    out["due_de"] = json!(day::parse(&t.due).map(format_date_de));
    out["text_de"] = json!(sentence(t));
    out["file"] = json!(format!("/v1/bank/outbox/{}", t.run));
    out
}

/// A run's transmission for its own JSON, `null` when it has none.
pub(crate) async fn of_run(state: &AppState, caller: &Caller, run: &str) -> Result<Value, Problem> {
    Ok(state
        .store
        .transmission(caller.creditor.as_str(), run)
        .await
        .map_err(|e| db(&e))?
        .as_ref()
        .map_or(Value::Null, view))
}

/// The query of `GET /v1/bank/outbox`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutboxQuery {
    state: Option<String>,
}

/// `GET /v1/bank/outbox?state=`: the open runs, the earliest due first; `state` names
/// another state, `all` every one.
pub(crate) async fn list(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Query(query): Query<OutboxQuery>,
) -> Result<Json<Value>, Problem> {
    let wanted = query.state.as_deref().unwrap_or("open");
    if wanted != "all" && !STATES.contains(&wanted) {
        return Err(Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "Unbekannter Stand {wanted}; open, sending, sent, uncertain, refused oder all."
            ),
        ));
    }
    let list = state
        .store
        .transmissions(
            caller.creditor.as_str(),
            (wanted != "all").then_some(wanted),
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(
        json!({ "transmissions": list.iter().map(view).collect::<Vec<_>>() }),
    ))
}

async fn current(state: &AppState, caller: &Caller, run: &str) -> Result<Transmission, Problem> {
    state
        .store
        .transmission(caller.creditor.as_str(), run)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Lauf {run} im Ausgang zur Bank")))
}

/// The stored file of a run, and its kind.
async fn file_of(
    state: &AppState,
    caller: &Caller,
    run: &str,
) -> Result<(&'static str, String), Problem> {
    let creditor = caller.creditor.as_str();
    if let Some(r) = state
        .store
        .debit_run(creditor, run)
        .await
        .map_err(|e| db(&e))?
    {
        return Ok(("pain.008", r.file));
    }
    if let Some(r) = state
        .store
        .payout_run(creditor, run)
        .await
        .map_err(|e| db(&e))?
    {
        return Ok(("pain.001", r.file));
    }
    Err(Problem::NotFound(format!("Lauf {run}")))
}

/// `GET /v1/bank/outbox/{run}`: the run's file, as stored at confirmation, with its
/// `Repr-Digest` [RFC 9530].
pub(crate) async fn file(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Path(run): Path<String>,
) -> Result<Response, Problem> {
    let t = current(&state, &caller, &run).await?;
    let (kind, file) = file_of(&state, &caller, &run).await?;
    let sha =
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(file.as_bytes()));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}.{kind}.xml\"", t.run),
            ),
            (
                header::HeaderName::from_static("repr-digest"),
                format!("sha-256=:{sha}:"),
            ),
        ],
        file,
    )
        .into_response())
}

fn settled(t: &Transmission) -> Problem {
    Problem::Refused(Refusal::new(
        RefusalKind::TransmissionSettled,
        format!("Der Lauf {} ist {}.", t.run, sentence(t)),
    ))
}

fn reason(text: Option<&str>, required: bool) -> Result<Option<String>, Problem> {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    match text {
        None if required => Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            "Der Grund (reason) fehlt.",
        ))),
        Some(t) if t.chars().count() > MAX_REASON || t.chars().any(char::is_control) => {
            Err(Problem::Refused(Refusal::new(
                RefusalKind::InvalidText,
                format!("Der Grund (reason): 1 bis {MAX_REASON} Zeichen ohne Steuerzeichen."),
            )))
        }
        t => Ok(t.map(str::to_owned)),
    }
}

/// An EBICS order id: a letter, then three letters or digits [EBICS 3.0.2, `OrderIDType`].
fn order_id(id: Option<&str>) -> Result<Option<String>, Problem> {
    match id {
        None => Ok(None),
        Some(id)
            if id.len() == 4
                && id.starts_with(|c: char| c.is_ascii_uppercase())
                && id
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) =>
        {
            Ok(Some(id.to_owned()))
        }
        Some(_) => Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidId,
            "Die Auftragsnummer (order_id) ist ein Großbuchstabe und drei Großbuchstaben oder Ziffern, etwa N0A1.",
        ))),
    }
}

/// Take `step`, or answer the transmission as it is when it already is what the step
/// leads to.
async fn step(
    state: &AppState,
    caller: &Caller,
    run: &str,
    step: Step<'_>,
) -> Result<Json<Value>, Problem> {
    let before = current(state, caller, run).await?;
    let same = before.state == step.to
        && (step.order_id.is_none() || before.order_id.as_deref() == step.order_id);
    if same && step.to != "sending" {
        let mut out = view(&before);
        out["replayed"] = json!(true);
        return Ok(Json(out));
    }
    if !state
        .store
        .step_transmission(caller.creditor.as_str(), run, step)
        .await
        .map_err(|e| db(&e))?
    {
        return Err(settled(&current(state, caller, run).await?));
    }
    let mut out = view(&current(state, caller, run).await?);
    out["replayed"] = json!(false);
    Ok(Json(out))
}

/// The body of a claim.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Claim {
    digest: String,
}

/// `POST /v1/bank/outbox/{run}/claim`: take an open run for sending, for the file with
/// `digest`. Never answered twice: a second claim is `transmission_settled`.
pub(crate) async fn claim(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Path(run): Path<String>,
    Body(body): Body<Claim>,
) -> Result<Json<Value>, Problem> {
    let t = current(&state, &caller, &run).await?;
    if !body.digest.eq_ignore_ascii_case(&t.digest) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::StaleEvidence,
            format!(
                "Die Datei des Laufs {run} hat die Prüfsumme {}; die Datei erneut abrufen.",
                t.digest
            ),
        )));
    }
    if t.state != "open" {
        return Err(settled(&t));
    }
    let at = state.now().unix_timestamp();
    step(
        &state,
        &caller,
        &run,
        Step {
            from: &["open"],
            to: "sending",
            order_id: None,
            reason: None,
            by: &caller.actor,
            at,
        },
    )
    .await
}

/// The body of a sent report.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sent {
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /v1/bank/outbox/{run}/sent`: the bank holds the run. The bank channel reports a
/// run it claimed or one left uncertain, with the bank's order id; a clerk reports any run
/// not sent yet, also one taken to the bank by hand.
pub(crate) async fn sent(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Path(run): Path<String>,
    Body(body): Body<Sent>,
) -> Result<Json<Value>, Problem> {
    let order = order_id(body.order_id.as_deref())?;
    let note = reason(body.reason.as_deref(), false)?;
    let clerk = caller.role == Role::Clerk;
    if !clerk && order.is_none() {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidId,
            "Die Auftragsnummer der Bank (order_id) fehlt.",
        )));
    }
    let at = state.now().unix_timestamp();
    let s = Step {
        from: if clerk {
            &["open", "sending", "uncertain", "refused"]
        } else {
            &["sending", "uncertain"]
        },
        to: "sent",
        order_id: order.as_deref(),
        reason: note.as_deref(),
        by: &caller.actor,
        at,
    };
    if clerk && never_queued(&state, &caller, &run).await? {
        return open(&state, &caller, &run, s).await;
    }
    step(&state, &caller, &run, s).await
}

/// What became of a claimed run that did not reach the bank as it should.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Outcome {
    /// The bank refused it: it does not hold it.
    Refused,
    /// The bank may hold it.
    Uncertain,
    /// Nothing reached the bank (it was down or busy): back in the outbox.
    Unsent,
}

/// The body of a failure report.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Failed {
    outcome: Outcome,
    #[serde(default)]
    order_id: Option<String>,
    reason: String,
}

/// `POST /v1/bank/outbox/{run}/failed`: a claimed run the bank refused (`refused`, also one
/// left uncertain whose refusal the bank's customer protocol shows), may hold (`uncertain`:
/// only a clerk sends it again), or never received (`unsent`: back in the outbox).
pub(crate) async fn failed(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Path(run): Path<String>,
    Body(body): Body<Failed>,
) -> Result<Json<Value>, Problem> {
    let order = order_id(body.order_id.as_deref())?;
    let why = reason(Some(&body.reason), true)?;
    let at = state.now().unix_timestamp();
    step(
        &state,
        &caller,
        &run,
        Step {
            from: if body.outcome == Outcome::Refused {
                &["sending", "uncertain"]
            } else {
                &["sending"]
            },
            to: match body.outcome {
                Outcome::Refused => "refused",
                Outcome::Uncertain => "uncertain",
                Outcome::Unsent => "open",
            },
            order_id: order.as_deref(),
            reason: why.as_deref(),
            by: &caller.actor,
            at,
        },
    )
    .await
}

/// The body of a requeue.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requeue {
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /v1/bank/outbox/{run}/requeue`: a clerk puts a run back in the outbox, after
/// checking with the bank that it does not hold it, or puts a run confirmed before the
/// bank channel there.
pub(crate) async fn requeue(
    State(state): State<AppState>,
    Banker(caller): Banker,
    Path(run): Path<String>,
    Body(body): Body<Requeue>,
) -> Result<Json<Value>, Problem> {
    if caller.role != Role::Clerk {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::RoleForbidden,
            "Nur eine Sachbearbeiterin oder ein Sachbearbeiter sendet einen Lauf erneut.",
        )));
    }
    let note = reason(body.reason.as_deref(), false)?;
    let at = state.now().unix_timestamp();
    let s = Step {
        from: &["sending", "uncertain", "refused"],
        to: "open",
        order_id: None,
        reason: note.as_deref(),
        by: &caller.actor,
        at,
    };
    if never_queued(&state, &caller, &run).await? {
        return open(&state, &caller, &run, s).await;
    }
    step(&state, &caller, &run, s).await
}

async fn never_queued(state: &AppState, caller: &Caller, run: &str) -> Result<bool, Problem> {
    Ok(state
        .store
        .transmission(caller.creditor.as_str(), run)
        .await
        .map_err(|e| db(&e))?
        .is_none())
}

/// Open a transmission for a run without one, in the state `s` leads to; a concurrent
/// opening wins and this one is answered as settled.
async fn open(
    state: &AppState,
    caller: &Caller,
    run: &str,
    s: Step<'_>,
) -> Result<Json<Value>, Problem> {
    let (kind, file) = file_of(state, caller, run).await?;
    let opened = Opened {
        run: run.to_owned(),
        kind,
        digest: Digest::of(file.as_bytes()).to_string(),
    };
    let done = state
        .store
        .open_transmission(caller.creditor.as_str(), &opened, s)
        .await
        .map_err(|e| db(&e))?;
    let now = current(state, caller, run).await?;
    if !done {
        return Err(settled(&now));
    }
    let mut out = view(&now);
    out["replayed"] = json!(false);
    Ok(Json(out))
}

/// The runs a clerk must look at: uncertain, refused, or sending for more than an hour.
pub(crate) async fn worklist(
    state: &AppState,
    caller: &Caller,
) -> Result<Vec<Transmission>, Problem> {
    let now = state.now().unix_timestamp();
    Ok(state
        .store
        .transmissions(caller.creditor.as_str(), None)
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .filter(|t| match t.state.as_str() {
            "uncertain" | "refused" => true,
            "sending" => now - t.updated > 3600,
            _ => false,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::order_id;

    #[test]
    fn an_order_id_is_a_letter_and_three_more() {
        assert_eq!(order_id(Some("N0A1")).unwrap().as_deref(), Some("N0A1"));
        for bad in ["n0a1", "0NA1", "N0A", "N0A12", "N0-1"] {
            assert!(order_id(Some(bad)).is_err(), "{bad}");
        }
    }
}
