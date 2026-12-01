//! A suspension is a person's decision and the producer's act.
//!
//! [`propose`] returns a [`Proposal`] only when every term holds. [`decide`] re-assesses on
//! the decision date and refuses stale evidence. Only an approval with a reason yields a
//! [`SuspendOrder`], whose fields are private and which cannot be deserialised:
//!
//! ```compile_fail
//! use konto_collect::SuspendOrder;
//! let forged = SuspendOrder {
//!     account: todo!(), creditor: todo!(), contract: todo!(), earliest: todo!(),
//!     reviewer: todo!(), decided_on: todo!(), evidence: todo!(), products: todo!(),
//! };
//! ```
//!
//! The approval names the products (the sites) it covers. konto does not infer them from
//! the contract: the person deciding picks them from those the caller found eligible.

use konto_core::{
    AccountId, ContractRef, CreditorId, Digest, ProductId, Refusal, RefusalKind, ReviewerId, day,
    format_date_de,
};
use serde::{Deserialize, Serialize, Serializer};
use time::Date;

use crate::assess::{AccountAssessment, Step, assess};
use crate::calendar::add_lead;
use crate::claim::AccountCase;

/// The evidence that a suspension of one contract may be decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// The contract account.
    pub account: AccountId,
    /// The creditor.
    pub creditor: CreditorId,
    /// The contract to suspend.
    pub contract: ContractRef,
    /// The assessment's evidence digest.
    pub evidence: Digest,
    /// The threat it relies on.
    #[serde(with = "day")]
    pub threat_on: Date,
    /// The threat lead's end.
    #[serde(with = "day")]
    pub earliest: Date,
    /// When it was proposed.
    #[serde(with = "day")]
    pub proposed_on: Date,
}

/// Propose suspending `contract`.
///
/// # Errors
///
/// [`RefusalKind::NotProposable`] with the blocking reasons in German.
pub fn propose(
    assessment: &AccountAssessment,
    contract: &ContractRef,
) -> Result<Proposal, Refusal> {
    let not = |why: String| Refusal::new(RefusalKind::NotProposable, why).about(contract.as_str());
    let a = assessment.contract(contract).ok_or_else(|| {
        not(format!(
            "Der Vertrag {contract} gehört nicht zu dieser Bewertung."
        ))
    })?;
    match (a.next, a.available, a.threat_on, a.earliest) {
        (Step::Proposal, true, Some(threat_on), Some(earliest)) => Ok(Proposal {
            account: assessment.account.clone(),
            creditor: assessment.creditor.clone(),
            contract: contract.clone(),
            evidence: a.evidence,
            threat_on,
            earliest,
            proposed_on: assessment.on,
        }),
        _ => Err(not(format!(
            "Keine Sperrung vorschlagbar. {}",
            a.summary_de
        ))),
    }
}

/// A reviewer's decision on a proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decision {
    /// Suspend, for this reason, these products.
    Approve {
        /// Who decided.
        reviewer: ReviewerId,
        /// Why; required, kept with the decision, never sent to the producer.
        reason: String,
        /// The products (sites) to suspend; at least one.
        products: Vec<ProductId>,
    },
    /// Do not suspend.
    Decline {
        /// Who decided.
        reviewer: ReviewerId,
        /// Why, optionally.
        #[serde(default)]
        reason: Option<String>,
    },
}

/// The instruction to the producer to suspend one contract. Created only by an approved
/// [`Decision`]; carries no reason and no claim text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuspendOrder {
    account: AccountId,
    creditor: CreditorId,
    contract: ContractRef,
    earliest: Date,
    reviewer: ReviewerId,
    decided_on: Date,
    evidence: Digest,
    products: Vec<ProductId>,
}

impl SuspendOrder {
    /// The contract account.
    #[must_use]
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    /// The creditor the claim is owed to.
    #[must_use]
    pub fn creditor(&self) -> &CreditorId {
        &self.creditor
    }

    /// The day the person decided.
    #[must_use]
    pub const fn decided_on(&self) -> Date {
        self.decided_on
    }

    /// The products (sites) to suspend, in the order the person named them.
    #[must_use]
    pub fn products(&self) -> &[ProductId] {
        &self.products
    }

    /// The contract to suspend.
    #[must_use]
    pub fn contract(&self) -> &ContractRef {
        &self.contract
    }

    /// The first day the producer may suspend.
    #[must_use]
    pub const fn earliest(&self) -> Date {
        self.earliest
    }

    /// Who decided.
    #[must_use]
    pub fn reviewer(&self) -> &ReviewerId {
        &self.reviewer
    }

    /// The evidence the decision was made on.
    #[must_use]
    pub const fn evidence(&self) -> Digest {
        self.evidence
    }
}

impl Serialize for SuspendOrder {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            kind: &'static str,
            account: &'a AccountId,
            creditor: &'a CreditorId,
            contract: &'a ContractRef,
            earliest: String,
            reviewer: &'a ReviewerId,
            decided_on: String,
            evidence: Digest,
            products: &'a [ProductId],
        }
        Wire {
            kind: "suspend",
            account: &self.account,
            creditor: &self.creditor,
            contract: &self.contract,
            earliest: day::format(self.earliest),
            reviewer: &self.reviewer,
            decided_on: day::format(self.decided_on),
            evidence: self.evidence,
            products: &self.products,
        }
        .serialize(serializer)
    }
}

/// A recorded decline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declined {
    /// The contract.
    pub contract: ContractRef,
    /// Who declined.
    pub reviewer: ReviewerId,
    /// Why, if given.
    #[serde(default)]
    pub reason: Option<String>,
    /// When.
    #[serde(with = "day")]
    pub decided_on: Date,
    /// The evidence the proposal stood on.
    pub evidence: Digest,
}

/// The outcome of a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Suspend: the order for the producer.
    Approved {
        /// The order.
        order: SuspendOrder,
    },
    /// Do not suspend.
    Declined(Declined),
}

/// Decide `proposal` on the date `on`, against a fresh assessment of `case`. An approval may
/// name only products in `eligible`: those the caller holds active for the account at the
/// contract's engine.
///
/// # Errors
///
/// [`RefusalKind::ReasonMissing`] for an approval without reason;
/// [`RefusalKind::ProductsRequired`] for one naming no product;
/// [`RefusalKind::ProductNotEligible`] for one naming a product outside `eligible`, or one
/// twice;
/// [`RefusalKind::StaleEvidence`] when the facts changed or the proposal is no longer
/// available; [`RefusalKind::DateBeforeLetter`] for a date before the proposal.
pub fn decide(
    case: &AccountCase,
    proposal: &Proposal,
    decision: Decision,
    on: Date,
    eligible: &[ProductId],
) -> Result<Outcome, Refusal> {
    let about = proposal.contract.as_str();
    if on < proposal.proposed_on {
        return Err(Refusal::new(
            RefusalKind::DateBeforeLetter,
            format!(
                "Die Entscheidung am {} liegt vor dem Vorschlag.",
                format_date_de(on)
            ),
        )
        .about(about));
    }
    match decision {
        Decision::Decline { reviewer, reason } => Ok(Outcome::Declined(Declined {
            contract: proposal.contract.clone(),
            reviewer,
            reason,
            decided_on: on,
            evidence: proposal.evidence,
        })),
        Decision::Approve {
            reviewer,
            reason,
            products,
        } => {
            if reason.trim().is_empty() {
                return Err(Refusal::new(
                    RefusalKind::ReasonMissing,
                    "Eine Sperrung wird nur mit Begründung freigegeben.",
                )
                .about(about));
            }
            if products.is_empty() {
                return Err(Refusal::new(
                    RefusalKind::ProductsRequired,
                    "Die Freigabe nennt die zu sperrenden Standorte (Produkte).",
                )
                .about(about));
            }
            for (i, product) in products.iter().enumerate() {
                if !eligible.contains(product) || products[..i].contains(product) {
                    return Err(Refusal::new(
                        RefusalKind::ProductNotEligible,
                        format!(
                            "Das Produkt {product} ist nicht aktiv bei diesem Vertragskonto und Erzeuger, oder doppelt genannt."
                        ),
                    )
                    .about(product.as_str()));
                }
            }
            let fresh = assess(case, on)?;
            let stale = || {
                Refusal::new(
                    RefusalKind::StaleEvidence,
                    format!(
                        "Seit dem Vorschlag zu {} hat sich der Fall geändert.",
                        proposal.contract
                    ),
                )
                .about(about)
            };
            let a = fresh.contract(&proposal.contract).ok_or_else(stale)?;
            if fresh.account != proposal.account
                || fresh.creditor != proposal.creditor
                || a.evidence != proposal.evidence
                || a.next != Step::Proposal
                || !a.available
            {
                return Err(stale());
            }
            let terms = &case
                .contracts
                .iter()
                .find(|c| c.terms.contract == proposal.contract)
                .ok_or_else(stale)?
                .terms;
            let announced = match &terms.announcement_lead {
                Some(lead) => add_lead(on, lead, &case.holidays).ok_or_else(Refusal::overflow)?,
                None => on,
            };
            Ok(Outcome::Approved {
                order: SuspendOrder {
                    account: proposal.account.clone(),
                    creditor: proposal.creditor.clone(),
                    contract: proposal.contract.clone(),
                    earliest: announced.max(proposal.earliest),
                    reviewer,
                    decided_on: on,
                    evidence: proposal.evidence,
                    products,
                },
            })
        }
    }
}
