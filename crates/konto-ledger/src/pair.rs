//! Which open credit settles which open debit, decided in one place for direct debits,
//! payouts and what an account owes.
//!
//! A payment made for one contract settles that contract only [BGB § 366 Abs. 1]: it is
//! taken first, against that contract's debits, and what is left of it stays with it. Every
//! other credit settles what remains, in the order of the items.

use doubleentry::prelude::Clearing;
use konto_core::Refusal;
use rust_decimal::Decimal;
use time::Date;

use crate::books::{Item, amount};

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
    let mut at = 0;
    for d in 0..debits.len() {
        while at < free.len() && !p.debits[d].is_zero() {
            p.take(d, free[at]);
            if p.credits[free[at]].is_zero() {
                at += 1;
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

    /// What stays open of the credits that belong to no contract.
    pub fn free(&self, credits: &[Item]) -> Decimal {
        self.credits
            .iter()
            .zip(credits)
            .filter(|(_, i)| i.earmark.is_none())
            .map(|(rest, _)| *rest)
            .sum()
    }
}
