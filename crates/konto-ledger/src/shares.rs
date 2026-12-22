//! What a movement of money settled, per charge.
//!
//! The journal clears whole items: a contract's receivable or credit on one bill. Within an
//! item, a clearing settles the charges in line order, each up to what is still open of it;
//! a reset gives back exactly what its clearing took. One replay of the clearings in log
//! order therefore tells, for every clearing, the part of each charge, to the cent and
//! without a remainder rule. A return of a payment names the same parts its payment did.

use std::collections::BTreeMap;

use doubleentry::prelude::PostingRef;
use doubleentry::record::{ClearingAction, Record};
use konto_core::{ChargeId, ContractRef, PaymentId};
use rust_decimal::Decimal;

use crate::books::{Books, decimal};

/// The part of one charge a movement settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    /// The charge, as the bill's line names it.
    pub charge: ChargeId,
    /// Its contract.
    pub contract: ContractRef,
    /// The part settled, positive, to the cent.
    pub amount: Decimal,
}

/// One clearing of the journal, with the parts it settled on either side.
struct Applied {
    key: String,
    debit: PostingRef,
    credit: PostingRef,
    amount: Decimal,
    /// The parts of the debit item's charges, then of the credit item's.
    parts: [Vec<Share>; 2],
    /// The key of the reset that undid it.
    reset: Option<String>,
}

impl Books {
    /// Every clearing in log order, each with the parts of the charges it settled.
    fn replay(&self) -> Vec<Applied> {
        let mut open: BTreeMap<PostingRef, Vec<Decimal>> = self
            .charges
            .iter()
            .map(|(at, (_, parts))| (*at, parts.iter().map(|(_, v)| *v).collect()))
            .collect();
        let mut applied: Vec<Applied> = Vec::new();
        let mut at_position: BTreeMap<u64, usize> = BTreeMap::new();
        for leaf in self.journal.leaves() {
            let Ok(Record::Clearing(event)) = Record::<2>::decode(leaf.bytes) else {
                continue;
            };
            match event.action {
                ClearingAction::Apply {
                    key,
                    debit,
                    credit,
                    amount,
                } => {
                    let amount = decimal(amount);
                    let parts = [debit, credit].map(|side| self.fill(&mut open, side, amount));
                    at_position.insert(leaf.position, applied.len());
                    applied.push(Applied {
                        key: key.as_str().to_owned(),
                        debit,
                        credit,
                        amount,
                        parts,
                        reset: None,
                    });
                }
                ClearingAction::Reset { key, clearing } => {
                    let Some(&n) = at_position.get(&clearing) else {
                        continue;
                    };
                    let undone = &mut applied[n];
                    for (side, parts) in [undone.debit, undone.credit].iter().zip(&undone.parts) {
                        if let (Some(left), Some((_, charges))) =
                            (open.get_mut(side), self.charges.get(side))
                        {
                            for share in parts {
                                if let Some(i) =
                                    charges.iter().position(|(c, _)| *c == share.charge)
                                {
                                    left[i] += share.amount;
                                }
                            }
                        }
                    }
                    undone.reset = Some(key.as_str().to_owned());
                }
                _ => {}
            }
        }
        applied
    }

    /// Take `amount` from the charges of the item at `side`, in line order.
    fn fill(
        &self,
        open: &mut BTreeMap<PostingRef, Vec<Decimal>>,
        side: PostingRef,
        mut amount: Decimal,
    ) -> Vec<Share> {
        let (Some(left), Some((contract, charges))) =
            (open.get_mut(&side), self.charges.get(&side))
        else {
            return Vec::new();
        };
        let mut parts = Vec::new();
        for (i, (charge, _)) in charges.iter().enumerate() {
            let take = left[i].min(amount);
            if take > Decimal::ZERO {
                left[i] -= take;
                amount -= take;
                parts.push(Share {
                    charge: charge.clone(),
                    contract: contract.clone(),
                    amount: take,
                });
            }
            if amount.is_zero() {
                break;
            }
        }
        parts
    }

    /// The parts of the charges the payment `id` settles now.
    #[must_use]
    pub fn payment_shares(&self, id: &PaymentId) -> Vec<Share> {
        let Some(paid) = self.payment_posting(id) else {
            return Vec::new();
        };
        sum(self
            .replay()
            .into_iter()
            .filter(|a| a.credit == paid && a.reset.is_none())
            .flat_map(|a| a.parts.into_iter().next().unwrap_or_default()))
    }

    /// The parts of the charges the return of the payment `id` made owed again.
    #[must_use]
    pub fn returned_shares(&self, id: &PaymentId) -> Vec<Share> {
        let prefix = format!("payment-return/{id}/");
        sum(self
            .replay()
            .into_iter()
            .filter(|a| a.reset.as_deref().is_some_and(|k| k.starts_with(&prefix)))
            .flat_map(|a| a.parts.into_iter().next().unwrap_or_default()))
    }

    /// The parts of the credit charges the payout `id` paid.
    #[must_use]
    pub fn payout_shares(&self, id: &str) -> Vec<Share> {
        let Some(entry) = self.journal.entry_by_key(format!("payout/{id}")) else {
            return Vec::new();
        };
        let paid = PostingRef::at(entry.id(self.journal.id()), 0);
        sum(self
            .replay()
            .into_iter()
            .filter(|a| a.debit == paid && a.reset.is_none())
            .flat_map(|a| a.parts.into_iter().nth(1).unwrap_or_default()))
    }

    /// What the run booked under `entry` (`payout/<id>` or `debit/<id>`) netted: an open item
    /// cleared against a credit item, not against the run's own transfer. The amount netted,
    /// and the parts of the charges on both sides; an invoice from elsewhere names none.
    #[must_use]
    pub fn set_off_shares(&self, entry: &str) -> (Decimal, Vec<Share>) {
        self.set_offs_of(&[entry]).pop().unwrap_or_default()
    }

    /// [`Books::set_off_shares`] for each of a run's entries, reading the journal once.
    #[must_use]
    pub fn set_offs_of(&self, entries: &[&str]) -> Vec<(Decimal, Vec<Share>)> {
        let replayed = self.replay();
        entries
            .iter()
            .map(|entry| {
                let Some(own) = self.journal.entry_by_key(*entry) else {
                    return (Decimal::ZERO, Vec::new());
                };
                let own = own.id(self.journal.id());
                let prefix = format!("clear/{entry}/");
                let netted: Vec<&Applied> = replayed
                    .iter()
                    .filter(|a| {
                        a.key.starts_with(&prefix)
                            && a.reset.is_none()
                            && a.debit.entry != own
                            && a.credit.entry != own
                    })
                    .collect();
                let amount = netted.iter().map(|a| a.amount).sum();
                let parts = netted
                    .into_iter()
                    .flat_map(|a| a.parts.iter().flatten().cloned());
                (amount, sum(parts))
            })
            .collect()
    }
}

/// The parts per charge, in first-seen order.
fn sum(shares: impl Iterator<Item = Share>) -> Vec<Share> {
    let mut out: Vec<Share> = Vec::new();
    for s in shares {
        match out
            .iter_mut()
            .find(|o| o.charge == s.charge && o.contract == s.contract)
        {
            Some(o) => o.amount += s.amount,
            None => out.push(s),
        }
    }
    out
}
