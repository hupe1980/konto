//! One household account (power, fibre, water) assessed, proposed, decided and planned on
//! hand-derived dates.

use konto_collect::*;
use konto_core::{ContractRef, Decimal, ProductId, RefusalKind, ReviewerId, day};
use time::Date;

fn case() -> AccountCase {
    serde_json::from_str(include_str!("fixtures/account.json")).unwrap()
}

fn on(text: &str) -> Date {
    day::parse(text).unwrap()
}

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

const POWER: &str = "mako:vertrag/V-77";
const FIBRE: &str = "telco:subscription/S-9";
const WATER: &str = "mako:vertrag/V-78";

fn contract(a: &AccountAssessment, id: &str) -> ContractAssessment {
    a.contract(&ContractRef::new(id).unwrap()).unwrap().clone()
}

fn reviewer() -> ReviewerId {
    ReviewerId::new("clerk:anna").unwrap()
}

#[test]
fn on_20_march_the_lead_still_runs() {
    let a = assess(&case(), on("2027-03-20")).unwrap();
    let power = contract(&a, POWER);
    assert_eq!(power.arrears, d("172.41"));
    assert_eq!(
        power.threshold,
        Threshold {
            amount: d("160.00"),
            basis: ThresholdBasis::Instalment
        }
    );
    assert_eq!(power.excluded.len(), 1);
    assert_eq!(power.excluded[0].state, ClaimState::Disputed);
    assert_eq!(
        (power.next, power.available, power.earliest),
        (Step::Proposal, false, Some(on("2027-03-29")))
    );
    assert_eq!(
        power.blockers,
        [Blocker::LeadRunning {
            until: on("2027-03-29")
        }]
    );
    assert_eq!(power.blocks[0].id, "sozialhilfe");
    assert_eq!(
        power.summary_de,
        "Strom: Rückstand 172,41 € (39,99 € ausgenommen), Schwelle 160,00 €. Nächster Schritt: Vorschlag zur Sperrung (Entscheidung durch eine Person), frühestens am 29.03.2027. Die Frist nach der Androhung läuft bis 29.03.2027."
    );

    let fibre = contract(&a, FIBRE);
    assert_eq!(fibre.next, Step::None);
    assert_eq!(
        fibre.blockers,
        [Blocker::BelowThreshold { missing: d("5.00") }]
    );
    assert!(
        fibre
            .summary_de
            .contains("5,00 € unter der Mindestschwelle"),
        "{}",
        fibre.summary_de
    );

    let water = contract(&a, WATER);
    assert_eq!(water.arrears, d("18.40"));
    assert_eq!(water.not_yet_due, d("20.00"));
    assert_eq!((water.next, water.available), (Step::Reminder, true));
    assert_eq!(a.total_arrears, d("285.81"));
    assert!(propose(&a, &ContractRef::new(POWER).unwrap()).is_err());
}

#[test]
fn on_29_march_a_person_decides() {
    let case = case();
    let a = assess(&case, on("2027-03-29")).unwrap();
    let proposal = propose(&a, &ContractRef::new(POWER).unwrap()).unwrap();
    assert_eq!(proposal.earliest, on("2027-03-29"));

    let site = || ProductId::new("malo-1").unwrap();
    let empty = Decision::Approve {
        reviewer: reviewer(),
        reason: "  ".into(),
        products: vec![site()],
    };
    assert_eq!(
        decide(&case, &proposal, empty, on("2027-03-29"), &[site()])
            .unwrap_err()
            .kind,
        RefusalKind::ReasonMissing
    );

    let reason = "Kein Kontakt, kein Härtefall bekannt, Ratenplan abgelehnt.";
    for (products, kind) in [
        (vec![], RefusalKind::ProductsRequired),
        (
            vec![ProductId::new("other").unwrap()],
            RefusalKind::ProductNotEligible,
        ),
        (vec![site(), site()], RefusalKind::ProductNotEligible),
    ] {
        let approve = Decision::Approve {
            reviewer: reviewer(),
            reason: reason.into(),
            products,
        };
        assert_eq!(
            decide(&case, &proposal, approve, on("2027-03-29"), &[site()])
                .unwrap_err()
                .kind,
            kind
        );
    }
    let approve = Decision::Approve {
        reviewer: reviewer(),
        reason: reason.into(),
        products: vec![site()],
    };
    let Outcome::Approved { order } =
        decide(&case, &proposal, approve, on("2027-03-29"), &[site()]).unwrap()
    else {
        panic!("approved")
    };
    assert_eq!(order.products(), [site()]);
    // 8 working days from Monday 29.03.2027, skipping Good Friday, Easter Sunday and Monday.
    assert_eq!(order.earliest(), on("2027-04-09"));
    let json = serde_json::to_string(&order).unwrap();
    assert!(json.contains(r#""kind":"suspend""#) && json.contains("2027-04-09"));
    assert!(
        !json.contains("Härtefall") && !json.contains("p1"),
        "the order carries no reason and no claim: {json}"
    );

    let decline = Decision::Decline {
        reviewer: reviewer(),
        reason: Some("Kunde hat angerufen.".into()),
    };
    assert!(matches!(
        decide(&case, &proposal, decline, on("2027-03-30"), &[]).unwrap(),
        Outcome::Declined(_)
    ));
}

#[test]
fn a_changed_fact_makes_the_proposal_stale() {
    let mut case = case();
    let proposal = propose(
        &assess(&case, on("2027-03-29")).unwrap(),
        &ContractRef::new(POWER).unwrap(),
    )
    .unwrap();
    case.claims[0].state = ClaimState::Disputed;
    let site = ProductId::new("malo-1").unwrap();
    let approve = Decision::Approve {
        reviewer: reviewer(),
        reason: "Freigabe.".into(),
        products: vec![site.clone()],
    };
    assert_eq!(
        decide(&case, &proposal, approve, on("2027-03-30"), &[site])
            .unwrap_err()
            .kind,
        RefusalKind::StaleEvidence
    );
}

#[test]
fn plans_pauses_public_law_and_no_suspension_stop_the_civil_steps() {
    let mut paused = case();
    paused.claims.push(serde_json::from_str(r#"{ "id": "p3", "account": "VK-1000123", "creditor": "stadtwerke-musterstadt", "contract": "mako:vertrag/V-77", "amount": "10.00", "due": "2027-01-01", "state": "paused" }"#).unwrap());
    let power = contract(&assess(&paused, on("2027-03-29")).unwrap(), POWER);
    assert_eq!(power.blockers, [Blocker::PlanOrPause]);

    let mut public = case();
    public.contracts[2].terms.claim_nature = ClaimNature::Public;
    public.contracts[2].letters.reminder = Some(on("2027-03-01"));
    let water = contract(&assess(&public, on("2027-03-29")).unwrap(), WATER);
    assert_eq!(
        (water.next, water.blockers.clone()),
        (Step::None, vec![Blocker::PublicLaw])
    );

    let mut never = case();
    never.contracts[0].terms.suspension = false;
    assert_eq!(
        contract(&assess(&never, on("2027-03-29")).unwrap(), POWER).blockers,
        [Blocker::NoSuspension]
    );

    let mut floor = case();
    floor.contracts[0].monthly_instalment = None;
    assert_eq!(
        contract(&assess(&floor, on("2027-03-29")).unwrap(), POWER)
            .threshold
            .basis,
        ThresholdBasis::Floor
    );
}

#[test]
fn refusals() {
    assert_eq!(
        assess(&case(), on("2027-02-25")).unwrap_err().kind,
        RefusalKind::DateBeforeLetter
    );
    let mut empty_norm = case();
    empty_norm.contracts[1].terms.legal_basis = vec![" ".into()];
    assert_eq!(
        assess(&empty_norm, on("2027-03-20")).unwrap_err().kind,
        RefusalKind::UnknownTerms
    );
    let unknown = include_str!("fixtures/account.json").replacen(
        r#""state": "open""#,
        r#""state": "forgiven""#,
        1,
    );
    assert!(serde_json::from_str::<AccountCase>(&unknown).is_err());
    let mut foreign = case();
    foreign.claims[2].creditor = konto_core::CreditorId::new("andere-gmbh").unwrap();
    assert_eq!(
        assess(&foreign, on("2027-03-20")).unwrap_err().kind,
        RefusalKind::ForeignInput
    );
}

#[test]
fn limits_are_per_account() {
    let mut big = case();
    let template = big.claims[3].clone();
    big.claims = (0..MAX_CLAIMS)
        .map(|i| {
            let mut c = template.clone();
            c.id = konto_core::ClaimId::new(format!("w{i}")).unwrap();
            c
        })
        .collect();
    assert!(assess(&big, on("2027-03-20")).is_ok());
    big.claims.push({
        let mut c = template;
        c.id = konto_core::ClaimId::new("one-more").unwrap();
        c
    });
    assert_eq!(
        assess(&big, on("2027-03-20")).unwrap_err().kind,
        RefusalKind::TooLarge
    );
}

#[test]
fn zahlung_aufteilen() {
    let case = case();
    let mut terms = case.contracts[0].terms.clone();
    let envelope = Envelope { max_months: 24 };
    let first = on("2027-04-15");
    terms.plan = Some(PlanTerms {
        ranges: vec![PlanRange {
            above: None,
            min_months: 2,
            max_months: 6,
        }],
        interest_free: true,
    });
    let p = plan(&terms, &envelope, d("212.40"), 3, first).unwrap();
    assert_eq!(
        p.instalments.iter().map(|i| i.amount).collect::<Vec<_>>(),
        [d("70.80"); 3]
    );
    assert_eq!(p.instalments[2].due, on("2027-06-15"));
    assert_eq!(
        p.summary_de,
        "3 Raten zu je 70,80 €, monatlich ab 15.04.2027, zinsfrei. Zusammen 212,40 €."
    );
    let uneven = plan(&terms, &envelope, d("100.00"), 3, first).unwrap();
    assert_eq!(
        uneven
            .instalments
            .iter()
            .map(|i| i.amount)
            .collect::<Vec<_>>(),
        [d("33.34"), d("33.33"), d("33.33")]
    );
    assert!(
        uneven
            .summary_de
            .starts_with("3 Raten: 1 × 33,34 € und 2 × 33,33 €"),
        "{}",
        uneven.summary_de
    );

    let household = &case.contracts[0].terms;
    assert_eq!(
        plan(household, &envelope, d("350"), 6, first)
            .unwrap_err()
            .kind,
        RefusalKind::PlanOutOfRange
    );
    assert!(plan(household, &envelope, d("350"), 12, first).is_ok());
    let refusal = plan(&terms, &Envelope { max_months: 6 }, d("212.40"), 8, first).unwrap_err();
    assert_eq!(
        refusal.message,
        "Für 212,40 € sind 2 bis 6 Monatsraten möglich, nicht 8."
    );
}
