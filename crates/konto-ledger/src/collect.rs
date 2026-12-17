//! Direct debits: an account's announced, due debits, net of its open credits, collected.
//!
//! A run is reviewed, then confirmed: the review binds every open item it read, the bills
//! each debtor's pre-notification covers and each mandate's revision, so a payment, a new
//! bill or a changed mandate since makes the confirmation stale. Confirming books, per
//! account, the credits cleared against the collected items (oldest first) and an entry
//! `debit/<id>` (bank to receivable) on the collection day that clears the rest. A debit the
//! bank rejects or returns is booked back once as `debit-return/<id>`: every item it cleared
//! is open again with its contract and due day, the bank's fee is an item of its own.

use doubleentry::Posting;
use doubleentry::prelude::{BatchItem, Clearing, EUR, Entry, Journal, PostingRef, Side};
use konto_core::{
    AccountId, Canon, Confirmation, ContractRef, Current, Digest, Read, Refusal, RefusalKind,
    Review, ReviewId, ReviewKey, confirm, day,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::books::{BANK, Books, Item, Posted, amount, ledger, receivable};

/// The most items the ledger takes in one batch.
const MAX_BATCH: usize = Journal::<2>::MAX_BATCH;

/// The review action name for a debit run.
pub const COLLECT: &str = "collect";

/// At most this many debits in one run.
pub const MAX_DEBITS: usize = 1_000;

/// An account to debit: the bills its pre-notification covers and its mandate's revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Debtor {
    /// The account.
    pub account: AccountId,
    /// The digest of the mandate as read (reference, IBAN, holder, signature day).
    pub revision: Digest,
    /// The bills whose items may be collected: they named this mandate and were issued at
    /// least the pre-notification period before the collection day.
    pub bills: Vec<String>,
}

/// An item a debit cleared, and by how much, so a return reopens exactly it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cleared {
    /// The item's key.
    pub key: String,
    /// Its bill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bill: Option<String>,
    /// Its contract.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<ContractRef>,
    /// Its due day.
    #[serde(with = "day")]
    pub due: Date,
    /// What the debit took of it.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// One direct debit of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Debit {
    /// `<run>-<nnnn>`, the debit's end-to-end id.
    pub id: String,
    /// The account debited.
    pub account: AccountId,
    /// What is collected: the announced, due items less open credits.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// The bills collected, in item order.
    pub bills: Vec<String>,
    /// The items the debit itself clears.
    pub cleared: Vec<Cleared>,
}

struct Plan {
    debit: Debit,
    debits: Vec<Item>,
    credits: Vec<Item>,
}

impl Books {
    /// The announced items of `account` due by `collection` and its open credits.
    fn collectable_items(
        &self,
        account: &AccountId,
        bills: &[String],
        collection: Date,
    ) -> Result<(Vec<Item>, Vec<Item>), Refusal> {
        let (credits, debits): (Vec<Item>, Vec<Item>) = self
            .items(account)?
            .into_iter()
            .filter(|i| {
                i.side == Side::Credit
                    || (i.returned.is_none()
                        && i.due <= collection
                        && i.bill.as_ref().is_some_and(|b| bills.contains(b)))
            })
            .partition(|i| i.side == Side::Credit);
        Ok((debits, credits))
    }

    /// What a run on `collection` would collect from `account`: its announced items due by
    /// then less its open credits, when that is at least one cent.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn collectable(
        &self,
        account: &AccountId,
        bills: &[String],
        collection: Date,
    ) -> Result<Option<Decimal>, Refusal> {
        let (debits, credits) = self.collectable_items(account, bills, collection)?;
        let net = debits.iter().map(|i| i.open).sum::<Decimal>()
            - credits.iter().map(|i| i.open).sum::<Decimal>();
        Ok((net >= Decimal::new(1, 2)).then_some(net))
    }

    /// Whether `account` holds an open item a returned debit reopened.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn has_returned(&self, account: &AccountId) -> Result<bool, Refusal> {
        Ok(self.items(account)?.iter().any(|i| i.returned.is_some()))
    }

    fn plan_collections(
        &self,
        run: &ReviewId,
        collection: Date,
        debtors: &[Debtor],
    ) -> Result<Vec<Plan>, Refusal> {
        if debtors.len() > MAX_DEBITS {
            return Err(Refusal::new(
                RefusalKind::TooLarge,
                format!("Ein Lastschriftlauf umfasst höchstens {MAX_DEBITS} Konten."),
            ));
        }
        let mut plans = Vec::with_capacity(debtors.len());
        for (n, debtor) in debtors.iter().enumerate() {
            let (mut debits, credits) =
                self.collectable_items(&debtor.account, &debtor.bills, collection)?;
            debits.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.key.cmp(&b.key)));
            if debits.len() + credits.len() >= MAX_BATCH {
                return Err(Refusal::new(
                    RefusalKind::TooLarge,
                    format!(
                        "{} hat zu viele offene Posten für eine Lastschrift; bitte erst zuordnen.",
                        debtor.account
                    ),
                )
                .about(debtor.account.as_str()));
            }
            let net = debits.iter().map(|i| i.open).sum::<Decimal>()
                - credits.iter().map(|i| i.open).sum::<Decimal>();
            if net < Decimal::new(1, 2) {
                return Err(Refusal::new(
                    RefusalKind::NotBooked,
                    format!("Von {} ist nichts einzuziehen.", debtor.account),
                )
                .about(debtor.account.as_str()));
            }
            let mut bills: Vec<String> = debits.iter().filter_map(|i| i.bill.clone()).collect();
            bills.dedup();
            let cleared = Self::split(&debits, &credits)
                .into_iter()
                .filter(|(_, rest)| !rest.is_zero())
                .map(|(item, rest)| Cleared {
                    key: item.key.clone(),
                    bill: item.bill.clone(),
                    contract: item.contract.clone(),
                    due: item.due,
                    amount: rest,
                })
                .collect();
            plans.push(Plan {
                debit: Debit {
                    id: format!("{run}-{:04}", n + 1),
                    account: debtor.account.clone(),
                    amount: net,
                    bills,
                    cleared,
                },
                debits,
                credits,
            });
        }
        Ok(plans)
    }

    /// Each debit item with what is left of it once the credits are applied, oldest first.
    fn split<'a>(debits: &'a [Item], credits: &[Item]) -> Vec<(&'a Item, Decimal)> {
        let mut credit: Decimal = credits.iter().map(|i| i.open).sum();
        debits
            .iter()
            .map(|item| {
                let take = credit.min(item.open);
                credit -= take;
                (item, item.open - take)
            })
            .collect()
    }

    fn collect_binding(
        run: &ReviewId,
        on: Date,
        collection: Date,
        debtors: &[Debtor],
        plans: &[Plan],
    ) -> (Digest, Vec<Read>, Digest) {
        let mut request = Canon::new("konto/collect-request/v1");
        request
            .text(run.as_str())
            .date(on)
            .date(collection)
            .len(debtors.len());
        for debtor in debtors {
            request
                .text(debtor.account.as_str())
                .digest_value(&debtor.revision)
                .len(debtor.bills.len());
            for bill in &debtor.bills {
                request.text(bill);
            }
        }
        let mut reads = Vec::new();
        for plan in plans {
            for item in plan.debits.iter().chain(&plan.credits) {
                let mut c = Canon::new("konto/item/v1");
                c.text(&item.key).decimal(item.open).decimal(item.original);
                reads.push(Read {
                    id: format!("item:{}:{}", plan.debit.account, item.key),
                    revision: c.digest(),
                });
            }
        }
        let mut result = Canon::new("konto/collect/v1");
        result.len(plans.len());
        for plan in plans {
            result
                .text(&plan.debit.id)
                .text(plan.debit.account.as_str())
                .decimal(plan.debit.amount);
        }
        (request.digest(), reads, result.digest())
    }

    /// Review collecting from `debtors` on `collection` as run `run`, decided on `on`: one
    /// debit per account, bound to `actor`, the items read, the bills and each mandate.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::TooLarge`] past [`MAX_DEBITS`], [`RefusalKind::NotBooked`] for an
    /// account with nothing to collect, [`RefusalKind::OutsideBooks`].
    pub fn review_collections(
        &self,
        key: &ReviewKey,
        run: ReviewId,
        actor: &str,
        (on, collection): (Date, Date),
        debtors: &[Debtor],
    ) -> Result<(Review, Vec<Debit>), Refusal> {
        self.within(collection)?;
        let plans = self.plan_collections(&run, collection, debtors)?;
        let (request, reads, result) = Self::collect_binding(&run, on, collection, debtors, &plans);
        let review = Review::issue(key, run, actor, COLLECT, request, &reads, result);
        Ok((review, plans.into_iter().map(|p| p.debit).collect()))
    }

    /// Confirm a reviewed run and book it, dated on the collection day.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::StaleEvidence`] when an item, a bill or a mandate changed since the
    /// review; the review's own refusal kind when it was altered, foreign or used.
    pub fn confirm_collections(
        &mut self,
        key: &ReviewKey,
        review: &Review,
        actor: &str,
        (on, collection): (Date, Date),
        debtors: &[Debtor],
    ) -> Result<Vec<Debit>, Refusal> {
        if !review.verify(key) {
            return Err(Refusal::new(
                RefusalKind::ReviewNotIssuedHere,
                "Die Prüfung ist ungültig.",
            ));
        }
        self.within(collection)?;
        let Ok(plans) = self.plan_collections(&review.id, collection, debtors) else {
            return Err(stale());
        };
        let (request, reads, result) =
            Self::collect_binding(&review.id, on, collection, debtors, &plans);
        let current = Current {
            actor,
            action: COLLECT,
            request,
            reads: &reads,
            result,
        };
        match confirm(key, review, &current, false) {
            Confirmation::Accepted => {}
            Confirmation::Stale => return Err(stale()),
            Confirmation::Refused(kind) => return Err(Refusal::new(kind, kind.hint_de())),
        }
        // As payouts: batches that each hold whole accounts; a refusal after the first leaves
        // the books ahead of the store, and the caller rebuilds them.
        let mut batch: Vec<BatchItem> = Vec::new();
        for plan in &plans {
            let items = self.debit_items(plan, collection)?;
            if batch.len() + items.len() > MAX_BATCH {
                self.journal
                    .batch(std::mem::take(&mut batch))
                    .map_err(|e| ledger(&e))?;
            }
            batch.extend(items);
        }
        if !batch.is_empty() {
            self.journal.batch(batch).map_err(|e| ledger(&e))?;
        }
        Ok(plans.into_iter().map(|p| p.debit).collect())
    }

    /// One account's debit: credits cleared against the items oldest first, then the entry
    /// collecting the rest and its clearings.
    fn debit_items(&mut self, plan: &Plan, on: Date) -> Result<Vec<BatchItem>, Refusal> {
        let id = &plan.debit.id;
        let path = receivable(&plan.debit.account);
        let key = format!("debit/{id}");
        let mut items: Vec<BatchItem> = Vec::new();
        let mut credits: Vec<(PostingRef, &str, Decimal)> = plan
            .credits
            .iter()
            .map(|i| (i.posting, i.key.as_str(), i.open))
            .collect();
        let mut at = 0;
        let mut rests = Vec::with_capacity(plan.debits.len());
        for debit in &plan.debits {
            let mut open = debit.open;
            while open > Decimal::ZERO && at < credits.len() {
                let take = open.min(credits[at].2);
                items.push(
                    Clearing::new(
                        format!("clear/{key}/{}/{}", debit.key, credits[at].1),
                        debit.posting,
                        credits[at].0,
                        amount(take)?,
                        on,
                    )
                    .into(),
                );
                open -= take;
                credits[at].2 -= take;
                if credits[at].2.is_zero() {
                    at += 1;
                }
            }
            rests.push((debit, open));
        }
        let value = amount(plan.debit.amount)?;
        let entry = Entry::new(key.as_str(), on)
            .kind("debit")
            .posting(Posting::debit(BANK, value, EUR))
            .posting(Posting::credit(path.as_str(), value, EUR).dimension("debit", id.as_str()));
        let entry_id = self.journal.entry_id(&key).map_err(|e| ledger(&e))?;
        items.push(entry.into());
        for (debit, rest) in rests {
            if rest.is_zero() {
                continue;
            }
            items.push(
                Clearing::new(
                    format!("clear/{key}/{}", debit.key),
                    debit.posting,
                    PostingRef::at(entry_id, 1),
                    amount(rest)?,
                    on,
                )
                .into(),
            );
        }
        Ok(items)
    }

    /// Book a debit the bank rejected or returned, once: every item it cleared open again
    /// with its contract and due day, and the bank's `fee` as an item of its own, both naming
    /// the reason `code`. A retry returns the original receipt.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotBooked`] for a debit never booked or without items,
    /// [`RefusalKind::InvalidAmount`] for a negative fee, [`RefusalKind::OutsideBooks`], or a
    /// mapped ledger refusal (another return of the same debit with other figures).
    pub fn return_debit(
        &mut self,
        id: &str,
        account: &AccountId,
        cleared: &[Cleared],
        (fee, code): (Decimal, &str),
        on: Date,
    ) -> Result<Posted, Refusal> {
        self.within(on)?;
        if self.journal.entry_by_key(format!("debit/{id}")).is_none() || cleared.is_empty() {
            return Err(Refusal::new(
                RefusalKind::NotBooked,
                format!("Die Lastschrift {id} ist nicht gebucht."),
            )
            .about(id));
        }
        if fee < Decimal::ZERO {
            return Err(Refusal::new(
                RefusalKind::InvalidAmount,
                "Die Rücklastschriftgebühr ist nicht negativ.",
            ));
        }
        let path = receivable(account);
        let reopened = |posting: Posting, contract: Option<&ContractRef>, due: Date| {
            let posting = posting
                .dimension("returned", id)
                .dimension("reason", code)
                .dimension("due", day::format(due).as_str());
            match contract {
                Some(c) => posting.dimension("contract", c.as_str()),
                None => posting,
            }
        };
        let mut entry = Entry::new(format!("debit-return/{id}"), on).kind("debit-return");
        let mut total = Decimal::ZERO;
        for item in cleared {
            let mut posting = reopened(
                Posting::debit(path.as_str(), amount(item.amount)?, EUR),
                item.contract.as_ref(),
                item.due,
            );
            if let Some(bill) = &item.bill {
                posting = posting.dimension("of", bill.as_str());
            }
            entry = entry.posting(posting);
            total += item.amount;
        }
        if fee > Decimal::ZERO {
            let first = cleared.first().and_then(|c| c.contract.as_ref());
            entry = entry.posting(
                reopened(Posting::debit(path.as_str(), amount(fee)?, EUR), first, on)
                    .dimension("fee", "return"),
            );
            total += fee;
        }
        let entry = entry.posting(Posting::credit(BANK, amount(total)?, EUR));
        let recorded = self.journal.record(entry).map_err(|e| ledger(&e))?;
        Ok(Posted {
            entry: recorded.id,
            replayed: recorded.replayed,
        })
    }
}

fn stale() -> Refusal {
    Refusal::new(
        RefusalKind::StaleEvidence,
        "Seit der Prüfung haben sich offene Posten, Rechnungen oder Mandate geändert.",
    )
}
