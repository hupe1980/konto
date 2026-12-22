//! Which open credit settles which open debit, decided in one place for direct debits,
//! payouts and what an account owes.
//!
//! A payment made for one contract settles that contract only [BGB § 366 Abs. 1]: it is
//! taken first, against that contract's debits, and what is left of it stays with it. A
//! contract's own credit (a Gutschrift) settles only the debits its [`SetOff`] rule admits;
//! the engine states it, since the law of the claim decides whether it may be set off
//! [EEG 2023 § 27 Abs. 1 Satz 1]. Every other credit settles any debit. Debits are settled in
//! the order of the items, each by the credits in theirs.

use doubleentry::prelude::Clearing;
use konto_core::Refusal;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::books::{Item, amount};

/// Which open debits a contract's credit may settle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetOff {
    /// None: the credit is paid out in full.
    None,
    /// Those of its own contract.
    #[default]
    OwnContract,
    /// Any of the account's.
    Any,
}

impl SetOff {
    /// The rule's name: `none`, `own_contract` or `any`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OwnContract => "own_contract",
            Self::Any => "any",
        }
    }

    /// Whether `credit` may settle `debit` under its rule.
    fn admits(credit: &Item, debit: &Item) -> bool {
        match credit.set_off {
            None | Some(Self::Any) => true,
            Some(Self::OwnContract) => credit.contract == debit.contract,
            Some(Self::None) => false,
        }
    }
}

/// Credits set against debits.
pub(crate) struct Pairing {
    /// `(debit, credit, amount)` by index, in the order to clear them.
    pub taken: Vec<(usize, usize, Decimal)>,
    /// What stays open of each debit.
    pub debits: Vec<Decimal>,
    /// What stays open of each credit.
    pub credits: Vec<Decimal>,
}

/// Set `credits` against `debits`, both in the given order.
pub(crate) fn pair(debits: &[Item], credits: &[Item]) -> Pairing {
    let mut p = Pairing {
        taken: Vec::new(),
        debits: debits.iter().map(|i| i.open).collect(),
        credits: credits.iter().map(|i| i.open).collect(),
    };
    for (c, credit) in credits.iter().enumerate() {
        if let Some(contract) = &credit.earmark {
            for (d, debit) in debits.iter().enumerate() {
                if debit.contract.as_ref() == Some(contract) {
                    p.take(d, c);
                }
            }
        }
    }
    let free: Vec<usize> = (0..credits.len())
        .filter(|c| credits[*c].earmark.is_none())
        .collect();
    for (d, debit) in debits.iter().enumerate() {
        for &c in &free {
            if p.debits[d].is_zero() {
                break;
            }
            if SetOff::admits(&credits[c], debit) {
                p.take(d, c);
            }
        }
    }
    p
}

impl Pairing {
    fn take(&mut self, debit: usize, credit: usize) {
        let amount = self.debits[debit].min(self.credits[credit]);
        if amount > Decimal::ZERO {
            self.debits[debit] -= amount;
            self.credits[credit] -= amount;
            self.taken.push((debit, credit, amount));
        }
    }

    /// The pairs as clearings of the entry `key`, dated `on`.
    pub fn clearings(
        &self,
        key: &str,
        debits: &[Item],
        credits: &[Item],
        on: Date,
    ) -> Result<Vec<Clearing>, Refusal> {
        self.taken
            .iter()
            .map(|(d, c, taken)| {
                let (debit, credit) = (&debits[*d], &credits[*c]);
                Ok(Clearing::new(
                    format!("clear/{key}/{}/{}", debit.key, credit.key),
                    debit.posting,
                    credit.posting,
                    amount(*taken)?,
                    on,
                ))
            })
            .collect()
    }

    /// What stays open of the debits.
    pub fn owed(&self) -> Decimal {
        self.debits.iter().sum()
    }

    /// What stays open of the credits that are not kept for a contract: what may be paid out.
    pub fn free(&self, credits: &[Item]) -> Decimal {
        self.credits
            .iter()
            .zip(credits)
            .filter(|(_, i)| i.earmark.is_none())
            .map(|(rest, _)| *rest)
            .sum()
    }
}
