//! The events kontod writes: built from the fact, the caller and the command's reference,
//! addressed to the operator's subscribers, an engine's, or both.

use konto_core::CreditorId;
use konto_events::EventType;
use konto_events::envelope::{Actor, Context, Emitter};
use konto_service::outbox::Outgoing;
use serde::Serialize;

use crate::problem::Problem;
use crate::profiles::catalogue::catalogued;
use crate::state::AppState;

/// The operator's own systems.
pub(crate) const OPERATOR: &str = "operator";

/// An engine's audience key.
pub(crate) fn engine(name: &str) -> String {
    format!("engine:{name}")
}

/// Who an event is for.
pub(crate) fn to(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| (*k).to_owned()).collect()
}

/// The `source` of a creditor's events.
pub(crate) fn source(state: &AppState, creditor: &CreditorId) -> String {
    format!(
        "{}/tenants/{}/kontod",
        state
            .public_url
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/'),
        creditor.as_str()
    )
}

/// Who acted, as CloudEvents names it: a clerk or a customer is a user, a token a service.
fn actor(who: &str) -> Actor<'_> {
    if who.starts_with("clerk:") || who.starts_with("person:") {
        Actor::user(who)
    } else if who.starts_with("konto:") {
        Actor::system(who)
    } else {
        Actor::service(who)
    }
}

/// What every event of one command shares.
pub(crate) struct Fact<'a> {
    /// The tenant.
    pub creditor: &'a CreditorId,
    /// Who acted.
    pub actor: &'a str,
    /// The command's reference: its `Idempotency-Key`, or the causing event's correlation.
    pub correlation: &'a str,
    /// The causing event's id, when an event caused it.
    pub cause: Option<&'a str>,
}

impl<'a> Fact<'a> {
    /// What a caller's command writes, correlated by `correlation`.
    pub(crate) fn by(caller: &'a crate::auth::Caller, correlation: &'a str) -> Self {
        Self {
            creditor: &caller.creditor,
            actor: &caller.actor,
            correlation,
            cause: None,
        }
    }

    fn emit(
        &self,
        state: &AppState,
        build: impl FnOnce(
            &Emitter,
            &Context<'_>,
        ) -> Result<cloudevents_kit::Event, cloudevents_kit::Refusal>,
        audience: Vec<String>,
    ) -> Result<Outgoing, Problem> {
        let id = uuid::Uuid::now_v7().to_string();
        let context = Context {
            id: &id,
            time: state.now().unix_timestamp(),
            correlationid: self.correlation,
            causationid: self.cause,
            actor: actor(self.actor),
        };
        let event = build(&Emitter::new(source(state, self.creditor)), &context).map_err(|e| {
            eprintln!("kontod: event not built: {e}");
            Problem::Internal
        })?;
        debug_assert!(catalogued(event.ty()), "{} is not catalogued", event.ty());
        Ok(Outgoing {
            tenant: self.creditor.as_str().to_owned(),
            audience,
            event,
            written: state.transport(),
        })
    }

    /// An event of konto's own types.
    pub(crate) fn own<E: konto_events::Event>(
        &self,
        state: &AppState,
        payload: &E,
        audience: Vec<String>,
    ) -> Result<Outgoing, Problem> {
        self.emit(state, |e, c| e.emit(payload, c), audience)
    }

    /// A role contract's event: its document, subject and partition key.
    pub(crate) fn role(
        &self,
        state: &AppState,
        kind: &EventType,
        data: &impl Serialize,
        (subject, partitionkey): (&str, Option<&str>),
        audience: Vec<String>,
    ) -> Result<Outgoing, Problem> {
        self.emit(
            state,
            |e, c| e.emit_as(kind, data, subject, partitionkey, c),
            audience,
        )
    }
}
