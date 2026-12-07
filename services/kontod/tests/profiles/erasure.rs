//! konto's `erasure@1`: every engine contract named, what konto keeps and until when, and
//! the engines' confirmations checked.

use std::collections::BTreeSet;

use kontod::profiles::erasure::{Confirmation, Erased, document};
use serde_json::json;

fn erased() -> Erased<'static> {
    Erased {
        account: "VK-1000123",
        contracts: BTreeSet::from(["mako:vertrag/V-77".into(), "telco:vertrag/G-9".into()]),
        basis: "request",
        client_reference: Some("dsar-2026-11-0173"),
        erased_at: "2026-11-29T09:30:00Z".into(),
        last_bill_year: Some(2027),
        last_booking_year: Some(2027),
        confirm_to: Some("https://konto.example/v1/erasures/e1/confirmations".into()),
    }
}

#[test]
fn the_document_names_every_contract_and_what_konto_keeps() {
    assert_eq!(
        document(&erased()).unwrap(),
        json!({
            "profile": "erasure@1",
            "client_reference": "dsar-2026-11-0173",
            "subject": { "kind": "account", "id": "VK-1000123", "scheme": "konto" },
            "also_known_as": [
                { "kind": "contract", "id": "mako:vertrag/V-77", "scheme": "mako" },
                { "kind": "contract", "id": "telco:vertrag/G-9", "scheme": "telco" }
            ],
            "basis": "request",
            "erased_at": "2026-11-29T09:30:00Z",
            "retained": [
                { "category": "invoices", "basis": "Art. 17(3)(b) GDPR with § 147 AO, § 257 HGB", "until": "2035-12-31" },
                { "category": "bookings", "basis": "Art. 17(3)(b) GDPR with § 147 AO, § 257 HGB", "until": "2037-12-31" }
            ],
            "confirm_to": "https://konto.example/v1/erasures/e1/confirmations"
        })
    );
    let mut unknown = erased();
    unknown.basis = "whim";
    assert!(document(&unknown).is_err());
}

#[test]
fn a_confirmation_is_filed_only_under_its_erasure() {
    let text = include_str!("fixtures/erasure@1.confirmation.example.json");
    let confirmation: Confirmation = serde_json::from_str(text).unwrap();
    confirmation
        .check("0193a1b2-7c3d-7e4f-8a9b-0c1d2e3f4a5b")
        .unwrap();
    assert!(confirmation.check("another").is_err());
}
