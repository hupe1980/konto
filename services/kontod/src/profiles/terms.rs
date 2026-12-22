//! `collection-terms@1`: a contract engine's collection law for one contract, mapped to
//! konto's [`CollectionTerms`].
//!
//! konto counts only claims that are due and only claims from bills, so the profile's
//! `not_yet_due` and `advance_payment` exclusions hold by construction.

use konto_collect::{
    ClaimNature, ClaimState, CollectionTerms, Lead, LetterBlocks, MinimumArrears, PlanRange,
    PlanTerms,
};
use konto_core::{ContractRef, Refusal, RefusalKind, TextBlock};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::rated::Money;

/// The profile name.
pub const COLLECTION_TERMS: &str = "collection-terms@1";

/// A `collection-terms@1` document.
#[derive(Debug, Deserialize)]
pub struct TermsDocument {
    /// Always `collection-terms@1`.
    pub profile: String,
    /// `<producer>:<kind>/<id>`.
    pub contract: String,
    /// The engine that states the terms and performs a suspension.
    pub producer: String,
    /// What the customer calls the supply.
    pub title: String,
    /// `civil` or `public`.
    pub claim_nature: ClaimNature,
    /// Lower bounds; the largest present one applies.
    pub minimum: Minimum,
    /// What never counts towards the minimum.
    pub excluded: Vec<String>,
    /// From the threat to the announcement.
    pub threat_lead: Lead,
    /// From the announcement to the suspension.
    pub announcement_lead: Lead,
    /// Whether the contract can be suspended at all.
    pub suspension: bool,
    /// The plan the customer must be offered with the threat.
    #[serde(default)]
    pub plan: Option<Plan>,
    /// Texts the letters must carry.
    #[serde(default)]
    pub blocks: Blocks,
    /// The norms the terms implement.
    pub legal_basis: Vec<String>,
    /// Which debits the contract's credits may settle; absent means its own contract's.
    #[serde(default)]
    pub set_off: Option<konto_ledger::SetOff>,
    /// Engine detail, accepted and never read.
    #[serde(default)]
    #[expect(dead_code, reason = "the engine's detail; konto must not read it")]
    extensions: IgnoredAny,
}

/// The profile's minimum.
#[derive(Debug, Default, Deserialize)]
pub struct Minimum {
    /// A fixed amount.
    #[serde(default)]
    pub at_least: Option<Money>,
    /// A multiple of the monthly instalment.
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub instalment_multiple: Option<Decimal>,
    /// A fraction of the expected annual bill.
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub annual_fraction: Option<Decimal>,
}

/// The profile's plan.
#[derive(Debug, Deserialize)]
pub struct Plan {
    /// Length ranges.
    pub ranges: Vec<Range>,
    /// Whether instalments carry no interest.
    pub interest_free: bool,
}

/// One plan range.
#[derive(Debug, Deserialize)]
pub struct Range {
    /// Applies to claims above this amount.
    #[serde(default)]
    pub above: Option<Money>,
    /// At least this many months.
    pub min_months: u32,
    /// At most this many.
    pub max_months: u32,
}

/// Letter texts by id.
#[derive(Debug, Default, Deserialize)]
pub struct Blocks {
    /// The threat letter's.
    #[serde(default)]
    pub threat: Vec<TextBlock>,
    /// The announcement's.
    #[serde(default)]
    pub announcement: Vec<TextBlock>,
}

fn unknown(contract: &str, why: impl Into<String>) -> Refusal {
    Refusal::new(
        RefusalKind::UnknownTerms,
        format!(
            "Die Inkassobedingungen für {contract} sind nicht auswertbar: {}.",
            why.into()
        ),
    )
    .about(contract.to_owned())
}

fn euro(contract: &str, money: &Money) -> Result<Decimal, Refusal> {
    if money.currency == "EUR" {
        Ok(money.value)
    } else {
        Err(unknown(contract, format!("Betrag in {}", money.currency)))
    }
}

impl TermsDocument {
    /// konto's terms for this document, checked.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::UnknownTerms`] naming the contract when the profile, an exclusion or
    /// an amount is not something konto evaluates.
    pub fn to_terms(&self) -> Result<CollectionTerms, Refusal> {
        let c = self.contract.as_str();
        if self.profile != COLLECTION_TERMS {
            return Err(unknown(c, format!("Profil {}", self.profile)));
        }
        let mut excluded = Vec::new();
        for state in &self.excluded {
            match state.as_str() {
                "disputed" => excluded.push(ClaimState::Disputed),
                "in_plan" => excluded.push(ClaimState::InPlan),
                "in_dispute_procedure" => excluded.push(ClaimState::InDisputeProcedure),
                "paused" => excluded.push(ClaimState::Paused),
                // Never counted by konto: it counts due claims, and claims come from bills.
                "not_yet_due" | "advance_payment" => {}
                other => return Err(unknown(c, format!("Ausnahme {other}"))),
            }
        }
        let at_least = self
            .minimum
            .at_least
            .as_ref()
            .map(|m| euro(c, m))
            .transpose()?
            .unwrap_or(Decimal::ZERO);
        let plan = match &self.plan {
            None => None,
            Some(p) => Some(PlanTerms {
                ranges: p
                    .ranges
                    .iter()
                    .map(|r| {
                        Ok(PlanRange {
                            above: r.above.as_ref().map(|m| euro(c, m)).transpose()?,
                            min_months: r.min_months,
                            max_months: r.max_months,
                        })
                    })
                    .collect::<Result<_, Refusal>>()?,
                interest_free: p.interest_free,
            }),
        };
        let terms = CollectionTerms {
            contract: ContractRef::new(c)?,
            producer: self.producer.clone(),
            title: self.title.clone(),
            claim_nature: self.claim_nature,
            minimum: MinimumArrears {
                at_least,
                instalment_multiple: self.minimum.instalment_multiple,
                annual_fraction: self.minimum.annual_fraction,
            },
            excluded,
            threat_lead: self.threat_lead,
            announcement_lead: Some(self.announcement_lead),
            suspension: self.suspension,
            plan,
            blocks: LetterBlocks {
                threat: self.blocks.threat.clone(),
                announcement: self.blocks.announcement.clone(),
            },
            legal_basis: self.legal_basis.clone(),
        };
        terms.validate()?;
        Ok(terms)
    }
}
