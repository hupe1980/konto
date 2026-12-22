//! A sealed bill as receivables: one item per contract, summing exactly to the bill's gross.
//! An end price is owed as stated; a net price with its share of the VAT added to its group.
//! Each item knows the part of every charge in it, so what a payment settles can be told per
//! charge.

use konto_bill::{Bill, Charge, VatTreatment};
use konto_core::{ChargeId, ContractRef, Refusal, RefusalKind};
use rust_decimal::Decimal;

/// One contract's receivable on one bill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDraft {
    /// The contract.
    pub contract: ContractRef,
    /// The sum of its line nets.
    pub net: Decimal,
    /// The VAT in its end prices and its share of the VAT added to net prices.
    pub vat: Decimal,
    /// Net plus VAT; negative is a credit on that contract.
    pub gross: Decimal,
    /// Its charges in line order with their part of `gross`, each positive in the item's
    /// direction, summing to its absolute value. A line against the item's direction (a
    /// discount on a debit) lowers the parts of the charges before it, the latest first, so it
    /// is never reported as paid.
    pub charges: Vec<(ChargeId, Decimal)>,
}

fn group_key(vat: &VatTreatment) -> (&'static str, Decimal) {
    match vat {
        VatTreatment::Standard { rate } => ("S", rate.normalize()),
        VatTreatment::ZeroRated => ("Z", Decimal::ZERO),
        VatTreatment::Exempt { .. } => ("E", Decimal::ZERO),
        VatTreatment::ReverseCharge { .. } => ("AE", Decimal::ZERO),
        VatTreatment::OutOfScope { .. } => ("O", Decimal::ZERO),
    }
}

fn overflow() -> Refusal {
    Refusal::overflow()
}

/// Split `total` (in cents) across `weights` in proportion, by largest remainder: each share
/// floored to the cent, the leftover cents to the largest fractions, ties to the first.
/// Weights may be negative; the shares always sum to `total`.
pub(crate) fn split_cents(total: Decimal, weights: &[Decimal]) -> Result<Vec<Decimal>, Refusal> {
    let sum = weights
        .iter()
        .try_fold(Decimal::ZERO, |a, w| a.checked_add(*w))
        .ok_or_else(overflow)?;
    if sum.is_zero() {
        return if total.is_zero() {
            Ok(vec![Decimal::ZERO; weights.len()])
        } else {
            Err(Refusal::new(
                RefusalKind::InvalidAmount,
                "Ein Betrag lässt sich nicht auf eine Summe von null aufteilen.",
            ))
        };
    }
    let hundred = Decimal::ONE_HUNDRED;
    let mut floors = Vec::with_capacity(weights.len());
    let mut fractions = Vec::with_capacity(weights.len());
    for w in weights {
        let exact = total
            .checked_mul(*w)
            .and_then(|x| x.checked_div(sum))
            .ok_or_else(overflow)?;
        let floor = (exact * hundred).floor() / hundred;
        fractions.push(exact - floor);
        floors.push(floor);
    }
    let assigned: Decimal = floors.iter().sum();
    let left = ((total - assigned) * hundred).round();
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by(|a, b| fractions[*b].cmp(&fractions[*a]).then(a.cmp(b)));
    let cents = usize::try_from(left.mantissa()).unwrap_or(0) / 10usize.pow(left.scale());
    for i in order.into_iter().take(cents) {
        floors[i] += Decimal::new(1, 2);
    }
    Ok(floors)
}

/// The receivable items of a bill, one per contract in bill order.
///
/// # Errors
///
/// [`RefusalKind::InvalidAmount`] if the bill's lines and VAT groups disagree.
pub fn bill_items(bill: &Bill) -> Result<Vec<ItemDraft>, Refusal> {
    let charges: std::collections::BTreeMap<_, &Charge> =
        bill.request.charges.iter().map(|c| (&c.id, c)).collect();
    let mut contracts: Vec<ContractRef> = Vec::new();
    let mut nets: Vec<Decimal> = Vec::new();
    // per VAT group: the base contributed by each contract
    let mut bases: Vec<Vec<Decimal>> = vec![Vec::new(); bill.computed.vat_groups.len()];
    // what is left of each group's tax once every end price keeps the tax in it
    let mut added: Vec<Decimal> = bill.computed.vat_groups.iter().map(|g| g.tax).collect();
    let mut vat: Vec<Decimal> = Vec::new();
    // every line: its charge, contract, group, net, and its end price when it has one
    let mut lines: Vec<(&ChargeId, usize, usize, Decimal, Option<Decimal>)> = Vec::new();
    for section in &bill.computed.sections {
        for line in &section.lines {
            let charge = charges.get(&line.charge).ok_or_else(|| {
                Refusal::new(
                    RefusalKind::InvalidAmount,
                    format!("Zeile {} ohne Position.", line.charge),
                )
            })?;
            let i = if let Some(i) = contracts.iter().position(|c| c == &charge.contract) {
                i
            } else {
                contracts.push(charge.contract.clone());
                nets.push(Decimal::ZERO);
                vat.push(Decimal::ZERO);
                for b in &mut bases {
                    b.push(Decimal::ZERO);
                }
                contracts.len() - 1
            };
            nets[i] = nets[i].checked_add(line.net).ok_or_else(overflow)?;
            let (code, rate) = group_key(&charge.vat);
            let g = bill
                .computed
                .vat_groups
                .iter()
                .position(|g| g.category == code && g.rate.normalize() == rate)
                .ok_or_else(|| {
                    Refusal::new(
                        RefusalKind::InvalidAmount,
                        format!(
                            "Die USt-Gruppe {code} {rate} % der Zeile {} fehlt.",
                            line.charge
                        ),
                    )
                })?;
            lines.push((&line.charge, i, g, line.net, line.gross));
            if let Some(gross) = line.gross {
                let tax = gross.checked_sub(line.net).ok_or_else(overflow)?;
                vat[i] = vat[i].checked_add(tax).ok_or_else(overflow)?;
                added[g] = added[g].checked_sub(tax).ok_or_else(overflow)?;
            } else {
                bases[g][i] = bases[g][i].checked_add(line.net).ok_or_else(overflow)?;
            }
        }
    }
    // each contract's share of each group's added tax, then that share over its lines by net
    let mut line_gross: Vec<Decimal> = lines
        .iter()
        .map(|(_, _, _, net, gross)| gross.unwrap_or(*net))
        .collect();
    for (g, (bases, tax)) in bases.iter().zip(added).enumerate() {
        for (i, share) in split_cents(tax, bases)?.into_iter().enumerate() {
            vat[i] += share;
            let at: Vec<usize> = (0..lines.len())
                .filter(|n| lines[*n].1 == i && lines[*n].2 == g && lines[*n].4.is_none())
                .collect();
            let weights: Vec<Decimal> = at.iter().map(|n| lines[*n].3).collect();
            if at.is_empty() {
                continue;
            }
            for (n, part) in at.into_iter().zip(split_cents(share, &weights)?) {
                line_gross[n] = line_gross[n].checked_add(part).ok_or_else(overflow)?;
            }
        }
    }
    Ok(contracts
        .into_iter()
        .zip(nets)
        .zip(vat)
        .enumerate()
        .map(|(i, ((contract, net), vat))| {
            let gross = net + vat;
            let parts = lines
                .iter()
                .zip(&line_gross)
                .filter(|((_, c, ..), _)| *c == i)
                .map(|((charge, ..), g)| ((*charge).clone(), *g))
                .collect();
            ItemDraft {
                contract,
                net,
                vat,
                gross,
                charges: oriented(parts, gross),
            }
        })
        .collect())
}

/// The parts of `parts` as the item `gross` owes them: turned positive in its direction, a
/// part against it taken from the parts before it, the latest first, then after it.
fn oriented(parts: Vec<(ChargeId, Decimal)>, gross: Decimal) -> Vec<(ChargeId, Decimal)> {
    let turn = gross.is_sign_negative();
    let mut parts: Vec<(ChargeId, Decimal)> = parts
        .into_iter()
        .map(|(c, v)| (c, if turn { -v } else { v }))
        .collect();
    for at in 0..parts.len() {
        let mut against = -parts[at].1;
        if against <= Decimal::ZERO {
            continue;
        }
        parts[at].1 = Decimal::ZERO;
        let order = (0..at).rev().chain(at + 1..parts.len());
        for n in order.collect::<Vec<_>>() {
            let take = parts[n].1.min(against).max(Decimal::ZERO);
            parts[n].1 -= take;
            against -= take;
            if against.is_zero() {
                break;
            }
        }
    }
    parts.retain(|(_, v)| *v > Decimal::ZERO);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn largest_remainder_with_signs() {
        assert_eq!(
            split_cents(d("0.10"), &[d("1"), d("1"), d("1")]).unwrap(),
            [d("0.04"), d("0.03"), d("0.03")]
        );
        let shares = split_cents(d("27.69"), &[d("109.97"), d("39.99"), d("-4.20")]).unwrap();
        assert_eq!(shares.iter().copied().sum::<Decimal>(), d("27.69"));
        assert!(shares[2] < Decimal::ZERO);
        assert_eq!(split_cents(d("0"), &[d("0")]).unwrap(), [d("0")]);
        assert!(split_cents(d("1"), &[d("1"), d("-1")]).is_err());
    }

    fn id(text: &str) -> ChargeId {
        ChargeId::new(text).unwrap()
    }

    #[test]
    fn a_discount_lowers_the_charges_before_it() {
        let parts = vec![
            (id("a"), d("10.00")),
            (id("b"), d("5.00")),
            (id("rabatt"), d("-6.00")),
            (id("c"), d("2.00")),
        ];
        assert_eq!(
            oriented(parts, d("11.00")),
            [(id("a"), d("9.00")), (id("c"), d("2.00"))]
        );
        let credit = vec![(id("x"), d("-7.50")), (id("y"), d("-2.50"))];
        assert_eq!(
            oriented(credit, d("-10.00")),
            [(id("x"), d("7.50")), (id("y"), d("2.50"))]
        );
    }
}
