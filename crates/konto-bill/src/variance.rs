//! „Was hat sich geändert?“: the difference between two bills as effects that add up exactly.
//!
//! Per section and product (and unit), with old net `n0`, new net `n1`, quantities `q0`,
//! `q1` and period lengths `d0`, `d1` in days:
//!
//! - **period** = round(`n0` × (`d1` − `d0`) / `d0`): what the longer or shorter period
//!   explains at the old consumption rate and price;
//! - **quantity** = round(`n0` × `q1` / `q0`) − `n0` − period: the change in consumption at
//!   the old price beyond the period;
//! - **price** = (`n1` − `n0`) − quantity − period: the rest, which also absorbs rounding.
//!
//! A fixed amount counts as one unit. A product in only one bill is a new or ended line; a
//! correction is its own effect. VAT and payments received complete the picture, so the
//! effects sum to the change in the gross total and the amount payable to the cent.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use billing::AmountScale;
use konto_core::{Refusal, RefusalKind, SectionKey, format_eur_signed};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::bill::Bill;
use crate::charge::{Charge, ChargeAmount};

/// What an effect explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    /// More or less consumption.
    Quantity,
    /// A changed price or fixed amount.
    Price,
    /// A longer or shorter billing period.
    Period,
    /// A product that was not on the older bill.
    New,
    /// A product that is no longer billed.
    Ended,
    /// Corrections of earlier charges.
    Correction,
}

impl EffectKind {
    /// The German label.
    #[must_use]
    pub const fn label_de(self) -> &'static str {
        match self {
            Self::Quantity => "Menge",
            Self::Price => "Preis",
            Self::Period => "Zeitraum",
            Self::New => "neu",
            Self::Ended => "entfallen",
            Self::Correction => "Korrektur",
        }
    }
}

/// One effect on one product.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    /// What it explains.
    pub kind: EffectKind,
    /// The producer's product key.
    pub product: String,
    /// Its net amount, to the cent.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// The change of one section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionVariance {
    /// The section.
    pub key: SectionKey,
    /// Its heading.
    pub title: String,
    /// The change of its net.
    #[serde(with = "rust_decimal::serde::str")]
    pub change: Decimal,
    /// Effects that sum exactly to `change`, largest first.
    pub effects: Vec<Effect>,
}

/// The difference between two bills of one contract account and creditor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variance {
    /// The older bill's number, if sealed.
    pub older: Option<String>,
    /// The newer bill's number, if sealed (a preview answers „what will my next bill be?“).
    pub newer: Option<String>,
    /// Whether the bills are Gutschriften: the amounts are then the generator's receipts.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub self_billed: bool,
    /// Per section, largest change first.
    pub sections: Vec<SectionVariance>,
    /// The change in VAT.
    #[serde(with = "rust_decimal::serde::str")]
    pub vat: Decimal,
    /// The change in the gross total: Σ sections + VAT.
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_change: Decimal,
    /// The change in payments received.
    #[serde(with = "rust_decimal::serde::str")]
    pub prepaid_change: Decimal,
    /// The change in the amount payable: gross change − prepaid change.
    #[serde(with = "rust_decimal::serde::str")]
    pub payable_change: Decimal,
}

#[derive(Default, Clone)]
struct Aggregate {
    quantity: Decimal,
    net: Decimal,
}

type Key = (String, Option<String>);

/// round(Π `num` / Π `den`) to the cent, rounded once from the exact quotient, as the bill
/// rounds.
fn ratio(num: &[Decimal], den: &[Decimal]) -> Result<Decimal, Refusal> {
    let scale = AmountScale::EN16931;
    let exact: billing::Amount = scale
        .reduce_ratio(num, den)
        .map_err(|_| Refusal::overflow())?;
    scale.decimal(exact).map_err(|_| Refusal::overflow())
}

fn add(a: Decimal, b: Decimal) -> Result<Decimal, Refusal> {
    a.checked_add(b).ok_or_else(Refusal::overflow)
}

fn sub(a: Decimal, b: Decimal) -> Result<Decimal, Refusal> {
    a.checked_sub(b).ok_or_else(Refusal::overflow)
}

struct Side {
    regular: BTreeMap<Key, Aggregate>,
    corrections: Decimal,
    net: Decimal,
}

fn side(bill: &Bill, key: &SectionKey) -> Result<Side, Refusal> {
    let charges: BTreeMap<_, &Charge> = bill.request.charges.iter().map(|c| (&c.id, c)).collect();
    let mut side = Side {
        regular: BTreeMap::new(),
        corrections: Decimal::ZERO,
        net: Decimal::ZERO,
    };
    let Some(section) = bill.computed.sections.iter().find(|s| &s.key == key) else {
        return Ok(side);
    };
    side.net = section.net;
    for line in &section.lines {
        if line.correction {
            side.corrections = add(side.corrections, line.net)?;
            continue;
        }
        let Some(charge) = charges.get(&line.charge) else {
            continue;
        };
        let (unit, quantity) = match &charge.amount {
            ChargeAmount::Metered { quantity, unit, .. } => (Some(unit.clone()), *quantity),
            ChargeAmount::Fixed { .. } => (None, Decimal::ONE),
        };
        let entry = side
            .regular
            .entry((charge.product.clone(), unit))
            .or_default();
        entry.quantity = add(entry.quantity, quantity)?;
        entry.net = add(entry.net, line.net)?;
    }
    Ok(side)
}

fn split(old: &Aggregate, new: &Aggregate, d0: u32, d1: u32) -> Result<[Decimal; 3], Refusal> {
    let total = sub(new.net, old.net)?;
    if old.quantity.is_zero() {
        return Ok([total, Decimal::ZERO, Decimal::ZERO]);
    }
    let (d0, d1) = (Decimal::from(d0), Decimal::from(d1));
    let period = ratio(&[old.net, sub(d1, d0)?], &[d0])?;
    let at_old_price = ratio(&[old.net, new.quantity], &[old.quantity])?;
    let quantity = sub(sub(at_old_price, old.net)?, period)?;
    let price = sub(sub(total, quantity)?, period)?;
    Ok([quantity, price, period])
}

fn title(bill: &Bill, key: &SectionKey) -> Option<String> {
    bill.request
        .sections
        .iter()
        .find(|s| &s.key == key)
        .map(|s| s.title.clone())
}

fn section_variance(
    older: &Bill,
    newer: &Bill,
    key: SectionKey,
    d0: u32,
    d1: u32,
) -> Result<SectionVariance, Refusal> {
    let (old, new) = (side(older, &key)?, side(newer, &key)?);
    let mut effects = Vec::new();
    let mut push = |kind, product: &str, amount: Decimal| {
        if !amount.is_zero() {
            effects.push(Effect {
                kind,
                product: product.to_owned(),
                amount,
            });
        }
    };
    let products: std::collections::BTreeSet<&Key> =
        old.regular.keys().chain(new.regular.keys()).collect();
    for product in products {
        match (old.regular.get(product), new.regular.get(product)) {
            (None, Some(n)) => push(EffectKind::New, &product.0, n.net),
            (Some(o), None) => push(EffectKind::Ended, &product.0, -o.net),
            (Some(o), Some(n)) => {
                let [quantity, price, period] = split(o, n, d0, d1)?;
                push(EffectKind::Period, &product.0, period);
                push(EffectKind::Quantity, &product.0, quantity);
                push(EffectKind::Price, &product.0, price);
            }
            (None, None) => {}
        }
    }
    push(
        EffectKind::Correction,
        "",
        sub(new.corrections, old.corrections)?,
    );
    effects.sort_by(|a, b| {
        b.amount
            .abs()
            .cmp(&a.amount.abs())
            .then(a.kind.cmp(&b.kind))
    });

    let change = sub(new.net, old.net)?;
    let explained = effects
        .iter()
        .try_fold(Decimal::ZERO, |acc, e| add(acc, e.amount))?;
    if explained != change {
        return Err(Refusal::new(
            RefusalKind::Overflow,
            format!("Die Abweichung im Abschnitt {key} ließ sich nicht exakt aufteilen."),
        ));
    }
    let title = title(newer, &key)
        .or_else(|| title(older, &key))
        .unwrap_or_else(|| key.to_string());
    Ok(SectionVariance {
        key,
        title,
        change,
        effects,
    })
}

/// Decompose the change from `older` to `newer`.
///
/// # Errors
///
/// [`RefusalKind::BillsNotComparable`] for bills of different accounts or creditors, or for
/// an invoice and a Gutschrift; an overflow, or (never expected) a residue that would break the exact sum.
pub fn variance(older: &Bill, newer: &Bill) -> Result<Variance, Refusal> {
    if older.request.account != newer.request.account
        || older.request.creditor != newer.request.creditor
    {
        return Err(Refusal::new(
            RefusalKind::BillsNotComparable,
            "Die Rechnungen gehören zu verschiedenen Vertragskonten oder Gläubigern.",
        ));
    }
    if older.self_billed() != newer.self_billed() {
        return Err(Refusal::new(
            RefusalKind::BillsNotComparable,
            "Eine Rechnung und eine Gutschrift lassen sich nicht vergleichen.",
        ));
    }
    let (older, newer) = (&*older.as_read(), &*newer.as_read());
    let (d0, d1) = (older.request.period.days(), newer.request.period.days());

    let mut keys: Vec<SectionKey> = newer
        .computed
        .sections
        .iter()
        .map(|s| s.key.clone())
        .collect();
    for s in &older.computed.sections {
        if !keys.contains(&s.key) {
            keys.push(s.key.clone());
        }
    }

    let mut sections = Vec::with_capacity(keys.len());
    let mut sum = Decimal::ZERO;
    for key in keys {
        let section = section_variance(older, newer, key, d0, d1)?;
        sum = add(sum, section.change)?;
        sections.push(section);
    }
    sections.sort_by(|a, b| b.change.abs().cmp(&a.change.abs()).then(a.key.cmp(&b.key)));

    let vat = sub(newer.computed.vat_total, older.computed.vat_total)?;
    let gross_change = sub(newer.computed.gross_total, older.computed.gross_total)?;
    let prepaid_change = sub(newer.computed.prepaid, older.computed.prepaid)?;
    let payable_change = sub(newer.computed.payable, older.computed.payable)?;
    if add(sum, vat)? != gross_change || sub(gross_change, prepaid_change)? != payable_change {
        return Err(Refusal::new(
            RefusalKind::Overflow,
            "Die Abweichung der Summen ließ sich nicht exakt aufteilen.",
        ));
    }
    Ok(Variance {
        older: older.number().map(ToString::to_string),
        newer: newer.number().map(ToString::to_string),
        self_billed: newer.self_billed(),
        sections,
        vat,
        gross_change,
        prepaid_change,
        payable_change,
    })
}

impl Variance {
    /// A short German summary: the total change and the two largest effects of the three
    /// sections that changed most.
    #[must_use]
    pub fn summary_de(&self) -> String {
        let (what, total) = if self.self_billed {
            ("Gutschrift", "Gutschriftsbetrag")
        } else {
            ("Rechnung", "Rechnungsbetrag")
        };
        let against = self.older.as_ref().map_or_else(
            || format!("die vorige {what}"),
            |n| format!("die {what} {n}"),
        );
        let mut out = if self.gross_change.is_zero() {
            format!("Der {total} ist gleich hoch wie {against}.")
        } else {
            let direction = if self.gross_change > Decimal::ZERO {
                "höher"
            } else {
                "niedriger"
            };
            format!(
                "Der {total} ist um {} {direction} als {against}.",
                format_eur_signed(self.gross_change.abs()).trim_start_matches('+')
            )
        };
        for section in self.sections.iter().filter(|s| !s.change.is_zero()).take(3) {
            // One figure per kind: two lines whose price changed are one price effect.
            let mut kinds: Vec<(EffectKind, Decimal)> = Vec::new();
            for e in &section.effects {
                match kinds.iter_mut().find(|(k, _)| *k == e.kind) {
                    Some((_, sum)) => *sum += e.amount,
                    None => kinds.push((e.kind, e.amount)),
                }
            }
            kinds.retain(|(_, sum)| !sum.is_zero());
            kinds.sort_by(|a, b| b.1.abs().cmp(&a.1.abs()).then(a.0.cmp(&b.0)));
            let parts: Vec<String> = kinds
                .iter()
                .take(2)
                .map(|(kind, sum)| format!("{} {}", kind.label_de(), format_eur_signed(*sum)))
                .collect();
            let _ = write!(
                out,
                " {} {} netto ({}).",
                section.title,
                format_eur_signed(section.change),
                parts.join(", ")
            );
        }
        if !self.prepaid_change.is_zero() {
            let _ = write!(
                out,
                " Bereits gezahlt: {} {} als zuvor.",
                format_eur_signed(self.prepaid_change.abs()).trim_start_matches('+'),
                if self.prepaid_change > Decimal::ZERO {
                    "mehr"
                } else {
                    "weniger"
                }
            );
        }
        out
    }
}
