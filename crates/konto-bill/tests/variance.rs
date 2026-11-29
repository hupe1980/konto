//! The variance by hand.

mod common;

use common::*;
use konto_bill::{EffectKind, InvoiceNumber, preview, seal, variance};
use konto_core::{AccountId, RefusalKind};

fn power(
    id: &str,
    p: konto_core::Period,
    kwh: rust_decimal::Decimal,
    price: rust_decimal::Decimal,
) -> konto_bill::Charge {
    charge(id, "strom", "arbeit", p, metered(kwh, price), d("19"))
}

#[test]
fn period_quantity_and_price_sum_exactly() {
    // 300 kWh at 0.3120 over 30 days → 340 kWh at 0.3310 over 33 days.
    let p0 = period("2027-04-01", "2027-05-01");
    let p1 = period("2027-05-01", "2027-06-03");
    let old = preview(&request(
        p0,
        vec![section("strom", 1, "Strom")],
        vec![power("a", p0, d("300"), d("0.3120"))],
        vec![],
    ))
    .unwrap();
    let new = preview(&request(
        p1,
        vec![section("strom", 1, "Strom")],
        vec![power("b", p1, d("340"), d("0.3310"))],
        vec![],
    ))
    .unwrap();
    let v = variance(&old, &new).unwrap();
    let s = &v.sections[0];
    assert_eq!(s.change, d("18.94"));
    let get = |k| s.effects.iter().find(|e| e.kind == k).map(|e| e.amount);
    assert_eq!(get(EffectKind::Period), Some(d("9.36")));
    assert_eq!(get(EffectKind::Quantity), Some(d("3.12")));
    assert_eq!(get(EffectKind::Price), Some(d("6.46")));
    assert_eq!(
        v.gross_change,
        new.computed.gross_total - old.computed.gross_total
    );
    let summary = v.summary_de();
    assert!(
        summary.starts_with("Der Rechnungsbetrag ist um 22,54 € höher als die vorige Rechnung."),
        "{summary}"
    );
    assert!(
        summary.contains("Strom +18,94 € netto (Zeitraum +9,36 €, Preis +6,46 €)."),
        "{summary}"
    );
}

#[test]
fn new_ended_correction_and_unit_change() {
    let p = period("2027-01-01", "2027-02-01");
    let sections = || {
        vec![
            section("strom", 1, "Strom"),
            section("glasfaser", 2, "Glasfaser"),
        ]
    };
    let old = preview(&request(
        p,
        vec![section("strom", 1, "Strom")],
        vec![
            power("a", p, d("100"), d("0.30")),
            charge("w", "strom", "zaehler", p, fixed(d("5")), d("19")),
        ],
        vec![],
    ))
    .unwrap();
    let mut fix = charge(
        "k",
        "strom",
        "arbeit",
        period("2026-12-01", "2027-01-01"),
        fixed(d("-4.20")),
        d("19"),
    );
    fix.corrects = Some(konto_core::ChargeId::new("old").unwrap());
    let mut kwh_as_mwh = power("a2", p, d("0.1"), d("300"));
    if let konto_bill::ChargeAmount::Metered { unit, .. } = &mut kwh_as_mwh.amount {
        *unit = "MWH".into();
    }
    let new = preview(&request(
        p,
        sections(),
        vec![
            kwh_as_mwh,
            fix,
            charge("g", "glasfaser", "gf500", p, fixed(d("39.99")), d("19")),
        ],
        vec![payment("x", d("20"))],
    ))
    .unwrap();
    let v = variance(&old, &new).unwrap();
    let kinds = |key: &str| -> Vec<(EffectKind, String)> {
        v.sections
            .iter()
            .find(|s| s.key.as_str() == key)
            .unwrap()
            .effects
            .iter()
            .map(|e| (e.kind, e.amount.to_string()))
            .collect()
    };
    assert_eq!(kinds("glasfaser"), [(EffectKind::New, "39.99".into())]);
    let strom = kinds("strom");
    assert!(
        strom.contains(&(EffectKind::New, "30.00".into())),
        "{strom:?}"
    );
    assert!(
        strom.contains(&(EffectKind::Ended, "-30.00".into())),
        "{strom:?}"
    );
    assert!(
        strom.contains(&(EffectKind::Ended, "-5.00".into())),
        "{strom:?}"
    );
    assert!(
        strom.contains(&(EffectKind::Correction, "-4.20".into())),
        "{strom:?}"
    );
    assert_eq!(v.prepaid_change, d("20"));
    assert_eq!(v.payable_change, v.gross_change - d("20"));
}

#[test]
fn preview_against_sealed_and_other_accounts() {
    let sealed = seal(
        &household(),
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let next = preview(&household()).unwrap();
    let v = variance(&sealed, &next).unwrap();
    assert_eq!(v.older.as_deref(), Some("R-2027-000001"));
    assert_eq!(v.newer, None);
    assert!(
        v.summary_de()
            .contains("gleich hoch wie die Rechnung R-2027-000001")
    );
    let mut other = household();
    other.account = AccountId::new("VK-2").unwrap();
    for c in &mut other.charges {
        c.account = other.account.clone();
    }
    for p in &mut other.payments {
        p.account = other.account.clone();
    }
    let other = preview(&other).unwrap();
    assert_eq!(
        variance(&sealed, &other).unwrap_err().kind,
        RefusalKind::BillsNotComparable
    );
}

#[test]
fn the_summary_names_each_kind_of_effect_once() {
    // Two products in one section, both dearer over two 30-day periods: one price effect.
    let p0 = period("2027-04-01", "2027-05-01");
    let p1 = period("2027-06-01", "2027-07-01");
    let bill = |p, work, base, paid: Vec<konto_bill::PaymentReceived>| {
        preview(&request(
            p,
            vec![section("strom", 1, "Strom")],
            vec![
                charge("w", "strom", "arbeit", p, fixed(d(work)), d("19")),
                charge("g", "strom", "grund", p, fixed(d(base)), d("19")),
            ],
            paid,
        ))
        .unwrap()
    };
    let old = bill(p0, "90.00", "12.00", vec![]);
    let new = bill(p1, "100.00", "12.50", vec![payment("x", d("50.00"))]);
    let summary = variance(&old, &new).unwrap().summary_de();
    assert!(
        summary.contains("Strom +10,50 € netto (Preis +10,50 €)."),
        "{summary}"
    );
    assert_eq!(summary.matches("Preis").count(), 1, "{summary}");
    assert!(
        summary.ends_with("Bereits gezahlt: 50,00 € mehr als zuvor."),
        "{summary}"
    );
}
