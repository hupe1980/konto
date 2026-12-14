//! `bill-section@1`: what a contract engine contributes to a bill, mapped to konto's
//! [`Section`], with the digest of the document as received.
//!
//! konto places the section and never edits it. The engine's `ordinal` is a preference
//! (ties break by key); a section without one goes last.

use konto_bill::{Fact, Section};
use konto_core::{ContractRef, Refusal, RefusalKind, SectionKey, TextBlock};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

/// The profile name.
pub const BILL_SECTION: &str = "bill-section@1";

/// The position of a section that states none.
const LAST: u32 = 99;

#[derive(Debug, Deserialize)]
struct SectionDocument {
    profile: String,
    key: String,
    producer: String,
    contract: String,
    #[serde(default)]
    #[expect(dead_code, reason = "the bill's period decides what it covers")]
    period: IgnoredAny,
    #[serde(default)]
    ordinal: Option<u32>,
    title: String,
    legal_basis: Vec<String>,
    #[serde(default)]
    facts: Vec<Fact>,
    blocks: Vec<TextBlock>,
    #[serde(default)]
    #[expect(dead_code, reason = "the engine's detail; konto must not read it")]
    extensions: IgnoredAny,
}

/// A received section: konto's section, the contract it is for, and the document's digest.
#[derive(Debug, Clone)]
pub struct Received {
    /// konto's section.
    pub section: Section,
    /// The contract it is for.
    pub contract: ContractRef,
    /// `sha256:` over the RFC 8785 form of the document as received.
    pub digest: String,
}

fn invalid(why: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::InvalidText, why)
}

impl Received {
    /// Refuse the section unless `engine` delivered it as its own: named as producer, for one
    /// of its contracts.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::ForeignContract`].
    pub fn owned_by(&self, engine: &str) -> Result<(), Refusal> {
        if self.section.producer != engine {
            return Err(Refusal::new(
                RefusalKind::ForeignContract,
                format!(
                    "Der Abschnitt {} nennt den Erzeuger {}; geliefert hat {engine}.",
                    self.section.key, self.section.producer
                ),
            )
            .about(self.section.key.to_string()));
        }
        super::owned(engine, self.contract.as_str())
    }
}

/// Map a `bill-section@1` document.
///
/// # Errors
///
/// A refusal when it is not a `bill-section@1` document or cannot be digested.
pub fn receive(document: &Value) -> Result<Received, Refusal> {
    let doc: SectionDocument = serde_json::from_value(document.clone())
        .map_err(|e| invalid(format!("Kein bill-section@1-Dokument: {e}.")))?;
    if doc.profile != BILL_SECTION {
        return Err(invalid(format!("Unbekanntes Profil {}.", doc.profile)));
    }
    Ok(Received {
        section: Section {
            key: SectionKey::new(doc.key.as_str())?,
            producer: doc.producer,
            ordinal: doc.ordinal.unwrap_or(LAST),
            title: doc.title,
            blocks: doc.blocks,
            facts: doc.facts,
            legal_basis: doc.legal_basis,
        },
        contract: ContractRef::new(doc.contract.as_str())?,
        digest: super::digest(document)?,
    })
}
