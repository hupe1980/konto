//! Properties: no proposal unless every condition holds; plans sum exactly; speed.

use konto_collect::*;
use konto_core::{AccountId, ClaimId, ContractRef, CreditorId, Decimal, ReviewerId, SiteId, day};
use proptest::prelude::*;
use time::Date;

fn date(offset: i32) -> Date {
    Date::from_julian_day(day::parse("2027-01-01").unwrap().to_julian_day() + offset).unwrap()
}

fn terms(
    contract: &str,
    floor: i64,
    lead: u32,
    unit: LeadUnit,
    suspension: bool,
    public: bool,
) -> CollectionTerms {
    CollectionTerms {
        contract: ContractRef::new(contract).unwrap(),
        producer: "p".into(),
        title: "Vertrag".into(),
        claim_nature: if public {
            ClaimNature::Public
        } else {
            ClaimNature::Civil
        },
        minimum: MinimumArrears {
            at_least: Decimal::new(floor, 0),
            instalment_multiple: Some(Decimal::TWO),
            annual_fraction: None,
        },
        excluded: vec![ClaimState::Disputed, ClaimState::InPlan, ClaimState::Paused],
        threat_lead: Lead { days: lead, unit },
        announcement_lead: Some(Lead {
            days: 8,
            unit: LeadUnit::WorkingDays,
        }),
        suspension,
        plan: None,
        blocks: LetterBlocks::default(),
        legal_basis: vec![],
    }
}

prop_compose! {
    fn scenario()(
        claims in prop::collection::vec((-5_000i64..40_000, 0i32..120, 0u8..5), 0..8),
        floor in 0i64..300,
        instalment in prop::option::of(0i64..20_000),
        lead in 0u32..40,
        unit in prop_oneof![Just(LeadUnit::CalendarDays), Just(LeadUnit::WorkingDays), Just(LeadUnit::BusinessDays)],
        suspension in prop::bool::ANY,
        public in prop::bool::weighted(0.1),
        reminder in prop::option::of(0i32..60),
        threat in prop::option::of(0i32..90),
        today in 90i32..150,
    ) -> (AccountCase, Date) {
        let states = [ClaimState::Open, ClaimState::Disputed, ClaimState::InPlan, ClaimState::InDisputeProcedure, ClaimState::Paused];
        let account = AccountId::new("A").unwrap();
        let creditor = CreditorId::new("C").unwrap();
        let contract = ContractRef::new("k").unwrap();
        let claims = claims.into_iter().enumerate().map(|(i, (amount, due, state))| Claim {
            id: ClaimId::new(format!("c{i}")).unwrap(),
            account: account.clone(),
            creditor: creditor.clone(),
            contract: contract.clone(),
            amount: Decimal::new(amount, 2),
            due: date(due),
            state: states[usize::from(state)],
            returned: None,
        }).collect();
        let case = AccountCase {
            account,
            creditor,
            contracts: vec![ContractCase {
                terms: terms("k", floor, lead, unit, suspension, public),
                letters: Letters { reminder: reminder.map(date), threat: threat.map(date) },
                monthly_instalment: instalment.map(|i| Decimal::new(i, 2)),
                expected_annual: None,
            }],
            claims,
            holidays: vec![date(95), date(96), date(130)],
        };
        (case, date(today))
    }
}

/// The rule, written again from the spec without the crate's helpers.
fn oracle(case: &AccountCase, today: Date) -> bool {
    let k = &case.contracts[0];
    let counted: Decimal = case
        .claims
        .iter()
        .filter(|c| c.due <= today && !k.terms.excluded.contains(&c.state))
        .map(|c| c.amount)
        .sum::<Decimal>()
        .max(Decimal::ZERO);
    let derived = k
        .monthly_instalment
        .map_or(Decimal::ZERO, |i| (Decimal::TWO * i).round_dp(2));
    let threshold = k.terms.minimum.at_least.max(derived);
    let covered = case
        .claims
        .iter()
        .any(|c| matches!(c.state, ClaimState::InPlan | ClaimState::Paused));
    let Some(threat) = k.letters.threat else {
        return false;
    };
    let lead_end = add_lead(threat, &k.terms.threat_lead, &case.holidays).unwrap();
    !counted.is_zero()
        && counted >= threshold
        && k.letters.reminder.is_some()
        && k.terms.claim_nature == ClaimNature::Civil
        && k.terms.suspension
        && !covered
        && today >= lead_end
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn a_proposal_exists_exactly_when_every_condition_holds((case, today) in scenario()) {
        let Ok(a) = assess(&case, today) else { return Ok(()) };
        let proposal = propose(&a, &ContractRef::new("k").unwrap());
        prop_assert_eq!(proposal.is_ok(), oracle(&case, today));
        if let Ok(p) = proposal {
            let declined = decide(&case, &p, Decision::Decline { reviewer: ReviewerId::new("r").unwrap(), reason: None }, today, &[]).unwrap();
            prop_assert!(matches!(declined, Outcome::Declined(_)));
            let Outcome::Approved { order } = decide(&case, &p, Decision::Approve { reviewer: ReviewerId::new("r").unwrap(), reason: "ok".into(), sites: vec![SiteId::new("s").unwrap()] }, today, &[SiteId::new("s").unwrap()]).unwrap() else {
                return Err(TestCaseError::fail("approval yields an order"));
            };
            prop_assert!(order.earliest() >= p.earliest && order.earliest() > today);
        }
    }

    #[test]
    fn plans_sum_exactly(cents in 1i64..5_000_000, months in 1u32..=24) {
        let mut t = terms("k", 0, 14, LeadUnit::CalendarDays, true, false);
        t.plan = Some(PlanTerms { ranges: vec![PlanRange { above: None, min_months: 1, max_months: 24 }], interest_free: true });
        let arrears = Decimal::new(cents, 2);
        let p = plan(&t, &Envelope { max_months: 24 }, arrears, months, date(0)).unwrap();
        prop_assert_eq!(p.instalments.iter().map(|i| i.amount).sum::<Decimal>(), arrears);
        let max = p.instalments.iter().map(|i| i.amount).max().unwrap();
        let min = p.instalments.iter().map(|i| i.amount).min().unwrap();
        prop_assert!(max - min <= Decimal::new(1, 2));
        prop_assert!(p.instalments.windows(2).all(|w| w[0].amount >= w[1].amount && w[0].due < w[1].due));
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
fn a_thousand_claims_across_ten_contracts_are_instant() {
    let account = AccountId::new("A").unwrap();
    let creditor = CreditorId::new("C").unwrap();
    let contracts: Vec<_> = (0..10)
        .map(|k| ContractCase {
            terms: terms(
                &format!("k{k}"),
                100,
                28,
                LeadUnit::WorkingDays,
                true,
                false,
            ),
            letters: Letters {
                reminder: Some(date(10)),
                threat: Some(date(20)),
            },
            monthly_instalment: Some(Decimal::new(8_000, 2)),
            expected_annual: None,
        })
        .collect();
    let claims = (0..1_000)
        .map(|i| Claim {
            id: ClaimId::new(format!("c{i}")).unwrap(),
            account: account.clone(),
            creditor: creditor.clone(),
            contract: ContractRef::new(format!("k{}", i % 10)).unwrap(),
            amount: Decimal::new(1_234, 2),
            due: date(i % 60),
            state: ClaimState::Open,
            returned: None,
        })
        .collect();
    let case = AccountCase {
        account,
        creditor,
        contracts,
        claims,
        holidays: vec![],
    };
    let start = std::time::Instant::now();
    let a = assess(&case, date(100)).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(a.contracts.len(), 10);
    assert!(elapsed.as_millis() < 50, "{elapsed:?}");
}
