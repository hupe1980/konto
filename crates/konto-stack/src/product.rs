//! `product-lifecycle@1`: a product (a supply contract at one site, a line) changed state.
//!
//! konto keeps a product's account, state, sector, number and its `energy` extension. The
//! extension is carried as the engine wrote it and echoed into a suspension order; konto
//! never reads its meaning. Fields konto does not know are ignored.

use konto_core::{AccountId, ContractRef, Refusal};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::common::{Reason, ZonedDate, client_reference, extensions, id, invalid};

/// The profile name.
pub const PRODUCT_LIFECYCLE: &str = "product-lifecycle@1";

/// The largest `energy` extension konto keeps, in bytes of its JSON.
pub const MAX_ENERGY: usize = 4_096;

/// TMF637 `ProductStatusType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Created.
    Created,
    /// Waiting for activation.
    PendingActive,
    /// Active: the only state a suspension may name.
    Active,
    /// Suspended.
    Suspended,
    /// Waiting for termination.
    PendingTerminate,
    /// Terminated.
    Terminated,
    /// Cancelled.
    Cancelled,
    /// Aborted.
    Aborted,
}

impl State {
    /// The state as the profile writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::PendingActive => "pendingActive",
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::PendingTerminate => "pendingTerminate",
            Self::Terminated => "terminated",
            Self::Cancelled => "cancelled",
            Self::Aborted => "aborted",
        }
    }

    /// The state in German.
    #[must_use]
    pub const fn de(self) -> &'static str {
        match self {
            Self::Created => "angelegt",
            Self::PendingActive => "Beginn bestätigt",
            Self::Active => "aktiv",
            Self::Suspended => "gesperrt",
            Self::PendingTerminate => "gekündigt",
            Self::Terminated => "beendet",
            Self::Cancelled => "storniert",
            Self::Aborted => "abgebrochen",
        }
    }
}

#[derive(Debug, Deserialize)]
struct ProductRef {
    id: String,
    #[serde(default)]
    number: Option<String>,
    #[serde(default)]
    account: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Document {
    profile: String,
    #[serde(default)]
    client_reference: Option<String>,
    #[serde(default)]
    contract: Option<String>,
    product: ProductRef,
    state: State,
    #[serde(default)]
    previous_state: Option<State>,
    effective: ZonedDate,
    sector: String,
    #[serde(default)]
    reason: Option<Reason>,
    #[serde(default)]
    extensions: Option<Map<String, Value>>,
}

/// A product as konto keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    /// The engine's product id.
    pub id: String,
    /// The number a customer sees.
    pub number: Option<String>,
    /// konto's contract account, where the engine knows it.
    pub account: Option<AccountId>,
    /// The state.
    pub state: State,
    /// `electricity`, `gas`, `heat`, `water`, `telco`, `charging` or `other`.
    pub sector: String,
    /// The order that caused the change.
    pub client_reference: Option<String>,
    /// The contract it is supplied under, `<producer>:<kind>/<id>`.
    pub contract: Option<ContractRef>,
    /// The zone of its business dates, from `effective`.
    pub zone: String,
    /// The `energy` extension as JSON, at most [`MAX_ENERGY`] bytes.
    pub energy: Option<String>,
}

const SECTORS: [&str; 7] = [
    "electricity",
    "gas",
    "heat",
    "water",
    "telco",
    "charging",
    "other",
];
const TERMINATION: [&str; 4] = [
    "terminated-by-customer",
    "terminated-by-supplier",
    "withdrawn",
    "other",
];

/// Read a `product-lifecycle@1` document.
///
/// # Errors
///
/// [`konto_core::RefusalKind::EventInvalid`] for anything the profile does not allow.
pub fn receive(data: &Value) -> Result<Product, Refusal> {
    let d = Document::deserialize(data)
        .map_err(|e| invalid(format!("Das Dokument entspricht nicht dem Profil: {e}.")))?;
    if d.profile != PRODUCT_LIFECYCLE {
        return Err(invalid(format!("Unbekanntes Profil {}.", d.profile)));
    }
    if let Some(reference) = &d.client_reference {
        client_reference(reference)?;
    }
    id("Die Produkt-ID", &d.product.id, 128)?;
    if let Some(number) = &d.product.number {
        id("Die Produktnummer", number, 64)?;
    }
    let account = d.product.account.map(AccountId::new).transpose()?;
    let contract = d.contract.map(ContractRef::new).transpose()?;
    d.effective.check()?;
    if !SECTORS.contains(&d.sector.as_str()) {
        return Err(invalid(format!("Unbekannte Sparte {}.", d.sector)));
    }
    if d.state == State::Created && d.previous_state.is_some() {
        return Err(invalid("Ein angelegtes Produkt hat keinen vorigen Stand."));
    }
    if let Some(reason) = &d.reason {
        reason.check()?;
    }
    if d.state == State::PendingTerminate
        && !d
            .reason
            .as_ref()
            .is_some_and(|r| TERMINATION.contains(&r.code.as_str()))
    {
        return Err(invalid("Eine Kündigung nennt, wer gekündigt hat."));
    }
    extensions(d.extensions.as_ref())?;
    let energy = match d.extensions.as_ref().and_then(|e| e.get("energy")) {
        Some(energy) => {
            let text = serde_json::to_string(energy).map_err(|_| invalid("energy unlesbar"))?;
            if text.len() > MAX_ENERGY {
                return Err(invalid(format!(
                    "Die Erweiterung energy ist größer als {MAX_ENERGY} Byte."
                )));
            }
            Some(text)
        }
        None => None,
    };
    Ok(Product {
        id: d.product.id,
        number: d.product.number,
        account,
        state: d.state,
        sector: d.sector,
        client_reference: d.client_reference,
        contract,
        zone: d.effective.zone,
        energy,
    })
}
