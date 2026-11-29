//! A producer's collection law for one contract, as data.
//!
//! konto evaluates every field and interprets none: a floor is a number, a lead a duration,
//! an excluded state a set member, a required text an opaque block.

use konto_core::{Canon, ContractRef, Refusal, RefusalKind, TextBlock};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::claim::ClaimState;

/// Whether a claim is a civil-law price or a public-law fee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimNature {
    /// A private-law claim: reminder, threat, proposal.
    Civil,
    /// A public-law fee (Gebührenbescheid): its own enforcement track, no civil steps.
    Public,
}

/// How a lead is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadUnit {
    /// Every day.
    CalendarDays,
    /// Monday to Saturday, without supplied holidays (Werktage).
    WorkingDays,
    /// Monday to Friday, without supplied holidays.
    BusinessDays,
}

/// A duration counted from a recorded date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lead {
    /// How many units.
    pub days: u32,
    /// Which days count.
    pub unit: LeadUnit,
}

/// The minimum arrears before a threat: the larger of `at_least` and the instalment
/// multiple (when the contract has an instalment) or else the annual fraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MinimumArrears {
    /// The absolute floor.
    #[serde(with = "rust_decimal::serde::str")]
    pub at_least: Decimal,
    /// Times the monthly instalment.
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub instalment_multiple: Option<Decimal>,
    /// Times the expected annual amount, when there is no instalment.
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub annual_fraction: Option<Decimal>,
}

/// A plan length range, applying to arrears above `above` (or to all when absent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRange {
    /// Applies to arrears strictly above this amount.
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub above: Option<Decimal>,
    /// At least this many monthly instalments.
    pub min_months: u32,
    /// At most this many.
    pub max_months: u32,
}

/// What the producer's law allows for payment plans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanTerms {
    /// Ranges; the one with the highest `above` below the arrears applies.
    pub ranges: Vec<PlanRange>,
    /// Whether instalments carry no interest.
    pub interest_free: bool,
}

/// Required texts for the letters konto sends on the producer's behalf.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LetterBlocks {
    /// Blocks the threat letter must carry.
    #[serde(default)]
    pub threat: Vec<TextBlock>,
    /// Blocks the announcement of a suspension must carry.
    #[serde(default)]
    pub announcement: Vec<TextBlock>,
}

/// One producer's collection terms for one contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionTerms {
    /// The contract they govern.
    pub contract: ContractRef,
    /// Who sent them.
    pub producer: String,
    /// The German name the customer and clerk read („Strom“).
    pub title: String,
    /// Civil or public law.
    pub claim_nature: ClaimNature,
    /// The minimum arrears before a threat.
    pub minimum: MinimumArrears,
    /// Claim states that never count as arrears.
    pub excluded: Vec<ClaimState>,
    /// From the threat to the earliest suspension.
    pub threat_lead: Lead,
    /// From the decision (and announcement) to the earliest suspension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcement_lead: Option<Lead>,
    /// Whether the producer suspends at all.
    pub suspension: bool,
    /// What plans the law allows, if it says anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanTerms>,
    /// Required letter texts.
    #[serde(default)]
    pub blocks: LetterBlocks,
    /// The norms the terms implement, as the law cites them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legal_basis: Vec<String>,
}

fn unknown(contract: &ContractRef, why: &str) -> Refusal {
    Refusal::new(
        RefusalKind::UnknownTerms,
        format!("Die Inkassobedingungen für {contract} sind nicht auswertbar: {why}."),
    )
    .about(contract.as_str())
}

impl CollectionTerms {
    /// Refuse anything konto cannot evaluate exactly.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::UnknownTerms`] naming the contract and the reason.
    pub fn validate(&self) -> Result<(), Refusal> {
        let c = &self.contract;
        if self.title.trim().is_empty() || self.title.len() > 128 || self.producer.len() > 128 {
            return Err(unknown(c, "Titel oder Erzeuger fehlt oder ist zu lang"));
        }
        if self.excluded.contains(&ClaimState::Open) {
            return Err(unknown(
                c,
                "offene Forderungen können nicht ausgenommen sein",
            ));
        }
        let m = &self.minimum;
        let negative = |d: Option<Decimal>| d.is_some_and(|d| d < Decimal::ZERO);
        if m.at_least < Decimal::ZERO
            || negative(m.instalment_multiple)
            || negative(m.annual_fraction)
        {
            return Err(unknown(c, "negativer Mindestbetrag"));
        }
        for lead in std::iter::once(&self.threat_lead).chain(self.announcement_lead.as_ref()) {
            if lead.days > 366 {
                return Err(unknown(c, "Frist länger als ein Jahr"));
            }
        }
        if let Some(plan) = &self.plan
            && (plan.ranges.is_empty()
                || plan.ranges.iter().any(|r| {
                    r.min_months == 0 || r.min_months > r.max_months || r.max_months > 120
                }))
        {
            return Err(unknown(c, "ungültiger Ratenbereich"));
        }
        if self
            .legal_basis
            .iter()
            .any(|n| n.trim().is_empty() || n.len() > 128)
        {
            return Err(unknown(c, "ungültige Rechtsgrundlage"));
        }
        for block in self.blocks.threat.iter().chain(&self.blocks.announcement) {
            if block.text.len() > 4_096 || block.id.len() > 128 {
                return Err(unknown(c, "Textbaustein zu lang"));
            }
        }
        Ok(())
    }

    /// The plan range for `arrears`: the range with the highest `above` below it.
    #[must_use]
    pub fn plan_range(&self, arrears: Decimal) -> Option<&PlanRange> {
        self.plan
            .as_ref()?
            .ranges
            .iter()
            .filter(|r| r.above.is_none_or(|a| arrears > a))
            .max_by_key(|r| r.above)
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(self.contract.as_str())
            .text(&self.producer)
            .text(&self.title)
            .tag(self.claim_nature as u8)
            .decimal(self.minimum.at_least);
        c.option(self.minimum.instalment_multiple, |c, d| {
            c.decimal(d);
        });
        c.option(self.minimum.annual_fraction, |c, d| {
            c.decimal(d);
        });
        let mut excluded: Vec<u8> = self.excluded.iter().map(|s| *s as u8).collect();
        excluded.sort_unstable();
        excluded.dedup();
        c.len(excluded.len());
        for state in excluded {
            c.tag(state);
        }
        encode_lead(c, self.threat_lead);
        c.option(self.announcement_lead, encode_lead);
        c.tag(u8::from(self.suspension));
        c.option(self.plan.as_ref(), |c, plan| {
            c.len(plan.ranges.len());
            for r in &plan.ranges {
                c.option(r.above, |c, d| {
                    c.decimal(d);
                });
                c.u32(r.min_months).u32(r.max_months);
            }
            c.tag(u8::from(plan.interest_free));
        });
        for blocks in [&self.blocks.threat, &self.blocks.announcement] {
            c.len(blocks.len());
            for b in blocks {
                c.text(&b.id).text(&b.text);
            }
        }
        c.len(self.legal_basis.len());
        for norm in &self.legal_basis {
            c.text(norm);
        }
    }
}

fn encode_lead(c: &mut Canon, lead: Lead) {
    c.u32(lead.days).tag(lead.unit as u8);
}
