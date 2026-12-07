//! The umbrella's `collection-terms@1` example becomes konto's terms; what konto does not
//! evaluate is refused with the contract named.

use konto_collect::{ClaimState, LeadUnit};
use konto_core::RefusalKind;
use kontod::profiles::terms::TermsDocument;
use rust_decimal::Decimal;

const EXAMPLE: &str = include_str!("fixtures/collection-terms@1.example.json");

fn doc(text: &str) -> TermsDocument {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_example_maps_to_konto_terms() {
    let terms = doc(EXAMPLE).to_terms().unwrap();
    assert_eq!(terms.minimum.at_least, Decimal::ONE_HUNDRED);
    assert_eq!(terms.minimum.instalment_multiple, Some(Decimal::TWO));
    assert_eq!(
        terms.excluded,
        [
            ClaimState::Disputed,
            ClaimState::InPlan,
            ClaimState::InDisputeProcedure,
            ClaimState::Paused
        ]
    );
    assert_eq!(
        terms.announcement_lead.map(|l| (l.days, l.unit)),
        Some((8, LeadUnit::WorkingDays))
    );
    let plan = terms.plan.as_ref().unwrap();
    assert_eq!(plan.ranges[1].above, Some(Decimal::new(300, 0)));
    assert_eq!(
        terms.legal_basis,
        ["§ 19 Abs. 2 StromGVV", "§ 41f EnWG", "§ 41g EnWG"]
    );
}

#[test]
fn what_konto_does_not_evaluate_is_refused() {
    let state = EXAMPLE.replace(r#""paused"]"#, r#""paused", "forgiven"]"#);
    assert_eq!(
        doc(&state).to_terms().unwrap_err().kind,
        RefusalKind::UnknownTerms
    );
    let franc = EXAMPLE.replacen(r#""currency": "EUR""#, r#""currency": "CHF""#, 1);
    assert_eq!(
        doc(&franc).to_terms().unwrap_err().kind,
        RefusalKind::UnknownTerms
    );
    let profile = EXAMPLE.replace("collection-terms@1", "collection-terms@2");
    assert_eq!(
        doc(&profile).to_terms().unwrap_err().kind,
        RefusalKind::UnknownTerms
    );
    let not_due = EXAMPLE.replace(
        r#""paused"]"#,
        r#""paused", "not_yet_due", "advance_payment"]"#,
    );
    assert!(doc(&not_due).to_terms().is_ok(), "konto never counts them");
}
