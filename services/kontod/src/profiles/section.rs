//! `bill-section@1`: what a contract engine contributes to a bill, mapped to konto's
//! [`Section`], with the digest of the document as received.
//!
//! konto places the section and never edits it. The engine's `ordinal` is a preference
//! (ties break by key); a section without one goes last. The norm a fact or a text names
//! (`basis`) is covered by the document's digest and not printed: the section's own
//! `legal_basis` is.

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
    facts: Vec<FactDocument>,
    blocks: Vec<BlockDocument>,
    #[serde(default)]
    #[expect(dead_code, reason = "the engine's detail; konto must not read it")]
    extensions: IgnoredAny,
}

/// The longest `basis`, in characters.
const MAX_BASIS: usize = 80;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactDocument {
    id: String,
    label: String,
    value: String,
    #[serde(default)]
    basis: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockDocument {
    id: String,
    text: String,
    #[serde(default)]
    basis: Option<String>,
}

/// Refuse a `basis` the profile would not take.
fn check_basis(id: &str, basis: Option<&str>) -> Result<(), Refusal> {
    match basis {
        Some(norm) if norm.chars().count() > MAX_BASIS || norm.chars().any(char::is_control) => {
            Err(invalid(format!(
                "Die Rechtsgrundlage (basis) von „{id}“ hat höchstens {MAX_BASIS} Zeichen ohne Steuerzeichen."
            )))
        }
        _ => Ok(()),
    }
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
    let facts = doc
        .facts
        .into_iter()
        .map(|f| {
            check_basis(&f.id, f.basis.as_deref())?;
            Ok(Fact {
                id: f.id,
                label: f.label,
                value: f.value,
            })
        })
        .collect::<Result<_, Refusal>>()?;
    let blocks = doc
        .blocks
        .into_iter()
        .map(|b| {
            check_basis(&b.id, b.basis.as_deref())?;
            Ok(TextBlock {
                id: b.id,
                text: b.text,
            })
        })
        .collect::<Result<_, Refusal>>()?;
    Ok(Received {
        section: Section {
            key: SectionKey::new(doc.key.as_str())?,
            producer: doc.producer,
            ordinal: doc.ordinal.unwrap_or(LAST),
            title: doc.title,
            blocks,
            facts,
            legal_basis: doc.legal_basis,
        },
        contract: ContractRef::new(doc.contract.as_str())?,
        digest: super::digest(document)?,
    })
}
