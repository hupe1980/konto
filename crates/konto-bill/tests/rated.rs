//! The published `rated-charge@1` example becomes a charge and a bill.

mod common;

use common::*;
use konto_bill::{Charge, RatedCharge, VatTreatment, preview};
use konto_core::{AccountId, CreditorId, RefusalKind};

const EXAMPLE: &str = include_str!("fixtures/rated-charge@1.example.json");

fn rated(text: &str) -> RatedCharge {
    serde_json::from_str(text).unwrap()
}

fn map(text: &str) -> Result<Charge, konto_core::Refusal> {
    Charge::from_rated_charge(
        &rated(text),
        AccountId::new("VK-1").unwrap(),
        CreditorId::new("sw").unwrap(),
    )
}

#[test]
fn the_example_maps_and_bills() {
    let charge = map(EXAMPLE).unwrap();
    assert_eq!(charge.vat, VatTreatment::Standard { rate: d("19") });
    assert_eq!(
        charge.period,
        period("2026-07-01", "2026-08-01"),
        "inclusive end becomes exclusive"
    );
    assert_eq!(charge.section.as_str(), "energy");
    let r = request(
        period("2026-07-01", "2026-08-01"),
        vec![section("energy", 1, "Strom")],
        vec![charge],
        vec![],
    );
    let bill = preview(&r).unwrap();
    // rounded once on the line: -14.81481468 → -14.81
    assert_eq!(bill.computed.net_total, d("-14.81"));
    assert!(bill.computed.is_credit());
}

#[test]
fn unusable_documents_are_refused() {
    let exempt = EXAMPLE
        .replace(r#""tax_category": "S""#, r#""tax_category": "E""#)
        .replace(r#""tax_rate": "0.19""#, r#""tax_rate": "0""#);
    assert_eq!(map(&exempt).unwrap_err().kind, RefusalKind::InvalidAmount);
    let digest = EXAMPLE.replace("sha256:b59a", "md5:b59a");
    assert_eq!(map(&digest).unwrap_err().kind, RefusalKind::InvalidAmount);
    let scale = EXAMPLE.replace(r#""scale": 8"#, r#""scale": 2"#);
    assert_eq!(map(&scale).unwrap_err().kind, RefusalKind::InvalidAmount);
    let unknown = EXAMPLE.replacen('{', r#"{"surprise": 1, "#, 1);
    assert!(
        serde_json::from_str::<RatedCharge>(&unknown).is_err(),
        "the profile is closed"
    );
}
