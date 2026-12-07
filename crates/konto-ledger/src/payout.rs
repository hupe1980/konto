//! Payouts: an account's open credit, net of its open debits, paid out by credit transfer.
//!
//! A run is reviewed, then confirmed: the review binds every open item it read and each
//! payee's payout-account revision, so a credit that changed or an account that was
//! re-entered since makes the confirmation stale. Confirming books, per account, the
//! debits cleared against the credits (oldest first) and an entry `payout/<id>` (receivable
//! to bank) that clears the rest, so no credit is paid twice. A transfer the bank returns
//! is booked back as a new open credit.

use doubleentry::Posting;
use doubleentry::prelude::{BatchItem, Clearing, EUR, Entry, Journal, PostingRef, Side};

/// The most items the ledger takes in one batch.
const MAX_BATCH: usize = Journal::<2>::MAX_BATCH;
use konto_core::{
    AccountId, Canon, Confirmation, Current, Digest, Read, Refusal, RefusalKind, Review, ReviewId,
    ReviewKey, confirm,
};
use rust_decimal::Decimal;
use serde::Serialize;
use time::Date;

use crate::books::{BANK, Books, Item, Posted, amount, ledger, receivable};

/// The review action name for a payout run.
pub const PAYOUT: &str = "payout";

/// At most this many payouts in one run.
pub const MAX_PAYOUTS: usize = 1_000;

/// An account to pay, with the revision of the payout account it is paid to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payee {
    /// The account.
    pub account: AccountId,
    /// The digest of the payout account as read (its revision, IBAN and name).
    pub revision: Digest,
}

/// One transfer of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Payout {
    /// `<run>-<nnnn>`, the transfer's end-to-end id.
    pub id: String,
    /// The account paid.
    pub account: AccountId,
    /// What is paid: open credit less open debits.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// The bills whose credit it pays, in item order; empty for a Guthaben from payments.
    pub bills: Vec<String>,
}

struct Plan {
    payout: Payout,
    credits: Vec<Item>,
    debits: Vec<Item>,
}

impl Books {
    /// What `account` would be paid now: its open credit less its open debits, when that is
    /// at least one cent.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn payable(&self, account: &AccountId) -> Result<Option<Decimal>, Refusal> {
        let (credit, debit) =
            self.items(account)?
                .iter()
                .fold((Decimal::ZERO, Decimal::ZERO), |(c, d), i| match i.side {
                    Side::Credit => (c + i.open, d),
                    Side::Debit => (c, d + i.open),
                });
        let net = credit - debit;
        Ok((net >= Decimal::new(1, 2)).then_some(net))
    }

    fn plan_payouts(&self, run: &ReviewId, payees: &[Payee]) -> Result<Vec<Plan>, Refusal> {
        if payees.len() > MAX_PAYOUTS {
            return Err(Refusal::new(
                RefusalKind::TooLarge,
                format!("Ein Auszahlungslauf umfasst höchstens {MAX_PAYOUTS} Konten."),
            ));
        }
        let mut plans = Vec::with_capacity(payees.len());
        for (n, payee) in payees.iter().enumerate() {
            let (credits, debits): (Vec<Item>, Vec<Item>) = self
                .items(&payee.account)?
                .into_iter()
                .partition(|i| i.side == Side::Credit);
            if credits.len() + debits.len() >= MAX_BATCH {
                return Err(Refusal::new(
                    RefusalKind::TooLarge,
                    format!(
                        "{} hat zu viele offene Posten für eine Auszahlung; bitte erst zuordnen.",
                        payee.account
                    ),
                )
                .about(payee.account.as_str()));
            }
            let net = credits.iter().map(|i| i.open).sum::<Decimal>()
                - debits.iter().map(|i| i.open).sum::<Decimal>();
            if net < Decimal::new(1, 2) {
                return Err(Refusal::new(
                    RefusalKind::NotBooked,
                    format!("Für {} ist kein Guthaben auszuzahlen.", payee.account),
                )
                .about(payee.account.as_str()));
            }
            let mut bills: Vec<String> = credits.iter().filter_map(|i| i.bill.clone()).collect();
            bills.dedup();
            plans.push(Plan {
                payout: Payout {
                    id: format!("{run}-{:04}", n + 1),
                    account: payee.account.clone(),
                    amount: net,
                    bills,
                },
                credits,
                debits,
            });
        }
        Ok(plans)
    }

    fn payout_binding(
        run: &ReviewId,
        on: Date,
        payees: &[Payee],
        plans: &[Plan],
    ) -> (Digest, Vec<Read>, Digest) {
        let mut request = Canon::new("konto/payout-request/v1");
        request.text(run.as_str()).date(on).len(payees.len());
        for payee in payees {
            request
                .text(payee.account.as_str())
                .digest_value(&payee.revision);
        }
        let mut reads = Vec::new();
        for plan in plans {
            for item in plan.credits.iter().chain(&plan.debits) {
                let mut c = Canon::new("konto/item/v1");
                c.text(&item.key).decimal(item.open).decimal(item.original);
                reads.push(Read {
                    id: format!("item:{}:{}", plan.payout.account, item.key),
                    revision: c.digest(),
                });
            }
        }
        let mut result = Canon::new("konto/payout/v1");
        result.len(plans.len());
        for plan in plans {
            result
                .text(&plan.payout.id)
                .text(plan.payout.account.as_str())
                .decimal(plan.payout.amount);
        }
        (request.digest(), reads, result.digest())
    }

    /// Review paying `payees` on `on` as run `run`: one transfer per account, bound to
    /// `actor`, the open items read and each payout account's revision.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::TooLarge`] past [`MAX_PAYOUTS`], [`RefusalKind::NotBooked`] for an
    /// account with nothing to pay, [`RefusalKind::OutsideBooks`].
    pub fn review_payouts(
        &self,
        key: &ReviewKey,
        run: ReviewId,
        actor: &str,
        on: Date,
        payees: &[Payee],
    ) -> Result<(Review, Vec<Payout>), Refusal> {
        self.within(on)?;
        let plans = self.plan_payouts(&run, payees)?;
        let (request, reads, result) = Self::payout_binding(&run, on, payees, &plans);
        let review = Review::issue(key, run, actor, PAYOUT, request, &reads, result);
        Ok((review, plans.into_iter().map(|p| p.payout).collect()))
    }

    /// Confirm a reviewed run and book it in one batch.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::StaleEvidence`] when an item or a payout account changed since the
    /// review; the review's own refusal kind when it was altered, foreign or used.
    pub fn confirm_payouts(
        &mut self,
        key: &ReviewKey,
        review: &Review,
        actor: &str,
        on: Date,
        payees: &[Payee],
        already_used: bool,
    ) -> Result<Vec<Payout>, Refusal> {
        if !review.verify(key) {
            return Err(Refusal::new(
                RefusalKind::ReviewNotIssuedHere,
                "Die Prüfung ist ungültig.",
            ));
        }
        self.within(on)?;
        let Ok(plans) = self.plan_payouts(&review.id, payees) else {
            return Err(stale());
        };
        let (request, reads, result) = Self::payout_binding(&review.id, on, payees, &plans);
        let current = Current {
            actor,
            action: PAYOUT,
            request,
            reads: &reads,
            result,
        };
        match confirm(key, review, &current, already_used) {
            Confirmation::Accepted => {}
            Confirmation::Stale => return Err(stale()),
            Confirmation::Refused(kind) => return Err(Refusal::new(kind, kind.hint_de())),
        }
        // The ledger takes at most `MAX_BATCH` items at once, so a run is booked in
        // batches that each hold whole accounts. A refusal after the first batch leaves the
        // books ahead of the store; the caller rebuilds them.
        let mut batch: Vec<BatchItem> = Vec::new();
        for plan in &plans {
            let items = self.payout_items(plan, on)?;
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
        Ok(plans.into_iter().map(|p| p.payout).collect())
    }

    /// One account's payout: debits cleared against credits oldest first, then the entry
    /// paying the rest and its clearings.
    fn payout_items(&mut self, plan: &Plan, on: Date) -> Result<Vec<BatchItem>, Refusal> {
        let id = &plan.payout.id;
        let path = receivable(&plan.payout.account);
        let key = format!("payout/{id}");
        let mut items: Vec<BatchItem> = Vec::new();
        let mut credits: Vec<(PostingRef, &str, Decimal)> = plan
            .credits
            .iter()
            .map(|i| (i.posting, i.key.as_str(), i.open))
            .collect();
        let mut at = 0;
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
        }
        let value = amount(plan.payout.amount)?;
        let entry = Entry::new(key.as_str(), on)
            .kind("payout")
            .posting(Posting::debit(path.as_str(), value, EUR).dimension("payout", id.as_str()))
            .posting(Posting::credit(BANK, value, EUR));
        let entry_id = self.journal.entry_id(&key).map_err(|e| ledger(&e))?;
        items.push(entry.into());
        for (posting, item, rest) in credits.into_iter().skip(at) {
            if rest.is_zero() {
                continue;
            }
            items.push(
                Clearing::new(
                    format!("clear/{key}/{item}"),
                    PostingRef::at(entry_id, 0),
                    posting,
                    amount(rest)?,
                    on,
                )
                .into(),
            );
        }
        Ok(items)
    }

    /// Book a transfer the bank returned: bank back to the account as an open credit,
    /// keyed by the payout. A retry returns the original receipt.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::NotBooked`] for a payout never booked, [`RefusalKind::OutsideBooks`],
    /// or a mapped ledger refusal.
    pub fn return_payout(
        &mut self,
        id: &str,
        account: &AccountId,
        value: Decimal,
        on: Date,
    ) -> Result<Posted, Refusal> {
        self.within(on)?;
        if self.journal.entry_by_key(format!("payout/{id}")).is_none() {
            return Err(Refusal::new(
                RefusalKind::NotBooked,
                format!("Die Auszahlung {id} ist nicht gebucht."),
            )
            .about(id));
        }
        let path = receivable(account);
        let value = amount(value)?;
        let entry = Entry::new(format!("payout-return/{id}"), on)
            .kind("payout-return")
            .posting(Posting::debit(BANK, value, EUR))
            .posting(Posting::credit(path.as_str(), value, EUR).dimension("payout-return", id));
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
        "Seit der Prüfung haben sich offene Posten oder Auszahlungskonten geändert.",
    )
}
