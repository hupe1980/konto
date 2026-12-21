//! The inputs a bill is composed from: rated charges, producer sections, payments received.
//!
//! Every input is immutable. A correction is a new charge that cites the one it corrects.

use billing::{Amount, AmountScale};
use konto_core::{
    AccountId, Canon, ChargeId, ContractRef, CreditorId, Digest, PaymentId, Period, Refusal,
    RefusalKind, SectionKey, TextBlock, day,
};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use time::Date;

/// One rated amount from a producer for one contract account.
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
    /// The amount, as quantity and price or fixed; net unless `tax_included`.
    pub amount: ChargeAmount,
    /// Whether `amount` is an end price: what the customer pays, VAT included. The bill then
    /// takes the VAT out of it instead of adding it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tax_included: bool,
    /// The VAT treatment.
    pub vat: VatTreatment,
    /// Where the charge came from in the producer (contract, rating run).
    pub source: String,
    /// The digest of the producer's rating evidence.
    pub evidence: Digest,
    /// The charge this one corrects, if it is a correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrects: Option<ChargeId>,
    /// A correction's place in the history of the line it corrects, 1 for the first. Decided
    /// by konto ([`Line`](crate::Line)), never taken from a producer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// Whether this correction brings the line it corrects to zero: its Storno. Decided with
    /// the position.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversal: bool,
}

/// What a correction does to the line it corrects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionKind {
    /// It adds what changed.
    Difference,
    /// It brings the line to zero: its Storno.
    Reversal,
    /// The line rated anew, right after its Storno on the same bill.
    Rerating,
}

/// A charge's amount. A refund is a negative quantity or a negative amount.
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
        /// The price per unit, exact.
        #[serde(with = "rust_decimal::serde::str")]
        unit_price: Decimal,
    },
    /// A fixed amount.
    Fixed {
        /// The amount, exact.
        #[serde(with = "rust_decimal::serde::str")]
        amount: Decimal,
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
    /// Exempt (EN 16931 category `E`).
    Exempt {
        /// Why.
        exemption: Exemption,
    },
    /// Reverse charge (`AE`): the recipient owes the tax.
    ReverseCharge {
        /// Why.
        exemption: Exemption,
    },
    /// Not subject to VAT (`O`), such as a dunning fee or default interest: billed on its own
    /// document, never beside taxed charges.
    OutOfScope {
        /// Why.
        exemption: Exemption,
    },
}

/// Why a line carries no VAT: EN 16931 BT-120 (the text) and BT-121 (a code of the VATEX
/// list, such as `VATEX-EU-AE`). At least one of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exemption {
    /// The reason as printed on the bill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The VATEX code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl Exemption {
    /// The reason in words, or else its code.
    #[must_use]
    pub fn label(&self) -> &str {
        self.text
            .as_deref()
            .or(self.code.as_deref())
            .unwrap_or_default()
    }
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
    /// Mandatory figures, in the order shown: a meter number, the consumption of the same
    /// period last year.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// The norms whose mandatory content the section carries, as the law cites them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legal_basis: Vec<String>,
}

/// A figure a section must show, as the producer words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    /// Its id within the section.
    pub id: String,
    /// The German label („Verbrauch“).
    pub label: String,
    /// The value as printed („312,4 kWh“).
    pub value: String,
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
    /// The contract it was made for: it settles that contract only. The debtor names the debt
    /// they pay [BGB § 366 Abs. 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<ContractRef>,
    /// What it was, as the customer reads it.
    pub description: String,
    /// The gross amount received.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// The VAT in it, where an invoice for the instalment stated it: the final bill then
    /// deducts the instalment and its tax [UStG § 14 Abs. 5 Satz 2].
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    pub tax: Option<Decimal>,
}

/// Where a charge's service lies against the period of the bill that carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Within it.
    Within,
    /// Begun before it: billed late.
    Earlier,
    /// Ending after it: billed in advance.
    Later,
}

impl Charge {
    /// Whether a bill whose charges end with `end` (the first day no longer billed) takes
    /// this charge: a regular one once its whole service is rendered by then, however long
    /// ago, so a charge that arrives late goes on the next bill; a correction as soon as its
    /// period has begun.
    #[must_use]
    pub fn billable_until(&self, end: Date) -> bool {
        if self.is_correction() {
            self.period.start() < end
        } else {
            self.period.end() <= end
        }
    }

    /// Where the service lies against a bill's `period`.
    #[must_use]
    pub fn placed(&self, period: konto_core::Period) -> Place {
        if period.contains(&self.period) {
            Place::Within
        } else if self.period.end() <= period.end() {
            Place::Earlier
        } else {
            Place::Later
        }
    }

    /// What it states, rounded to the cent: a net amount, or an end price when
    /// `tax_included`.
    ///
    /// # Errors
    ///
    /// [`Refusal::overflow`] beyond exact arithmetic.
    pub fn stated(&self) -> Result<Decimal, Refusal> {
        let factors = match &self.amount {
            ChargeAmount::Metered {
                quantity,
                unit_price,
                ..
            } => [*quantity, *unit_price],
            ChargeAmount::Fixed { amount } => [*amount, Decimal::ONE],
        };
        // One rounding of the exact product, as the bill rounds.
        AmountScale::EN16931
            .reduce_ratio(&factors, &[Decimal::ONE])
            .and_then(|amount: Amount| AmountScale::EN16931.decimal(amount))
            .map_err(|_| Refusal::overflow())
    }

    /// Whether this charge corrects an earlier one.
    #[must_use]
    pub fn is_correction(&self) -> bool {
        self.corrects.is_some()
    }

    /// Its net on its own, to the cent. On a bill the VAT comes out of the sum of the end
    /// prices of its rate, so an end-priced line's net there can be a cent off.
    ///
    /// # Errors
    ///
    /// As [`Charge::stated`], or a rate no invoice carries.
    pub fn net(&self) -> Result<Decimal, Refusal> {
        let stated = self.stated()?;
        if self.tax_included {
            crate::compose::net_of(self, stated)
        } else {
            Ok(stated)
        }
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
            ChargeAmount::Fixed { amount } => {
                c.tag(1).decimal(*amount);
            }
        }
        encode_vat(c, &self.vat);
        c.text(&self.source).digest_value(&self.evidence);
        c.option(self.corrects.as_ref(), |c, id| {
            c.text(id.as_str());
        });
        // Appended only when set, so every net-priced charge keeps its revision.
        if self.tax_included {
            c.tag(1);
        }
    }
}

fn encode_vat(c: &mut Canon, vat: &VatTreatment) {
    match vat {
        VatTreatment::Standard { rate } => c.tag(0).decimal(*rate),
        VatTreatment::ZeroRated => c.tag(1),
        VatTreatment::Exempt { exemption } => encode_exemption(c.tag(2), exemption),
        VatTreatment::ReverseCharge { exemption } => encode_exemption(c.tag(3), exemption),
        VatTreatment::OutOfScope { exemption } => encode_exemption(c.tag(4), exemption),
    };
}

fn encode_exemption<'c>(c: &'c mut Canon, e: &Exemption) -> &'c mut Canon {
    c.option(e.text.as_ref(), |c, t| {
        c.text(t);
    });
    c.option(e.code.as_ref(), |c, code| {
        c.text(code);
    });
    c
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
        c.len(self.facts.len());
        for fact in &self.facts {
            c.text(&fact.id).text(&fact.label).text(&fact.value);
        }
        c.len(self.legal_basis.len());
        for norm in &self.legal_basis {
            c.text(norm);
        }
    }
}

impl PaymentReceived {
    /// Whether the stated tax can be in the amount: not negative and below it.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::InvalidAmount`] naming the payment.
    pub fn check_tax(&self) -> Result<(), Refusal> {
        match self.tax {
            Some(tax) if tax < Decimal::ZERO || tax >= self.amount => Err(Refusal::new(
                RefusalKind::InvalidAmount,
                format!(
                    "Die Umsatzsteuer der Zahlung {} liegt nicht zwischen null und ihrem Betrag.",
                    self.id
                ),
            )
            .about(self.id.as_str())),
            _ => Ok(()),
        }
    }

    /// The payment as far as `open` of it is still open, with the same part of its tax.
    #[must_use]
    pub fn part(mut self, open: Decimal) -> Self {
        if open != self.amount {
            self.tax = self
                .tax
                .and_then(|tax| tax.checked_mul(open)?.checked_div(self.amount))
                .map(|tax| tax.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero));
            self.amount = open;
        }
        self
    }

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
        // Appended only when present, so every payment without it keeps its revision. The tag
        // tells it from what follows: a length's first byte is always zero.
        if let Some(tax) = self.tax {
            c.tag(1).decimal(tax);
        }
        if let Some(contract) = &self.contract {
            c.tag(2).text(contract.as_str());
        }
    }
}
