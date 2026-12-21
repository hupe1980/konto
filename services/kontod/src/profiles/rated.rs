//! `rated-charge@1`: one rated line from a contract engine, mapped to konto's [`Charge`].
//!
//! The document carries the line before invoice rounding: a net amount, or as `gross_amount`
//! an end price with the VAT in it; a quantity and unit price where it has them; a tax
//! category with a fractional rate and, for a line without VAT, the exemption; an inclusive service period with its zone; the engine's evidence
//! digest. Sector detail stays in `extensions`, which konto accepts and never reads; fields
//! konto does not know are ignored, so a minor addition to the profile breaks nothing.

use konto_bill::{Charge, ChargeAmount, Exemption, VatTreatment};
use konto_core::{
    AccountId, ContractRef, CreditorId, Digest, Period, Refusal, RefusalKind, SectionKey, day,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::IgnoredAny;

/// The profile name.
pub const RATED_CHARGE: &str = "rated-charge@1";

/// A `rated-charge@1` document.
#[derive(Debug, Deserialize)]
pub struct RatedCharge {
    /// Always `rated-charge@1`.
    pub profile: String,
    /// The line's identity within the producer and tenant; stable across replays.
    pub client_reference: String,
    /// The contract, supply point or dispatch it came from.
    pub source_reference: String,
    /// konto's contract account, where the engine knows it.
    #[serde(default)]
    pub account: Option<String>,
    /// The line this one corrects.
    #[serde(default)]
    pub corrects: Option<String>,
    /// The engine's product key.
    pub product: String,
    /// The bill section it belongs to.
    pub section: String,
    /// The service period; both dates inclusive.
    pub service_period: DatePeriod,
    /// The net amount before invoice rounding. A line states this or `gross_amount`.
    #[serde(default)]
    pub net_amount: Option<Money>,
    /// The end price before invoice rounding: what the customer pays, VAT included.
    #[serde(default)]
    pub gross_amount: Option<Money>,
    /// The rated quantity, where the line has one.
    #[serde(default)]
    pub quantity: Option<Quantity>,
    /// The price per unit, where the line has one; with VAT when the line states its
    /// `gross_amount`.
    #[serde(default)]
    pub unit_price: Option<Money>,
    /// UNTDID 5305: `S`, `Z`, `AE`, `E` or `O`.
    pub tax_category: String,
    /// The VAT rate as a fraction (`0.19`); absent on an `O` line, where `0` means "not
    /// stated".
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub tax_rate: Option<Decimal>,
    /// Why no VAT is charged; required for `E`, `AE` and `O`.
    #[serde(default)]
    pub tax_exemption: Option<Exemption>,
    /// The line text.
    pub description: String,
    /// `sha256:` and 64 hex characters.
    pub rating_evidence_digest: String,
    /// Sector detail: accepted, and never read.
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "sector detail is the producer's; konto must not read it"
    )]
    extensions: IgnoredAny,
}

/// Business dates, both ends inclusive, with their zone.
#[derive(Debug, Deserialize)]
pub struct DatePeriod {
    /// The first day.
    pub from: String,
    /// The last day, inclusive.
    pub to: String,
    /// The IANA zone the dates are in.
    pub zone: String,
}

/// An amount with its currency and scale.
#[derive(Debug, Deserialize)]
pub struct Money {
    /// ISO 4217.
    pub currency: String,
    /// The exact decimal value.
    #[serde(with = "rust_decimal::serde::str")]
    pub value: Decimal,
    /// The number of fractional digits of `value`.
    pub scale: u32,
}

/// A quantity in a UN/ECE Recommendation 20 unit.
#[derive(Debug, Deserialize)]
pub struct Quantity {
    /// The exact value.
    #[serde(with = "rust_decimal::serde::str")]
    pub value: Decimal,
    /// `KWH`, `MTQ`, `MON`, …
    pub unit: String,
}

/// A mapped charge and the zone its dates are in.
#[derive(Debug)]
pub struct Rated {
    /// konto's charge.
    pub charge: Charge,
    /// The service period's zone.
    pub zone: String,
}

fn invalid(reference: &str, message: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::InvalidAmount, message).about(reference.to_owned())
}

impl RatedCharge {
    /// konto's charge for this document of `producer`, received for `creditor`. The account is
    /// the document's, or else `delivered_for`; when both are given they must agree. Without a
    /// `producer` (a clerk delivers) the line is that of the engine whose contract it names.
    ///
    /// # Errors
    ///
    /// A refusal naming the line when the profile, the account, a date, the digest, an
    /// amount or the tax treatment is not usable on an invoice.
    pub fn to_charge(
        &self,
        delivered_for: Option<&AccountId>,
        creditor: CreditorId,
        producer: Option<&str>,
    ) -> Result<Rated, Refusal> {
        let reference = self.client_reference.as_str();
        if self.profile != RATED_CHARGE {
            return Err(invalid(
                reference,
                format!("Unbekanntes Profil {}.", self.profile),
            ));
        }
        let account = match (self.account.as_deref(), delivered_for) {
            (Some(own), Some(given)) if own != given.as_str() => {
                return Err(invalid(
                    reference,
                    format!("Die Position nennt das Konto {own}, geliefert für {given}."),
                ));
            }
            (Some(own), _) => AccountId::new(own)?,
            (None, Some(given)) => given.clone(),
            (None, None) => return Err(invalid(reference, "Die Position nennt kein Konto.")),
        };
        let date = |text: &str| {
            day::parse(text).ok_or_else(|| {
                Refusal::new(RefusalKind::InvalidPeriod, format!("Kein Datum: {text}."))
                    .about(reference.to_owned())
            })
        };
        let last = date(&self.service_period.to)?;
        let end = last.next_day().ok_or_else(Refusal::overflow)?;
        let period = Period::new(date(&self.service_period.from)?, end)?;
        let (stated, tax_included) = match (&self.net_amount, &self.gross_amount) {
            (Some(net), None) => (net, false),
            (None, Some(gross)) => (gross, true),
            _ => {
                return Err(invalid(
                    reference,
                    "Eine Position nennt entweder ihren Nettobetrag oder ihren Endpreis.",
                ));
            }
        };
        if let Some(price) = &self.unit_price
            && price.currency != stated.currency
        {
            return Err(invalid(
                reference,
                "Einzelpreis und Betrag haben verschiedene Währungen.",
            ));
        }
        for money in std::iter::once(stated).chain(&self.unit_price) {
            if money.value.scale() > money.scale {
                return Err(invalid(
                    reference,
                    "Ein Betrag hat mehr Nachkommastellen, als seine Skala angibt.",
                ));
            }
        }
        let evidence = self
            .rating_evidence_digest
            .strip_prefix("sha256:")
            .and_then(Digest::from_hex)
            .ok_or_else(|| invalid(reference, "Die Bewertungs-Prüfsumme ist kein sha256-Wert."))?;
        let producer = producer.or_else(|| super::contract_owner(&self.source_reference));
        let line = |reference: &str| super::line_id(producer, reference);
        Ok(Rated {
            charge: Charge {
                id: line(reference)?,
                account,
                creditor,
                contract: ContractRef::new(self.source_reference.as_str())?,
                currency: stated.currency.clone(),
                section: SectionKey::new(self.section.as_str())?,
                period,
                product: self.product.clone(),
                description: self.description.clone(),
                amount: self.amount(reference, stated.value)?,
                vat: self.vat(reference)?,
                source: self.source_reference.clone(),
                evidence,
                position: None,
                corrects: self.corrects.as_deref().map(line).transpose()?,
                reversal: false,
                tax_included,
            },
            zone: self.service_period.zone.clone(),
        })
    }

    /// Quantity times unit price where both are given and make `stated` exactly; `stated`
    /// alone otherwise. A product a decimal would have to round proves nothing.
    fn amount(&self, reference: &str, stated: Decimal) -> Result<ChargeAmount, Refusal> {
        match (&self.quantity, &self.unit_price) {
            (Some(q), Some(p)) => {
                if !billing::exact::mul(q.value, p.value).is_ok_and(|product| product == stated) {
                    return Err(invalid(
                        reference,
                        "Menge mal Einzelpreis ergibt nicht genau den Betrag der Position.",
                    ));
                }
                Ok(ChargeAmount::Metered {
                    quantity: q.value,
                    unit: q.unit.clone(),
                    unit_price: p.value,
                })
            }
            _ => Ok(ChargeAmount::Fixed { amount: stated }),
        }
    }

    fn vat(&self, reference: &str) -> Result<VatTreatment, Refusal> {
        let exemption = || {
            self.tax_exemption.clone().ok_or_else(|| {
                invalid(
                    reference,
                    format!(
                        "Eine Position der Kategorie {} braucht einen Befreiungsgrund.",
                        self.tax_category
                    ),
                )
            })
        };
        match self.tax_category.as_str() {
            "S" => Ok(VatTreatment::Standard {
                rate: self
                    .tax_rate
                    .ok_or_else(|| {
                        invalid(
                            reference,
                            "Eine Position der Kategorie S nennt ihren Steuersatz.",
                        )
                    })?
                    .checked_mul(Decimal::ONE_HUNDRED)
                    .ok_or_else(Refusal::overflow)?
                    .normalize(),
            }),
            "Z" => Ok(VatTreatment::ZeroRated),
            "E" => Ok(VatTreatment::Exempt {
                exemption: exemption()?,
            }),
            "AE" => Ok(VatTreatment::ReverseCharge {
                exemption: exemption()?,
            }),
            "O" => Ok(VatTreatment::OutOfScope {
                exemption: exemption()?,
            }),
            other => Err(invalid(
                reference,
                format!("Unbekannte Steuerkategorie {other}."),
            )),
        }
    }
}
