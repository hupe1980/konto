//! The Open Utility Stack's profiles as kontod reads and writes them. The published crates
//! know konto's own types only; the daemon maps the profile documents onto them and back,
//! and computes the profiles' digest.

pub mod bill;
pub mod catalogue;
mod common;
pub mod erasure;
pub mod event;
pub mod holder;
pub mod order;
pub mod outcome;
pub mod product;
pub mod rated;
pub mod section;
pub mod terms;

pub use bill::{BILL, Context, document};
pub(crate) use common::{contract_owner, line_id, own_reference, owned, to_producer};

/// The profiles' digest: `sha256:` and the SHA-256 of the document's RFC 8785 form.
///
/// # Errors
///
/// A refusal for a float or an integer beyond ±2^53.
pub fn digest(document: &serde_json::Value) -> Result<String, konto_core::Refusal> {
    Ok(format!("sha256:{}", konto_core::jcs::digest(document)?))
}
