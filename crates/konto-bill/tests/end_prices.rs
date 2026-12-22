//! An end price is what the customer pays: billed to the cent, its VAT taken out.

mod common;

use common::{charge, d, fixed, metered, payment, period, request, section};
use konto_bill::{
    Bill, BillRequest, Charge, ChargeAmount, Line, VatTreatment, Verdict, preview, recompute, seal,
};
use konto_core::{ChargeId, RefusalKind};
use proptest::prelude::*;
use rust_decimal::Decimal;

fn end_price(id: &str, section: &str, amount: ChargeAmount, rate: Decimal) -> Charge {
    let mut charge = charge(
        id,
        section,
        "tarif",
        period("2027-01-01", "2027-02-01"),
        amount,
        rate,
    );
    charge.tax_included = true;
    charge
}

fn bill_of(charges: Vec<Charge>) -> BillRequest {
    request(
        period("2027-01-01", "2027-02-01"),
        vec![section("mobil", 1, "Mobilfunk")],
        charges,
        vec![],
    )
}

fn gross(bill: &Bill) -> Decimal {
    bill.computed.gross_total
}

#[test]
fn every_price_to_150_euro_is_billed_as_stated() {
    for rate in [19, 7] {
        for cents in 1..=15_000 {
            let price = Decimal::new(cents, 2);
            let b = preview(&bill_of(vec![end_price(
                "a",
                "mobil",
                fixed(price),
                rate.into(),
            )]))
            .unwrap();
            assert_eq!(gross(&b), price, "{price} at {rate} %");
            let group = &b.computed.vat_groups[0];
            assert_eq!(group.base + group.tax, price);
            assert_eq!(group.gross, Some(price));
        }
    }
}

#[test]
fn a_consumer_price_no_net_reaches() {
    let b = preview(&bill_of(vec![end_price(
        "a",
        "mobil",
        fixed(d("39.99")),
        d("19"),
    )]))
    .unwrap();
    let c = &b.computed;
    assert_eq!(
        (c.net_total, c.vat_total, c.gross_total, c.payable),
        (d("33.61"), d("6.38"), d("39.99"), d("39.99"))
    );
    let line = &c.sections[0].lines[0];
    assert_eq!((line.net, line.gross), (d("33.61"), Some(d("39.99"))));
}

#[test]
fn each_end_price_is_split_on_its_own() {
    let mut net = charge(
        "n",
        "mobil",
        "n",
        period("2027-01-01", "2027-02-01"),
        fixed(d("39.99")),
        d("19"),
    );
    net.product = "anschluss".into();
    let b = preview(&bill_of(vec![
        net,
        end_price("a", "mobil", fixed(d("9.99")), d("19")),
    ]))
    .unwrap();
    let c = &b.computed;
    let line = c.sections[0]
        .lines
        .iter()
        .find(|l| l.charge.as_str() == "a")
        .unwrap();
    assert_eq!((line.net, line.gross), (d("8.39"), Some(d("9.99"))));
    let [group] = &c.vat_groups[..] else {
        panic!("one group")
    };
    // 9,99 − 8,39 = 1,60 kept, plus 39,99 × 19 % = 7,60.
    assert_eq!(
        (group.base, group.tax, group.gross),
        (d("48.38"), d("9.20"), Some(d("9.99")))
    );
    assert_eq!(
        (c.net_total, c.vat_total, c.gross_total),
        (d("48.38"), d("9.20"), d("57.58"))
    );
}

#[test]
fn lines_round_alone_not_their_sum() {
    // 0,05 ÷ 1,19 = 0,042 → 0,04 each, 0,12 together; the sum's 0,15 ÷ 1,19 would be 0,13.
    let b = preview(&bill_of(
        ["a", "b", "c"]
            .map(|id| end_price(id, "mobil", fixed(d("0.05")), d("19")))
            .to_vec(),
    ))
    .unwrap();
    let c = &b.computed;
    assert!(c.sections[0].lines.iter().all(|l| l.net == d("0.04")));
    let group = &c.vat_groups[0];
    assert_eq!(
        (group.base, group.tax, group.gross),
        (d("0.12"), d("0.03"), Some(d("0.15")))
    );
    assert_eq!(c.gross_total, d("0.15"));
}

#[test]
fn a_credit_is_its_debit_turned() {
    let debit = preview(&bill_of(vec![end_price(
        "a",
        "mobil",
        fixed(d("9.99")),
        d("19"),
    )]))
    .unwrap();
    let credit = preview(&bill_of(vec![end_price(
        "a",
        "mobil",
        fixed(d("-9.99")),
        d("19"),
    )]))
    .unwrap();
    let (l, k) = (
        &debit.computed.sections[0].lines[0],
        &credit.computed.sections[0].lines[0],
    );
    assert_eq!((k.net, k.gross), (-l.net, l.gross.map(|g| -g)));
    assert_eq!(credit.computed.vat_groups[0].tax, d("-1.60"));
    assert_eq!(credit.computed.gross_total, d("-9.99"));
}

#[test]
fn net_and_end_prices_share_a_rate() {
    let mut net = charge(
        "n",
        "mobil",
        "n",
        period("2027-01-01", "2027-02-01"),
        fixed(d("100.00")),
        d("19"),
    );
    net.product = "anschluss".into();
    let b = preview(&bill_of(vec![
        net,
        end_price("a", "mobil", fixed(d("39.99")), d("19")),
    ]))
    .unwrap();
    let [group] = &b.computed.vat_groups[..] else {
        panic!("one group")
    };
    assert_eq!(
        (group.base, group.tax, group.gross),
        (d("133.61"), d("25.38"), Some(d("39.99")))
    );
    assert_eq!(gross(&b), d("158.99")); // 119,00 + 39,99
}

#[test]
fn a_quantity_at_an_end_price() {
    let b = preview(&bill_of(vec![end_price(
        "a",
        "mobil",
        metered(d("7"), d("0.0990")),
        d("19"),
    )]))
    .unwrap();
    assert_eq!(gross(&b), d("0.69")); // 0,693
}

#[test]
fn without_vat_the_end_price_is_the_net() {
    for vat in [
        VatTreatment::ZeroRated,
        VatTreatment::Exempt {
            exemption: konto_bill::Exemption {
                text: Some("Steuerfrei".into()),
                code: None,
            },
        },
    ] {
        let mut c = end_price("a", "mobil", fixed(d("9.99")), d("19"));
        c.vat = vat;
        let b = preview(&bill_of(vec![c])).unwrap();
        assert_eq!(
            (b.computed.net_total, b.computed.vat_total, gross(&b)),
            (d("9.99"), d("0.00"), d("9.99"))
        );
    }
}

#[test]
fn payments_come_off_the_end_price() {
    let mut r = bill_of(vec![end_price("a", "mobil", fixed(d("39.99")), d("19"))]);
    r.payments = vec![payment("p", d("39.99"))];
    assert_eq!(preview(&r).unwrap().computed.payable, d("0.00"));
}

#[test]
fn the_basis_is_part_of_the_proof() {
    let stated = end_price("a", "mobil", fixed(d("39.99")), d("19"));
    let mut net = stated.clone();
    net.tax_included = false;
    assert_ne!(stated.revision(), net.revision());

    let first = konto_bill::InvoiceNumber {
        series: "R".into(),
        sequence: 1,
    };
    let sealed = seal(&bill_of(vec![stated]), first, None).unwrap();
    assert_eq!(recompute(&sealed), Verdict::Matches);
    let mut forged = sealed.clone();
    forged.request.charges[0].tax_included = false;
    assert!(matches!(recompute(&forged), Verdict::Differs(_)));
    let mut forged = sealed.clone();
    forged.computed.sections[0].lines[0].gross = Some(d("39.98"));
    let Verdict::Differs(at) = recompute(&forged) else {
        panic!("undetected")
    };
    assert_eq!(at.element, "Zeile a, Endpreis");
    let mut forged = sealed;
    forged.computed.vat_groups[0].gross = None;
    let Verdict::Differs(at) = recompute(&forged) else {
        panic!("undetected")
    };
    assert_eq!(at.element, "USt-Gruppe S 19 %, Endpreis");
}

#[test]
fn a_correction_states_its_amount_like_its_line() {
    let original = end_price("a", "mobil", fixed(d("39.99")), d("19"));
    let correction = |id: &str, amount: &str, tax_included| {
        let mut c = end_price(id, "mobil", fixed(d(amount)), d("19"));
        c.corrects = Some(ChargeId::new("a").unwrap());
        c.tax_included = tax_included;
        c
    };
    let mut line = Line::of(&original);
    let refused = line.apply(&correction("k", "-10.00", false)).unwrap_err();
    assert_eq!(refused.kind, RefusalKind::CorrectionUnbalanced);
    assert!(refused.message.contains("Umsatzsteuer"), "{refused:?}");
    line.apply(&correction("k", "-10.00", true)).unwrap();
    // Once the line stands at nothing, it may be billed anew either way.
    line.apply(&correction("s", "-29.99", true)).unwrap();
    line.apply(&correction("neu", "33.61", false)).unwrap();
    assert!(line.apply(&correction("k2", "-1.00", true)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    // Any mix of end prices sums to what was stated, a credit is its turned bill, and the
    // group's tax strays from base times rate by at most each end price's rounding, half a
    // cent times (1 + rate), plus the rest's half cent (EN 16931 BR-CO-17 allows it).
    #[test]
    fn end_prices_sum(
        prices in prop::collection::vec((-9_999i64..20_000, any::<bool>()), 1..12),
        nets in prop::collection::vec(1i64..20_000, 0..4),
    ) {
        let mut charges: Vec<Charge> = prices.iter().enumerate().map(|(i, (cents, reduced))| {
            let rate = if *reduced { 7 } else { 19 };
            end_price(&format!("e{i:02}"), "mobil", fixed(Decimal::new(*cents, 2)), rate.into())
        }).collect();
        for (i, cents) in nets.iter().enumerate() {
            let mut c = end_price(&format!("n{i}"), "mobil", fixed(Decimal::new(*cents, 2)), d("19"));
            c.tax_included = false;
            charges.push(c);
        }
        let b = preview(&bill_of(charges.clone())).unwrap();
        let stated: Decimal = prices.iter().map(|(c, _)| Decimal::new(*c, 2)).sum();
        let net: Decimal = nets.iter().map(|c| Decimal::new(*c, 2)).sum();
        let added = (net * d("0.19")).round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
        prop_assert_eq!(gross(&b), stated + net + added);
        for g in &b.computed.vat_groups {
            let priced = prices.iter().filter(|(_, reduced)| Decimal::from(if *reduced { 7 } else { 19 }) == g.rate).count();
            let bound = d("0.005") * (Decimal::ONE + g.rate / d("100")) * Decimal::from(priced) + d("0.005");
            prop_assert!((g.base * g.rate / d("100") - g.tax).abs() <= bound);
        }

        for c in &mut charges {
            if let ChargeAmount::Fixed { amount } = &mut c.amount { *amount = -*amount; }
        }
        let turned = preview(&bill_of(charges)).unwrap();
        for (a, b) in b.computed.sections[0].lines.iter().zip(&turned.computed.sections[0].lines) {
            prop_assert_eq!(a.net, -b.net);
            prop_assert_eq!(a.gross.map(|g| -g), b.gross);
        }
        prop_assert_eq!(turned.computed.vat_total, -b.computed.vat_total);
    }
}
