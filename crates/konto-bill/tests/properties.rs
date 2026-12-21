//! Properties over generated bills.

mod common;

use common::*;
use konto_bill::{
    BillRequest, InvoiceNumber, VatTreatment, Verdict, preview, recompute, seal, variance,
};
use konto_core::Digest;
use proptest::prelude::*;
use rust_decimal::Decimal;

const PRODUCTS: [&str; 4] = ["arbeit", "grund", "gf", "wasser"];

fn amount() -> impl Strategy<Value = konto_bill::ChargeAmount> {
    prop_oneof![
        (0i64..2_000_000, 0i64..6_000)
            .prop_map(|(q, p)| metered(Decimal::new(q, 3), Decimal::new(p, 4))),
        (-50_000i64..80_000).prop_map(|n| fixed(Decimal::new(n, 2))),
    ]
}

prop_compose! {
    fn bill_request(start: &'static str, end: &'static str)
        (lines in prop::collection::vec((0usize..4, amount(), prop::bool::ANY), 1..12),
         paid in prop::collection::vec(0i64..30_000, 0..3))
        -> BillRequest {
        let p = period(start, end);
        let charges = lines.into_iter().enumerate().map(|(i, (product, amount, reduced))| {
            let section = if product < 2 { "strom" } else { "andere" };
            let rate = if reduced { Decimal::from(7) } else { Decimal::from(19) };
            charge(&format!("c{i}"), section, PRODUCTS[product], p, amount, rate)
        }).collect::<Vec<_>>();
        let mut sections = vec![];
        if charges.iter().any(|c| c.section.as_str() == "strom") { sections.push(section("strom", 1, "Strom")); }
        if charges.iter().any(|c| c.section.as_str() == "andere") { sections.push(section("andere", 2, "Andere")); }
        let payments = paid.into_iter().enumerate().map(|(i, a)| payment(&format!("p{i}"), Decimal::new(a, 2))).collect();
        request(p, sections, charges, payments)
    }
}

fn first() -> InvoiceNumber {
    InvoiceNumber {
        series: "R".into(),
        sequence: 1,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    // The effects sum to the difference with zero residue.
    #[test]
    fn variance_sums_exactly(old in bill_request("2027-01-01", "2027-02-01"), new in bill_request("2027-02-01", "2027-03-01")) {
        let (o, n) = (preview(&old).unwrap(), preview(&new).unwrap());
        let v = variance(&o, &n).unwrap();
        let sum: Decimal = v.sections.iter().flat_map(|s| &s.effects).map(|e| e.amount).sum();
        prop_assert_eq!(sum + v.vat, v.gross_change);
        prop_assert_eq!(v.gross_change, n.computed.gross_total - o.computed.gross_total);
        prop_assert_eq!(v.payable_change, n.computed.payable - o.computed.payable);
        for s in &v.sections {
            prop_assert_eq!(s.effects.iter().map(|e| e.amount).sum::<Decimal>(), s.change);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    // Any single changed amount, rate, evidence or stated total is caught.
    #[test]
    fn tampering_is_named(r in bill_request("2027-01-01", "2027-02-01"), which in 0usize..5, pick in 0usize..12) {
        let mut bill = seal(&r, first(), None).unwrap();
        let i = pick % bill.request.charges.len();
        match which {
            0 => match &mut bill.request.charges[i].amount {
                konto_bill::ChargeAmount::Fixed { amount } => *amount += Decimal::new(1, 2),
                konto_bill::ChargeAmount::Metered { unit_price, .. } => *unit_price += Decimal::new(1, 2),
            },
            1 => bill.request.charges[i].vat = VatTreatment::Standard { rate: Decimal::from(16) },
            2 => bill.request.charges[i].evidence = Digest::of(b"forged"),
            3 => bill.computed.payable += Decimal::new(1, 2),
            _ => bill.request.charges[i].description.push('!'),
        }
        let verdict = recompute(&bill);
        prop_assert!(matches!(verdict, Verdict::Differs(_)), "undetected: {which}");
        if which == 2 {
            let Verdict::Differs(d) = verdict else { unreachable!() };
            prop_assert_eq!(d.element, format!("Position {}", bill.request.charges[i].id));
        }
    }

    // Determinism: preview and seal share totals, not digests; input order never matters.
    #[test]
    fn preview_seal_and_order(r in bill_request("2027-01-01", "2027-02-01")) {
        let (p, s) = (preview(&r).unwrap(), seal(&r, first(), None).unwrap());
        prop_assert_eq!(&p.computed, &s.computed);
        prop_assert_ne!(p.digest, s.digest);
        let mut shuffled = r.clone();
        shuffled.charges.reverse();
        shuffled.sections.reverse();
        shuffled.payments.reverse();
        let again = preview(&shuffled).unwrap();
        prop_assert_eq!(again.digest, p.digest);
    }
}

#[cfg_attr(
    debug_assertions,
    ignore = "a time budget holds for optimised code: just perf"
)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
fn thousand_charges_are_instant() {
    let p = period("2027-01-01", "2027-02-01");
    let charges = (0..1_000)
        .map(|i| {
            charge(
                &format!("c{i}"),
                "s",
                PRODUCTS[i % 4],
                p,
                metered(
                    Decimal::new(31_240 + i64::try_from(i).unwrap(), 2),
                    Decimal::new(3_120, 4),
                ),
                Decimal::from(19),
            )
        })
        .collect();
    let r = request(
        p,
        vec![section("s", 1, "Strom")],
        charges,
        vec![payment("x", Decimal::from(500))],
    );
    let start = std::time::Instant::now();
    let bill = seal(&r, first(), None).unwrap();
    assert_eq!(recompute(&bill), Verdict::Matches);
    let elapsed = start.elapsed();
    assert!(elapsed.as_millis() < 100, "{elapsed:?}");
}
