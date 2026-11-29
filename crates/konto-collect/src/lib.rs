//! # konto-collect
//!
//! Collections that obey sector law konto does not know.
//!
//! - Each producer sends [`CollectionTerms`] (`collection-terms@1`) per contract: a floor,
//!   multiples, excluded claim states, leads in calendar, working or business days, whether
//!   it suspends at all, plan ranges and the texts its letters must carry. konto evaluates
//!   them and interprets nothing.
//! - [`assess`] says per contract how much counts as arrears, which claims are excluded and
//!   why, the threshold, the next step (reminder, threat, proposal) and its earliest date,
//!   or what blocks it — each as a code and a German sentence.
//! - A suspension is a person's decision and the producer's act: [`propose`] only when every
//!   term holds, [`decide`] against a fresh assessment, and only an approval with a reason
//!   yields a [`SuspendOrder`], which no other code can construct.
//! - Help first: [`plan`] splits the arrears into monthly instalments inside the producer's
//!   and the tenant's ranges, exact to the cent.
//!
//! Sans I/O: the date and the Land's holidays are inputs.

#![forbid(unsafe_code)]

mod assess;
mod calendar;
mod claim;
mod decide;
mod plan;
mod terms;

pub use assess::{
    AccountAssessment, Blocker, ContractAssessment, Excluded, Step, Threshold, ThresholdBasis,
    assess,
};
pub use calendar::add_lead;
pub use claim::{AccountCase, Claim, ClaimState, ContractCase, Letters, MAX_CLAIMS, MAX_CONTRACTS};
pub use decide::{Decision, Declined, Outcome, Proposal, SuspendOrder, decide, propose};
pub use plan::{Envelope, Instalment, Plan, allowed_months, plan};
pub use terms::{
    ClaimNature, CollectionTerms, Lead, LeadUnit, LetterBlocks, MinimumArrears, PlanRange,
    PlanTerms, TERMS_VERSION,
};
