//! The events konto emits, as a contract a subscriber can build on.
//!
//! One constant per `type`, so a producer cannot misspell one and a subscriber matches the
//! same spelling. Without features the crate is `no_std` and has no dependencies: the
//! catalogue of every type with its schema URI and data classification. `serde` adds the
//! typed payloads, `envelope` builds and opens CloudEvents 1.0 envelopes through
//! `cloudevents-kit`, `schema` gives each payload's JSON Schema.
//!
//! ```
//! use konto_events::{find, payment};
//!
//! let booked = find("de.konto.payment.booked").unwrap();
//! assert_eq!(booked, &payment::BOOKED);
//! assert!(booked.dataschema.ends_with("/v1/de.konto.payment.booked.json"));
//! assert_eq!(booked.classification.level, "confidential");
//! ```
//!
//! # The contract with subscribers
//!
//! - Every type is `de.konto.<aggregate>.<fact>`, named for what happened, in the past.
//! - Data carries ids, states and dates: never a name, an address, an IBAN or an amount. A
//!   subscriber that needs more reads it through konto's API with its own authorization.
//! - A type is never renamed; a fact that changes meaning gets a new type and a new
//!   `dataschema`. Data only gains optional fields.
//! - Every event names an account of a person, so every type is `confidential` personal
//!   data under GDPR.
//! - Events of one account share its `partitionkey` and arrive in the order konto wrote them.

#![cfg_attr(not(any(feature = "serde", test)), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "envelope")]
pub mod envelope;
#[cfg(feature = "serde")]
mod payload;
#[cfg(feature = "schema")]
pub mod schema;

#[cfg(feature = "serde")]
pub use payload::{Channel, Decision, Event, Lift, MandateState, Purpose};

/// Where the schemas of konto's own types are published; a type's `dataschema` is this plus
/// `<type>.json`.
pub const SCHEMAS: &str = "https://hupe1980.github.io/konto/schemas/events/v1/";

/// The data classification of an event (the CloudEvents data classification extension).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classification {
    /// `dataclassification`: `public`, `internal`, `confidential` or `restricted`.
    pub level: &'static str,
    /// `dataregulation`, such as `GDPR`.
    pub regulation: Option<&'static str>,
    /// `datacategory`: `non-sensitive`, `standard`, `sensitive` or `special-category`.
    pub category: Option<&'static str>,
}

/// Personal data of standard sensitivity: what every konto event is.
pub const PERSONAL: Classification = Classification {
    level: "confidential",
    regulation: Some("GDPR"),
    category: Some("standard"),
};

/// An event type: its name, the URI of its data's schema, and its classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventType {
    /// The `type` attribute.
    pub name: &'static str,
    /// The `dataschema` attribute: the schema of `data`, with its major version.
    pub dataschema: &'static str,
    /// The default classification; an emitter may raise it, never lower it.
    pub classification: Classification,
    /// What happened, in one sentence.
    pub summary: &'static str,
}

macro_rules! own {
    ($name:literal, $summary:literal) => {
        $crate::EventType {
            name: $name,
            dataschema: concat!(
                "https://hupe1980.github.io/konto/schemas/events/v1/",
                $name,
                ".json"
            ),
            classification: $crate::PERSONAL,
            summary: $summary,
        }
    };
}

/// `de.konto.payment.*`
pub mod payment {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::{Booked, PaymentReleased as Released, PaymentReturned as Returned};
    /// A payment was booked to an account.
    pub const BOOKED: EventType = own!(
        "de.konto.payment.booked",
        "A payment was booked to an account."
    );
    /// What is left of a payment made for one contract is no longer kept for it.
    pub const RELEASED: EventType = own!(
        "de.konto.payment.released",
        "What is left of a payment made for one contract is no longer kept for it."
    );
    /// A payment was taken back: what it settled is open again.
    pub const RETURNED: EventType = own!(
        "de.konto.payment.returned",
        "A payment was taken back: what it settled is open again."
    );
}

/// `de.konto.bill.*`
pub mod bill {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::Delivered;
    /// A sealed bill reached its holder by e-mail, over PEPPOL or by post.
    pub const DELIVERED: EventType = own!(
        "de.konto.bill.delivered",
        "A sealed bill reached its holder by e-mail, over PEPPOL or by post."
    );
}

/// `de.konto.suspension.*`
pub mod suspension {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::{Decided, Lifted};
    /// A person decided a proposed suspension: approved or declined.
    pub const DECIDED: EventType = own!(
        "de.konto.suspension.decided",
        "A person decided a proposed suspension: approved or declined."
    );
    /// A suspension was lifted, by payment or because its site left the account.
    pub const LIFTED: EventType = own!(
        "de.konto.suspension.lifted",
        "A suspension was lifted, by payment or because its site left the account."
    );
}

/// `de.konto.site.*`
pub mod site {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::{Bound, Revoked};
    /// A site of an engine's contract was bound to an account.
    pub const BOUND: EventType = own!(
        "de.konto.site.bound",
        "A site of an engine's contract was bound to an account."
    );
    /// A site's binding to an account ended.
    pub const REVOKED: EventType = own!(
        "de.konto.site.revoked",
        "A site's binding to an account ended."
    );
}

/// `de.konto.mandate.*`
pub mod mandate {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::MandateChanged as Changed;
    /// An account's SEPA direct debit mandate was granted or ended.
    pub const CHANGED: EventType = own!(
        "de.konto.mandate.changed",
        "An account's SEPA direct debit mandate was granted or ended."
    );
}

/// `de.konto.payout.*`
pub mod payout {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::{Confirmed, Executed, Returned};
    /// A reviewed payout run was confirmed and its transfer file written.
    pub const CONFIRMED: EventType = own!(
        "de.konto.payout.confirmed",
        "A reviewed payout run was confirmed and its transfer file written."
    );
    /// The bank executed a payout.
    pub const EXECUTED: EventType = own!("de.konto.payout.executed", "The bank executed a payout.");
    /// The bank returned a payout; its credit is open again.
    pub const RETURNED: EventType = own!(
        "de.konto.payout.returned",
        "The bank returned a payout; its credit is open again."
    );
}

/// `de.konto.debit.*`
pub mod debit {
    use crate::EventType;
    #[cfg(feature = "serde")]
    pub use crate::payload::{DebitConfirmed as Confirmed, DebitReturned as Returned};
    /// A reviewed direct debit run was confirmed and its collection file written.
    pub const CONFIRMED: EventType = own!(
        "de.konto.debit.confirmed",
        "A reviewed direct debit run was confirmed and its collection file written."
    );
    /// The bank returned a direct debit; its items are open again.
    pub const RETURNED: EventType = own!(
        "de.konto.debit.returned",
        "The bank returned a direct debit; its items are open again."
    );
}

/// Every own type, in catalogue order.
pub const ALL: [&EventType; 14] = [
    &payment::BOOKED,
    &payment::RELEASED,
    &payment::RETURNED,
    &bill::DELIVERED,
    &suspension::DECIDED,
    &suspension::LIFTED,
    &site::BOUND,
    &site::REVOKED,
    &mandate::CHANGED,
    &payout::CONFIRMED,
    &payout::EXECUTED,
    &payout::RETURNED,
    &debit::CONFIRMED,
    &debit::RETURNED,
];

/// The own type named `name`.
#[must_use]
pub fn find(name: &str) -> Option<&'static EventType> {
    ALL.iter().copied().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_is_konto_s_and_schema_follows_its_name() {
        for t in ALL {
            assert!(t.name.starts_with("de.konto."), "{}", t.name);
            assert_eq!(t.dataschema, format!("{SCHEMAS}{}.json", t.name));
            assert_eq!(t.classification, PERSONAL);
            assert_eq!(find(t.name), Some(t));
        }
        let mut names: Vec<_> = ALL.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        assert_eq!(find("de.konto.bill.invented"), None);
    }
}
