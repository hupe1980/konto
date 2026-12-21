//! CloudEvents 1.0 envelopes, built and opened through `cloudevents-kit`.
//!
//! An event is built from a typed payload: the `type`, `dataschema` and classification come
//! from the catalogue, `subject` and `partitionkey` from the payload, and the attributes a
//! receiver needs to deduplicate, order and audit it (`id`, `time`, `correlationid`, the
//! actor) are required arguments. Ids and times are inputs, so the same inputs build the
//! same event.
//!
//! ```
//! use konto_events::envelope::{Actor, Context, Emitter, open_as};
//! use konto_events::payment;
//!
//! let emitter = Emitter::new("https://konto.example/tenants/stadtwerke/kontod");
//! let booked = payment::Booked {
//!     creditor: "stadtwerke".into(),
//!     account: "VK-1000123".into(),
//!     payment: "p-1".into(),
//!     value_date: time::macros::date!(2027 - 02 - 03),
//!     contract: None,
//! };
//! let context = Context {
//!     id: "0190f5c2-7d1e-7000-8000-000000000001",
//!     time: 1_801_900_800,
//!     correlationid: "pay-2027-02-03-1",
//!     causationid: None,
//!     actor: Actor::service("token:bank-import"),
//! };
//! let event = emitter.emit(&booked, &context)?;
//! assert_eq!(event.ty(), "de.konto.payment.booked");
//! assert_eq!(event.subject(), Some("p-1"));
//! assert_eq!(open_as::<payment::Booked>(&event)?, booked);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use cloudevents_kit::{Data, Event as CloudEvent, Refusal, Timestamp};
use serde::Serialize;

use crate::{Event, EventType};

/// Who acted (the CloudEvents `authtype` and `authid`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor<'a> {
    /// `user`, `service_account`, `system`, …
    pub authtype: &'a str,
    /// The principal, such as `clerk:anna` or `token:bank-import`.
    pub authid: &'a str,
}

impl<'a> Actor<'a> {
    /// A person: a clerk or a signed-in customer.
    #[must_use]
    pub const fn user(authid: &'a str) -> Self {
        Self {
            authtype: "user",
            authid,
        }
    }

    /// A machine with its own credential.
    #[must_use]
    pub const fn service(authid: &'a str) -> Self {
        Self {
            authtype: "service_account",
            authid,
        }
    }

    /// konto on its own (a lift after a payment).
    #[must_use]
    pub const fn system(authid: &'a str) -> Self {
        Self {
            authtype: "system",
            authid,
        }
    }
}

/// What an emitter must say about every event beyond its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context<'a> {
    /// Unique with the source; survives a restore (a version 7 UUID, for example).
    pub id: &'a str,
    /// When the fact happened, Unix seconds (written in UTC, `Z`).
    pub time: i64,
    /// The whole chain: the command's reference, or the causing event's correlation.
    pub correlationid: &'a str,
    /// The causing event's `id`, when an event caused this one.
    pub causationid: Option<&'a str>,
    /// Who acted.
    pub actor: Actor<'a>,
}

/// Builds the events of one source: a deployment and tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emitter {
    source: String,
}

impl Emitter {
    /// An emitter for `source`, a URI that names the deployment and the tenant.
    #[must_use]
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
        }
    }

    /// The `source` attribute.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The event for a typed payload.
    ///
    /// # Errors
    /// A [`Refusal`] when an attribute is not valid CloudEvents (an empty id, a source that
    /// is not a URI reference).
    pub fn emit<E: Event>(
        &self,
        payload: &E,
        context: &Context<'_>,
    ) -> Result<CloudEvent, Refusal> {
        self.emit_as(
            E::TYPE,
            payload,
            payload.subject(),
            Some(payload.partitionkey()),
            context,
        )
    }

    /// The event of a type declared outside this crate, such as a contract a service shares
    /// with other systems: its data, subject and partition key are the caller's.
    ///
    /// # Errors
    /// As [`Emitter::emit`].
    pub fn emit_as(
        &self,
        kind: &EventType,
        data: &impl Serialize,
        subject: &str,
        partitionkey: Option<&str>,
        context: &Context<'_>,
    ) -> Result<CloudEvent, Refusal> {
        let class = kind.classification;
        let mut builder = CloudEvent::builder(context.id, self.source.as_str(), kind.name)
            .datacontenttype("application/json")
            .dataschema(kind.dataschema)
            .subject(subject)
            .time(Timestamp::from_unix(context.time, 0)?)
            .data(Data::json(data)?)
            .dataclassification(class.level)
            .correlationid(context.correlationid)
            .authtype(context.actor.authtype)
            .authid(context.actor.authid);
        if let Some(regulation) = class.regulation {
            builder = builder.dataregulation(&[regulation]);
        }
        if let Some(category) = class.category {
            builder = builder.datacategory(category);
        }
        if let Some(key) = partitionkey {
            builder = builder.partitionkey(key);
        }
        if let Some(cause) = context.causationid {
            builder = builder.causationid(cause);
        }
        builder.build()
    }
}

/// Why an event could not be opened as a payload.
#[derive(Debug)]
pub enum OpenError {
    /// The event is of another type or schema.
    OtherType {
        /// The type asked for.
        expected: &'static str,
        /// The event's type.
        found: String,
    },
    /// A required attribute is missing.
    Missing(&'static str),
    /// The data does not fit the payload.
    Data(Refusal),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OtherType { expected, found } => write!(f, "expected {expected}, got {found}"),
            Self::Missing(attribute) => write!(f, "the event has no {attribute}"),
            Self::Data(refusal) => write!(f, "the data does not fit: {refusal}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Open `event` as payload `E`: refused when it is another type or schema, or lacks
/// `time`, `partitionkey` or `dataclassification`.
///
/// # Errors
/// [`OpenError`] naming what did not fit.
pub fn open_as<E: Event>(event: &CloudEvent) -> Result<E, OpenError> {
    if event.ty() != E::TYPE.name || event.dataschema() != Some(E::TYPE.dataschema) {
        return Err(OpenError::OtherType {
            expected: E::TYPE.name,
            found: event.ty().to_owned(),
        });
    }
    if event.time().is_none() {
        return Err(OpenError::Missing("time"));
    }
    for attribute in ["partitionkey", "dataclassification"] {
        if event.extension(attribute).is_none() {
            return Err(OpenError::Missing(attribute));
        }
    }
    event.data_as::<E>().map_err(OpenError::Data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{payment, site};

    fn context() -> Context<'static> {
        Context {
            id: "0190f5c2-7d1e-7000-8000-000000000001",
            time: 1_801_900_800,
            correlationid: "k-1",
            causationid: Some("cause-1"),
            actor: Actor::user("clerk:anna"),
        }
    }

    fn revoked() -> site::Revoked {
        site::Revoked {
            creditor: "c".into(),
            account: "VK-1".into(),
            site: "s-1".into(),
            engine: "mako".into(),
        }
    }

    #[test]
    fn an_event_carries_every_attribute_a_receiver_needs() {
        let event = Emitter::new("https://k.example/tenants/c/kontod")
            .emit(&revoked(), &context())
            .unwrap();
        assert_eq!(
            event.time().map(Timestamp::as_str),
            Some("2027-02-06T08:00:00Z")
        );
        for (name, value) in [
            ("partitionkey", "VK-1"),
            ("dataclassification", "confidential"),
            ("dataregulation", "GDPR"),
            ("datacategory", "standard"),
            ("correlationid", "k-1"),
            ("causationid", "cause-1"),
            ("authtype", "user"),
            ("authid", "clerk:anna"),
        ] {
            assert_eq!(
                event.extension(name).and_then(|v| v.as_str()),
                Some(value),
                "{name}"
            );
        }
        assert_eq!(event.dataschema(), Some(site::REVOKED.dataschema));
    }

    #[test]
    fn open_as_refuses_another_type_and_a_missing_partition() {
        let event = Emitter::new("/k").emit(&revoked(), &context()).unwrap();
        assert!(matches!(
            open_as::<payment::Booked>(&event),
            Err(OpenError::OtherType { .. })
        ));
        let bare = event.into_builder().remove("partitionkey").build().unwrap();
        assert!(matches!(
            open_as::<site::Revoked>(&bare),
            Err(OpenError::Missing("partitionkey"))
        ));
    }
}
