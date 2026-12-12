//! Charges not subject to VAT go on their own document; a correction keeps its VAT and the
//! bill names the earlier bills it corrects.

mod common;

use common::*;
use konto_bill::{
    Charge, Exemption, PrecedingInvoice, Scope, VatTreatment, assemble, compose, preview,
};
use konto_core::{ChargeId, RefusalKind, day};
use proptest::prelude::*;

fn fee(id: &str) -> Charge {
    let mut c = charge(
        id,
        "gebuehren",
        "MAHNGEBUEHR",
        period("2027-01-01", "2027-02-01"),
        fixed(d("2.50")),
        d("0"),
    );
    c.vat = VatTreatment::OutOfScope {
        exemption: Exemption {
            text: Some("Nicht steuerbar: Schadensersatz, kein Leistungsaustausch".into()),
            code: Some("VATEX-EU-O".into()),
        },
    };
    c
}

fn energy(id: &str) -> Charge {
    charge(
        id,
        "strom",
        "ARBEIT",
        period("2027-01-01", "2027-02-01"),
        metered(d("100"), d("0.30")),
        d("19"),
    )
}

#[test]
fn a_statement_of_charges_not_subject_to_vat_has_one_o_group() {
    let r = request(
        period("2027-01-01", "2027-02-01"),
        vec![section("gebuehren", 1, "Gebühren")],
        vec![fee("m-1"), fee("m-2")],
        vec![],
    );
    let bill = preview(&r).unwrap();
    assert!(bill.out_of_scope());
    assert_eq!(bill.computed.vat_groups.len(), 1);
    assert_eq!(bill.computed.vat_groups[0].category, "O");
    assert_eq!(bill.computed.vat_total, d("0.00"));
    assert_eq!(bill.computed.payable, d("5.00"));
}

#[test]
fn an_o_charge_without_a_reason_is_refused() {
    let mut c = fee("m-1");
    c.vat = VatTreatment::OutOfScope {
        exemption: Exemption {
            text: None,
            code: None,
        },
    };
    assert_eq!(c.validate().unwrap_err().kind, RefusalKind::InvalidText);
}

#[test]
fn a_mixed_request_names_the_o_charge() {
    for order in [vec![energy("a"), fee("b")], vec![fee("b"), energy("a")]] {
        let r = request(
            period("2027-01-01", "2027-02-01"),
            vec![
                section("strom", 1, "Strom"),
                section("gebuehren", 2, "Gebühren"),
            ],
            order,
            vec![],
        );
        let refused = preview(&r).unwrap_err();
        assert_eq!(
            (refused.kind, refused.subject.as_deref()),
            (RefusalKind::OutOfScopeMixed, Some("b"))
        );
    }
}

#[test]
fn assembly_takes_one_scope() {
    let r = request(
        period("2027-01-01", "2027-02-01"),
        vec![
            section("strom", 1, "Strom"),
            section("gebuehren", 2, "Gebühren"),
        ],
        vec![],
        vec![],
    );
    let charges = [energy("a"), fee("b")];
    let take = |scope| {
        assemble(
            &r.account,
            &r.creditor,
            r.period,
            r.issue_date,
            r.due_date,
            (&r.seller, &r.buyer),
            &charges,
            &r.sections,
            &[],
            (scope, &[]),
        )
        .unwrap()
    };
    let taxed = take(Scope::Taxed);
    assert_eq!(taxed.charges.len(), 1);
    assert_eq!(taxed.sections.len(), 1);
    assert!(!preview(&taxed).unwrap().out_of_scope());
    let fees = take(Scope::OutOfScope);
    assert_eq!(fees.charges[0].id.as_str(), "b");
    assert!(preview(&fees).unwrap().out_of_scope());
}

#[test]
fn a_correction_billed_with_its_charge_keeps_its_vat() {
    let mut fix = energy("fix");
    fix.corrects = Some(ChargeId::new("a").unwrap());
    fix.vat = VatTreatment::Standard { rate: d("7") };
    let r = request(
        period("2027-01-01", "2027-02-01"),
        vec![section("strom", 1, "Strom")],
        vec![energy("a"), fix],
        vec![],
    );
    let refused = preview(&r).unwrap_err();
    assert_eq!(
        (refused.kind, refused.subject.as_deref()),
        (RefusalKind::CorrectionVatChanged, Some("fix"))
    );
}

#[test]
fn preceding_bills_are_sealed_and_checked() {
    let mut fix = energy("a");
    fix.corrects = Some(konto_core::ChargeId::new("x").unwrap());
    let mut r = request(
        period("2027-01-01", "2027-02-01"),
        vec![section("strom", 1, "Strom")],
        vec![fix],
        vec![],
    );
    let plain = preview(&r).unwrap();
    r.preceding = vec![PrecedingInvoice {
        number: konto_bill::InvoiceNumber {
            series: "R-2026".into(),
            sequence: 1,
        },
        issue_date: day::parse("2026-12-31").unwrap(),
        charges: vec![konto_core::ChargeId::new("x").unwrap()],
    }];
    let named = preview(&r).unwrap();
    assert_ne!(
        plain.digest, named.digest,
        "the reference is part of the seal"
    );

    // Only charges a line of this bill corrects, each once and in order.
    let mut other = r.clone();
    other.preceding[0].charges = vec![konto_core::ChargeId::new("y").unwrap()];
    assert_eq!(
        preview(&other).unwrap_err().kind,
        RefusalKind::CorrectionUnknown
    );
    other.preceding[0].charges = vec![];
    assert_eq!(preview(&other).unwrap_err().kind, RefusalKind::InvalidId);

    r.preceding.push(r.preceding[0].clone());
    assert_eq!(preview(&r).unwrap_err().kind, RefusalKind::DuplicateId);
    r.preceding.truncate(1);
    r.preceding[0].issue_date = day::parse("2027-03-01").unwrap();
    assert_eq!(preview(&r).unwrap_err().kind, RefusalKind::InvalidPeriod);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    /// Whatever an inbox holds, a document never mixes VAT and charges outside its scope.
    #[test]
    fn no_assembled_document_mixes_scopes(kinds in prop::collection::vec(any::<bool>(), 1..12)) {
        let charges: Vec<Charge> = kinds
            .iter()
            .enumerate()
            .map(|(i, o)| if *o { fee(&format!("c{i}")) } else { energy(&format!("c{i}")) })
            .collect();
        let r = request(
            period("2027-01-01", "2027-02-01"),
            vec![section("strom", 1, "Strom"), section("gebuehren", 2, "Gebühren")],
            vec![],
            vec![],
        );
        for scope in [Scope::Taxed, Scope::OutOfScope] {
            let Ok(document) = assemble(
                &r.account, &r.creditor, r.period, r.issue_date, r.due_date,
                (&r.seller, &r.buyer), &charges, &r.sections, &[], (scope, &[]),
            ) else { continue };
            let computed = compose(&document).unwrap();
            let o = computed.vat_groups.iter().filter(|g| g.category == "O").count();
            prop_assert!(o == 0 || computed.vat_groups.len() == 1);
            prop_assert!(document.charges.iter().all(|c| Scope::of(&c.vat) == scope));
        }
    }
}

#[test]
fn the_corrected_charges_and_the_reversal_are_sealed() {
    let x = konto_core::ChargeId::new("x").unwrap();
    let mut a = energy("a");
    a.corrects = Some(x.clone());
    let mut b = energy("b");
    b.corrects = Some(konto_core::ChargeId::new("y").unwrap());
    let mut r = request(
        period("2027-01-01", "2027-02-01"),
        vec![section("strom", 1, "Strom")],
        vec![a, b],
        vec![],
    );
    let bill = |n: u64| konto_bill::InvoiceNumber {
        series: "R-2026".into(),
        sequence: n,
    };
    let day = day::parse("2026-12-31").unwrap();
    r.preceding = vec![PrecedingInvoice {
        number: bill(1),
        issue_date: day,
        charges: vec![x.clone(), konto_core::ChargeId::new("y").unwrap()],
    }];
    let one = preview(&r).unwrap().digest;
    // The same bills, but which charge each carried differs.
    let mut split = r.clone();
    split.preceding = vec![
        PrecedingInvoice {
            number: bill(1),
            issue_date: day,
            charges: vec![x],
        },
        PrecedingInvoice {
            number: bill(2),
            issue_date: day,
            charges: vec![konto_core::ChargeId::new("y").unwrap()],
        },
    ];
    assert_ne!(preview(&split).unwrap().digest, one);
    let mut reversed = r.clone();
    reversed.charges[0].reversal = true;
    assert_ne!(
        preview(&reversed).unwrap().digest,
        one,
        "the reversal is sealed"
    );
}

#[test]
fn a_reversal_is_the_exact_negation_and_a_new_price_reprices() {
    let p = period("2026-10-01", "2026-11-01");
    let line = |amount| charge("c", "strom", "arbeit", p, amount, d("19"));
    let old = line(metered(d("100.5"), d("0.312")));
    assert!(line(metered(d("-100.5"), d("0.312"))).negates(&old));
    for not in [
        metered(d("-100.4"), d("0.312")),
        metered(d("-100.5"), d("0.318")),
        metered(d("100.5"), d("0.312")),
    ] {
        assert!(!line(not).negates(&old));
    }
    let mut elsewhere = line(metered(d("-100.5"), d("0.312")));
    elsewhere.period = period("2026-10-01", "2026-10-15");
    assert!(!elsewhere.negates(&old), "another period cancels nothing");
    assert!(line(fixed(d("-9.90"))).negates(&line(fixed(d("9.90")))));
    assert!(!line(fixed(d("-9.80"))).negates(&line(fixed(d("9.90")))));

    assert!(line(metered(d("100.5"), d("0.318"))).reprices(&old));
    assert!(!line(metered(d("-0.25"), d("0.312"))).reprices(&old));
    assert!(!line(fixed(d("1"))).reprices(&line(fixed(d("2")))));
    assert!(line(fixed(d("1"))).reprices(&old));
}
