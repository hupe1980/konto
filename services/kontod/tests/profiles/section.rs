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

#[test]
fn a_fact_and_a_text_may_name_their_norm() {
    let mut doc: Value = serde_json::from_str(EXAMPLE).unwrap();
    let plain = receive(&doc).unwrap();
    doc["facts"][0]["basis"] = "§ 40 Abs. 2 Nr. 3 EnWG".into();
    doc["blocks"][0]["basis"] = "§ 40 Abs. 2 Nr. 11 EnWG".into();
    let named = receive(&doc).unwrap();
    assert_eq!(named.section, plain.section);
    assert_ne!(named.digest, plain.digest, "the digest covers it");

    let mut long = doc.clone();
    long["facts"][0]["basis"] = "§".repeat(81).into();
    assert!(receive(&long).unwrap_err().message.contains("basis"));
    for member in ["facts", "blocks"] {
        let mut misspelt = doc.clone();
        misspelt[member][0]["bases"] = "§ 40 EnWG".into();
        let refusal = receive(&misspelt).unwrap_err();
        assert!(refusal.message.contains("bases"), "{}", refusal.message);
    }
}

/// A market location's eleventh digit checks the first ten (BDEW, MaLo-ID): odd places
/// summed, even places doubled and summed, the check digit makes the total a multiple of ten.
fn malo_checks(id: &str) -> bool {
    let digits: Vec<u32> = id.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() != 11 || id.len() != 11 {
        return false;
    }
    let odd: u32 = digits[..10].iter().step_by(2).sum();
    let even: u32 = digits[1..10].iter().step_by(2).sum::<u32>() * 2;
    (10 - (odd + even) % 10) % 10 == digits[10]
}

/// Every vendored example names a market location a reader can check.
#[test]
fn every_market_location_in_the_examples_checks() {
    assert!(malo_checks("51238696781") && !malo_checks("50000000000"));
    let doc: Value = serde_json::from_str(EXAMPLE).unwrap();
    for fact in doc["facts"].as_array().unwrap() {
        if fact["id"] == "malo" {
            let id = fact["value"].as_str().unwrap();
            assert!(malo_checks(id), "{id}");
        }
    }
}
