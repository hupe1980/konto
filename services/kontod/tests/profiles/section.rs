//! The umbrella's `bill-section@1` example becomes konto's section, digested as received.

use kontod::profiles::{digest, section::receive};
use serde_json::Value;

const EXAMPLE: &str = include_str!("fixtures/bill-section@1.example.json");

#[test]
fn the_example_becomes_a_section_with_its_digest() {
    let doc: Value = serde_json::from_str(EXAMPLE).unwrap();
    let received = receive(&doc).unwrap();
    assert_eq!(received.section.key.as_str(), "strom");
    assert_eq!(received.section.ordinal, 1);
    assert_eq!(received.section.facts[1].label, "Verbrauch");
    assert_eq!(received.section.legal_basis, ["§ 40 EnWG"]);
    assert_eq!(received.contract.as_str(), "mako:vertrag/V-77");
    assert_eq!(received.digest, digest(&doc).unwrap());
    // The digest covers the document as received, extensions included.
    let mut extended = doc.clone();
    extended["extensions"] = serde_json::json!({ "mako": { "tariff": "Grundversorgung" } });
    assert_ne!(receive(&extended).unwrap().digest, received.digest);
}

#[test]
fn another_profile_is_refused_an_unknown_field_ignored() {
    let mut doc: Value = serde_json::from_str(EXAMPLE).unwrap();
    doc["added_in_a_minor_version"] = 1.into();
    assert!(receive(&doc).is_ok());
    let mut doc: Value = serde_json::from_str(EXAMPLE).unwrap();
    doc["profile"] = "bill-section@2".into();
    assert!(receive(&doc).is_err());
}
