//! `POST /v1/events`: the umbrella's events over signed webhooks, in CloudEvents structured
//! mode, one or a batch.
//!
//! A request is authenticated by its Standard Webhooks signature with a key of a configured
//! sender, checked on the raw bytes before anything is parsed; the matching sender is the
//! caller, with its creditor and engine. Every event of a batch is checked before any is
//! applied, so a malformed batch changes nothing. Each event is applied once per sender,
//! `source` and `id` (CloudEvents CE-1): again with the same content is a replay, with other
//! content a conflict. Events are applied in order; one refused while applying stops the
//! batch and names itself, and those before it stay applied.

use crate::profiles::event::{self, Event, MAX_BATCH, Profile};
use crate::profiles::rated::RatedCharge;
use crate::profiles::terms::TermsDocument;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use konto_core::{Refusal, RefusalKind};
use konto_service::inbox::{self, Received, Seen};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Sender;
use crate::problem::Problem;
use crate::routes::store_charges;
use crate::state::AppState;
use crate::store::ProductRow;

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
    tracing::error!("{error}");
    Problem::Internal
}

/// The sender whose key signed `body`, if the timestamp is within five minutes.
fn signer<'a>(state: &'a AppState, headers: &HeaderMap, body: &[u8]) -> Option<&'a Sender> {
    let now = state.transport();
    state
        .senders
        .iter()
        .find(|sender| sender.keys.verify(headers, body, now))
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
    let checked = values
        .into_iter()
        .enumerate()
        .map(|(index, value)| checked(&sender, index, value))
        .collect::<Result<Vec<_>, _>>()?;
    let mut outcomes = Vec::with_capacity(checked.len());
    for (digest, e) in checked {
        match one(&state, &sender, &digest, &e).await {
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

/// Check one event of a batch and that its `source` is the sender's; with its digest.
fn checked(sender: &Sender, index: usize, value: Value) -> Result<(String, Event), Problem> {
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
    Ok((digest, e))
}

/// Deduplicate and apply one checked event.
async fn one(state: &AppState, sender: &Sender, digest: &str, e: &Event) -> Result<Value, Problem> {
    let pool = state.store.pool();
    let answer = |outcome: &str| json!({ "id": e.id, "source": e.source, "outcome": outcome });
    match inbox::seen(pool, &sender.name, &e.source, &e.id, digest)
        .await
        .map_err(|err| db(&err))?
    {
        Seen::Fresh => {}
        Seen::Replay(_) => return Ok(answer("replayed")),
        Seen::Conflict => return Err(conflict(e)),
    }
    let outcome = apply(state, sender, e).await?;
    let received = Received {
        sender: &sender.name,
        tenant: sender.creditor.as_str(),
        source: &e.source,
        id: &e.id,
        kind: &e.kind,
        dataschema: e.profile.dataschema(),
        digest,
        outcome,
    };
    if inbox::record(pool, &received, state.now().unix_timestamp())
        .await
        .map_err(|err| db(&err))?
    {
        return Ok(answer(outcome));
    }
    // Another delivery of the same event won; every effect is idempotent.
    match inbox::seen(pool, &sender.name, &e.source, &e.id, digest)
        .await
        .map_err(|err| db(&err))?
    {
        Seen::Replay(_) => Ok(answer("replayed")),
        _ => Err(conflict(e)),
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
            received.owned_by(&sender.engine).map_err(about)?;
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
            crate::profiles::owned(&sender.engine, terms.contract.as_str()).map_err(about)?;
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
            // The rule is a command: a run replays under the rule it was confirmed with.
            let rule = document.set_off.unwrap_or_default();
            let tenant = state.tenant(creditor).await?;
            let mut tenant = tenant.lock().await;
            if tenant.books.set_off(&terms.contract, rule) {
                let command = crate::state::Command::SetOff {
                    contract: terms.contract.clone(),
                    rule,
                };
                let actor = format!("engine:{}", sender.engine);
                state
                    .commit(creditor, &actor, &mut tenant, &command, |_| {})
                    .await?;
            }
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
            let updated = e.time.clone();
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
