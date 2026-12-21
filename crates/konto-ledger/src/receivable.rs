//! An invoice another system numbered and sealed, taken over as a receivable: konto books
//! what the customer owes, the revenue and the VAT, and never renders or sends it.
//!
//! It is booked under the same key as konto's own bills, so one number names one invoice in
//! a creditor's books whoever sealed it. A cancellation is an invoice of its own, the exact
//! opposite of the one it names, and clears what is still open of it in the same batch.

use std::collections::BTreeMap;

use doubleentry::prelude::{
    AccountKind, BatchItem, Clearing, Document, EUR, Entry, PostingRef, Side,
};
use doubleentry::{DimensionValue, Posting};
use konto_core::{
    AccountId, Canon, ContractRef, Digest, Refusal, RefusalKind, SectionKey, day, format_date_de,
    format_eur_signed,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::books::{Books, INCOME, OUTPUT_VAT, Posted, amount, ledger, receivable, segment};

/// At most this many items on one invoice.
pub const MAX_RECEIVABLE_ITEMS: usize = 200;

/// The longest invoice number, in characters.
const MAX_NUMBER: usize = 64;

/// The VAT categories an item may name: EN 16931's codes.
const CATEGORIES: [&str; 5] = ["S", "Z", "E", "AE", "O"];

/// One contract's net and tax at one rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceivableItem {
    /// The contract that owes it.
    pub contract: ContractRef,
    /// The section its revenue is booked to.
    pub section: SectionKey,
    /// The VAT category: `S`, `Z`, `E`, `AE` or `O`.
    pub category: String,
    /// The VAT rate in percent; zero for every category but `S`.
    #[serde(with = "rust_decimal::serde::str")]
    pub rate: Decimal,
    /// The net amount; negative is owed to the customer.
    #[serde(with = "rust_decimal::serde::str")]
    pub net: Decimal,
    /// The tax on it.
    #[serde(with = "rust_decimal::serde::str")]
    pub tax: Decimal,
}

/// An invoice sealed elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receivable {
    /// Its number, as the customer reads it.
    pub number: String,
    /// The SHA-256 of the document that was sent, in hex, with or without `sha256:`.
    #[serde(deserialize_with = "digest")]
    pub digest: Digest,
    /// The contract account that owes it.
    pub account: AccountId,
    /// The issue date: its booking date.
    #[serde(with = "day")]
    pub issue_date: Date,
    /// When it falls due.
    #[serde(with = "day")]
    pub due_date: Date,
    /// Net and tax per contract, section and rate.
    pub items: Vec<ReceivableItem>,
    /// The sum of all net and tax amounts.
    #[serde(with = "rust_decimal::serde::str")]
    pub gross: Decimal,
    /// The mandate the invoice announced its direct debit under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mandate: Option<String>,
    /// The invoice this one cancels in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancels: Option<String>,
}

/// What the books remember of an invoice from elsewhere.
#[derive(Debug, Clone)]
pub(crate) struct Elsewhere {
    /// Everything it said: a repeat says the same.
    content: Digest,
    /// Its account and amounts: a cancellation has the exact opposite.
    legs: Digest,
    issued: Date,
    cancels: bool,
    cancelled_by: Option<String>,
}

fn invalid(kind: RefusalKind, receivable: &Receivable, message: String) -> Refusal {
    Refusal::new(kind, message).about(receivable.number.as_str())
}

fn digest<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Digest, D::Error> {
    let text = String::deserialize(deserializer)?;
    Digest::from_hex(text.strip_prefix("sha256:").unwrap_or(&text))
        .ok_or_else(|| serde::de::Error::custom("digest: 64 Hex-Zeichen erwartet"))
}

fn cents(value: Decimal) -> bool {
    value.normalize().scale() <= 2
}

impl Receivable {
    /// Whether the invoice is complete and adds up to the cent.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::InvalidId`] for a number or mandate that is empty, too long or has
    /// spaces at its ends; [`RefusalKind::DueBeforeIssue`]; [`RefusalKind::TooLarge`];
    /// [`RefusalKind::InvalidAmount`] naming what does not add up.
    pub fn check(&self) -> Result<(), Refusal> {
        for text in std::iter::once(&self.number)
            .chain(&self.mandate)
            .chain(&self.cancels)
        {
            if text.is_empty()
                || text.trim() != text
                || text.chars().count() > MAX_NUMBER
                || text.chars().any(char::is_control)
            {
                return Err(invalid(
                    RefusalKind::InvalidId,
                    self,
                    format!("„{text}“ ist keine gültige Nummer oder Mandatsreferenz."),
                ));
            }
        }
        if self.due_date < self.issue_date {
            return Err(invalid(
                RefusalKind::DueBeforeIssue,
                self,
                format!(
                    "Die Rechnung {} wäre vor ihrem Rechnungsdatum fällig.",
                    self.number
                ),
            ));
        }
        if self.items.len() > MAX_RECEIVABLE_ITEMS {
            return Err(invalid(
                RefusalKind::TooLarge,
                self,
                format!("Eine Rechnung hat höchstens {MAX_RECEIVABLE_ITEMS} Posten."),
            ));
        }
        let wrong = |message: String| Err(invalid(RefusalKind::InvalidAmount, self, message));
        // The tax per category and rate against its base. Rounding per line or per invoice
        // are both allowed, so the group may differ by one cent per item.
        let mut groups: BTreeMap<(&str, Decimal), (Decimal, Decimal, i64)> = BTreeMap::new();
        let mut sum = Decimal::ZERO;
        for item in &self.items {
            if !cents(item.net) || !cents(item.tax) {
                return wrong(format!(
                    "Die Beträge von {} sind nicht in ganzen Cent.",
                    item.contract
                ));
            }
            let taxed = item.category == "S";
            if !CATEGORIES.contains(&item.category.as_str())
                || taxed != (item.rate > Decimal::ZERO)
                || item.rate >= Decimal::ONE_HUNDRED
                || (!taxed && !item.tax.is_zero())
            {
                return wrong(format!(
                    "Steuerkategorie „{}“ mit {} % und {} Steuer passt nicht zusammen.",
                    item.category,
                    item.rate,
                    format_eur_signed(item.tax)
                ));
            }
            sum = sum
                .checked_add(item.net)
                .and_then(|s| s.checked_add(item.tax))
                .ok_or_else(Refusal::overflow)?;
            let group = groups
                .entry((item.category.as_str(), item.rate.normalize()))
                .or_default();
            group.0 += item.net;
            group.1 += item.tax;
            group.2 += 1;
        }
        for ((_, rate), (net, tax, items)) in &groups {
            let due = net.checked_mul(*rate).ok_or_else(Refusal::overflow)? / Decimal::ONE_HUNDRED;
            if (tax - due).abs() > Decimal::new(*items, 2) {
                return wrong(format!(
                    "{rate} % auf {} sind nicht {}.",
                    format_eur_signed(*net),
                    format_eur_signed(*tax)
                ));
            }
        }
        if sum != self.gross {
            return wrong(format!(
                "Die Posten ergeben {}, die Rechnung nennt {}.",
                format_eur_signed(sum),
                format_eur_signed(self.gross)
            ));
        }
        if self.items.iter().all(|i| (i.net + i.tax).is_zero()) {
            return wrong(format!(
                "Die Rechnung {} über 0,00 € braucht keine Buchung.",
                self.number
            ));
        }
        Ok(())
    }

    /// The digest of everything the invoice says.
    #[must_use]
    pub fn content(&self) -> Digest {
        let mut c = Canon::new("konto/receivable/v1");
        c.text(&self.number)
            .digest_value(&self.digest)
            .date(self.issue_date)
            .date(self.due_date)
            .decimal(self.gross.normalize())
            .option(self.mandate.as_deref(), |c, m| {
                c.text(m);
            })
            .option(self.cancels.as_deref(), |c, n| {
                c.text(n);
            })
            .digest_value(&self.legs(false));
        c.digest()
    }

    /// The digest of the account and its net and tax per contract, section and rate, in any
    /// order; `opposite` with every sign turned.
    fn legs(&self, opposite: bool) -> Digest {
        let mut legs: BTreeMap<(&str, &str, &str, Decimal), (Decimal, Decimal)> = BTreeMap::new();
        for item in &self.items {
            let leg = legs
                .entry((
                    item.contract.as_str(),
                    item.section.as_str(),
                    item.category.as_str(),
                    item.rate.normalize(),
                ))
                .or_default();
            leg.0 += item.net;
            leg.1 += item.tax;
        }
        let turned = |v: Decimal| if opposite { -v } else { v }.normalize();
        let mut c = Canon::new("konto/receivable-legs/v1");
        c.text(self.account.as_str()).len(legs.len());
        for ((contract, section, category, rate), (net, tax)) in legs {
            c.text(contract)
                .text(section)
                .text(category)
                .decimal(rate)
                .decimal(turned(net))
                .decimal(turned(tax));
        }
        c.digest()
    }

    /// The gross amount per contract, in the order the invoice names them.
    fn per_contract(&self) -> Vec<(&ContractRef, Decimal)> {
        let mut out: Vec<(&ContractRef, Decimal)> = Vec::new();
        for item in &self.items {
            let gross = item.net + item.tax;
            match out.iter_mut().find(|(c, _)| *c == &item.contract) {
                Some((_, sum)) => *sum += gross,
                None => out.push((&item.contract, gross)),
            }
        }
        out.retain(|(_, gross)| !gross.is_zero());
        out
    }
}

/// A posting of `value`: debit when positive.
fn signed(path: &str, value: Decimal) -> Result<Posting, Refusal> {
    let side = if value > Decimal::ZERO {
        Posting::debit
    } else {
        Posting::credit
    };
    Ok(side(path, amount(value)?, EUR))
}

impl Books {
    /// Whether `number` is an invoice another system sealed.
    #[must_use]
    pub fn is_elsewhere(&self, number: &str) -> bool {
        self.elsewhere.contains_key(number)
    }

    /// The invoice that cancelled `number`, when it is one from elsewhere and cancelled.
    #[must_use]
    pub fn cancelled_by(&self, number: &str) -> Option<&str> {
        self.elsewhere.get(number)?.cancelled_by.as_deref()
    }

    /// Whether `receivable` may cancel what it names.
    fn check_cancels(&self, receivable: &Receivable, number: &str) -> Result<(), Refusal> {
        let mismatch = |message: String| {
            Err(Refusal::new(RefusalKind::CancellationMismatch, message).about(number))
        };
        let Some(original) = self.elsewhere.get(number) else {
            return if self
                .journal
                .entry_by_key(format!("bill/{number}"))
                .is_some()
            {
                mismatch(format!(
                    "Die Rechnung {number} hat konto erstellt; sie wird mit einer Korrektur berichtigt."
                ))
            } else {
                Err(Refusal::new(
                    RefusalKind::NotBooked,
                    format!("Die stornierte Rechnung {number} ist nicht gebucht."),
                )
                .about(number))
            };
        };
        if let Some(by) = &original.cancelled_by {
            return mismatch(format!(
                "Die Rechnung {number} ist bereits mit {by} storniert."
            ));
        }
        if original.cancels {
            return mismatch(format!("{number} ist selbst ein Storno."));
        }
        if receivable.issue_date < original.issued {
            return mismatch(format!(
                "Das Storno {} liegt vor der Rechnung {number} vom {}.",
                receivable.number,
                format_date_de(original.issued)
            ));
        }
        if receivable.legs(true) != original.legs {
            return mismatch(format!(
                "Das Storno {} hebt die Rechnung {number} nicht genau auf: Konto, Verträge, Abschnitte, Steuersätze und Beträge müssen übereinstimmen.",
                receivable.number
            ));
        }
        Ok(())
    }

    /// Book an invoice sealed elsewhere once: receivables per contract, revenue per section,
    /// VAT per rate. A cancellation clears what is still open of the invoice it names in the
    /// same batch; what was paid stays as a credit. The same invoice again returns the
    /// original receipt.
    ///
    /// # Errors
    ///
    /// As [`Receivable::check`]; [`RefusalKind::DuplicateId`] when the number is taken by a
    /// bill of konto's own or by other content; [`RefusalKind::NotBooked`] or
    /// [`RefusalKind::CancellationMismatch`] for a cancellation;
    /// [`RefusalKind::OutsideBooks`], or a mapped ledger refusal.
    pub fn post_receivable(&mut self, receivable: &Receivable) -> Result<Posted, Refusal> {
        receivable.check()?;
        self.within(receivable.issue_date)?;
        let number = receivable.number.as_str();
        let key = format!("bill/{number}");
        let content = receivable.content();
        if let Some(booked) = self.journal.entry_by_key(&key) {
            return match self.elsewhere.get(number) {
                Some(known) if known.content == content => Ok(Posted {
                    entry: booked.id(self.journal.id()),
                    replayed: true,
                }),
                Some(_) => Err(taken(number, "mit anderem Inhalt gebucht")),
                None => Err(taken(number, "eine Rechnung, die konto erstellt hat")),
            };
        }
        if let Some(original) = &receivable.cancels {
            self.check_cancels(receivable, original)?;
        }
        let per_contract = receivable.per_contract();
        let entry = self.receivable_entry(receivable, &key, &per_contract)?;
        let id = self.journal.entry_id(&key).map_err(|e| ledger(&e))?;
        let mut batch: Vec<BatchItem> = vec![entry.into()];
        if let Some(original) = &receivable.cancels {
            let open = self.items(&receivable.account)?;
            for (index, (contract, gross)) in (0_u16..).zip(&per_contract) {
                let mut left = gross.abs();
                let opposite = if *gross < Decimal::ZERO {
                    Side::Debit
                } else {
                    Side::Credit
                };
                for item in &open {
                    if left.is_zero()
                        || item.bill.as_ref() != Some(original)
                        || item.contract.as_ref() != Some(contract)
                        || item.side != opposite
                        || item.fee
                    {
                        continue;
                    }
                    let applied = item.open.min(left);
                    left -= applied;
                    let own = PostingRef::at(id, index);
                    let (debit, credit) = match opposite {
                        Side::Debit => (item.posting, own),
                        Side::Credit => (own, item.posting),
                    };
                    batch.push(
                        Clearing::new(
                            format!("cancel/{number}#{index}/{}", item.key),
                            debit,
                            credit,
                            amount(applied)?,
                            receivable.issue_date,
                        )
                        .into(),
                    );
                }
            }
        }
        self.journal.batch(batch).map_err(|e| ledger(&e))?;
        if let Some(original) = receivable
            .cancels
            .as_ref()
            .and_then(|c| self.elsewhere.get_mut(c))
        {
            original.cancelled_by = Some(number.to_owned());
        }
        self.elsewhere.insert(
            number.to_owned(),
            Elsewhere {
                content,
                legs: receivable.legs(false),
                issued: receivable.issue_date,
                cancels: receivable.cancels.is_some(),
                cancelled_by: None,
            },
        );
        Ok(Posted {
            entry: id,
            replayed: false,
        })
    }

    fn receivable_entry(
        &mut self,
        invoice: &Receivable,
        key: &str,
        per_contract: &[(&ContractRef, Decimal)],
    ) -> Result<Entry, Refusal> {
        let path = receivable(&invoice.account);
        self.ensure(&path, AccountKind::Asset)?;
        let document = Document::new("bill", &invoice.number)
            .map_err(|e| {
                Refusal::new(
                    RefusalKind::InvalidId,
                    format!("Die Rechnungsnummer ist für das Hauptbuch ungültig: {e}."),
                )
            })?
            .dated(invoice.issue_date)
            .with_sha256(*invoice.digest.as_bytes());
        let kind = if invoice.cancels.is_some() {
            "cancellation"
        } else {
            "receivable"
        };
        let due = day::format(invoice.due_date);
        let mut entry = Entry::new(key, invoice.issue_date)
            .kind(kind)
            .document(document);
        for (contract, gross) in per_contract {
            let mut posting = signed(&path, *gross)?
                .dimension("bill", invoice.number.as_str())
                .dimension("contract", contract.as_str())
                .dimension("due", due.as_str());
            if let Some(original) = &invoice.cancels {
                posting = posting.dimension("cancels", original.as_str());
            }
            entry = entry.posting(posting);
        }
        let mut income: BTreeMap<String, Decimal> = BTreeMap::new();
        let mut vat: BTreeMap<String, Decimal> = BTreeMap::new();
        for item in &invoice.items {
            *income
                .entry(format!("{INCOME}:{}", segment(item.section.as_str())))
                .or_default() -= item.net;
            *vat.entry(format!(
                "{OUTPUT_VAT}:{}-{}",
                item.category,
                segment(&item.rate.normalize().to_string())
            ))
            .or_default() -= item.tax;
        }
        for (accounts, kind) in [(income, AccountKind::Income), (vat, AccountKind::Liability)] {
            for (path, value) in accounts.into_iter().filter(|(_, v)| !v.is_zero()) {
                self.ensure(&path, kind)?;
                entry = entry.posting(signed(&path, value)?);
            }
        }
        Ok(entry)
    }
}

fn taken(number: &str, by: &str) -> Refusal {
    Refusal::new(
        RefusalKind::DuplicateId,
        format!("Die Nummer {number} ist bereits vergeben: {by}."),
    )
    .about(number)
}

/// A bill of konto's own whose number another system already used.
pub(crate) fn numbered_elsewhere(number: &str) -> Refusal {
    taken(number, "eine Rechnung aus einem anderen System")
}

const _: () = assert!(MAX_NUMBER <= DimensionValue::MAX_CHARS);
