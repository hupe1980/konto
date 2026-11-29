//! The `rated-charge@1` role contract as producers publish it, and its mapping to a
//! [`Charge`].
//!
//! The profile carries one line before invoice rounding: a net amount, a tax category and a
//! fractional rate, an inclusive service period and the producer's evidence digest. The
//! contract account and creditor come from the envelope it arrives in. Sector detail stays
//! in `extensions`, which konto accepts and never reads.

use konto_core::{
    AccountId, ChargeId, ContractRef, CreditorId, Digest, Period, Refusal, RefusalKind, SectionKey,
    day,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::charge::{Charge, ChargeAmount, VatTreatment};

/// The profile name every `rated-charge@1` document carries.
pub const RATED_CHARGE_PROFILE: &str = "rated-charge@1";

/// A `rated-charge@1` document.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RatedCharge {
    /// Always `rated-charge@1`.
    pub profile: String,
    /// The line's identity within the producer and tenant; stable across replays.
    pub client_reference: String,
    /// The contract, supply point or dispatch it came from.
    pub source_reference: String,
    /// The producer's product key.
    pub product: String,
    /// The bill section it belongs to.
    pub section: String,
    /// The service period; both dates inclusive.
    pub service_period: ServicePeriod,
    /// The net amount before invoice rounding.
    pub net_amount: NetAmount,
    /// UNTDID 5305: `S`, `Z`, `AE`, `E` or `O`.
    pub tax_category: String,
    /// The VAT rate as a fraction (`0.19`).
    #[serde(with = "rust_decimal::serde::str")]
    pub tax_rate: Decimal,
    /// The line text.
    pub description: String,
    /// `sha256:` and 64 hex characters.
    pub rating_evidence_digest: String,
    /// Sector detail: accepted so the profile stays closed, and never read.
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "sector detail is the producer's; konto must not read it"
    )]
    extensions: IgnoredAny,
}

/// An inclusive service period.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicePeriod {
    /// The first day.
    pub from: String,
    /// The last day, inclusive.
    pub to: String,
}

/// A net amount with its currency and scale.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetAmount {
    /// ISO 4217.
    pub currency: String,
    /// The exact decimal value.
    #[serde(with = "rust_decimal::serde::str")]
    pub value: Decimal,
    /// The number of fractional digits of `value`.
    pub scale: u32,
}

fn invalid(reference: &str, message: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::InvalidAmount, message).about(reference.to_owned())
}

impl Charge {
    /// Map a `rated-charge@1` document received for `account` and `creditor` to a charge.
    ///
    /// # Errors
    ///
    /// A refusal naming the line when the profile, a date, the digest, the scale or the tax
    /// treatment is not usable on an invoice. Exempt and reverse-charge lines are refused
    /// because the profile carries no exemption reason, which an EN 16931 invoice requires.
    pub fn from_rated_charge(
        rated: &RatedCharge,
        account: AccountId,
        creditor: CreditorId,
    ) -> Result<Self, Refusal> {
        let reference = rated.client_reference.as_str();
        if rated.profile != RATED_CHARGE_PROFILE {
            return Err(invalid(
                reference,
                format!("Unbekanntes Profil {}.", rated.profile),
            ));
        }
        let date = |text: &str| {
            day::parse(text).ok_or_else(|| {
                Refusal::new(RefusalKind::InvalidPeriod, format!("Kein Datum: {text}."))
                    .about(reference.to_owned())
            })
        };
        let last = date(&rated.service_period.to)?;
        let end = last.next_day().ok_or_else(Refusal::overflow)?;
        let period = Period::new(date(&rated.service_period.from)?, end)?;
        if rated.net_amount.value.scale() > rated.net_amount.scale {
            return Err(invalid(
                reference,
                "Der Betrag hat mehr Nachkommastellen, als seine Skala angibt.",
            ));
        }
        let evidence = rated
            .rating_evidence_digest
            .strip_prefix("sha256:")
            .and_then(Digest::from_hex)
            .ok_or_else(|| invalid(reference, "Die Bewertungs-Prüfsumme ist kein sha256-Wert."))?;
        let vat = match rated.tax_category.as_str() {
            "S" => VatTreatment::Standard {
                rate: rated
                    .tax_rate
                    .checked_mul(Decimal::ONE_HUNDRED)
                    .ok_or_else(Refusal::overflow)?
                    .normalize(),
            },
            "Z" => VatTreatment::ZeroRated,
            "O" => VatTreatment::OutOfScope {
                reason: rated.description.clone(),
            },
            "E" | "AE" => {
                return Err(invalid(
                    reference,
                    "Steuerbefreite Positionen brauchen einen Befreiungsgrund, den rated-charge@1 nicht enthält.",
                ));
            }
            other => {
                return Err(invalid(
                    reference,
                    format!("Unbekannte Steuerkategorie {other}."),
                ));
            }
        };
        Ok(Self {
            id: ChargeId::new(reference)?,
            account,
            creditor,
            contract: ContractRef::new(rated.source_reference.as_str())?,
            currency: rated.net_amount.currency.clone(),
            section: SectionKey::new(rated.section.as_str())?,
            period,
            product: rated.product.clone(),
            description: rated.description.clone(),
            amount: ChargeAmount::Fixed {
                net: rated.net_amount.value,
            },
            vat,
            source: rated.source_reference.clone(),
            evidence,
            corrects: None,
        })
    }
}
