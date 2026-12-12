//! Composition: lines, VAT and totals, derived once with the `billing` crate.

use billing::{
    AmountScale, Currency, Document, ErrorKind, Exemption, Line, Location, Payment, Percent, Price,
    Quantity, TaxCategory, UnitPrice, Vat,
};
use konto_core::{ChargeId, Digest, Refusal, RefusalKind, SectionKey};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::charge::{Charge, ChargeAmount, VatTreatment};
use crate::request::BillRequest;

/// One line of the bill: a charge's net, rounded once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputedLine {
    /// The charge.
    pub charge: ChargeId,
    /// Its revision when the bill was composed.
    pub revision: Digest,
    /// Its net, to the cent.
    #[serde(with = "rust_decimal::serde::str")]
    pub net: Decimal,
    /// Whether it corrects an earlier charge.
    pub correction: bool,
}

/// One section of the bill with its lines and net subtotal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionTotal {
    /// The section.
    pub key: SectionKey,
    /// The sum of its line nets.
    #[serde(with = "rust_decimal::serde::str")]
    pub net: Decimal,
    /// Regular lines first, then corrections.
    pub lines: Vec<ComputedLine>,
}

/// One VAT group (EN 16931 BG-23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatGroupTotal {
    /// The UNTDID 5305 category code (`S`, `Z`, `E`, `AE`, `O`).
    pub category: String,
    /// The rate in percent.
    #[serde(with = "rust_decimal::serde::str")]
    pub rate: Decimal,
    /// The taxable base.
    #[serde(with = "rust_decimal::serde::str")]
    pub base: Decimal,
    /// The tax, rounded once.
    #[serde(with = "rust_decimal::serde::str")]
    pub tax: Decimal,
}

/// Everything konto derives from a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computed {
    /// Sections in bill order.
    pub sections: Vec<SectionTotal>,
    /// VAT groups.
    pub vat_groups: Vec<VatGroupTotal>,
    /// Sum of line nets.
    #[serde(with = "rust_decimal::serde::str")]
    pub net_total: Decimal,
    /// Sum of the groups' tax.
    #[serde(with = "rust_decimal::serde::str")]
    pub vat_total: Decimal,
    /// Net plus VAT.
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_total: Decimal,
    /// Payments already received.
    #[serde(with = "rust_decimal::serde::str")]
    pub prepaid: Decimal,
    /// Gross minus prepaid; below zero it is a Guthaben.
    #[serde(with = "rust_decimal::serde::str")]
    pub payable: Decimal,
}

impl Computed {
    /// Whether the customer is owed money (a Guthaben).
    #[must_use]
    pub fn is_credit(&self) -> bool {
        self.payable < Decimal::ZERO
    }
}

/// An amount the document derived, at its scale: `97.47`, never `97.47000`.
fn cents(doc: &Document, amount: billing::Amount) -> Result<Decimal, Refusal> {
    doc.scale().decimal(amount).map_err(|e| refuse(&e, None))
}

fn refuse(err: &billing::Error, subject: Option<&ChargeId>) -> Refusal {
    let refusal = if matches!(err.kind(), ErrorKind::Overflow) {
        Refusal::overflow()
    } else {
        Refusal::new(
            RefusalKind::InvalidAmount,
            format!("Betrag oder Umsatzsteuer sind für eine Rechnung ungültig ({err})."),
        )
    };
    match subject {
        Some(id) => refusal.about(id.as_str()),
        None => refusal,
    }
}

/// BT-120 and BT-121 as the billing crate takes them.
fn billing_exemption(e: &crate::charge::Exemption) -> Exemption {
    match (&e.text, &e.code) {
        (Some(text), Some(code)) => Exemption::Both {
            text: text.clone(),
            code: code.clone(),
        },
        (None, Some(code)) => Exemption::Code(code.clone()),
        (text, None) => Exemption::Text(text.clone().unwrap_or_default()),
    }
}

fn vat(charge: &Charge) -> Result<Vat, Refusal> {
    let result = match &charge.vat {
        VatTreatment::Standard { rate } => Vat::standard(Percent::new(*rate)),
        VatTreatment::ZeroRated => Ok(Vat::zero_rated()),
        VatTreatment::Exempt { exemption } => {
            Vat::exempt(TaxCategory::Exempt, billing_exemption(exemption))
        }
        VatTreatment::ReverseCharge { exemption } => {
            Vat::exempt(TaxCategory::ReverseCharge, billing_exemption(exemption))
        }
        VatTreatment::OutOfScope { exemption } => {
            Vat::exempt(TaxCategory::OutOfScope, billing_exemption(exemption))
        }
    };
    result.map_err(|e| refuse(&e, Some(&charge.id)))
}

fn line(charge: &Charge) -> Result<Line, Refusal> {
    let line = match &charge.amount {
        ChargeAmount::Metered {
            quantity,
            unit,
            unit_price,
        } => Line::new(
            charge.description.clone(),
            Quantity::new(*quantity, unit.clone()),
            UnitPrice::new(Price::new(*unit_price)),
        ),
        ChargeAmount::Fixed { net } => Line::fixed(charge.description.clone(), *net),
    };
    Ok(line.with_vat(vat(charge)?))
}

/// The bill order: sections by `(ordinal, key)`, lines by `(correction, start, product, id)`,
/// a reversal before the new rating it makes room for.
pub(crate) fn ordered(request: &BillRequest) -> Vec<(SectionKey, Vec<&Charge>)> {
    let mut sections: Vec<_> = request.sections.iter().collect();
    sections.sort_by(|a, b| (a.ordinal, &a.key).cmp(&(b.ordinal, &b.key)));
    sections
        .into_iter()
        .map(|section| {
            let mut charges: Vec<&Charge> = request
                .charges
                .iter()
                .filter(|c| c.section == section.key)
                .collect();
            charges.sort_by(|a, b| {
                (
                    a.is_correction(),
                    a.period.start(),
                    &a.product,
                    !a.reversal,
                    &a.id,
                )
                    .cmp(&(
                        b.is_correction(),
                        b.period.start(),
                        &b.product,
                        !b.reversal,
                        &b.id,
                    ))
            });
            (section.key.clone(), charges)
        })
        .collect()
}

/// The `billing` document of a request: its lines in bill order, VAT and payments. Every
/// amount on the bill, and on its e-invoice, comes from this one computation.
///
/// # Errors
///
/// The first rule the request breaks, or an amount outside exact arithmetic.
pub fn document(request: &BillRequest) -> Result<Document, Refusal> {
    request.validate()?;
    let order = ordered(request);
    let mut builder = Document::builder(Currency::EUR, AmountScale::EN16931);
    for (_, charges) in &order {
        for charge in charges {
            builder = builder.line(line(charge)?);
        }
    }
    let mut payments: Vec<_> = request.payments.iter().collect();
    payments.sort_by(|a, b| a.id.cmp(&b.id));
    builder = builder.payments(payments.iter().map(|p| Payment::Gross {
        description: p.description.clone(),
        amount: p.amount,
    }));
    builder.build().map_err(|e| {
        // Name the charge or payment the arithmetic failed on, in the order it was given.
        let subject = match e.location() {
            Some(Location::Line(i)) => order
                .iter()
                .flat_map(|(_, c)| c)
                .nth(*i)
                .map(|c| c.id.to_string()),
            Some(Location::Payment(i)) => payments.get(*i).map(|p| p.id.to_string()),
            _ => None,
        };
        let refusal = refuse(&e, None);
        match subject {
            Some(subject) => refusal.about(subject),
            None => refusal,
        }
    })
}

/// Validate and compose.
///
/// # Errors
///
/// The first rule the request breaks, or an amount outside exact arithmetic.
pub fn compose(request: &BillRequest) -> Result<Computed, Refusal> {
    let doc = document(request)?;
    let order = ordered(request);
    let mut index = 0;
    let mut sections = Vec::with_capacity(order.len());
    for (key, charges) in order {
        let mut lines = Vec::with_capacity(charges.len());
        let mut net = Decimal::ZERO;
        for charge in charges {
            let line_net = cents(&doc, doc.line_net(index))?;
            index += 1;
            net = net.checked_add(line_net).ok_or_else(Refusal::overflow)?;
            lines.push(ComputedLine {
                charge: charge.id.clone(),
                revision: charge.revision(),
                net: line_net,
                correction: charge.is_correction(),
            });
        }
        sections.push(SectionTotal { key, net, lines });
    }

    let vat_groups = doc
        .vat_groups()
        .iter()
        .map(|g| {
            Ok(VatGroupTotal {
                category: g.category().code().to_owned(),
                rate: g.rate_percent().value().normalize(),
                base: cents(&doc, g.taxable_base())?,
                tax: cents(&doc, g.tax())?,
            })
        })
        .collect::<Result<_, Refusal>>()?;

    Ok(Computed {
        sections,
        vat_groups,
        net_total: cents(&doc, doc.tax_exclusive_total())?,
        vat_total: cents(&doc, doc.vat_total())?,
        gross_total: cents(&doc, doc.tax_inclusive_total())?,
        prepaid: cents(&doc, doc.prepaid())?,
        payable: cents(&doc, doc.payable())?,
    })
}
