//! # konto-ledger
//!
//! One ledger per creditor, on `doubleentry`'s append-only, hash-chained journal.
//!
//! - [`Books::post_bill`] books a sealed bill once: a receivable per contract (net plus its
//!   share of VAT), revenue per section, VAT per group, the bill number and digest attached,
//!   and the bill's prepaid payments cleared against it in the same batch.
//! - [`Books::receive`] books a payment; [`Books::review_allocation`] and
//!   [`Books::confirm_allocation`] apply it to open items: what the customer named first,
//!   then due before not yet due, the oldest first, equal due dates in proportion
//!   [BGB § 366 Abs. 1, 2] [TKG § 62 Abs. 3], the rest an open credit.
//! - A payment made for one contract settles that contract only, on a bill, in a debit run
//!   and by hand, and is never paid out, until [`Books::release`] frees it;
//!   [`Books::standing`] tells it apart from what the account owes.
//! - [`Books::post_receivable`] books an invoice another system numbered and sealed, or its
//!   cancellation, so it is owed, paid and dunned like one of konto's own.
//! - [`Books::statement`] is the Kontoauszug, one line per entry with a running balance;
//!   [`Books::claims`] hands the open items to `konto-collect`.
//! - [`Books::review_payouts`] and [`Books::confirm_payouts`] pay an account's open credit,
//!   net of its open debits, in one reviewed run; [`Books::return_payout`] books a returned
//!   transfer back as an open credit.
//! - [`Books::handover`] cuts an Übergabe for the general ledger: the journal since the
//!   previous one, mapped to the operator's accounts and summed; [`handover::check`]
//!   recomputes one without konto. A Gutschrift is booked as the creditor's expense and
//!   input VAT, a bill as revenue and output VAT.
//!
//! The books are in memory and need no clock; the service runs the same drafts against
//! persistent `doubleentry` storage. konto writes no memos, so the ledger draws no
//! randomness.

#![forbid(unsafe_code)]

mod allocate;
mod books;
mod claims;
mod collect;
pub mod extf;
pub mod handover;
mod import;
mod items;
mod pair;
mod payout;
mod receivable;
mod shares;
mod statement;

pub use allocate::{Allocation, MAX_TARGETS, Purpose, Target, allocate};
pub use books::{
    ALLOCATE, BookedPayment, Books, Item, Kept, PaymentReturn, Posted, Returned, Standing,
};
pub use claims::bill_posting;
pub use collect::{COLLECT, Cleared, Debit, Debtor, MAX_DEBITS};
pub use import::{
    Difference, MAX_IMPORT_ACCOUNTS, MAX_IMPORT_ITEMS, Opening, OpeningAccount, Proof, prove,
};
pub use items::{ItemDraft, bill_items};
pub use pair::SetOff;
pub use payout::{MAX_PAYOUTS, PAYOUT, Payee, Payout};
pub use receivable::{MAX_RECEIVABLE_ITEMS, Receivable, ReceivableItem};
pub use shares::Share;
pub use statement::{EntryKind, Statement, StatementLine, balance_de};

/// The side of an open item (debit: owed by the customer).
pub use doubleentry::prelude::Side;
