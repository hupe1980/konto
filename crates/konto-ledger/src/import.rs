//! The import of another ledger: each account's open items on a cut-off day, proven against
//! the balances the old ledger states before anything is booked.
//!
//! An account's items are booked as one opening entry, `import/<id>/<account>`, against
//! `Equity:Opening`; each item keeps its contract and due day, so dunning and direct debits
//! treat it like any other.

use std::collections::BTreeSet;

use doubleentry::prelude::{AccountKind, EUR, Entry};
use doubleentry::{DimensionValue, Posting};
use konto_core::{AccountId, ContractRef, Refusal, RefusalKind, day, format_eur_signed};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::books::{Books, Posted, amount, ledger, receivable};

/// The account opening balances are booked against.
pub(crate) const OPENING: &str = "Equity:Opening";

/// At most this many accounts in one import.
pub const MAX_IMPORT_ACCOUNTS: usize = 10_000;

/// At most this many items of one account.
pub const MAX_IMPORT_ITEMS: usize = 1_000;

/// One open item from the old ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    /// The old ledger's key of the item, unique within the account.
    pub key: String,
    /// The contract it belongs to; without one it is never dunned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<ContractRef>,
    /// When it falls or fell due.
    #[serde(with = "day")]
    pub due: Date,
    /// Positive: the customer owes it. Negative: owed to the customer.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// What it was, as the old ledger names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// One account of an import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningAccount {
    /// The contract account.
    pub account: AccountId,
    /// What the old ledger says the account owes; negative is a Guthaben.
    #[serde(with = "rust_decimal::serde::str")]
    pub balance: Decimal,
    /// Its open items.
    pub items: Vec<Opening>,
}

/// One account whose items do not add up to its balance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Difference {
    /// The account.
    pub account: AccountId,
    /// The balance stated.
    #[serde(with = "rust_decimal::serde::str")]
    pub balance: Decimal,
    /// The sum of its items.
    #[serde(with = "rust_decimal::serde::str")]
    pub items: Decimal,
}

/// The proof of an import: every account and the total add up to the cent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proof {
    /// The accounts.
    pub accounts: usize,
    /// The items.
    pub items: usize,
    /// The sum of all balances, equal to the stated total.
    #[serde(with = "rust_decimal::serde::str")]
    pub total: Decimal,
}

fn cents(value: Decimal) -> bool {
    value.normalize().scale() <= 2
}

/// The sum of `account`'s items, each key once and each amount in cents and non-zero.
fn item_sum(account: &OpeningAccount) -> Result<Decimal, Refusal> {
    if account.items.len() > MAX_IMPORT_ITEMS {
        return Err(Refusal::new(
            RefusalKind::TooLarge,
            format!(
                "{} hat mehr als {MAX_IMPORT_ITEMS} offene Posten.",
                account.account
            ),
        )
        .about(account.account.as_str()));
    }
    let mut keys = BTreeSet::new();
    let mut items_sum = Decimal::ZERO;
    for item in &account.items {
        if !keys.insert(item.key.as_str()) {
            return Err(Refusal::new(
                RefusalKind::DuplicateId,
                format!(
                    "Der Posten {} steht zweimal bei {}.",
                    item.key, account.account
                ),
            )
            .about(account.account.as_str()));
        }
        if item.amount.is_zero() || !cents(item.amount) {
            return Err(Refusal::new(
                RefusalKind::InvalidAmount,
                format!(
                    "Der Posten {} von {} braucht einen Betrag in Cent ungleich null.",
                    item.key, account.account
                ),
            )
            .about(account.account.as_str()));
        }
        items_sum += item.amount;
    }
    Ok(items_sum)
}

/// Prove `accounts` against `total`: each account's items sum to its balance, the balances
/// to the total, every amount in cents and non-zero, every account and item key once.
///
/// # Errors
///
/// [`RefusalKind::ImportUnbalanced`] naming every account that differs (its subject lists
/// them, comma-separated) or the total; [`RefusalKind::DuplicateId`],
/// [`RefusalKind::InvalidAmount`] or [`RefusalKind::TooLarge`] for a malformed import.
pub fn prove(accounts: &[OpeningAccount], total: Decimal) -> Result<Proof, Refusal> {
    if accounts.len() > MAX_IMPORT_ACCOUNTS {
        return Err(Refusal::new(
            RefusalKind::TooLarge,
            format!("Eine Übernahme umfasst höchstens {MAX_IMPORT_ACCOUNTS} Konten."),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut differences = Vec::new();
    let mut sum = Decimal::ZERO;
    let mut items = 0;
    for account in accounts {
        if !seen.insert(account.account.as_str()) {
            return Err(Refusal::new(
                RefusalKind::DuplicateId,
                format!(
                    "Das Konto {} steht zweimal in der Übernahme.",
                    account.account
                ),
            )
            .about(account.account.as_str()));
        }
        let items_sum = item_sum(account)?;
        items += account.items.len();
        if !cents(account.balance) || items_sum != account.balance {
            differences.push(Difference {
                account: account.account.clone(),
                balance: account.balance,
                items: items_sum,
            });
        }
        sum += account.balance;
    }
    if !differences.is_empty() {
        let named: Vec<String> = differences
            .iter()
            .map(|d| {
                format!(
                    "{} (Saldo {}, Posten {})",
                    d.account,
                    format_eur_signed(d.balance),
                    format_eur_signed(d.items)
                )
            })
            .collect();
        let subjects: Vec<&str> = differences.iter().map(|d| d.account.as_str()).collect();
        return Err(Refusal::new(
            RefusalKind::ImportUnbalanced,
            format!(
                "Die Posten stimmen nicht mit dem Saldo überein: {}. Nichts wurde übernommen.",
                named.join("; ")
            ),
        )
        .about(subjects.join(",")));
    }
    if sum != total {
        return Err(Refusal::new(
            RefusalKind::ImportUnbalanced,
            format!(
                "Die Salden ergeben {}, die Übernahme nennt {}. Nichts wurde übernommen.",
                format_eur_signed(sum),
                format_eur_signed(total)
            ),
        ));
    }
    Ok(Proof {
        accounts: accounts.len(),
        items,
        total,
    })
}

impl Books {
    /// Book `account`'s opening items of import `id` on `on`, once. A retry returns the
    /// original receipt.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::ImportConflict`] when the account already holds bookings,
    /// [`RefusalKind::OutsideBooks`], or a mapped ledger refusal.
    pub fn open_account(
        &mut self,
        id: &str,
        on: Date,
        account: &OpeningAccount,
    ) -> Result<Option<Posted>, Refusal> {
        self.within(on)?;
        if account.items.is_empty() {
            return Ok(None);
        }
        let key = format!("import/{id}/{}", account.account);
        let path = receivable(&account.account);
        if self.journal.entry_by_key(&key).is_none()
            && self.journal.account(path.as_str()).is_some()
        {
            return Err(Refusal::new(
                RefusalKind::ImportConflict,
                format!("{} hat bereits Buchungen in konto.", account.account),
            )
            .about(account.account.as_str()));
        }
        self.ensure(&path, AccountKind::Asset)?;
        self.ensure(OPENING, AccountKind::Equity)?;
        let mut entry = Entry::new(key, on).kind("import");
        for item in &account.items {
            let value = amount(item.amount)?;
            let mut posting = if item.amount > Decimal::ZERO {
                Posting::debit(path.as_str(), value, EUR)
            } else {
                Posting::credit(path.as_str(), value, EUR)
            }
            .dimension("import", id)
            .dimension("item", item.key.as_str())
            .dimension("due", day::format(item.due).as_str());
            if let Some(contract) = &item.contract {
                posting = posting.dimension("contract", contract.as_str());
            }
            if let Some(text) = &item.text {
                let text: String = text.chars().take(DimensionValue::MAX_CHARS).collect();
                if !text.trim().is_empty() {
                    posting = posting.dimension("text", text.trim());
                }
            }
            entry = entry.posting(posting);
        }
        let net: Decimal = account.items.iter().map(|i| i.amount).sum();
        if net > Decimal::ZERO {
            entry = entry.posting(Posting::credit(OPENING, amount(net)?, EUR));
        } else if net < Decimal::ZERO {
            entry = entry.posting(Posting::debit(OPENING, amount(net)?, EUR));
        }
        let recorded = self.journal.record(entry).map_err(|e| ledger(&e))?;
        Ok(Some(Posted {
            entry: recorded.id,
            replayed: recorded.replayed,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, amount: &str) -> Opening {
        Opening {
            key: key.into(),
            contract: Some(ContractRef::new("mako:strom/V-1").unwrap()),
            due: day::parse("2026-12-15").unwrap(),
            amount: amount.parse().unwrap(),
            text: Some("Abschlag Dezember".into()),
        }
    }

    fn account(id: &str, balance: &str, items: Vec<Opening>) -> OpeningAccount {
        OpeningAccount {
            account: AccountId::new(id).unwrap(),
            balance: balance.parse().unwrap(),
            items,
        }
    }

    #[test]
    fn an_import_that_adds_up_is_proven() {
        let accounts = [
            account("A", "80.00", vec![item("1", "100.00"), item("2", "-20.00")]),
            account("B", "0", vec![]),
        ];
        let proof = prove(&accounts, "80".parse().unwrap()).unwrap();
        assert_eq!((proof.accounts, proof.items), (2, 2));
    }

    #[test]
    fn every_differing_account_is_named_and_the_total_checked() {
        let accounts = [
            account("A", "80.01", vec![item("1", "80.00")]),
            account("B", "5.00", vec![item("1", "5.00")]),
            account("C", "1.00", vec![item("1", "2.00")]),
        ];
        let refusal = prove(&accounts, "86.01".parse().unwrap()).unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::ImportUnbalanced);
        assert_eq!(refusal.subject.as_deref(), Some("A,C"));
        let ok = [account("A", "80.00", vec![item("1", "80.00")])];
        let refusal = prove(&ok, "80.01".parse().unwrap()).unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::ImportUnbalanced);
    }

    #[test]
    fn a_booked_import_opens_the_items_once() {
        let creditor = konto_core::CreditorId::new("sw").unwrap();
        let mut books = Books::new(&creditor, 2026..=2027).unwrap();
        let on = day::parse("2026-12-31").unwrap();
        let a = account("A", "80.00", vec![item("1", "100.00"), item("2", "-20.00")]);
        let first = books.open_account("I-1", on, &a).unwrap().unwrap();
        assert!(!first.replayed);
        assert!(books.open_account("I-1", on, &a).unwrap().unwrap().replayed);
        let items = books.items(&a.account).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.key.starts_with("import/I-1#")));
        let refusal = books.open_account("I-2", on, &a).unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::ImportConflict);
        books.audit().unwrap();
    }
}
