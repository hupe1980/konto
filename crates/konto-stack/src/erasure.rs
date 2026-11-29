//! `erasure@1`: konto as the emitter. konto holds the party, account and bank data of every
//! sector, so when it erases an account it names every engine's contract reference for it,
//! says what it keeps, and collects the engines' confirmations.
//!
//! konto keeps the sealed bills and the books. Treating an issued invoice as a
//! Buchungsbeleg, it keeps the bills eight years [AO § 147 Abs. 3 Satz 1, Abs. 1 Nr. 4]
//! [HGB § 257 Abs. 4 Satz 1, Abs. 1 Nr. 4] and the books ten [AO § 147 Abs. 3 Satz 1,
//! Abs. 1 Nr. 1] [HGB § 257 Abs. 4 Satz 1, Abs. 1 Nr. 1], each counted from the end of the
//! calendar year of the last bill or booking [AO § 147 Abs. 4] [HGB § 257 Abs. 5].

use std::collections::BTreeSet;

use konto_core::{Refusal, RefusalKind};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};

/// The profile name.
pub const ERASURE: &str = "erasure@1";

/// Why konto erases: the profile's `basis`.
pub const BASES: [&str; 6] = [
    "request",
    "retention-ended",
    "consent-withdrawn",
    "objection",
    "order",
    "other",
];

/// What konto erased an account's personal data for, and what it keeps.
#[derive(Debug, Clone)]
pub struct Erased<'a> {
    /// The contract account.
    pub account: &'a str,
    /// Every engine contract the account had, as `<producer>:<kind>/<id>`.
    pub contracts: BTreeSet<String>,
    /// One of [`BASES`].
    pub basis: &'a str,
    /// The data subject's request, where one caused it.
    pub client_reference: Option<&'a str>,
    /// When, RFC 3339 in UTC.
    pub erased_at: String,
    /// The year of the last sealed bill, if any.
    pub last_bill_year: Option<i32>,
    /// The year of the last booking, if any.
    pub last_booking_year: Option<i32>,
    /// Where engines send their confirmations, if konto collects them.
    pub confirm_to: Option<String>,
}

/// The `erasure@1` document konto emits.
///
/// # Errors
///
/// A refusal for a basis the profile does not know.
pub fn document(e: &Erased<'_>) -> Result<Value, Refusal> {
    if !BASES.contains(&e.basis) {
        return Err(Refusal::new(
            RefusalKind::InvalidText,
            format!(
                "Unbekannter Löschgrund {}; erlaubt: {}.",
                e.basis,
                BASES.join(", ")
            ),
        ));
    }
    let also: Vec<Value> = e
        .contracts
        .iter()
        .map(|c| {
            let scheme = c.split_once(':').map_or("other", |(producer, _)| producer);
            json!({ "kind": "contract", "id": c, "scheme": scheme })
        })
        .collect();
    let law = "Art. 17(3)(b) GDPR with § 147 AO, § 257 HGB";
    let mut retained = Vec::new();
    if let Some(year) = e.last_bill_year {
        retained.push(
            json!({ "category": "invoices", "basis": law, "until": format!("{}-12-31", year + 8) }),
        );
    }
    if let Some(year) = e.last_booking_year {
        retained.push(json!({ "category": "bookings", "basis": law, "until": format!("{}-12-31", year + 10) }));
    }
    let mut doc = Map::new();
    doc.insert("profile".into(), json!(ERASURE));
    if let Some(reference) = e.client_reference {
        doc.insert("client_reference".into(), json!(reference));
    }
    doc.insert(
        "subject".into(),
        json!({ "kind": "account", "id": e.account, "scheme": "konto" }),
    );
    if !also.is_empty() {
        doc.insert("also_known_as".into(), Value::Array(also));
    }
    doc.insert("basis".into(), json!(e.basis));
    doc.insert("erased_at".into(), json!(e.erased_at));
    if !retained.is_empty() {
        doc.insert("retained".into(), Value::Array(retained));
    }
    if let Some(uri) = &e.confirm_to {
        doc.insert("confirm_to".into(), json!(uri));
    }
    Ok(Value::Object(doc))
}

/// An engine's confirmation of an erasure (`erasure@1#/$defs/Confirmation`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    /// Always `erasure@1`.
    pub profile: String,
    /// The reference the engine knew the person by.
    pub subject: Value,
    /// The id of the erasure confirmed.
    pub erasure: String,
    /// The confirming system.
    pub consumer: String,
    /// When, RFC 3339 in UTC.
    pub done_at: String,
    /// `erased`, `anonymised`, `none-held` or `retained`.
    pub outcome: String,
    /// What the engine keeps.
    #[serde(default)]
    pub retained: Option<Value>,
    /// Engine detail, accepted and never read.
    #[serde(default)]
    #[expect(dead_code, reason = "the engine's detail; konto must not read it")]
    extensions: IgnoredAny,
}

impl Confirmation {
    /// Refuse a confirmation konto cannot file under `erasure`.
    ///
    /// # Errors
    ///
    /// A refusal naming what does not fit.
    pub fn check(&self, erasure: &str) -> Result<(), Refusal> {
        let wrong = |why: &str| {
            Refusal::new(
                RefusalKind::InvalidText,
                format!("Die Bestätigung passt nicht: {why}."),
            )
        };
        if self.profile != ERASURE {
            return Err(wrong("anderes Profil"));
        }
        if self.erasure != erasure {
            return Err(wrong("andere Löschung"));
        }
        if !["erased", "anonymised", "none-held", "retained"].contains(&self.outcome.as_str()) {
            return Err(wrong("unbekanntes Ergebnis"));
        }
        if self.consumer.trim().is_empty()
            || self.consumer.len() > 128
            || !self.done_at.ends_with('Z')
        {
            return Err(wrong("Absender oder Zeitpunkt fehlt"));
        }
        Ok(())
    }
}
