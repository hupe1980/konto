//! Open claims and the account case they are assessed in.

use std::collections::BTreeSet;

use konto_core::{
    AccountId, ClaimId, ContractRef, CreditorId, Refusal, RefusalKind, day, day_list, day_option,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::terms::CollectionTerms;

/// At most this many claims per account case.
pub const MAX_CLAIMS: usize = 10_000;
/// At most this many contracts per account case.
pub const MAX_CONTRACTS: usize = 100;

/// Where a claim stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimState {
    /// Owed and not contested.
    Open,
    /// The customer objected.
    Disputed,
    /// Covered by an agreed payment plan.
    InPlan,
    /// Before a dispute body (Schlichtung).
    InDisputeProcedure,
    /// Dunning paused (Mahnstopp) by a clerk, with a reason recorded elsewhere.
    Paused,
}

impl ClaimState {
    /// The German label.
    #[must_use]
    pub const fn label_de(self) -> &'static str {
        match self {
            Self::Open => "offen",
            Self::Disputed => "bestritten",
            Self::InPlan => "in Ratenzahlung",
            Self::InDisputeProcedure => "im Schlichtungsverfahren",
            Self::Paused => "Mahnstopp",
        }
    }
}

/// One open claim of a contract account. A negative amount is a credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// Its id.
    pub id: ClaimId,
    /// The contract account.
    pub account: AccountId,
    /// The creditor.
    pub creditor: CreditorId,
    /// The contract it arises from.
    pub contract: ContractRef,
    /// The amount still open.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// When it fell or falls due.
    #[serde(with = "day")]
    pub due: Date,
    /// Where it stands.
    pub state: ClaimState,
    /// The direct debit whose return reopened it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned: Option<ReturnedDebit>,
}

/// A direct debit the bank rejected or returned, as dunning names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReturnedDebit {
    /// The debit's id.
    pub debit: String,
    /// The bank's reason code, such as `AM04`.
    pub code: String,
    /// The day of the return.
    #[serde(with = "day")]
    pub on: Date,
}

impl ReturnedDebit {
    /// „Lastschrift DD… am 04.01.2027 zurückgegeben: Deckung unzureichend (AM04).“
    #[must_use]
    pub fn text_de(&self) -> String {
        format!(
            "Lastschrift {} am {} zurückgegeben: {}.",
            self.debit,
            konto_core::format_date_de(self.on),
            konto_core::reason_label(&self.code)
        )
    }
}

/// The dunning letters sent for a contract: the latest of each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Letters {
    /// The latest reminder (Mahnung).
    #[serde(default, with = "day_option", skip_serializing_if = "Option::is_none")]
    pub reminder: Option<Date>,
    /// The latest threat (Androhung).
    #[serde(default, with = "day_option", skip_serializing_if = "Option::is_none")]
    pub threat: Option<Date>,
}

/// One contract of the account: its terms, letters and the amounts its threshold may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractCase {
    /// The producer's terms.
    pub terms: CollectionTerms,
    /// Letters sent.
    #[serde(default)]
    pub letters: Letters,
    /// The monthly instalment (Abschlag), if the contract has one.
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub monthly_instalment: Option<Decimal>,
    /// The expected annual amount, if the producer forecasts one.
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub expected_annual: Option<Decimal>,
}

/// One contract account with one creditor, as collections sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountCase {
    /// The contract account.
    pub account: AccountId,
    /// The creditor.
    pub creditor: CreditorId,
    /// Its contracts with their terms.
    pub contracts: Vec<ContractCase>,
    /// Its open claims.
    pub claims: Vec<Claim>,
    /// Public holidays of the Land, for working-day leads.
    #[serde(default, with = "day_list")]
    pub holidays: Vec<Date>,
}

impl AccountCase {
    /// Check limits, scope and references, then every contract's terms.
    ///
    /// # Errors
    ///
    /// The first rule broken, naming the claim or contract.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.claims.len() > MAX_CLAIMS || self.contracts.len() > MAX_CONTRACTS {
            return Err(Refusal::new(
                RefusalKind::TooLarge,
                format!(
                    "Ein Fall darf höchstens {MAX_CLAIMS} Forderungen und {MAX_CONTRACTS} Verträge enthalten."
                ),
            ));
        }
        let mut contracts = BTreeSet::new();
        for case in &self.contracts {
            case.terms.validate()?;
            if !contracts.insert(&case.terms.contract) {
                return Err(Refusal::new(
                    RefusalKind::DuplicateId,
                    format!("Vertrag {} ist doppelt übergeben.", case.terms.contract),
                )
                .about(case.terms.contract.as_str()));
            }
        }
        let mut ids = BTreeSet::new();
        for claim in &self.claims {
            if claim.account != self.account || claim.creditor != self.creditor {
                return Err(Refusal::new(
                    RefusalKind::ForeignInput,
                    format!(
                        "Die Forderung {} gehört zu Vertragskonto {} bei {}, nicht zu diesem Fall.",
                        claim.id, claim.account, claim.creditor
                    ),
                )
                .about(claim.id.as_str()));
            }
            if !ids.insert(&claim.id) {
                return Err(Refusal::new(
                    RefusalKind::DuplicateId,
                    format!("Forderung {} ist doppelt übergeben.", claim.id),
                )
                .about(claim.id.as_str()));
            }
            if !contracts.contains(&claim.contract) {
                return Err(Refusal::new(
                    RefusalKind::UnknownTerms,
                    format!(
                        "Für den Vertrag {} der Forderung {} fehlen Inkassobedingungen.",
                        claim.contract, claim.id
                    ),
                )
                .about(claim.id.as_str()));
            }
        }
        Ok(())
    }
}
