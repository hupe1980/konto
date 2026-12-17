//! # konto-core
//!
//! The vocabulary every konto crate shares: identifiers, periods, German money formatting,
//! refusals with German messages, the canonical encoding and its digest, and the
//! review-then-confirm primitive.
//!
//! konto is the customer account of a multi-utility. It holds **accounts, not contracts**:
//! the sector contract, its rating and its law stay in the producers that send konto priced
//! charges.
//!
//! This crate is sans I/O: no clock, socket, file, environment, random source or float.
//! Time, identifiers and keys are inputs, so it also runs in a browser.

#![forbid(unsafe_code)]

pub mod canon;
pub mod date;
pub mod id;
pub mod jcs;
pub mod local;
pub mod money;
pub mod period;
pub mod quantity;
pub mod reason;
pub mod refusal;
pub mod review;
pub mod target;
pub mod text;

pub use canon::{Canon, Digest};
pub use date::format_date_de;
pub use id::{
    AccountId, ChargeId, ClaimId, ContractRef, CreditorId, PaymentId, ReviewId, ReviewerId,
    SectionKey, SiteId,
};
pub use money::{format_eur, format_eur_signed};
pub use period::{Period, day, day_list, day_option};
pub use quantity::{format_decimal_de, unit_label};
pub use reason::{ends_mandate, reason_de, reason_label};
pub use refusal::{Refusal, RefusalKind};
pub use review::{Confirmation, Current, Read, Review, ReviewKey, confirm};
pub use target::{is_target_day, next_target_day};
pub use text::TextBlock;

/// Decimal, re-exported so callers use the same type konto computes with.
pub use rust_decimal::Decimal;
