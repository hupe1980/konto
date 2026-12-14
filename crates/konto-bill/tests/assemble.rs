//! Assembling a bill request from held charges, sections and open payments.

mod common;

use common::*;
use konto_bill::{InvoiceNumber, Scope, assemble, preview, seal};
use konto_core::RefusalKind;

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
        r.period,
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
        feb,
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
        next.charges.iter().all(konto_bill::Charge::is_correction) && !next.charges.is_empty(),
        "February takes the late correction, not January's charges"
    );
}

#[test]
fn nothing_in_the_period_or_a_missing_section_is_refused() {
    let r = household();
    let feb = period("2027-02-01", "2027-03-01");
    let regular: Vec<_> = r
        .charges
        .iter()
        .filter(|c| !c.is_correction())
        .cloned()
        .collect();
    let empty = assemble(
        &r.account,
        &r.creditor,
        feb,
        r.issue_date,
        r.due_date,
        (&r.seller, &r.buyer),
        &regular,
        &r.sections,
        &[],
        (Scope::Taxed, &[]),
    )
    .unwrap_err();
    assert_eq!(empty.kind, RefusalKind::EmptySection);
    assert!(empty.message.contains("keine Positionen"));
    let mut charges = r.charges.clone();
    charges.retain(|c| !c.is_correction());
    let missing = assemble(
        &r.account,
        &r.creditor,
        r.period,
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
        r.period,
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
