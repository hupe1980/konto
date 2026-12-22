//! Composition: lines, VAT and totals, derived once with the `billing` crate.
//!
//! A net-priced line has its VAT added. An end price is what the customer pays, so its VAT is
//! taken out per line: its net is the end price ÷ (1 + rate), rounded once, and the VAT in it
//! is the rest. A group's tax is that VAT plus its other lines' base × rate, rounded once.
//! Deriving the tax from the nets alone would miss an end price by a cent: no net yields
//! 39,99 € at 19 %.

use std::collections::BTreeMap;

use billing::{
    Amount, AmountScale, Currency, Document, ErrorKind, Exemption, Line, Location, Payment,
    Percent, Price, Quantity, TaxCategory, UnitPrice, Vat,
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
    /// Its end price, when the charge states one: what the customer pays, VAT included.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    pub gross: Option<Decimal>,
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
    /// The tax: added to the net prices, rounded once, and taken out of the end prices,
    /// rounded once.
    #[serde(with = "rust_decimal::serde::str")]
    pub tax: Decimal,
    /// The sum of its end prices, when it has any.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rust_decimal::serde::str_option"
    )]
    pub gross: Option<Decimal>,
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

const SCALE: AmountScale = AmountScale::EN16931;

/// An amount the document derived, at its scale: `97.47`, never `97.47000`.
fn cents(amount: Amount) -> Result<Decimal, Refusal> {
    SCALE.decimal(amount).map_err(|e| refuse(&e, None))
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

/// The end prices of one bill, their VAT taken out line by line.
#[derive(Default)]
struct EndPrices<'a> {
    /// Net and end price by charge.
    lines: BTreeMap<&'a ChargeId, (Decimal, Decimal)>,
    /// By category and rate: the sum of the nets and the sum of the end prices.
    groups: BTreeMap<(&'static str, Decimal), [Decimal; 2]>,
}

impl<'a> EndPrices<'a> {
    fn of(order: &[(SectionKey, Vec<&'a Charge>)]) -> Result<Self, Refusal> {
        let mut out = Self::default();
        let charges = order.iter().flat_map(|(_, charges)| charges);
        for charge in charges.filter(|c| c.tax_included) {
            let vat = vat(charge)?;
            let gross = charge.stated()?;
            let net = net_of(charge, gross)?;
            let [nets, grosses] = out
                .groups
                .entry((vat.category().code(), vat.rate_percent().value()))
                .or_default();
            *nets = nets.checked_add(net).ok_or_else(Refusal::overflow)?;
            *grosses = grosses.checked_add(gross).ok_or_else(Refusal::overflow)?;
            out.lines.insert(&charge.id, (net, gross));
        }
        Ok(out)
    }
}

/// The net in the end price `gross` of `charge`: gross ÷ (1 + rate), rounded once to the
/// cent, half away from zero, so a credit's net is exactly its turned debit's.
pub(crate) fn net_of(charge: &Charge, gross: Decimal) -> Result<Decimal, Refusal> {
    let share = Decimal::ONE_HUNDRED
        .checked_add(vat(charge)?.rate_percent().value())
        .ok_or_else(Refusal::overflow)?;
    SCALE
        .reduce_ratio(&[gross, Decimal::ONE_HUNDRED], &[share])
        .and_then(|net: Amount| SCALE.decimal(net))
        .map_err(|e| refuse(&e, Some(&charge.id)))
}

/// The net price per unit in an end price, for the e-invoice (BT-146), which knows no other.
/// The line's net does not follow from it.
fn net_price(price: Decimal, rate: Decimal) -> Result<Decimal, Refusal> {
    let share = Decimal::ONE_HUNDRED
        .checked_add(rate)
        .ok_or_else(Refusal::overflow)?;
    price
        .checked_mul(Decimal::ONE_HUNDRED)
        .and_then(|p| p.checked_div(share))
        .map(|p| p.round_dp(10).normalize())
        .ok_or_else(Refusal::overflow)
}

fn line(charge: &Charge, end_prices: &EndPrices<'_>) -> Result<Line, Refusal> {
    let vat = vat(charge)?;
    let net = end_prices.lines.get(&charge.id).map(|(net, _)| *net);
    let line = match (&charge.amount, net) {
        (
            ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            },
            net,
        ) => {
            let price = match net {
                Some(_) => net_price(*unit_price, vat.rate_percent().value())?,
                None => *unit_price,
            };
            let line = Line::new(
                charge.description.clone(),
                Quantity::new(*quantity, unit.clone()),
                UnitPrice::new(Price::new(price)),
            );
            match net {
                Some(net) => line.with_net(net),
                None => line,
            }
        }
        (ChargeAmount::Fixed { amount }, net) => {
            Line::fixed(charge.description.clone(), net.unwrap_or(*amount))
        }
    };
    Ok(line.with_vat(vat))
}

/// The bill order: sections by `(ordinal, key)`, lines by `(correction, start, product,
/// position, id)`, so a line's corrections follow its history.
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
                    a.position,
                    &a.id,
                )
                    .cmp(&(
                        b.is_correction(),
                        b.period.start(),
                        &b.product,
                        b.position,
                        &b.id,
                    ))
            });
            (section.key.clone(), charges)
        })
        .collect()
}

/// The `billing` document of a request: its lines in bill order, VAT and payments. The bill
/// and its e-invoice share it. It derives each group's tax from the nets, so where a group
/// holds end prices the tax and the totals are [`Computed`]'s.
///
/// # Errors
///
/// The first rule the request breaks, or an amount outside exact arithmetic.
pub fn document(request: &BillRequest) -> Result<Document, Refusal> {
    request.validate()?;
    let order = ordered(request);
    build(request, &order, &EndPrices::of(&order)?)
}

fn build(
    request: &BillRequest,
    order: &[(SectionKey, Vec<&Charge>)],
    end_prices: &EndPrices<'_>,
) -> Result<Document, Refusal> {
    let mut builder = Document::builder(Currency::EUR, SCALE);
    for (_, charges) in order {
        for charge in charges {
            builder = builder.line(line(charge, end_prices)?);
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
    request.validate()?;
    let order = ordered(request);
    let end_prices = EndPrices::of(&order)?;
    let doc = build(request, &order, &end_prices)?;
    let mut index = 0;
    let mut sections = Vec::with_capacity(order.len());
    for (key, charges) in order {
        let mut lines = Vec::with_capacity(charges.len());
        let mut net = Decimal::ZERO;
        for charge in charges {
            let line_net = cents(doc.line_net(index))?;
            index += 1;
            net = net.checked_add(line_net).ok_or_else(Refusal::overflow)?;
            lines.push(ComputedLine {
                charge: charge.id.clone(),
                revision: charge.revision(),
                net: line_net,
                gross: end_prices.lines.get(&charge.id).map(|(_, gross)| *gross),
                correction: charge.is_correction(),
            });
        }
        sections.push(SectionTotal { key, net, lines });
    }

    let vat_groups = doc
        .vat_groups()
        .iter()
        .map(|g| {
            let (category, rate) = (g.category().code(), g.rate_percent().value());
            let base = cents(g.taxable_base())?;
            let (tax, gross) = match end_prices.groups.get(&(category, rate)) {
                None => (cents(g.tax())?, None),
                Some([nets, gross]) => {
                    // The end prices keep their VAT; the rest of the base is taxed once.
                    let rest = base.checked_sub(*nets).ok_or_else(Refusal::overflow)?;
                    let added = Amount::from_decimal(rest)
                        .and_then(|rest| g.vat().tax(rest, SCALE))
                        .map_err(|e| refuse(&e, None))?;
                    let added = cents(added)?;
                    let tax = gross
                        .checked_sub(*nets)
                        .and_then(|kept| kept.checked_add(added))
                        .ok_or_else(Refusal::overflow)?;
                    (tax, Some(*gross))
                }
            };
            Ok(VatGroupTotal {
                category: category.to_owned(),
                rate: rate.normalize(),
                base,
                tax,
                gross,
            })
        })
        .collect::<Result<Vec<_>, Refusal>>()?;
    let net_total = cents(doc.tax_exclusive_total())?;
    let vat_total = vat_groups
        .iter()
        .try_fold(Decimal::new(0, 2), |sum, g| sum.checked_add(g.tax))
        .ok_or_else(Refusal::overflow)?;
    let gross_total = net_total
        .checked_add(vat_total)
        .ok_or_else(Refusal::overflow)?;
    let prepaid = cents(doc.prepaid())?;

    Ok(Computed {
        sections,
        vat_groups,
        net_total,
        vat_total,
        gross_total,
        prepaid,
        payable: gross_total
            .checked_sub(prepaid)
            .ok_or_else(Refusal::overflow)?,
    })
}
