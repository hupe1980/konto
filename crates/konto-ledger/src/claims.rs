//! Open items as collection claims, so dunning runs on booked facts.

use std::collections::BTreeMap;

use doubleentry::prelude::Side;
use konto_collect::{Claim, ClaimState};
use konto_core::{AccountId, ClaimId, Refusal};

use crate::books::Books;

impl Books {
    /// One claim per open contract item of `account`: a debit owes, a credit on a contract
    /// is a negative claim. Unapplied payment credits are not claims. `states` is the
    /// caller's dispute register, keyed by item key; items not in it are open.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal, or an invalid id.
    pub fn claims(
        &self,
        account: &AccountId,
        states: &BTreeMap<String, ClaimState>,
    ) -> Result<Vec<Claim>, Refusal> {
        self.items(account)?
            .into_iter()
            .filter_map(|item| {
                let contract = item.contract.clone()?;
                Some((item, contract))
            })
            .map(|(item, contract)| {
                Ok(Claim {
                    id: ClaimId::new(item.key.as_str())?,
                    account: account.clone(),
                    creditor: self.creditor().clone(),
                    contract,
                    amount: if item.side == Side::Debit {
                        item.open
                    } else {
                        -item.open
                    },
                    due: item.due,
                    state: states.get(&item.key).copied().unwrap_or(ClaimState::Open),
                })
            })
            .collect()
    }
}
