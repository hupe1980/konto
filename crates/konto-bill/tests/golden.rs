//! The household fixture is konto's published test vector: hand-calculated totals and a
//! digest any implementation of the canonical encoding must reproduce.

mod common;

use konto_bill::{BillStatus, Verdict, preview, recompute, seal};

#[test]
fn household_seals_to_its_golden_totals_and_digest() {
    let expected = &common::fixture()["expected"];
    let bill = seal(
        &common::household(),
        common::number(),
        Some(&common::previous()),
    )
    .unwrap();
    let c = &bill.computed;
    for (field, value) in [
        ("net_total", c.net_total),
        ("vat_total", c.vat_total),
        ("gross_total", c.gross_total),
        ("prepaid", c.prepaid),
        ("payable", c.payable),
    ] {
        assert_eq!(
            value.to_string(),
            expected[field].as_str().unwrap(),
            "{field}"
        );
    }
    assert_eq!(
        bill.digest.to_string(),
        expected["digest"].as_str().unwrap(),
        "the test vector's digest"
    );
    assert_eq!(recompute(&bill), Verdict::Matches);
}

#[test]
fn bill_order_and_sections_are_as_supplied() {
    // Sections by ordinal; the correction after the regular lines; blocks unchanged.
    let request = common::household();
    let bill = preview(&request).unwrap();
    let keys: Vec<_> = bill
        .computed
        .sections
        .iter()
        .map(|s| s.key.as_str())
        .collect();
    assert_eq!(keys, ["strom", "glasfaser", "wasser"]);
    let strom = &bill.computed.sections[0];
    let lines: Vec<_> = strom
        .lines
        .iter()
        .map(|l| (l.charge.as_str(), l.correction))
        .collect();
    assert_eq!(
        lines,
        [
            ("strom-2027-01-arbeit", false),
            ("strom-2027-01-grund", false),
            ("strom-2026-12-korrektur", true)
        ]
    );
    assert_eq!(strom.net.to_string(), "105.77");
    assert_eq!(bill.request.sections, request.sections);
}

#[test]
fn a_bill_survives_json() {
    let bill = seal(
        &common::household(),
        common::number(),
        Some(&common::previous()),
    )
    .unwrap();
    let json = serde_json::to_string(&bill).unwrap();
    assert!(json.contains(r#""status":{"kind":"sealed""#));
    let back: konto_bill::Bill = serde_json::from_str(&json).unwrap();
    assert_eq!(back, bill);
    assert_eq!(recompute(&back), Verdict::Matches);
    assert!(matches!(back.status, BillStatus::Sealed { .. }));
}

#[test]
fn amounts_as_json_numbers_are_refused() {
    // A JSON number is a binary float on the way in; only decimal strings are money.
    let text = common::HOUSEHOLD.replacen(r#""quantity": "312.4""#, r#""quantity": 312.4"#, 1);
    assert_ne!(text, common::HOUSEHOLD);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(serde_json::from_value::<konto_bill::BillRequest>(value["request"].clone()).is_err());
}
