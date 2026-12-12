//! The inputs a bill is composed from: rated charges, producer sections, payments received.
//!
//! Every input is immutable. A correction is a new charge that cites the one it corrects.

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
    /// Whether this correction reverses the charge it corrects: its exact negation, so a later
    /// line of the same charge is its new rating. Decided by whoever checked it against the
    /// corrected charge ([`Charge::negates`]), never taken from a producer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversal: bool,
}

/// What a correction does to the line it corrects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionKind {
    /// It adds the difference at the line's price.
    Difference,
    /// It cancels the line: its exact negation.
    Reversal,
    /// The line rated anew, in full, beside its reversal.
    Rerating,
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

impl Charge {
    /// Whether a bill for `period` takes this charge: a regular charge lies within it, a
    /// correction of an earlier or the same period goes on the next bill.
    #[must_use]
    pub fn billable_in(&self, period: konto_core::Period) -> bool {
        if self.is_correction() {
            self.period.start() < period.end()
        } else {
            period.contains(&self.period)
        }
    }

    /// Whether this charge corrects an earlier one.
    #[must_use]
    pub fn is_correction(&self) -> bool {
        self.corrects.is_some()
    }

    /// Whether this charge is the exact negation of `old`: same period, and the negated
    /// quantity at the same unit and price, or the negated net of a fixed amount. Such a
    /// correction cancels `old`; any other correction of `old` billed with it is `old` rated
    /// anew.
    #[must_use]
    pub fn negates(&self, old: &Self) -> bool {
        self.period == old.period
            && match (&self.amount, &old.amount) {
                (
                    ChargeAmount::Metered {
                        quantity,
                        unit,
                        unit_price,
                    },
                    ChargeAmount::Metered {
                        quantity: q,
                        unit: u,
                        unit_price: p,
                    },
                ) => unit == u && unit_price == p && *quantity == -*q && !q.is_zero(),
                (ChargeAmount::Fixed { net }, ChargeAmount::Fixed { net: n }) => {
                    *net == -*n && !n.is_zero()
                }
                _ => false,
            }
    }

    /// Whether this correction rates `old` at another unit or price, or as another kind of
    /// amount: only a reversal of `old` in the same delivery makes it billable.
    #[must_use]
    pub fn reprices(&self, old: &Self) -> bool {
        match (&self.amount, &old.amount) {
            (
                ChargeAmount::Metered {
                    unit, unit_price, ..
                },
                ChargeAmount::Metered {
                    unit: u,
                    unit_price: p,
                    ..
                },
            ) => unit != u || unit_price != p,
            (ChargeAmount::Fixed { .. }, ChargeAmount::Fixed { .. }) => false,
            _ => true,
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
    }
}
