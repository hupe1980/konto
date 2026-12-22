//! Every type kontod emits: konto's own (`konto-events`) and the umbrella's role contracts,
//! each emitted once under konto's `type` with the profile's URN as `dataschema`. An
//! uncatalogued type cannot be written.

use konto_events::{EventType, PERSONAL};

/// A bill was sealed: the `bill@1` document. For the operator's own systems only.
pub const BILL_SEALED: EventType = EventType {
    name: "de.konto.bill.sealed",
    dataschema: "urn:open-utility-stack:bill:1",
    classification: PERSONAL,
    summary: "A bill was sealed.",
};

/// An order to an engine: the `order@1` request. For that engine only.
pub const ORDER_REQUESTED: EventType = EventType {
    name: "de.konto.order.requested",
    dataschema: "urn:open-utility-stack:order:1:request",
    classification: PERSONAL,
    summary: "konto asks an engine to suspend or resume a site.",
};

/// An account's personal data was erased: the `erasure@1` document. For the operator and
/// every engine it names.
pub const ACCOUNT_ERASED: EventType = EventType {
    name: "de.konto.account.erased",
    dataschema: "urn:open-utility-stack:erasure:1",
    classification: PERSONAL,
    summary: "An account's personal data was erased.",
};

/// The role events.
pub const ROLE: [&EventType; 5] = [
    &BILL_SEALED,
    &ORDER_REQUESTED,
    &ACCOUNT_ERASED,
    &super::outcome::PAYMENT_OUTCOME_EVENT,
    &super::holder::HOLDER_CHANGED,
];

/// Whether kontod emits `name`.
#[must_use]
pub fn catalogued(name: &str) -> bool {
    konto_events::find(name).is_some() || ROLE.iter().any(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_events_carry_a_profile_urn_without_fragment() {
        for t in ROLE {
            assert!(t.name.starts_with("de.konto."));
            assert!(
                t.dataschema.starts_with("urn:open-utility-stack:") && !t.dataschema.contains('#')
            );
            assert!(konto_events::find(t.name).is_none(), "not also an own type");
            assert!(catalogued(t.name));
        }
        assert!(!catalogued("de.konto.bill.invented"));
    }
}
