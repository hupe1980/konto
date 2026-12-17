//! Open items as collection claims, so dunning runs on booked facts.

use std::collections::BTreeMap;

use doubleentry::prelude::Side;
use konto_collect::{Claim, ClaimState, ReturnedDebit};
use konto_core::{AccountId, ClaimId, Refusal};

use crate::books::Books;

/// The key of a bill's receivable posting: the bill number and the posting's index in the
/// bill's entry. Every other open item's key starts with a prefix (`payment/`,
/// `payout-return/`, `debit-return/`, `import/`, `entry/`), so a key reads back unambiguously.
pub(crate) fn bill_key(bill: &str, posting: u16) -> String {
    format!("{bill}#{posting}")
}

/// The bill and posting index a claim key names; `None` for a key that is not a bill's
/// receivable. Read from the last `#`, since a bill number is the operator's text.
#[must_use]
pub fn bill_posting(key: &str) -> Option<(&str, u16)> {
    if [
        "payment/",
        "payout-return/",
        "entry/",
        "debit-return/",
        "import/",
    ]
    .iter()
    .any(|p| key.starts_with(p))
    {
        return None;
    }
    let (bill, index) = key.rsplit_once('#')?;
    if bill.is_empty() || index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((bill, index.parse().ok()?))
}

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
                    returned: item.returned.as_ref().map(|r| ReturnedDebit {
                        debit: r.debit.clone(),
                        code: r.code.clone(),
                        on: r.on,
                    }),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{bill_key, bill_posting};

    #[test]
    fn a_bill_key_reads_back() {
        assert_eq!(
            bill_posting(&bill_key("R-2027-000042", 2)),
            Some(("R-2027-000042", 2))
        );
        assert_eq!(
            bill_posting(&bill_key("R#7", 0)),
            Some(("R#7", 0)),
            "from the last #"
        );
    }

    #[test]
    fn other_keys_name_no_bill() {
        for key in [
            "payment/p-1",
            "payout-return/r-1",
            "entry/e-1#0",
            "R-1",
            "#0",
            "R-1#",
            "R-1#+1",
            "R-1#x",
            "R-1#65536",
        ] {
            assert_eq!(bill_posting(key), None, "{key}");
        }
    }
}
