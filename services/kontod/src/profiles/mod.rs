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

/// `document` as a profile's `T`; `what` names it in the refusal, which names the member.
///
/// # Errors
///
/// [`RefusalKind::DocumentInvalid`] with the member's path, such as `party: unknown field …`.
pub(crate) fn parse<'a, T: serde::Deserialize<'a>>(
    document: &'a serde_json::Value,
    what: &str,
) -> Result<T, konto_core::Refusal> {
    serde_path_to_error::deserialize(document).map_err(|e| {
        let at = e.path().to_string();
        let why = e.into_inner();
        let why = if at == "." {
            why.to_string()
        } else {
            format!("{at}: {why}")
        };
        konto_core::Refusal::new(
            konto_core::RefusalKind::DocumentInvalid,
            format!("{what} entspricht nicht dem Profil: {why}."),
        )
    })
}

/// The profiles' digest: `sha256:` and the SHA-256 of the document's RFC 8785 form.
///
/// # Errors
///
/// A refusal for a float or an integer beyond ±2^53.
pub fn digest(document: &serde_json::Value) -> Result<String, konto_core::Refusal> {
    Ok(format!("sha256:{}", konto_core::jcs::digest(document)?))
}
