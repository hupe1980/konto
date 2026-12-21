//! Assembling a bill request from held charges, sections and open payments.

mod common;

use common::*;
use konto_bill::{Charge, InvoiceNumber, Place, Scope, assemble, preview, seal};
use konto_core::{Period, RefusalKind};

#[test]
fn the_household_assembles_to_the_household_bill() {
    let r = household();
    let mut later = r.charges[0].clone();
    later.id = konto_core::ChargeId::new("strom-2027-02-arbeit").unwrap();
    later.period = period("2027-02-01", "2027-03-01");
    let mut charges = r.charges.clone();
    charges.push(later);
    charges.retain(|c| !c.is_correction()); // corrections arrive with their own period, see below
    let mut correction = r
        .charges
        .iter()
        .find(|c| c.is_correction())
        .unwrap()
        .clone();
    correction.corrects = None;
    correction.position = None;
    correction.period = period("2027-01-01", "2027-02-01");
    charges.push(correction);
    let assembled = assemble(
        &r.account,
        &r.creditor,
        (r.period, None),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &charges,
        &r.sections,
        &r.payments,
        (Scope::Taxed, &[]),
    )
    .unwrap();
    assert_eq!(assembled.charges.len(), 5, "the February charge waits");
    assert!(
        assembled
            .charges
            .iter()
            .all(|c| r.period.contains(&c.period))
    );
    assert_eq!(preview(&assembled).unwrap().computed.payable, d("27.71"));
    assert!(
        seal(
            &assembled,
            InvoiceNumber {
                series: "R".into(),
                sequence: 1
            },
            None
        )
        .is_ok()
    );
}

#[test]
fn a_correction_of_an_earlier_period_goes_on_the_next_bill() {
    let r = household();
    let feb = period("2027-02-01", "2027-03-01");
    let next = assemble(
        &r.account,
        &r.creditor,
        (feb, None),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &r.charges,
        &r.sections,
        &[],
        (Scope::Taxed, &[]),
    )
    .unwrap();
    assert!(
        next.charges.iter().any(konto_bill::Charge::is_correction),
        "February takes the late correction"
    );
}

#[test]
fn nothing_in_the_period_or_a_missing_section_is_refused() {
    let r = household();
    let december = period("2026-12-01", "2027-01-01");
    let regular: Vec<_> = r
        .charges
        .iter()
        .filter(|c| !c.is_correction())
        .cloned()
        .collect();
    let empty = assemble(
        &r.account,
        &r.creditor,
        (december, None),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &regular,
        &r.sections,
        &[],
        (Scope::Taxed, &[]),
    )
    .unwrap_err();
    assert_eq!(empty.kind, RefusalKind::NothingToBill);
    assert!(empty.message.contains("keine Positionen"));
    let mut charges = r.charges.clone();
    charges.retain(|c| !c.is_correction());
    let missing = assemble(
        &r.account,
        &r.creditor,
        (r.period, None),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &charges,
        &r.sections[..1],
        &[],
        (Scope::Taxed, &[]),
    )
    .unwrap_err();
    assert_eq!(
        (missing.kind, missing.subject.as_deref()),
        (RefusalKind::UnknownSection, Some("glasfaser"))
    );
}

#[test]
fn only_payments_before_the_end_count() {
    let r = household();
    let mut charges = r.charges.clone();
    charges.retain(|c| !c.is_correction());
    let mut late = r.payments[0].clone();
    late.id = konto_core::PaymentId::new("late").unwrap();
    late.date = r.period.end();
    let mut payments = r.payments.clone();
    payments.push(late);
    let assembled = assemble(
        &r.account,
        &r.creditor,
        (r.period, None),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &charges,
        &r.sections,
        &payments,
        (Scope::Taxed, &[]),
    )
    .unwrap();
    assert_eq!(assembled.payments.len(), 2);
}

fn assembled(
    charges: &[Charge],
    bill: Period,
    end: Option<&str>,
) -> Result<konto_bill::BillRequest, konto_core::Refusal> {
    let r = household();
    assemble(
        &r.account,
        &r.creditor,
        (bill, end.map(|e| konto_core::day::parse(e).unwrap())),
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        charges,
        &r.sections,
        &[],
        (Scope::Taxed, &[]),
    )
}

/// The household's first charge three times: before, across and after February.
fn around_february() -> [Charge; 3] {
    let charge = |id: &str, start: &str, end: &str| {
        let mut c = household().charges[0].clone();
        c.id = konto_core::ChargeId::new(id).unwrap();
        c.period = period(start, end);
        c
    };
    [
        charge("late", "2027-01-01", "2027-02-01"),
        charge("across", "2027-02-15", "2027-03-15"),
        charge("next", "2027-03-01", "2027-04-01"),
    ]
}

fn taken(request: &konto_bill::BillRequest) -> Vec<&str> {
    request.charges.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn a_late_charge_goes_on_the_next_bill_and_later_ones_when_asked() {
    let february = period("2027-02-01", "2027-03-01");
    let charges = around_february();
    let plain = assembled(&charges, february, None).unwrap();
    assert_eq!(taken(&plain), ["late"], "the rest is not rendered yet");
    let mid = assembled(&charges, february, Some("2027-03-15")).unwrap();
    assert_eq!(taken(&mid), ["across", "late"]);
    let all = assembled(&charges, february, Some("2027-04-01")).unwrap();
    assert_eq!(taken(&all), ["across", "late", "next"]);
    let places: Vec<Place> = all.charges.iter().map(|c| c.placed(february)).collect();
    assert_eq!(places, [Place::Later, Place::Earlier, Place::Later]);
    let earlier = assembled(&charges, february, Some("2027-02-28")).unwrap_err();
    assert_eq!(earlier.kind, RefusalKind::InvalidPeriod);
}

#[test]
fn the_digest_says_how_far_a_bill_reaches_and_only_then() {
    let february = period("2027-02-01", "2027-03-01");
    let late = &around_february()[..1];
    let plain = assembled(late, february, None).unwrap();
    let same = assembled(late, february, Some("2027-03-01")).unwrap();
    assert_eq!(plain, same, "one bill has one form");
    assert!(
        !serde_json::to_string(&plain)
            .unwrap()
            .contains("charges_end")
    );
    let further = assembled(late, february, Some("2027-04-01")).unwrap();
    assert_ne!(
        preview(&plain).unwrap().digest,
        preview(&further).unwrap().digest
    );
    let mut wrong = plain;
    wrong.charges_end = Some(wrong.period.end());
    assert_eq!(
        preview(&wrong).unwrap_err().kind,
        RefusalKind::InvalidPeriod
    );
}

#[test]
fn a_charges_net_is_its_line_net() {
    let r = household();
    let bill = preview(&r).unwrap();
    for line in bill.computed.sections.iter().flat_map(|s| &s.lines) {
        let charge = r.charges.iter().find(|c| c.id == line.charge).unwrap();
        assert_eq!(charge.net().unwrap(), line.net, "{}", charge.id);
    }
}
