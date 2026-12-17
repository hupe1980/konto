//! What may happen next on each contract, from when, and why not yet.

use std::fmt::Write as _;

use konto_core::{
    AccountId, Canon, ClaimId, ContractRef, CreditorId, Digest, Refusal, RefusalKind, TextBlock,
    day, format_date_de, format_eur,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::calendar::add_lead;
use crate::claim::{AccountCase, Claim, ClaimState, ContractCase};
use crate::terms::ClaimNature;

/// The next dunning step of a contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Nothing to do.
    None,
    /// A reminder (Mahnung).
    Reminder,
    /// A threat of suspension (Androhung), with the producer's blocks.
    Threat,
    /// A proposal to suspend, for a person to decide.
    Proposal,
}

impl Step {
    /// The German label.
    #[must_use]
    pub const fn label_de(self) -> &'static str {
        match self {
            Self::None => "kein Schritt",
            Self::Reminder => "Mahnung",
            Self::Threat => "Androhung",
            Self::Proposal => "Vorschlag zur Sperrung (Entscheidung durch eine Person)",
        }
    }
}

/// Which rule set the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdBasis {
    /// The absolute floor.
    Floor,
    /// A multiple of the monthly instalment.
    Instalment,
    /// A fraction of the expected annual amount.
    Annual,
}

/// The minimum arrears before a threat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Threshold {
    /// The amount, to the cent.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// Which rule set it.
    pub basis: ThresholdBasis,
}

/// A claim that does not count, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    /// The claim.
    pub claim: ClaimId,
    /// Its state, excluded by the terms.
    pub state: ClaimState,
    /// Its amount.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// Why the next step is not (yet) possible.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Blocker {
    /// Nothing is due.
    NothingDue,
    /// The arrears are below the threshold.
    BelowThreshold {
        /// How much is missing.
        #[serde(with = "rust_decimal::serde::str")]
        missing: Decimal,
    },
    /// A payment plan or a pause covers claims of this contract.
    PlanOrPause,
    /// The terms foresee no suspension.
    NoSuspension,
    /// A public-law fee follows its own track.
    PublicLaw,
    /// The threat lead runs until a date.
    LeadRunning {
        /// The first day a proposal is possible.
        #[serde(with = "day")]
        until: Date,
    },
}

impl Blocker {
    /// The German sentence for clerk and customer.
    #[must_use]
    pub fn text_de(&self) -> String {
        match self {
            Self::NothingDue => "Es ist nichts fällig.".to_owned(),
            Self::BelowThreshold { missing } => format!(
                "Der Rückstand liegt {} unter der Mindestschwelle.",
                format_eur(*missing)
            ),
            Self::PlanOrPause => {
                "Eine Ratenzahlung oder ein Mahnstopp läuft; weitere Schritte ruhen.".to_owned()
            }
            Self::NoSuspension => "Für diesen Vertrag ist keine Sperrung vorgesehen.".to_owned(),
            Self::PublicLaw => {
                "Öffentlich-rechtliche Gebühren werden im Verwaltungsverfahren beigetrieben, nicht angedroht.".to_owned()
            }
            Self::LeadRunning { until } => format!(
                "Die Frist nach der Androhung läuft bis {}.",
                format_date_de(*until)
            ),
        }
    }
}

/// One contract's assessment on one date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractAssessment {
    /// The contract.
    pub contract: ContractRef,
    /// Its German name.
    pub title: String,
    /// Civil or public law.
    pub nature: ClaimNature,
    /// Counted arrears, never below zero.
    #[serde(with = "rust_decimal::serde::str")]
    pub arrears: Decimal,
    /// Claims that count.
    pub counted: Vec<ClaimId>,
    /// Claims excluded by the terms.
    pub excluded: Vec<Excluded>,
    /// Open amounts not yet due.
    #[serde(with = "rust_decimal::serde::str")]
    pub not_yet_due: Decimal,
    /// The threshold.
    pub threshold: Threshold,
    /// The next step.
    pub next: Step,
    /// Whether it is possible on the assessment date.
    pub available: bool,
    /// The first day it is possible.
    #[serde(
        default,
        with = "konto_core::day_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub earliest: Option<Date>,
    /// What blocks the step after the current one.
    pub blockers: Vec<Blocker>,
    /// The producer's blocks the next letter must carry.
    pub blocks: Vec<TextBlock>,
    /// The date of the threat the proposal relies on.
    #[serde(
        default,
        with = "konto_core::day_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub threat_on: Option<Date>,
    /// The returned direct debits that reopened its claims, so a letter can name them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub returns: Vec<crate::claim::ReturnedDebit>,
    /// Digest over terms, letters, amounts and the counted and excluded claims.
    pub evidence: Digest,
    /// One German sentence.
    pub summary_de: String,
}

/// An account's assessment: one entry per contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountAssessment {
    /// The contract account.
    pub account: AccountId,
    /// The creditor.
    pub creditor: CreditorId,
    /// The assessment date.
    #[serde(with = "day")]
    pub on: Date,
    /// Per contract, in the order supplied.
    pub contracts: Vec<ContractAssessment>,
    /// Sum of all contracts' arrears.
    #[serde(with = "rust_decimal::serde::str")]
    pub total_arrears: Decimal,
}

impl AccountAssessment {
    /// The assessment of one contract.
    #[must_use]
    pub fn contract(&self, contract: &ContractRef) -> Option<&ContractAssessment> {
        self.contracts.iter().find(|c| &c.contract == contract)
    }
}

fn add(a: Decimal, b: Decimal) -> Result<Decimal, Refusal> {
    a.checked_add(b).ok_or_else(Refusal::overflow)
}

/// To the cent, as the bill rounds.
fn cents(value: Decimal) -> Result<Decimal, Refusal> {
    billing::AmountScale::EN16931
        .round(value)
        .map_err(|_| Refusal::overflow())
}

fn threshold(case: &ContractCase) -> Result<Threshold, Refusal> {
    let m = &case.terms.minimum;
    let derived = match (
        m.instalment_multiple,
        case.monthly_instalment,
        m.annual_fraction,
        case.expected_annual,
    ) {
        (Some(k), Some(instalment), _, _) => {
            Some((k.checked_mul(instalment), ThresholdBasis::Instalment))
        }
        (_, None, Some(f), Some(annual)) => Some((f.checked_mul(annual), ThresholdBasis::Annual)),
        _ => None,
    };
    let floor = Threshold {
        amount: m.at_least,
        basis: ThresholdBasis::Floor,
    };
    Ok(match derived {
        Some((value, basis)) => {
            let amount = cents(value.ok_or_else(Refusal::overflow)?)?;
            if amount > floor.amount {
                Threshold { amount, basis }
            } else {
                floor
            }
        }
        None => floor,
    })
}

struct Count {
    arrears: Decimal,
    counted: Vec<ClaimId>,
    excluded: Vec<Excluded>,
    not_yet_due: Decimal,
    plan_or_pause: bool,
}

fn count(case: &ContractCase, claims: &[&Claim], on: Date) -> Result<Count, Refusal> {
    let mut sum = Decimal::ZERO;
    let mut c = Count {
        arrears: Decimal::ZERO,
        counted: vec![],
        excluded: vec![],
        not_yet_due: Decimal::ZERO,
        plan_or_pause: false,
    };
    for claim in claims {
        c.plan_or_pause |= matches!(claim.state, ClaimState::InPlan | ClaimState::Paused);
        if claim.due > on {
            c.not_yet_due = add(c.not_yet_due, claim.amount)?;
        } else if case.terms.excluded.contains(&claim.state) {
            c.excluded.push(Excluded {
                claim: claim.id.clone(),
                state: claim.state,
                amount: claim.amount,
            });
        } else {
            sum = add(sum, claim.amount)?;
            c.counted.push(claim.id.clone());
        }
    }
    c.arrears = sum.max(Decimal::ZERO);
    Ok(c)
}

fn evidence(
    case: &ContractCase,
    claims: &[&Claim],
    c: &Count,
    t: &Threshold,
    holidays: &[Date],
) -> Digest {
    let mut canon = Canon::new("konto/collect/v1");
    case.terms.encode(&mut canon);
    canon.option(case.letters.reminder, |c, d| {
        c.date(d);
    });
    canon.option(case.letters.threat, |c, d| {
        c.date(d);
    });
    canon.option(case.monthly_instalment, |c, d| {
        c.decimal(d);
    });
    canon.option(case.expected_annual, |c, d| {
        c.decimal(d);
    });
    let mut holidays = holidays.to_vec();
    holidays.sort_unstable();
    canon.len(holidays.len());
    for h in holidays {
        canon.date(h);
    }
    canon.len(claims.len());
    for claim in claims {
        canon
            .text(claim.id.as_str())
            .decimal(claim.amount)
            .date(claim.due)
            .tag(claim.state as u8);
    }
    canon.len(c.counted.len());
    for id in &c.counted {
        canon.text(id.as_str());
    }
    canon.len(c.excluded.len());
    for e in &c.excluded {
        canon.text(e.claim.as_str());
    }
    canon
        .decimal(c.arrears)
        .decimal(t.amount)
        .tag(t.basis as u8);
    canon.digest()
}

struct Next {
    step: Step,
    available: bool,
    earliest: Option<Date>,
    blockers: Vec<Blocker>,
}

fn next(
    case: &ContractCase,
    c: &Count,
    t: &Threshold,
    on: Date,
    holidays: &[Date],
) -> Result<Next, Refusal> {
    let terms = &case.terms;
    let now = |step| Next {
        step,
        available: true,
        earliest: Some(on),
        blockers: vec![],
    };
    let stop = |blocker| Next {
        step: Step::None,
        available: false,
        earliest: None,
        blockers: vec![blocker],
    };
    if c.arrears.is_zero() {
        return Ok(stop(Blocker::NothingDue));
    }
    if case.letters.reminder.is_none() {
        return Ok(now(Step::Reminder));
    }
    if terms.claim_nature == ClaimNature::Public {
        return Ok(stop(Blocker::PublicLaw));
    }
    if c.plan_or_pause {
        return Ok(stop(Blocker::PlanOrPause));
    }
    if c.arrears < t.amount {
        return Ok(stop(Blocker::BelowThreshold {
            missing: t.amount - c.arrears,
        }));
    }
    let Some(threat) = case.letters.threat else {
        return Ok(now(Step::Threat));
    };
    if !terms.suspension {
        return Ok(stop(Blocker::NoSuspension));
    }
    let until = add_lead(threat, &terms.threat_lead, holidays).ok_or_else(Refusal::overflow)?;
    let available = on >= until;
    Ok(Next {
        step: Step::Proposal,
        available,
        earliest: Some(until),
        blockers: if available {
            vec![]
        } else {
            vec![Blocker::LeadRunning { until }]
        },
    })
}

fn summary(a: &ContractAssessment) -> String {
    let mut out = format!("{}: Rückstand {}", a.title, format_eur(a.arrears));
    let excluded: Decimal = a.excluded.iter().map(|e| e.amount).sum();
    if !excluded.is_zero() {
        let _ = write!(out, " ({} ausgenommen)", format_eur(excluded));
    }
    let _ = write!(out, ", Schwelle {}.", format_eur(a.threshold.amount));
    match (a.next, a.available, a.earliest) {
        (Step::None, _, _) => {}
        (step, false, Some(date)) => {
            let _ = write!(
                out,
                " Nächster Schritt: {}, frühestens am {}.",
                step.label_de(),
                format_date_de(date)
            );
        }
        (step, _, _) => {
            let _ = write!(out, " Nächster Schritt: {}.", step.label_de());
        }
    }
    for b in &a.blockers {
        out.push(' ');
        out.push_str(&b.text_de());
    }
    for r in &a.returns {
        out.push(' ');
        out.push_str(&r.text_de());
    }
    out
}

/// Assess every contract of `case` on the date `on`.
///
/// # Errors
///
/// A refusal for invalid input, or [`RefusalKind::DateBeforeLetter`] when `on` precedes a
/// recorded letter.
pub fn assess(case: &AccountCase, on: Date) -> Result<AccountAssessment, Refusal> {
    case.validate()?;
    let mut contracts = Vec::with_capacity(case.contracts.len());
    let mut total = Decimal::ZERO;
    for contract in &case.contracts {
        let terms = &contract.terms;
        if [contract.letters.reminder, contract.letters.threat]
            .into_iter()
            .flatten()
            .any(|d| d > on)
        {
            return Err(Refusal::new(
                RefusalKind::DateBeforeLetter,
                format!(
                    "Das Bewertungsdatum {} liegt vor einem Schreiben zu {}.",
                    format_date_de(on),
                    terms.contract
                ),
            )
            .about(terms.contract.as_str()));
        }
        let mut claims: Vec<&Claim> = case
            .claims
            .iter()
            .filter(|c| c.contract == terms.contract)
            .collect();
        claims.sort_by(|a, b| a.id.cmp(&b.id));
        let counted = count(contract, &claims, on)?;
        let threshold = threshold(contract)?;
        let step = next(contract, &counted, &threshold, on, &case.holidays)?;
        let blocks = match step.step {
            Step::Threat => terms.blocks.threat.clone(),
            Step::Proposal => terms.blocks.announcement.clone(),
            Step::None | Step::Reminder => vec![],
        };
        total = add(total, counted.arrears)?;
        let mut returns: Vec<_> = claims.iter().filter_map(|c| c.returned.clone()).collect();
        returns.sort();
        returns.dedup();
        let mut assessment = ContractAssessment {
            returns,
            contract: terms.contract.clone(),
            title: terms.title.clone(),
            nature: terms.claim_nature,
            evidence: evidence(contract, &claims, &counted, &threshold, &case.holidays),
            arrears: counted.arrears,
            counted: counted.counted,
            excluded: counted.excluded,
            not_yet_due: counted.not_yet_due,
            threshold,
            next: step.step,
            available: step.available,
            earliest: step.earliest,
            blockers: step.blockers,
            blocks,
            threat_on: contract.letters.threat,
            summary_de: String::new(),
        };
        assessment.summary_de = summary(&assessment);
        contracts.push(assessment);
    }
    Ok(AccountAssessment {
        account: case.account.clone(),
        creditor: case.creditor.clone(),
        on,
        contracts,
        total_arrears: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_blocker_speaks_german_and_names_its_amount_or_date() {
        let until = day::parse("2027-03-29").unwrap();
        let all = [
            Blocker::NothingDue,
            Blocker::BelowThreshold {
                missing: Decimal::new(500, 2),
            },
            Blocker::PlanOrPause,
            Blocker::NoSuspension,
            Blocker::PublicLaw,
            Blocker::LeadRunning { until },
        ];
        for blocker in &all {
            let text = blocker.text_de();
            assert!(text.len() > 15 && text.ends_with('.'), "{text}");
        }
        assert!(all[1].text_de().contains("5,00 €"));
        assert!(all[5].text_de().contains("29.03.2027"));
    }
}
