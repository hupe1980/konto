//! A line and its corrections: positions, the Storno, and what a line never does.

mod common;

use common::{charge, d, fixed, metered, period};
use konto_bill::{Charge, ChargeAmount, Line, MAX_CORRECTIONS, Step};
use konto_core::{ChargeId, RefusalKind};

fn original(amount: ChargeAmount) -> Charge {
    charge(
        "oktober",
        "strom",
        "arbeit",
        period("2026-10-01", "2026-11-01"),
        amount,
        d("19"),
    )
}

fn correction(id: &str, amount: ChargeAmount) -> Charge {
    let mut c = original(amount);
    c.id = ChargeId::new(id).unwrap();
    c.corrects = Some(ChargeId::new("oktober").unwrap());
    c
}

fn kwh(quantity: &str) -> ChargeAmount {
    metered(d(quantity), d("0.312"))
}

fn step(position: u32, storno: bool) -> Step {
    Step { position, storno }
}

fn refused(line: &mut Line, c: &Charge) -> RefusalKind {
    line.apply(c).unwrap_err().kind
}

#[test]
fn readings_revised_three_times_end_in_one_storno() {
    let mut line = Line::of(&original(kwh("10")));
    let steps: Vec<Step> = [("r1", "10"), ("r2", "-10"), ("r3", "-10")]
        .into_iter()
        .map(|(id, q)| line.apply(&correction(id, kwh(q))).unwrap())
        .collect();
    assert_eq!(steps, [step(1, false), step(2, false), step(3, true)]);
    assert!(line.is_zero());
}

#[test]
fn a_line_never_crosses_zero() {
    let mut line = Line::of(&original(kwh("10")));
    assert_eq!(
        refused(&mut line, &correction("x", kwh("-12"))),
        RefusalKind::CorrectionUnbalanced
    );
    assert_eq!(
        line.apply(&correction("a", kwh("-10"))).unwrap(),
        step(1, true)
    );
    assert_eq!(
        refused(&mut line, &correction("b", kwh("-10"))),
        RefusalKind::CorrectionUnbalanced
    );
    // Brought to zero, it is billed again and cancelled again.
    assert_eq!(
        line.apply(&correction("c", kwh("5"))).unwrap(),
        step(2, false)
    );
    assert_eq!(
        line.apply(&correction("d", kwh("-5"))).unwrap(),
        step(3, true)
    );
    // Never into a credit in two steps either.
    assert_eq!(
        refused(&mut line, &correction("e", kwh("-1"))),
        RefusalKind::CorrectionUnbalanced
    );
}

#[test]
fn a_gutschrift_line_never_turns_positive() {
    let mut line = Line::of(&original(kwh("-8")));
    assert_eq!(
        refused(&mut line, &correction("x", kwh("9"))),
        RefusalKind::CorrectionUnbalanced
    );
    assert_eq!(
        line.apply(&correction("a", kwh("-2"))).unwrap(),
        step(1, false)
    );
    assert_eq!(
        line.apply(&correction("b", kwh("10"))).unwrap(),
        step(2, true)
    );
}

#[test]
fn a_new_price_needs_the_line_at_zero() {
    let mut line = Line::of(&original(kwh("10")));
    line.apply(&correction("plus", kwh("2"))).unwrap();
    for other in [metered(d("12"), d("0.318")), fixed(d("0.07"))] {
        assert_eq!(
            refused(&mut line, &correction("x", other)),
            RefusalKind::CorrectionUnbalanced
        );
    }
    let mut other_unit = correction("x", kwh("1"));
    other_unit.amount = ChargeAmount::Metered {
        quantity: d("1"),
        unit: "MWH".into(),
        unit_price: d("0.312"),
    };
    assert_eq!(
        refused(&mut line, &other_unit),
        RefusalKind::CorrectionUnbalanced
    );
    assert_eq!(
        line.apply(&correction("storno", kwh("-12"))).unwrap(),
        step(2, true)
    );
    let rated = line
        .apply(&correction("neu", metered(d("12"), d("0.318"))))
        .unwrap();
    assert_eq!(rated, step(3, false));
}

#[test]
fn a_fixed_amount_brought_to_zero_is_its_storno() {
    let mut line = Line::of(&original(fixed(d("9.90"))));
    assert_eq!(
        line.apply(&correction("a", fixed(d("-0.90")))).unwrap(),
        step(1, false)
    );
    assert_eq!(
        line.apply(&correction("b", fixed(d("-9.00")))).unwrap(),
        step(2, true)
    );
}

#[test]
fn a_correction_names_the_original_line() {
    let first = correction("a", kwh("1"));
    let mut of_correction = Line::of(&first);
    let mut second = correction("b", kwh("1"));
    second.corrects = Some(first.id.clone());
    assert_eq!(
        refused(&mut of_correction, &second),
        RefusalKind::CorrectionUnknown
    );

    let mut line = Line::of(&original(kwh("10")));
    let mut elsewhere = correction("c", kwh("1"));
    elsewhere.corrects = Some(ChargeId::new("november").unwrap());
    assert_eq!(
        refused(&mut line, &elsewhere),
        RefusalKind::CorrectionUnknown
    );
}

#[test]
fn a_line_takes_a_bounded_history() {
    let mut line = Line::of(&original(kwh("10")));
    for n in 0..MAX_CORRECTIONS {
        let q = if n.is_multiple_of(2) { "1" } else { "-1" };
        line.apply(&correction(&format!("c{n}"), kwh(q))).unwrap();
    }
    assert_eq!(
        refused(&mut line, &correction("one-more", kwh("1"))),
        RefusalKind::TooLarge
    );
}
