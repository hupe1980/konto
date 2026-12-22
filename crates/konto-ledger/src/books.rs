//! One creditor's books: bills and payments booked on `doubleentry`, open items read back.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use doubleentry::prelude::{
    AccountKind, Amount, BalanceQuery, BatchItem, Clearing, Document, EUR, Entry, EntryId, Journal,
    LedgerId, PostingRef, Side,
};
use doubleentry::record::{ClearingAction, Record};
use doubleentry::{DimensionValue, Posting};
use konto_bill::{Bill, BillStatus, PaymentReceived};
use konto_core::{
    AccountId, Canon, ChargeId, Confirmation, ContractRef, CreditorId, Current, Digest, PaymentId,
    Read, Refusal, RefusalKind, Review, ReviewId, ReviewKey, confirm, day, format_date_de,
};
use rust_decimal::Decimal;
use time::{Date, Month};

use crate::allocate::{Allocation, Purpose, Target, allocate};
use crate::claims;
use crate::items::bill_items;
use crate::pair::{SetOff, pair};

pub(crate) const RECEIVABLES: &str = "Assets:Receivables";
pub(crate) const BANK: &str = "Assets:Bank";
pub(crate) const INCOME: &str = "Income";
pub(crate) const EXPENSES: &str = "Expenses";
pub(crate) const OUTPUT_VAT: &str = "Liabilities:VAT";
pub(crate) const INPUT_VAT: &str = "Assets:VAT:Input";

/// The dimension that names the contract a payment was made for.
const EARMARK: &str = "for";

/// The review action name for an allocation.
pub const ALLOCATE: &str = "allocate";

/// A booking's receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Posted {
    /// The entry's id in the books.
    pub entry: EntryId,
    /// Whether it was already booked (a retry).
    pub replayed: bool,
}

/// One open item of an account: a contract's receivable from a bill, or a credit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Stable key: `{bill}#{posting index}` for a bill's receivable, read back by
    /// [`crate::bill_posting`]; `payment/{id}`, `payout-return/{id}` or `entry/{entry}#{index}`
    /// otherwise.
    pub key: String,
    /// The bill, for a bill item.
    pub bill: Option<String>,
    /// The payment, for a payment credit.
    pub payment: Option<PaymentId>,
    /// The contract, for a bill item.
    pub contract: Option<ContractRef>,
    /// The due date (a payment's value date).
    pub due: Date,
    /// Debit: owed by the customer. Credit: owed to the customer.
    pub side: Side,
    /// The original amount, positive.
    pub original: Decimal,
    /// What is still open, positive.
    pub open: Decimal,
    /// The returned debit that reopened this item, with the bank's reason code.
    pub returned: Option<Returned>,
    /// Whether the item is the bank's fee for a returned debit.
    pub fee: bool,
    /// The contract a payment credit is kept for: it settles only that contract's items until
    /// it is released. Not set on what a contract itself is owed.
    pub earmark: Option<ContractRef>,
    /// Which debits a contract's own credit may settle; `None` for a debit and for a credit
    /// of no contract, which settles any.
    pub set_off: Option<SetOff>,
    pub(crate) posting: PostingRef,
}

impl Item {
    /// What a review read of the item: its amounts and whom it may settle.
    pub(crate) fn revision(&self) -> Digest {
        let mut c = Canon::new("konto/item/v1");
        c.text(&self.key).decimal(self.open).decimal(self.original);
        if let Some(contract) = &self.earmark {
            c.text(contract.as_str());
        }
        if let Some(rule) = self.set_off {
            c.text(rule.as_str());
        }
        c.digest()
    }
}

/// A payment as the books hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookedPayment {
    /// The account it was received on.
    pub account: AccountId,
    /// The value date.
    pub date: Date,
    /// What was received.
    pub amount: Decimal,
    /// What is not applied to any item yet.
    pub open: Decimal,
    /// The contract it was made for.
    pub contract: Option<ContractRef>,
    /// Whether what is open is no longer kept for that contract.
    pub released: bool,
    /// Its return, when it was taken back.
    pub returned: Option<PaymentReturn>,
}

/// Why and when a payment was taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentReturn {
    /// The bank's reason code, such as `FRAD`; `NARR` when a clerk took it back.
    pub code: String,
    /// The clerk's words, when a clerk took it back.
    pub text: Option<String>,
    /// The day of the return.
    pub on: Date,
}

/// What an account owes and what it is owed once credits settled what they may, and what is
/// kept for single contracts beside it. Owed and credit both stand when a credit may not be
/// set off against a debit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// What the customer owes after every credit settled what it may.
    pub owed: Decimal,
    /// The credit left to pay out.
    pub credit: Decimal,
    /// The payments kept for a contract that has nothing open left for them to settle.
    pub kept: Vec<Kept>,
}

impl Standing {
    /// One figure: what is owed, or, when nothing is, the credit as a negative amount (a
    /// Guthaben).
    #[must_use]
    pub fn balance(&self) -> Decimal {
        if self.owed > Decimal::ZERO || self.credit.is_zero() {
            self.owed
        } else {
            -self.credit
        }
    }
}

/// A payment, or what is left of it, kept for one contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The payment.
    pub payment: PaymentId,
    /// The contract it was made for.
    pub contract: ContractRef,
    /// The value date.
    pub on: Date,
    /// What is kept.
    pub amount: Decimal,
}

/// The debit whose return reopened an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Returned {
    /// The debit's id.
    pub debit: String,
    /// The bank's reason code, such as `AM04`.
    pub code: String,
    /// The day of the return.
    pub on: Date,
}

/// One creditor's books.
pub struct Books {
    pub(crate) journal: Journal,
    creditor: CreditorId,
    first: Date,
    last: Date,
    /// Invoices other systems sealed, by number.
    pub(crate) elsewhere: BTreeMap<String, crate::receivable::Elsewhere>,
    /// The account of each payment received.
    received: BTreeMap<PaymentId, AccountId>,
    /// Payments made for one contract that are free for any item again.
    released: BTreeSet<PaymentId>,
    /// Each contract's set-off rule, where its engine stated one.
    set_off: BTreeMap<ContractRef, SetOff>,
    /// Each bill item's contract and its charges' parts, by its posting.
    pub(crate) charges: BTreeMap<PostingRef, (ContractRef, Vec<(ChargeId, Decimal)>)>,
}

pub(crate) fn ledger(error: &doubleentry::Error) -> Refusal {
    let code = error.code().map_or_else(String::new, |c| format!(" [{c}]"));
    Refusal::new(
        RefusalKind::LedgerRejected,
        format!("Das Hauptbuch hat die Buchung abgelehnt{code}: {error}."),
    )
}

fn value(error: &doubleentry::error::ValueError, what: &str) -> Refusal {
    Refusal::new(
        RefusalKind::InvalidText,
        format!("{what} ist für das Hauptbuch ungültig: {error}."),
    )
}

/// An account-path segment: `%`, `:` and spaces escaped, so distinct ids stay distinct.
pub(crate) fn segment(text: &str) -> String {
    text.replace('%', "%25")
        .replace(':', "%3A")
        .replace(' ', "%20")
}

pub(crate) fn amount(value: Decimal) -> Result<Amount, Refusal> {
    let mut v = value.abs();
    if v.normalize().scale() > 2 {
        return Err(Refusal::new(
            RefusalKind::InvalidAmount,
            format!("{value} hat mehr als zwei Nachkommastellen."),
        ));
    }
    v.rescale(2);
    Amount::parse(&v.to_string()).map_err(|_| Refusal::overflow())
}

pub(crate) fn decimal(amount: Amount) -> Decimal {
    amount.to_string().parse().unwrap_or(Decimal::ZERO)
}

pub(crate) fn receivable(account: &AccountId) -> String {
    format!("{RECEIVABLES}:{}", segment(account.as_str()))
}

/// A bill's receivable posting and what is still open of it.
#[derive(Clone)]
struct Debit {
    index: u16,
    contract: ContractRef,
    open: Decimal,
}

impl Books {
    /// Books for `creditor` covering the calendar `years`.
    ///
    /// # Errors
    ///
    /// A refusal if the creditor id or the years are not valid for the ledger.
    pub fn new(creditor: &CreditorId, years: RangeInclusive<i32>) -> Result<Self, Refusal> {
        let outside = || Refusal::new(RefusalKind::OutsideBooks, "Ungültiger Jahresbereich.");
        let first =
            Date::from_calendar_date(*years.start(), Month::January, 1).map_err(|_| outside())?;
        let last =
            Date::from_calendar_date(*years.end(), Month::December, 31).map_err(|_| outside())?;
        if first > last {
            return Err(outside());
        }
        let id = LedgerId::new(format!(
            "konto/{}",
            creditor.as_str().replace([' ', '+'], "-")
        ))
        .map_err(|e| value(&e, "Der Gläubiger"))?;
        let mut journal = Journal::new(id);
        journal
            .declare_currency(EUR, 2, first)
            .map_err(|e| ledger(&e))?;
        for year in years {
            journal
                .define_months(year, 1..=12)
                .map_err(|e| ledger(&e))?;
        }
        journal
            .open(BANK, AccountKind::Asset, first)
            .map_err(|e| ledger(&e))?;
        Ok(Self {
            journal,
            creditor: creditor.clone(),
            first,
            last,
            elsewhere: BTreeMap::new(),
            received: BTreeMap::new(),
            released: BTreeSet::new(),
            set_off: BTreeMap::new(),
            charges: BTreeMap::new(),
        })
    }

    /// The creditor these books belong to.
    #[must_use]
    pub const fn creditor(&self) -> &CreditorId {
        &self.creditor
    }

    /// The journal's tree head as text (`size N root <hex>`): equal heads mean equal books.
    #[must_use]
    pub fn head(&self) -> String {
        self.journal.head().to_string()
    }

    /// The underlying journal, for proofs and exports.
    #[must_use]
    pub const fn journal(&self) -> &Journal {
        &self.journal
    }

    pub(crate) fn within(&self, date: Date) -> Result<(), Refusal> {
        if date < self.first || date > self.last {
            return Err(Refusal::new(
                RefusalKind::OutsideBooks,
                format!(
                    "Der {} liegt außerhalb der Bücher ({} bis {}).",
                    format_date_de(date),
                    format_date_de(self.first),
                    format_date_de(self.last)
                ),
            ));
        }
        Ok(())
    }

    pub(crate) fn ensure(&mut self, path: &str, kind: AccountKind) -> Result<(), Refusal> {
        if self.journal.account(path).is_none() {
            self.journal
                .open(path, kind, self.first)
                .map_err(|e| ledger(&e))?;
        }
        Ok(())
    }

    fn scope(&self, creditor: &CreditorId) -> Result<(), Refusal> {
        if creditor == &self.creditor {
            Ok(())
        } else {
            Err(Refusal::new(
                RefusalKind::ForeignInput,
                format!(
                    "Diese Bücher gehören zu {}, nicht zu {creditor}.",
                    self.creditor
                ),
            ))
        }
    }

    /// Book a sealed bill once: receivables per contract, revenue per section, VAT per
    /// group, the bill number and digest as its document, and its prepaid payments cleared
    /// against its items in the same batch. A retry returns the original receipt. A bill whose
    /// every amount is 0,00 € is a document without a booking: `None`.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotSealed`] for a preview, [`RefusalKind::NotBooked`] for a prepaid
    /// payment not received yet, [`RefusalKind::DuplicateId`] when an invoice from elsewhere
    /// has the number, [`RefusalKind::OutsideBooks`], or a mapped ledger refusal.
    pub fn post_bill(&mut self, bill: &Bill) -> Result<Option<Posted>, Refusal> {
        let BillStatus::Sealed { number } = &bill.status else {
            return Err(Refusal::new(
                RefusalKind::NotSealed,
                "Eine Vorschau wird nicht gebucht.",
            ));
        };
        let request = &bill.request;
        self.scope(&request.creditor)?;
        self.within(request.issue_date)?;
        let number = number.to_string();
        if self.is_elsewhere(&number) {
            return Err(crate::receivable::numbered_elsewhere(&number));
        }
        let key = format!("bill/{number}");
        if let Some(existing) = self.journal.entry_by_key(&key) {
            return Ok(Some(Posted {
                entry: existing.id(self.journal.id()),
                replayed: true,
            }));
        }
        let (entry, debits) = self.bill_entry(bill, &key, &number)?;
        if entry.postings().is_empty() {
            return Ok(None);
        }
        let bill_id = self.journal.entry_id(&key).map_err(|e| ledger(&e))?;
        let mut batch: Vec<BatchItem> = vec![entry.into()];
        batch.extend(self.prepaid_clearings(bill, &number, bill_id, &debits)?);
        // A retry was answered above from the stored entry, so this batch is always new.
        self.journal.batch(batch).map_err(|e| ledger(&e))?;
        // The entry posts the nonzero items first, in this order.
        let items = bill_items(bill)?.into_iter().filter(|i| !i.gross.is_zero());
        for (index, item) in (0u16..).zip(items) {
            self.charges.insert(
                PostingRef::at(bill_id, index),
                (item.contract, item.charges),
            );
        }
        Ok(Some(Posted {
            entry: bill_id,
            replayed: false,
        }))
    }

    /// The bill's entry and its debit receivable postings.
    fn bill_entry(
        &mut self,
        bill: &Bill,
        key: &str,
        number: &str,
    ) -> Result<(Entry, Vec<Debit>), Refusal> {
        let request = &bill.request;
        let items = bill_items(bill)?;
        let receivable = receivable(&request.account);
        self.ensure(&receivable, AccountKind::Asset)?;
        let self_billed = bill.self_billed();

        let document = Document::new("bill", number)
            .map_err(|e| value(&e, "Die Rechnungsnummer"))?
            .dated(request.issue_date)
            .with_sha256(*bill.digest.as_bytes());
        // A Gutschrift and a statement of charges not subject to VAT are booked like a bill
        // and named apart.
        let kind = if bill.self_billed() {
            "gutschrift"
        } else if bill.out_of_scope() {
            "statement"
        } else {
            "bill"
        };
        let mut entry = Entry::new(key, request.issue_date)
            .kind(kind)
            .document(document);
        let due = day::format(request.due_date);
        let mut debit_postings = Vec::new();
        let mut index: u16 = 0;
        for item in &items {
            if item.gross.is_zero() {
                continue;
            }
            let side = if item.gross > Decimal::ZERO {
                Posting::debit
            } else {
                Posting::credit
            };
            let posting = side(receivable.as_str(), amount(item.gross)?, EUR)
                .dimension("bill", number)
                .dimension("contract", item.contract.as_str())
                .dimension("due", due.as_str());
            entry = entry.posting(posting);
            if item.gross > Decimal::ZERO {
                debit_postings.push(Debit {
                    index,
                    contract: item.contract.clone(),
                    open: item.gross,
                });
            }
            index += 1;
        }
        for section in &bill.computed.sections {
            if section.net.is_zero() {
                continue;
            }
            // A Gutschrift is the creditor's purchase: an expense, not negative revenue.
            let (family, kind) = if self_billed {
                (EXPENSES, AccountKind::Expense)
            } else {
                (INCOME, AccountKind::Income)
            };
            let income = format!("{family}:{}", segment(section.key.as_str()));
            self.ensure(&income, kind)?;
            let side = if section.net > Decimal::ZERO {
                Posting::credit
            } else {
                Posting::debit
            };
            entry = entry.posting(side(income.as_str(), amount(section.net)?, EUR));
        }
        for group in &bill.computed.vat_groups {
            if group.tax.is_zero() {
                continue;
            }
            // The tax on a Gutschrift is the creditor's input VAT [UStG § 15 Abs. 1 Satz 1 Nr. 1],
            // which the VAT return states apart from output VAT.
            let (family, kind) = if self_billed {
                (INPUT_VAT, AccountKind::Asset)
            } else {
                (OUTPUT_VAT, AccountKind::Liability)
            };
            let vat = format!(
                "{family}:{}-{}",
                group.category,
                segment(&group.rate.normalize().to_string())
            );
            self.ensure(&vat, kind)?;
            let side = if group.tax > Decimal::ZERO {
                Posting::credit
            } else {
                Posting::debit
            };
            entry = entry.posting(side(vat.as_str(), amount(group.tax)?, EUR));
        }

        Ok((entry, debit_postings))
    }

    /// Clearings that apply the bill's prepaid payments to its debit items.
    fn prepaid_clearings(
        &self,
        bill: &Bill,
        number: &str,
        bill_id: EntryId,
        debit_postings: &[Debit],
    ) -> Result<Vec<BatchItem>, Refusal> {
        let request = &bill.request;
        let mut batch = Vec::new();
        let mut remaining = debit_postings.to_vec();
        let credits = self.credits(&request.account)?;
        // A payment made for one contract first: another could take what it is for.
        let (own, free): (Vec<_>, Vec<_>) =
            request.payments.iter().partition(|p| p.contract.is_some());
        for payment in own.into_iter().chain(free) {
            let open = credits.get(payment.id.as_str()).ok_or_else(|| {
                Refusal::new(
                    RefusalKind::NotBooked,
                    format!("Die Zahlung {} ist noch nicht gebucht.", payment.id),
                )
                .about(payment.id.as_str())
            })?;
            let targets: Vec<Target> = remaining
                .iter()
                .filter(|d| d.open > Decimal::ZERO)
                .filter(|d| open.earmark.as_ref().is_none_or(|c| *c == d.contract))
                .map(|d| Target {
                    key: d.index.to_string(),
                    bill: Some(number.to_owned()),
                    contract: None,
                    due: request.due_date,
                    open: d.open,
                })
                .collect();
            let wanted = payment.amount.min(open.open);
            if targets.is_empty() || wanted <= Decimal::ZERO {
                continue;
            }
            let allocation = allocate(wanted, &Purpose::None, &targets, request.issue_date)?;
            for (target, applied) in allocation.applied {
                let i: u16 = target.parse().map_err(|_| Refusal::overflow())?;
                remaining
                    .iter_mut()
                    .find(|d| d.index == i)
                    .ok_or_else(Refusal::overflow)?
                    .open -= applied;
                batch.push(
                    Clearing::new(
                        format!("clear/{}/{number}#{i}", payment.id),
                        PostingRef::at(bill_id, i),
                        open.posting,
                        amount(applied)?,
                        request.issue_date,
                    )
                    .into(),
                );
            }
        }
        Ok(batch)
    }

    /// Book a payment received: bank to the account's receivables, keyed by its id.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::ForeignInput`] for another creditor, [`RefusalKind::InvalidAmount`]
    /// for a non-positive amount or fractions of a cent, [`RefusalKind::OutsideBooks`], or a
    /// mapped ledger refusal.
    pub fn receive(&mut self, payment: &PaymentReceived) -> Result<Posted, Refusal> {
        self.scope(&payment.creditor)?;
        self.within(payment.date)?;
        if payment.amount <= Decimal::ZERO {
            return Err(Refusal::new(
                RefusalKind::InvalidAmount,
                format!("Die Zahlung {} braucht einen positiven Betrag.", payment.id),
            ));
        }
        payment.check_tax()?;
        let receivable = receivable(&payment.account);
        self.ensure(&receivable, AccountKind::Asset)?;
        let value = amount(payment.amount)?;
        let text: String = payment
            .description
            .chars()
            .take(DimensionValue::MAX_CHARS)
            .collect();
        let text = text.trim();
        let mut credit = Posting::credit(receivable.as_str(), value, EUR)
            .dimension("payment", payment.id.as_str());
        if !text.is_empty() {
            credit = credit.dimension("text", text);
        }
        if let Some(contract) = &payment.contract {
            credit = credit.dimension(EARMARK, contract.as_str());
        }
        let entry = Entry::new(format!("payment/{}", payment.id), payment.date)
            .kind("payment")
            .posting(Posting::debit(BANK, value, EUR))
            .posting(credit);
        let recorded = self.journal.record(entry).map_err(|e| ledger(&e))?;
        self.received
            .insert(payment.id.clone(), payment.account.clone());
        Ok(Posted {
            entry: recorded.id,
            replayed: recorded.replayed,
        })
    }

    /// State which debits `contract`'s credits may settle from now on; `false` when it was so
    /// already.
    pub fn set_off(&mut self, contract: &ContractRef, rule: SetOff) -> bool {
        let before = self.set_off_of(contract);
        self.set_off.insert(contract.clone(), rule);
        before != rule
    }

    /// `contract`'s set-off rule; its own contract when none was stated.
    #[must_use]
    pub fn set_off_of(&self, contract: &ContractRef) -> SetOff {
        self.set_off.get(contract).copied().unwrap_or_default()
    }

    /// The credit posting of the payment `id`.
    pub(crate) fn payment_posting(&self, id: &PaymentId) -> Option<PostingRef> {
        let entry = self.journal.entry_by_key(format!("payment/{id}"))?;
        Some(PostingRef::at(entry.id(self.journal.id()), 1))
    }

    /// Whether `account` was ever booked.
    #[must_use]
    pub fn knows(&self, account: &AccountId) -> bool {
        self.journal.account(receivable(account).as_str()).is_some()
    }

    /// The account's open items, debit and credit, in log order.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn items(&self, account: &AccountId) -> Result<Vec<Item>, Refusal> {
        let path = receivable(account);
        if self.journal.account(path.as_str()).is_none() {
            return Ok(vec![]);
        }
        let open = self
            .journal
            .open_items(path.as_str(), EUR, &BalanceQuery::all())
            .map_err(|e| ledger(&e))?;
        Ok(open
            .into_iter()
            .map(|o| {
                let dims: BTreeMap<&str, &str> = o
                    .dimensions
                    .iter()
                    .map(|(a, v)| (a.as_str(), v.as_str()))
                    .collect();
                let bill = dims.get("bill").map(|b| (*b).to_owned());
                let payment = dims.get("payment").and_then(|p| PaymentId::new(*p).ok());
                let returned = dims.get("returned").map(|debit| Returned {
                    debit: (*debit).to_owned(),
                    code: dims
                        .get("reason")
                        .map(|c| (*c).to_owned())
                        .unwrap_or_default(),
                    on: o.value_date,
                });
                let key = if let Some(r) = &returned {
                    format!("debit-return/{}#{}", r.debit, o.posting)
                } else if let Some(import) = dims.get("import") {
                    format!("import/{import}#{}", o.posting)
                } else {
                    match (&bill, &payment, dims.get("payout-return")) {
                        (Some(b), _, _) => claims::bill_key(b, o.posting),
                        (None, Some(p), _) => format!("payment/{p}"),
                        (None, None, Some(r)) => format!("payout-return/{r}"),
                        (None, None, None) => format!("entry/{}#{}", o.entry, o.posting),
                    }
                };
                let bill = bill.or_else(|| dims.get("of").map(|b| (*b).to_owned()));
                let contract = dims.get("contract").and_then(|c| ContractRef::new(*c).ok());
                let set_off = (o.side == Side::Credit && payment.is_none())
                    .then(|| contract.as_ref().map(|c| self.set_off_of(c)))
                    .flatten();
                let earmark = dims
                    .get(EARMARK)
                    .and_then(|c| ContractRef::new(*c).ok())
                    .filter(|_| payment.as_ref().is_none_or(|p| !self.released.contains(p)));
                Item {
                    key,
                    bill,
                    payment,
                    contract,
                    due: dims
                        .get("due")
                        .and_then(|d| day::parse(d))
                        .unwrap_or(o.value_date),
                    side: o.side,
                    original: decimal(o.original),
                    open: decimal(o.residual),
                    fee: dims.contains_key("fee"),
                    earmark,
                    set_off,
                    returned,
                    posting: o.posting_ref(),
                }
            })
            .collect())
    }

    /// What `account` owes once each payment made for one contract has settled that contract,
    /// and what is kept of those payments.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn standing(&self, account: &AccountId) -> Result<Standing, Refusal> {
        let (credits, debits): (Vec<Item>, Vec<Item>) = self
            .items(account)?
            .into_iter()
            .partition(|i| i.side == Side::Credit);
        let paired = pair(&debits, &credits);
        let kept = credits
            .iter()
            .zip(&paired.credits)
            .filter(|(_, rest)| !rest.is_zero())
            .filter_map(|(credit, rest)| {
                Some(Kept {
                    payment: credit.payment.clone()?,
                    contract: credit.earmark.clone()?,
                    on: credit.due,
                    amount: *rest,
                })
            })
            .collect();
        let (mut owed, mut credit) = (paired.owed(), paired.free(&credits));
        owed.rescale(2);
        credit.rescale(2);
        Ok(Standing { owed, credit, kept })
    }

    /// The payment `id` as booked; `None` when it never was.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn payment(&self, id: &PaymentId) -> Result<Option<BookedPayment>, Refusal> {
        let (Some(entry), Some(account)) = (
            self.journal.entry_by_key(format!("payment/{id}")),
            self.received.get(id),
        ) else {
            return Ok(None);
        };
        let parts = entry.parts();
        // `receive` books the bank first, then the account's receivables.
        let Some(credit) = parts.postings.get(1) else {
            return Ok(None);
        };
        let dim = |axis: &str| {
            credit
                .dimensions
                .iter()
                .find(|(a, _)| a.as_str() == axis)
                .map(|(_, v)| v.as_str())
        };
        let open = self
            .credits(account)?
            .get(id.as_str())
            .map_or(Decimal::new(0, 2), |i| i.open);
        let returned = self
            .journal
            .entry_by_key(format!("payment-return/{id}"))
            .and_then(|r| {
                let parts = r.parts();
                let posting = parts.postings.get(1)?;
                let dim = |axis: &str| {
                    posting
                        .dimensions
                        .iter()
                        .find(|(a, _)| a.as_str() == axis)
                        .map(|(_, v)| v.as_str().to_owned())
                };
                Some(PaymentReturn {
                    code: dim("reason")?,
                    text: dim("text"),
                    on: parts.booking_date,
                })
            });
        Ok(Some(BookedPayment {
            returned,
            date: parts.booking_date,
            amount: decimal(credit.amount),
            open,
            contract: dim(EARMARK).and_then(|c| ContractRef::new(c).ok()),
            released: self.released.contains(id),
            account: account.clone(),
        }))
    }

    /// Free what is left of a payment made for one contract, so it settles any item and can be
    /// paid out. Nothing is booked: the credit stays where it is. `false` when it was free
    /// already.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotBooked`] for a payment not booked, or booked for no contract.
    pub fn release(&mut self, id: &PaymentId) -> Result<bool, Refusal> {
        match self.payment(id)? {
            Some(BookedPayment {
                contract: Some(_), ..
            }) => Ok(self.released.insert(id.clone())),
            _ => Err(Refusal::new(
                RefusalKind::NotBooked,
                format!("Keine Zahlung {id}, die für einen Vertrag zurückgelegt ist."),
            )
            .about(id.as_str())),
        }
    }

    /// Take back the payment `id` once, on `on`, for the bank's reason `code` (`NARR` with a
    /// clerk's `text`): every clearing that applied it is reset, so what it settled is owed as
    /// before with its contract and due day, and a mirror of it takes what is left. A payout of
    /// it is owed again. The same return again is a replay.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotBooked`] for a payment never booked, [`RefusalKind::OutsideBooks`], or a
    /// mapped ledger refusal.
    pub fn return_payment(
        &mut self,
        id: &PaymentId,
        (code, text): (&str, Option<&str>),
        on: Date,
    ) -> Result<Posted, Refusal> {
        let key = format!("payment-return/{id}");
        if let Some(done) = self.journal.entry_by_key(&key) {
            return Ok(Posted {
                entry: done.id(self.journal.id()),
                replayed: true,
            });
        }
        self.within(on)?;
        let (Some(entry), Some(account)) = (
            self.journal.entry_by_key(format!("payment/{id}")),
            self.received.get(id).cloned(),
        ) else {
            return Err(Refusal::new(
                RefusalKind::NotBooked,
                format!("Die Zahlung {id} ist nicht gebucht."),
            )
            .about(id.as_str()));
        };
        let paid = PostingRef::at(entry.id(self.journal.id()), 1);
        let value = entry
            .parts()
            .postings
            .get(1)
            .map(|p| p.amount)
            .ok_or_else(|| ledger_gap(id))?;
        let mut batch: Vec<BatchItem> = self
            .clearings_of(paid)
            .into_iter()
            .map(|at| BatchItem::reset(format!("{key}/reset/{at}"), at, on))
            .collect();
        let mut debit = Posting::debit(receivable(&account).as_str(), value, EUR)
            .dimension("payment-return", id.as_str())
            .dimension("reason", code);
        if let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) {
            let text: String = text.chars().take(DimensionValue::MAX_CHARS).collect();
            debit = debit.dimension("text", text.trim());
        }
        let mirror = self.journal.entry_id(&key).map_err(|e| ledger(&e))?;
        batch.push(
            Entry::new(key.as_str(), on)
                .kind("payment-return")
                .posting(Posting::credit(BANK, value, EUR))
                .posting(debit)
                .into(),
        );
        batch.push(
            Clearing::new(
                format!("{key}/clear"),
                PostingRef::at(mirror, 1),
                paid,
                value,
                on,
            )
            .into(),
        );
        self.journal.batch(batch).map_err(|e| ledger(&e))?;
        self.released.remove(id);
        Ok(Posted {
            entry: mirror,
            replayed: false,
        })
    }

    /// The log positions of the clearings that apply `credit` and stand.
    fn clearings_of(&self, credit: PostingRef) -> Vec<u64> {
        let mut standing = BTreeSet::new();
        for leaf in self.journal.leaves() {
            let Ok(Record::Clearing(event)) = Record::<2>::decode(leaf.bytes) else {
                continue;
            };
            match event.action {
                ClearingAction::Apply { credit: c, .. } if c == credit => {
                    standing.insert(leaf.position);
                }
                ClearingAction::Reset { clearing, .. } => {
                    standing.remove(&clearing);
                }
                _ => {}
            }
        }
        standing.into_iter().collect()
    }

    /// Open payment credits of an account by payment id.
    fn credits(&self, account: &AccountId) -> Result<BTreeMap<String, Item>, Refusal> {
        Ok(self
            .items(account)?
            .into_iter()
            .filter_map(|i| Some((i.payment.clone()?.as_str().to_owned(), i)))
            .filter(|(_, i)| i.side == Side::Credit)
            .collect())
    }

    fn plan(
        &self,
        account: &AccountId,
        payment: &PaymentId,
        purpose: &Purpose,
        on: Date,
    ) -> Result<(Item, Vec<Item>, Allocation), Refusal> {
        self.within(on)?;
        let (mut credits, debits): (Vec<Item>, Vec<Item>) = self
            .items(account)?
            .into_iter()
            .partition(|i| i.side == Side::Credit);
        let credit = credits
            .iter()
            .position(|i| i.payment.as_ref() == Some(payment))
            .map(|at| credits.swap_remove(at))
            .ok_or_else(|| {
                Refusal::new(
                    RefusalKind::NotBooked,
                    format!("Die Zahlung {payment} hat keinen offenen Betrag."),
                )
                .about(payment.as_str())
            })?;

        let targets: Vec<Target> = debits
            .iter()
            .filter(|i| credit.earmark.is_none() || i.contract == credit.earmark)
            .map(|i| Target {
                key: i.key.clone(),
                bill: i.bill.clone(),
                contract: i.contract.clone(),
                due: i.due,
                open: i.open,
            })
            .collect();
        let allocation = allocate(credit.open, purpose, &targets, on)?;
        Ok((credit, debits, allocation))
    }

    fn binding(
        account: &AccountId,
        payment: &PaymentId,
        purpose: &Purpose,
        on: Date,
        credit: &Item,
        debits: &[Item],
        allocation: &Allocation,
    ) -> (Digest, Vec<Read>, Digest) {
        let mut request = Canon::new("konto/allocation-request/v1");
        request
            .text(account.as_str())
            .text(payment.as_str())
            .date(on);
        match purpose {
            Purpose::None => request.tag(0),
            Purpose::Bill(b) => request.tag(1).text(b),
            Purpose::Contract(c) => request.tag(2).text(c.as_str()),
        };
        let read = |i: &Item| Read {
            id: format!("item:{}", i.key),
            revision: i.revision(),
        };
        let reads = std::iter::once(credit).chain(debits).map(read).collect();
        let mut result = Canon::new("konto/allocation/v1");
        result.len(allocation.applied.len());
        for (key, amount) in &allocation.applied {
            result.text(key).decimal(*amount);
        }
        result.decimal(allocation.rest);
        (request.digest(), reads, result.digest())
    }

    /// Review allocating `payment`'s open amount on `on`: the allocation it would make,
    /// bound to `actor` and the open amounts it read.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotBooked`] when the payment has nothing open; as [`allocate`].
    #[allow(
        clippy::too_many_arguments,
        reason = "the review binds exactly these inputs"
    )]
    pub fn review_allocation(
        &self,
        key: &ReviewKey,
        id: ReviewId,
        actor: &str,
        account: &AccountId,
        payment: &PaymentId,
        purpose: &Purpose,
        on: Date,
    ) -> Result<(Review, Allocation), Refusal> {
        let (credit, debits, allocation) = self.plan(account, payment, purpose, on)?;
        let (request, reads, result) =
            Self::binding(account, payment, purpose, on, &credit, &debits, &allocation);
        Ok((
            Review::issue(key, id, actor, ALLOCATE, request, &reads, result),
            allocation,
        ))
    }

    /// Confirm a reviewed allocation and book its clearings in one batch.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::StaleEvidence`] when an open item changed since the review; the
    /// review's own refusal kind when it was altered, foreign, used or for another request.
    #[allow(
        clippy::too_many_arguments,
        reason = "confirm recomputes exactly what review bound"
    )]
    pub fn confirm_allocation(
        &mut self,
        key: &ReviewKey,
        review: &Review,
        actor: &str,
        account: &AccountId,
        payment: &PaymentId,
        purpose: &Purpose,
        on: Date,
        already_used: bool,
    ) -> Result<Allocation, Refusal> {
        if !review.verify(key) {
            return Err(Refusal::new(
                RefusalKind::ReviewNotIssuedHere,
                "Die Prüfung ist ungültig.",
            ));
        }
        let Ok((credit, debits, allocation)) = self.plan(account, payment, purpose, on) else {
            return Err(stale());
        };
        let (request, reads, result) =
            Self::binding(account, payment, purpose, on, &credit, &debits, &allocation);
        let current = Current {
            actor,
            action: ALLOCATE,
            request,
            reads: &reads,
            result,
        };
        match confirm(key, review, &current, already_used) {
            Confirmation::Accepted => {}
            Confirmation::Stale => return Err(stale()),
            Confirmation::Refused(kind) => return Err(Refusal::new(kind, kind.hint_de())),
        }
        let by_key: BTreeMap<&str, &Item> = debits.iter().map(|i| (i.key.as_str(), i)).collect();
        let mut batch: Vec<BatchItem> = Vec::with_capacity(allocation.applied.len());
        for (target, applied) in &allocation.applied {
            let item = by_key.get(target.as_str()).ok_or_else(stale)?;
            batch.push(
                Clearing::new(
                    format!("clear/{payment}/{target}/{}", review.id),
                    item.posting,
                    credit.posting,
                    amount(*applied)?,
                    on,
                )
                .into(),
            );
        }
        if !batch.is_empty() {
            self.journal.batch(batch).map_err(|e| ledger(&e))?;
        }
        Ok(allocation)
    }

    /// Replay the whole log and compare every derived table.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::LedgerRejected`] if the books are inconsistent.
    pub fn audit(&self) -> Result<(), Refusal> {
        self.journal.audit().map(|_| ()).map_err(|e| ledger(&e))
    }

    pub(crate) fn receivable_path(account: &AccountId) -> String {
        receivable(account)
    }
}

fn stale() -> Refusal {
    Refusal::new(
        RefusalKind::StaleEvidence,
        "Seit der Prüfung haben sich die offenen Posten geändert.",
    )
}

fn ledger_gap(id: &PaymentId) -> Refusal {
    Refusal::new(
        RefusalKind::LedgerRejected,
        format!("Die Buchung der Zahlung {id} hat keine Kontoposting."),
    )
}
