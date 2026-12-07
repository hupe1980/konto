//! The Open Utility Stack's profiles as kontod reads and writes them. The published crates
//! know konto's own types only; the daemon maps the profile documents onto them and back,
//! and computes the profiles' digest.

pub mod bill;
pub mod catalogue;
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
