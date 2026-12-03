//! The stack's `rated-charge@1` example becomes a charge and a bill; what konto cannot bill
//! is refused with the line named.

#[path = "../../konto-bill/tests/common/mod.rs"]
mod common;

use common::*;
use konto_bill::{ChargeAmount, Exemption, VatTreatment, preview};
use konto_core::{AccountId, CreditorId, RefusalKind};
use konto_stack::rated::{Rated, RatedCharge};

const EXAMPLE: &str = include_str!("fixtures/rated-charge@1.example.json");

fn map(text: &str, delivered_for: Option<&str>) -> Result<Rated, konto_core::Refusal> {
    let rated: RatedCharge = serde_json::from_str(text).unwrap();
    let account = delivered_for.map(|a| AccountId::new(a).unwrap());
    rated.to_charge(account.as_ref(), CreditorId::new("sw").unwrap())
}

#[test]
fn the_example_maps_and_bills() {
    let Rated { charge, zone } = map(EXAMPLE, Some("VK-1")).unwrap();
    assert_eq!(zone, "Europe/Berlin");
    assert_eq!(charge.vat, VatTreatment::Standard { rate: d("19") });
    assert_eq!(
        charge.amount,
        ChargeAmount::Metered {
            quantity: d("-123.456789"),
            unit: "KWH".into(),
            unit_price: d("0.12")
        }
    );
    assert_eq!(
        charge.period,
        period("2026-07-01", "2026-08-01"),
        "inclusive end becomes exclusive"
    );
    let r = request(
        period("2026-07-01", "2026-08-01"),
        vec![section("energy", 1, "Strom")],
        vec![charge],
        vec![],
    );
    let bill = preview(&r).unwrap();
    // rounded once on the line: -14.81481468 → -14.81
    assert_eq!(bill.computed.net_total, d("-14.81"));
}

#[test]
fn an_exempt_or_reverse_charge_line_carries_its_exemption() {
    let exempt = EXAMPLE
        .replace(r#""tax_category": "S""#, r#""tax_category": "AE""#)
        .replace(r#""tax_rate": "0.19""#, r#""tax_rate": "0""#);
    assert_eq!(
        map(&exempt, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
    let with = exempt.replacen(
        '{',
        r#"{"tax_exemption": {"text": "Steuerschuldnerschaft des Leistungsempfängers", "code": "VATEX-EU-AE"}, "#,
        1,
    );
    assert_eq!(
        map(&with, Some("VK-1")).unwrap().charge.vat,
        VatTreatment::ReverseCharge {
            exemption: Exemption {
                text: Some("Steuerschuldnerschaft des Leistungsempfängers".into()),
                code: Some("VATEX-EU-AE".into()),
            }
        }
    );
}

#[test]
fn the_account_comes_from_the_document_or_the_delivery_and_they_agree() {
    let own = EXAMPLE.replacen('{', r#"{"account": "VK-2", "#, 1);
    assert_eq!(map(&own, None).unwrap().charge.account.as_str(), "VK-2");
    assert_eq!(
        map(&own, Some("VK-2")).unwrap().charge.account.as_str(),
        "VK-2"
    );
    assert_eq!(
        map(&own, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
    assert_eq!(
        map(EXAMPLE, None).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
}

#[test]
fn unusable_documents_are_refused() {
    let digest = EXAMPLE.replace(
        "\"rating_evidence_digest\": \"sha256:",
        "\"rating_evidence_digest\": \"md5:",
    );
    assert_eq!(
        map(&digest, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
    let scale = EXAMPLE.replace(r#""scale": 8"#, r#""scale": 2"#);
    assert_eq!(
        map(&scale, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
    let price = EXAMPLE.replace(r#""value": "0.12""#, r#""value": "0.13""#);
    assert_eq!(
        map(&price, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount
    );
    let unknown = EXAMPLE.replacen('{', r#"{"added_in_a_minor_version": 1, "#, 1);
    assert!(
        map(&unknown, Some("VK-1")).is_ok(),
        "a field konto does not know is ignored"
    );
    let taxed_without_rate = EXAMPLE.replace(r#""tax_rate": "0.19","#, "");
    assert_eq!(
        map(&taxed_without_rate, Some("VK-1")).unwrap_err().kind,
        RefusalKind::InvalidAmount,
        "a taxed line names its rate"
    );
}

#[test]
fn a_not_subject_line_needs_no_rate() {
    let fee = include_str!("fixtures/rated-charge@1.not-subject.example.json");
    assert!(!fee.contains("tax_rate"), "the umbrella's example omits it");
    let Rated { charge, .. } = map(fee, Some("VK-1")).unwrap();
    assert!(matches!(charge.vat, VatTreatment::OutOfScope { .. }));
}
