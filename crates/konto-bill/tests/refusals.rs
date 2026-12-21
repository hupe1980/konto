//! Every refusal of composition and sealing, with its German message.

mod common;

use common::*;
use konto_bill::{InvoiceNumber, MAX_CHARGES, VatTreatment, preview, seal};
use konto_core::{CreditorId, RefusalKind};

fn kind(r: &konto_bill::BillRequest) -> RefusalKind {
    preview(r).unwrap_err().kind
}

#[test]
fn foreign_creditor_is_refused_and_named() {
    let mut r = household();
    r.charges[1].creditor = CreditorId::new("andere-gmbh").unwrap();
    let refusal = preview(&r).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::ForeignInput);
    assert_eq!(refusal.subject.as_deref(), Some("strom-2027-01-grund"));
    assert!(refusal.message.contains("andere-gmbh"));
    let mut r = household();
    r.payments[0].creditor = CreditorId::new("andere-gmbh").unwrap();
    assert_eq!(kind(&r), RefusalKind::ForeignInput);

    // A payment for a contract the bill has no charge of pays nothing on it.
    let mut r = household();
    r.payments[0].contract = Some(konto_core::ContractRef::new("telco:contract/C-9").unwrap());
    assert_eq!(kind(&r), RefusalKind::ForeignInput);
}

#[test]
fn structural_refusals() {
    let mut r = household();
    r.charges.push(r.charges[0].clone());
    assert_eq!(kind(&r), RefusalKind::DuplicateId);

    let mut r = household();
    r.sections.push(section("gas", 9, "Gas"));
    assert_eq!(kind(&r), RefusalKind::EmptySection);

    let mut r = household();
    r.sections.retain(|s| s.key.as_str() != "wasser");
    assert_eq!(kind(&r), RefusalKind::UnknownSection);

    let mut r = household();
    r.charges[0].period = period("2027-01-15", "2027-02-15");
    assert_eq!(kind(&r), RefusalKind::ChargeOutsidePeriod);

    let mut r = household();
    r.due_date = r.issue_date.previous_day().unwrap();
    assert_eq!(kind(&r), RefusalKind::DueBeforeIssue);

    let mut r = household();
    r.charges[3].vat = VatTreatment::OutOfScope {
        exemption: konto_bill::Exemption {
            text: Some("Abwassergebühr".into()),
            code: None,
        },
    };
    assert_eq!(kind(&r), RefusalKind::OutOfScopeMixed);

    let mut r = household();
    r.currency = "CHF".into();
    assert_eq!(kind(&r), RefusalKind::CurrencyNotSupported);

    let mut r = household();
    r.charges[0].amount = metered(d("1"), d("-0.30"));
    assert_eq!(kind(&r), RefusalKind::InvalidAmount);

    let mut r = household();
    r.charges[0].description = "x".repeat(4097);
    assert_eq!(kind(&r), RefusalKind::InvalidText);
}

#[test]
fn limits_are_per_document() {
    // 10,000 charges are accepted, 10,001 refused before any arithmetic.
    let p = period("2027-01-01", "2027-02-01");
    let charges: Vec<_> = (0..MAX_CHARGES)
        .map(|i| charge(&format!("c{i}"), "s", "p", p, fixed(d("1")), d("19")))
        .collect();
    let mut r = request(p, vec![section("s", 1, "S")], charges, vec![]);
    assert!(preview(&r).is_ok());
    r.charges
        .push(charge("one-too-many", "s", "p", p, fixed(d("1")), d("19")));
    assert_eq!(kind(&r), RefusalKind::TooLarge);
}

#[test]
fn overflow_is_a_refusal() {
    let p = period("2027-01-01", "2027-02-01");
    let r = request(
        p,
        vec![section("s", 1, "S")],
        vec![charge(
            "huge",
            "s",
            "p",
            p,
            metered(d("79228162514264337593543950"), d("1000")),
            d("19"),
        )],
        vec![],
    );
    assert_eq!(kind(&r), RefusalKind::Overflow);
}

#[test]
fn guthaben_and_zero_quantity() {
    let p = period("2027-01-01", "2027-02-01");
    let r = request(
        p,
        vec![section("s", 1, "Strom")],
        vec![
            charge("a", "s", "arbeit", p, metered(d("0"), d("0.31")), d("19")),
            charge("b", "s", "grund", p, fixed(d("10")), d("19")),
        ],
        vec![payment("x", d("100"))],
    );
    let bill = preview(&r).unwrap();
    assert_eq!(bill.computed.sections[0].lines[0].net, d("0.00"));
    assert_eq!(bill.computed.payable, d("-88.10"));
    assert!(bill.computed.is_credit());
}

#[test]
fn numbers_are_gapless() {
    let r = household();
    let prev = InvoiceNumber {
        series: "R-2027".into(),
        sequence: 41,
    };
    for wrong in [43, 41] {
        let refusal = seal(
            &r,
            InvoiceNumber {
                series: "R-2027".into(),
                sequence: wrong,
            },
            Some(&prev),
        )
        .unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::NumberNotNext);
        assert!(
            refusal.message.contains("R-2027-000042"),
            "{}",
            refusal.message
        );
    }
    let other = seal(
        &r,
        InvoiceNumber {
            series: "G-2027".into(),
            sequence: 42,
        },
        Some(&prev),
    )
    .unwrap_err();
    assert_eq!(other.kind, RefusalKind::NumberNotNext);
    assert!(
        seal(
            &r,
            InvoiceNumber {
                series: "R-2028".into(),
                sequence: 1
            },
            None
        )
        .is_ok()
    );
    assert!(
        seal(
            &r,
            InvoiceNumber {
                series: "R-2028".into(),
                sequence: 2
            },
            None
        )
        .is_err()
    );
}

#[test]
fn a_payment_with_fractions_of_a_cent_is_named() {
    let mut r = household();
    r.payments[1].amount = d("80.001");
    let refusal = preview(&r).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::InvalidAmount);
    assert_eq!(refusal.subject.as_deref(), Some("abschlag-2027-01-15"));
}

#[test]
fn an_invoice_names_both_parties() {
    let mut r = household();
    r.seller.tax_number = None;
    r.seller.vat_id = None;
    let refusal = preview(&r).unwrap_err();
    assert!(
        refusal.message.contains("§ 14 Abs. 4 Nr. 2"),
        "{}",
        refusal.message
    );
    let mut r = household();
    r.buyer.address.lines.clear();
    assert!(
        preview(&r)
            .unwrap_err()
            .message
            .contains("Rechnungsempfänger")
    );
    let mut r = household();
    r.buyer.address.country = "Deutschland".into();
    assert!(preview(&r).unwrap_err().message.contains("ISO 3166"));
}

#[test]
fn a_changed_buyer_is_caught_by_recompute() {
    let mut bill = seal(
        &household(),
        InvoiceNumber {
            series: "R".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    assert_eq!(konto_bill::recompute(&bill), konto_bill::Verdict::Matches);
    bill.request.buyer.address.lines[0] = "Andere Straße 9".into();
    assert!(
        matches!(konto_bill::recompute(&bill), konto_bill::Verdict::Differs(d) if d.element == "Prüfsumme")
    );
}
