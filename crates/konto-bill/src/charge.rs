//! The inputs a bill is composed from: rated charges, producer sections, payments received.
//!
//! Every input is immutable. A correction is a new charge that cites the one it corrects.

use konto_core::{
    AccountId, Canon, ChargeId, ContractRef, CreditorId, Digest, PaymentId, Period, SectionKey,
    TextBlock, day,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

/// One rated amount from a producer for one contract account (`rated-charge@1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Charge {
    /// The producer's id for the charge.
    pub id: ChargeId,
    /// The contract account billed.
    pub account: AccountId,
    /// The creditor the claim is owed to.
    pub creditor: CreditorId,
    /// The sector contract it was rated under; open items and dunning are per contract.
    pub contract: ContractRef,
    /// ISO 4217 code; only `EUR` is accepted.
    pub currency: String,
    /// The producer section it belongs to.
    pub section: SectionKey,
    /// The period it covers.
    pub period: Period,
    /// The producer's product key, stable across bills (for the variance).
    pub product: String,
    /// The line text the customer reads.
    pub description: String,
    /// The net amount, as quantity and price or as a fixed net.
    pub amount: ChargeAmount,
    /// The VAT treatment.
    pub vat: VatTreatment,
    /// Where the charge came from in the producer (contract, rating run).
    pub source: String,
    /// The digest of the producer's rating evidence.
    pub evidence: Digest,
    /// The charge this one corrects, if it is a correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrects: Option<ChargeId>,
}

/// A charge's net amount. A refund is a negative quantity or a negative net.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChargeAmount {
    /// `quantity` × `unit_price`; the price is never negative.
    Metered {
        /// The quantity, exact.
        #[serde(with = "rust_decimal::serde::str")]
        quantity: Decimal,
        /// The UN/ECE unit code, such as `KWH`.
        unit: String,
        /// The net price per unit, exact.
        #[serde(with = "rust_decimal::serde::str")]
        unit_price: Decimal,
    },
    /// A fixed net amount.
    Fixed {
        /// The net amount, exact.
        #[serde(with = "rust_decimal::serde::str")]
        net: Decimal,
    },
}

/// The VAT treatment of a charge (EN 16931 categories konto bills today).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "category", rename_all = "snake_case", deny_unknown_fields)]
pub enum VatTreatment {
    /// Standard or reduced rate, in percent (`19`, `7`).
    Standard {
        /// The rate in percent.
        #[serde(with = "rust_decimal::serde::str")]
        rate: Decimal,
    },
    /// Zero rated.
    ZeroRated,
    /// Exempt, with the reason printed on the bill.
    Exempt {
        /// The exemption reason.
        reason: String,
    },
    /// Reverse charge, with the reason printed on the bill.
    ReverseCharge {
        /// The reason.
        reason: String,
    },
    /// Not subject to VAT (a public-law fee). Refused on an invoice.
    OutOfScope {
        /// The reason.
        reason: String,
    },
}

/// A producer's section: konto places it and never edits its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// The key charges refer to.
    pub key: SectionKey,
    /// Who supplied it (`mako`, `telco`, …).
    pub producer: String,
    /// Position on the bill; ties break by key.
    pub ordinal: u32,
    /// The German heading.
    pub title: String,
    /// Mandatory texts of the producer's sector.
    #[serde(default)]
    pub blocks: Vec<TextBlock>,
}

/// A payment already received (an Abschlag, a transfer), applied as prepaid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentReceived {
    /// The payment's id.
    pub id: PaymentId,
    /// The contract account it was received for.
    pub account: AccountId,
    /// The creditor that received it.
    pub creditor: CreditorId,
    /// The value date.
    #[serde(with = "day")]
    pub date: Date,
    /// What it was, as the customer reads it.
    pub description: String,
    /// The gross amount received.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

impl Charge {
    /// Whether this charge corrects an earlier one.
    #[must_use]
    pub fn is_correction(&self) -> bool {
        self.corrects.is_some()
    }

    /// Its revision: the digest of its canonical encoding (`konto/charge/v1`).
    #[must_use]
    pub fn revision(&self) -> Digest {
        let mut canon = Canon::new("konto/charge/v1");
        self.encode(&mut canon);
        canon.digest()
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(self.id.as_str())
            .text(self.account.as_str())
            .text(self.creditor.as_str())
            .text(self.contract.as_str())
            .text(&self.currency)
            .text(self.section.as_str())
            .period(&self.period)
            .text(&self.product)
            .text(&self.description);
        match &self.amount {
            ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            } => {
                c.tag(0).decimal(*quantity).text(unit).decimal(*unit_price);
            }
            ChargeAmount::Fixed { net } => {
                c.tag(1).decimal(*net);
            }
        }
        encode_vat(c, &self.vat);
        c.text(&self.source).digest_value(&self.evidence);
        c.option(self.corrects.as_ref(), |c, id| {
            c.text(id.as_str());
        });
    }
}

fn encode_vat(c: &mut Canon, vat: &VatTreatment) {
    match vat {
        VatTreatment::Standard { rate } => c.tag(0).decimal(*rate),
        VatTreatment::ZeroRated => c.tag(1),
        VatTreatment::Exempt { reason } => c.tag(2).text(reason),
        VatTreatment::ReverseCharge { reason } => c.tag(3).text(reason),
        VatTreatment::OutOfScope { reason } => c.tag(4).text(reason),
    };
}

impl Section {
    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(self.key.as_str())
            .text(&self.producer)
            .u32(self.ordinal)
            .text(&self.title);
        c.len(self.blocks.len());
        for block in &self.blocks {
            c.text(&block.id).text(&block.text);
        }
    }
}

impl PaymentReceived {
    /// Its revision: the digest of its canonical encoding (`konto/payment/v1`).
    #[must_use]
    pub fn revision(&self) -> Digest {
        let mut canon = Canon::new("konto/payment/v1");
        self.encode(&mut canon);
        canon.digest()
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(self.id.as_str())
            .text(self.account.as_str())
            .text(self.creditor.as_str())
            .date(self.date)
            .text(&self.description)
            .decimal(self.amount);
    }
}
