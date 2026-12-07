//! `POST /v1/events`: the umbrella's events over signed webhooks, in CloudEvents structured
//! mode, one or a batch.
//!
//! A request is authenticated by its Standard Webhooks signature (`v1`, HMAC-SHA256 over
//! `id.timestamp.body`) with a key of a configured sender, checked on the raw bytes before
//! anything is parsed; the matching sender is the caller, with its creditor and engine. Each
//! event is applied once per sender, `source` and `id` (CloudEvents CE-1): again with the same
//! content is a replay, with other content a conflict. Events are applied in order; a refused
//! event stops the batch and names itself, and those before it stay applied.

use crate::profiles::event::{self, Event, MAX_BATCH, Profile};
use crate::profiles::rated::RatedCharge;
use crate::profiles::terms::TermsDocument;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use konto_core::{Refusal, RefusalKind};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::config::Sender;
use crate::problem::Problem;
use crate::routes::store_charges;
use crate::state::AppState;
use crate::store::ProductRow;

/// How far a webhook's timestamp may be from kontod's clock, in seconds.
pub const TOLERANCE: i64 = 300;

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

fn unsigned() -> Problem {
    refused(
        RefusalKind::EventSignature,
        "Die Signatur fehlt, passt zu keinem Absender oder ist zu alt.",
    )
}

fn db(error: &sqlx::Error) -> Problem {
    eprintln!("kontod: {error}");
    Problem::Internal
}

/// The sender whose key signed `body`, if the timestamp is fresh.
fn signer<'a>(state: &'a AppState, headers: &HeaderMap, body: &[u8]) -> Option<&'a Sender> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let id = header("webhook-id")?;
    let timestamp = header("webhook-timestamp")?;
    let at: i64 = timestamp.parse().ok()?;
    if (state.now().unix_timestamp() - at).abs() > TOLERANCE {
        return None;
    }
    let signatures: Vec<Vec<u8>> = header("webhook-signature")?
        .split(' ')
        .filter_map(|s| s.strip_prefix("v1,"))
        .filter_map(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
        .collect();
    state.senders.iter().find(|sender| {
        sender.keys.iter().any(|key| {
            signatures.iter().any(|signature| {
                let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) else {
                    return false;
                };
                mac.update(id.as_bytes());
                mac.update(b".");
                mac.update(timestamp.as_bytes());
                mac.update(b".");
                mac.update(body);
                // Constant time.
                mac.verify_slice(signature).is_ok()
            })
        })
    })
}

/// `POST /v1/events`.
pub(crate) async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, Problem> {
    let sender = signer(&state, &headers, &body)
        .ok_or_else(unsigned)?
        .clone();
    let content = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim);
    let values: Vec<Value> = match content {
        Some("application/cloudevents+json") => vec![parse(&body)?],
        Some("application/cloudevents-batch+json") => match parse(&body)? {
            Value::Array(events) => events,
            _ => {
                return Err(refused(
                    RefusalKind::EventInvalid,
                    "Ein Stapel ist eine JSON-Liste von Ereignissen.",
                ));
            }
        },
        _ => {
            return Err(refused(
                RefusalKind::EventInvalid,
                "Ereignisse kommen als application/cloudevents+json oder application/cloudevents-batch+json.",
            ));
        }
    };
    if values.len() > MAX_BATCH {
        return Err(refused(
            RefusalKind::TooLarge,
            format!("Ein Stapel hat höchstens {MAX_BATCH} Ereignisse."),
        ));
    }
    let mut outcomes = Vec::with_capacity(values.len());
    for (index, value) in values.into_iter().enumerate() {
        match one(&state, &sender, index, value).await {
            Ok(outcome) => outcomes.push(outcome),
            Err(Problem::Refused(mut r)) if !outcomes.is_empty() => {
                r.message = format!(
                    "{} Die {} Ereignisse davor sind übernommen.",
                    r.message,
                    outcomes.len()
                );
                return Err(Problem::Refused(r));
            }
            Err(other) => return Err(other),
        }
    }
    Ok(Json(json!({ "events": outcomes })))
}

fn parse(body: &[u8]) -> Result<Value, Problem> {
    serde_json::from_slice(body).map_err(|_| {
        refused(
            RefusalKind::EventInvalid,
            "Der Inhalt ist kein JSON im CloudEvents-Format.",
        )
    })
}

/// Check, deduplicate and apply one event.
async fn one(
    state: &AppState,
    sender: &Sender,
    index: usize,
    value: Value,
) -> Result<Value, Problem> {
    let digest = crate::profiles::digest(&value)?;
    let e = event::check(value, index)?;
    let within = e
        .source
        .strip_prefix(sender.source.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || rest.starts_with(':'));
    if !within {
        return Err(Problem::Refused(
            Refusal::new(
                RefusalKind::EventInvalid,
                format!(
                    "Ereignis {}: Die Quelle {} gehört nicht zum Absender {}.",
                    index + 1,
                    e.source,
                    sender.name
                ),
            )
            .about(e.id.clone()),
        ));
    }
    let seen = state
        .store
        .event(&sender.name, &e.source, &e.id)
        .await
        .map_err(|err| db(&err))?;
    let answer = |outcome: &str| json!({ "id": e.id, "source": e.source, "outcome": outcome });
    if let Some((stored, _)) = seen {
        return if stored == digest {
            Ok(answer("replayed"))
        } else {
            Err(conflict(&e))
        };
    }
    let outcome = apply(state, sender, &e).await?;
    let recorded = state
        .store
        .record_event(
            [
                &sender.name,
                &e.source,
                &e.id,
                sender.creditor.as_str(),
                &e.kind,
                e.profile.dataschema(),
                &digest,
                outcome,
            ],
            state.now().unix_timestamp(),
        )
        .await
        .map_err(|err| db(&err))?;
    if recorded {
        return Ok(answer(outcome));
    }
    // Another delivery of the same event won; every effect is idempotent.
    match state
        .store
        .event(&sender.name, &e.source, &e.id)
        .await
        .map_err(|err| db(&err))?
    {
        Some((stored, _)) if stored == digest => Ok(answer("replayed")),
        _ => Err(conflict(&e)),
    }
}

fn conflict(e: &Event) -> Problem {
    Problem::Refused(
        Refusal::new(
            RefusalKind::EventConflict,
            format!(
                "Das Ereignis {} von {} ist bereits mit anderem Inhalt eingegangen.",
                e.id, e.source
            ),
        )
        .about(e.id.clone()),
    )
}

fn data<T: for<'de> Deserialize<'de>>(e: &Event) -> Result<T, Problem> {
    T::deserialize(&e.data).map_err(|err| {
        Problem::Refused(
            Refusal::new(
                RefusalKind::EventInvalid,
                format!("Das Ereignis {} entspricht nicht dem Profil: {err}.", e.id),
            )
            .about(e.id.clone()),
        )
    })
}

fn foreign_engine(e: &Event, named: &str, sender: &Sender) -> Problem {
    Problem::Refused(
        Refusal::new(
            RefusalKind::EventInvalid,
            format!(
                "Das Ereignis {} nennt den Erzeuger {named}; der Absender ist {}.",
                e.id, sender.engine
            ),
        )
        .about(e.id.clone()),
    )
}

/// Apply an event as its profile says: `applied`, or `ignored` for what is not konto's.
async fn apply(state: &AppState, sender: &Sender, e: &Event) -> Result<&'static str, Problem> {
    let creditor = &sender.creditor;
    let about = |r: Refusal| Problem::Refused(r.about(e.id.clone()));
    match e.profile {
        Profile::RatedCharge => {
            let rated: RatedCharge = data(e)?;
            store_charges(state, (creditor, Some(&sender.engine)), None, &[rated]).await?;
            Ok("applied")
        }
        Profile::BillSection => {
            let received = crate::profiles::section::receive(&e.data).map_err(about)?;
            if received.section.producer != sender.engine {
                return Err(foreign_engine(e, &received.section.producer, sender));
            }
            let body = serde_json::to_string(&received.section).map_err(|_| Problem::Internal)?;
            state
                .store
                .put_sections(
                    creditor.as_str(),
                    &[(
                        received.contract.to_string(),
                        received.section.key.to_string(),
                        body,
                        received.digest,
                    )],
                )
                .await
                .map_err(|err| db(&err))?;
            Ok("applied")
        }
        Profile::CollectionTerms => {
            let document: TermsDocument = data(e)?;
            let terms = document.to_terms().map_err(about)?;
            if terms.producer != sender.engine {
                return Err(foreign_engine(e, &terms.producer, sender));
            }
            let body = serde_json::to_string(&e.data).map_err(|_| Problem::Internal)?;
            let digest = crate::profiles::digest(&e.data)?;
            state
                .store
                .put_terms(
                    creditor.as_str(),
                    terms.contract.as_str(),
                    (&terms.producer, &body, &digest),
                    state.now().unix_timestamp(),
                )
                .await
                .map_err(|err| db(&err))?;
            Ok("applied")
        }
        Profile::ProductLifecycle => {
            let p = crate::profiles::product::receive(&e.data).map_err(about)?;
            let row = ProductRow {
                engine: sender.engine.clone(),
                product: p.id.clone(),
                account: p.account.map(|a| a.to_string()),
                contract: p.contract.map(|c| c.to_string()),
                state: p.state.as_str().to_owned(),
                sector: p.sector,
                number: p.number,
                zone: p.zone,
                energy: p.energy,
            };
            // Without `time`, the event counts as of now.
            let updated = e.time.clone().unwrap_or_else(|| now_utc(state));
            let kept = state
                .store
                .put_product(
                    creditor.as_str(),
                    &row,
                    (&updated, p.client_reference.as_deref()),
                )
                .await
                .map_err(|err| db(&err))?;
            Ok(if kept { "applied" } else { "ignored" })
        }
        Profile::Order => crate::suspension::report(state, sender, e).await,
    }
}

/// kontod's clock as an RFC 3339 instant in UTC.
pub(crate) fn now_utc(state: &AppState) -> String {
    let now = state.now();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}
