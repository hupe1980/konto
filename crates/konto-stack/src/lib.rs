//! # konto-stack
//!
//! konto's side of the Open Utility Stack's contracts. The published crates know konto's
//! own types only; this crate maps the stack's profile documents onto them and back, and
//! computes the stack's digest. Only kontod depends on it.

#![forbid(unsafe_code)]

pub mod bill;
mod common;
pub mod erasure;
pub mod event;
pub mod jcs;
pub mod order;
pub mod product;
pub mod rated;
pub mod section;
pub mod terms;

pub use bill::{BILL, Context, document};
pub use jcs::{canonical, digest};
