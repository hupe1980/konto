//! Sealing behind review-then-confirm.

mod common;

use common::*;
use konto_bill::{confirm_seal, review_seal};
use konto_core::{Confirmation, RefusalKind, ReviewId, ReviewKey};

fn key() -> ReviewKey {
    ReviewKey::from_bytes([42; 32])
}

#[test]
fn unchanged_is_sealed() {
    let r = household();
    let (review, reviewed) = review_seal(
        &key(),
        ReviewId::new("rv-1").unwrap(),
        "clerk:anna",
        &r,
        number(),
        Some(&previous()),
    )
    .unwrap();
    let bill = confirm_seal(
        &key(),
        &review,
        "clerk:anna",
        &r,
        number(),
        Some(&previous()),
        false,
    )
    .unwrap();
    assert_eq!(bill, reviewed);
    assert_eq!(review.result, bill.digest);
}

#[test]
fn a_changed_charge_makes_it_stale() {
    let r = household();
    let (review, _) = review_seal(
        &key(),
        ReviewId::new("rv-2").unwrap(),
        "clerk:anna",
        &r,
        number(),
        Some(&previous()),
    )
    .unwrap();
    let mut changed = r.clone();
    changed.charges[3].amount = fixed(d("44.99"));
    assert_eq!(
        confirm_seal(
            &key(),
            &review,
            "clerk:anna",
            &changed,
            number(),
            Some(&previous()),
            false
        ),
        Err(Confirmation::Stale)
    );
    let mut paid = r.clone();
    paid.payments.pop();
    assert_eq!(
        confirm_seal(
            &key(),
            &review,
            "clerk:anna",
            &paid,
            number(),
            Some(&previous()),
            false
        ),
        Err(Confirmation::Stale)
    );
}

#[test]
fn altered_foreign_used_or_other_request_is_refused() {
    let r = household();
    let (review, _) = review_seal(
        &key(),
        ReviewId::new("rv-3").unwrap(),
        "clerk:anna",
        &r,
        number(),
        Some(&previous()),
    )
    .unwrap();
    let refused = |k| Err(Confirmation::Refused(k));
    assert_eq!(
        confirm_seal(
            &ReviewKey::from_bytes([1; 32]),
            &review,
            "clerk:anna",
            &r,
            number(),
            Some(&previous()),
            false
        ),
        refused(RefusalKind::ReviewNotIssuedHere)
    );
    let mut forged = review.clone();
    forged.result = konto_core::Digest::of(b"another bill");
    assert_eq!(
        confirm_seal(
            &key(),
            &forged,
            "clerk:anna",
            &r,
            number(),
            Some(&previous()),
            false
        ),
        refused(RefusalKind::ReviewNotIssuedHere)
    );
    assert_eq!(
        confirm_seal(
            &key(),
            &review,
            "clerk:anna",
            &r,
            number(),
            Some(&previous()),
            true
        ),
        refused(RefusalKind::ReviewAlreadyUsed)
    );
    assert_eq!(
        confirm_seal(
            &key(),
            &review,
            "clerk:bob",
            &r,
            number(),
            Some(&previous()),
            false
        ),
        refused(RefusalKind::ReviewForOtherRequest)
    );
    let mut later = r.clone();
    later.due_date = later.due_date.next_day().unwrap();
    assert_eq!(
        confirm_seal(
            &key(),
            &review,
            "clerk:anna",
            &later,
            number(),
            Some(&previous()),
            false
        ),
        refused(RefusalKind::ReviewForOtherRequest)
    );
}

#[test]
fn a_review_survives_json() {
    let r = household();
    let (review, _) = review_seal(
        &key(),
        ReviewId::new("rv-4").unwrap(),
        "clerk:anna",
        &r,
        number(),
        Some(&previous()),
    )
    .unwrap();
    let back: konto_core::Review =
        serde_json::from_str(&serde_json::to_string(&review).unwrap()).unwrap();
    assert!(
        confirm_seal(
            &key(),
            &back,
            "clerk:anna",
            &r,
            number(),
            Some(&previous()),
            false
        )
        .is_ok()
    );
}
