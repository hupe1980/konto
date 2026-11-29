//! Allocation of a payment to open items.
//!
//! What the customer names comes first [BGB § 366 Abs. 1]. Without a name: due claims
//! before those not yet due, the earlier due date first, and claims due on the same day in
//! proportion to their open amounts [BGB § 366 Abs. 2], which is also how a partial payment
//! of a telecom bill is applied [TKG § 62 Abs. 3]. konto cannot judge a claim's security or
//! burden, so those steps of § 366 Abs. 2 count as equal.

use std::fmt::Write as _;

use konto_core::{ContractRef, Refusal, RefusalKind, format_eur};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::items::split_cents;

/// At most this many open items per allocation.
pub const MAX_TARGETS: usize = 10_000;

/// What the customer named with the payment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Purpose {
    /// Nothing: the default order applies.
    None,
    /// A bill number („R-2027-000042“).
    Bill(String),
    /// A contract.
    Contract(ContractRef),
}

/// An open debit item a payment may settle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The item's stable key.
    pub key: String,
    /// Its bill number.
    pub bill: Option<String>,
    /// Its contract.
    pub contract: Option<ContractRef>,
    /// Its due date.
    pub due: Date,
    /// What is still open, above zero.
    pub open: Decimal,
}

/// The amounts applied to items and the rest that stays an open credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    /// `(item key, amount)`, in the order applied.
    pub applied: Vec<(String, Decimal)>,
    /// What could not be applied: an open credit (Guthaben).
    #[serde(with = "rust_decimal::serde::str")]
    pub rest: Decimal,
}

impl Allocation {
    /// The allocation in one German sentence.
    #[must_use]
    pub fn summary_de(&self) -> String {
        let applied: Decimal = self.applied.iter().map(|(_, a)| *a).sum();
        let mut out = format!(
            "{} auf {} offene Posten verteilt",
            format_eur(applied),
            self.applied.len()
        );
        if self.rest.is_zero() {
            out.push('.');
        } else {
            let _ = write!(out, ", {} bleiben als Guthaben.", format_eur(self.rest));
        }
        out
    }
}

fn apply(
    remaining: &mut Decimal,
    targets: &[&Target],
    on: Date,
    out: &mut Vec<(String, Decimal)>,
) -> Result<(), Refusal> {
    let mut order: Vec<&&Target> = targets.iter().collect();
    // due before not yet due; earlier due date first; stable by key within a date
    order.sort_by(|a, b| (a.due > on, a.due, &a.key).cmp(&(b.due > on, b.due, &b.key)));
    let mut i = 0;
    while i < order.len() && *remaining > Decimal::ZERO {
        let due = order[i].due;
        let group: Vec<&Target> = order[i..]
            .iter()
            .take_while(|t| t.due == due)
            .map(|t| **t)
            .collect();
        i += group.len();
        let total: Decimal = group.iter().map(|t| t.open).sum();
        if *remaining >= total {
            for t in &group {
                out.push((t.key.clone(), t.open));
            }
            *remaining -= total;
        } else {
            let weights: Vec<Decimal> = group.iter().map(|t| t.open).collect();
            for (t, share) in group.iter().zip(split_cents(*remaining, &weights)?) {
                if !share.is_zero() {
                    out.push((t.key.clone(), share));
                }
            }
            *remaining = Decimal::ZERO;
        }
    }
    Ok(())
}

/// Allocate `amount` received on `on` to `targets`.
///
/// # Errors
///
/// [`RefusalKind::TooLarge`] above [`MAX_TARGETS`]; [`RefusalKind::InvalidAmount`] for a
/// non-positive amount, an amount with fractions of a cent, or a target without an open
/// amount.
pub fn allocate(
    amount: Decimal,
    purpose: &Purpose,
    targets: &[Target],
    on: Date,
) -> Result<Allocation, Refusal> {
    if targets.len() > MAX_TARGETS {
        return Err(Refusal::new(
            RefusalKind::TooLarge,
            format!("Eine Zahlung lässt sich auf höchstens {MAX_TARGETS} offene Posten verteilen."),
        ));
    }
    if amount <= Decimal::ZERO || amount.normalize().scale() > 2 {
        return Err(Refusal::new(
            RefusalKind::InvalidAmount,
            format!("Eine Zahlung braucht einen positiven Betrag in Cent, nicht {amount}."),
        ));
    }
    if let Some(t) = targets
        .iter()
        .find(|t| t.open <= Decimal::ZERO || t.open.normalize().scale() > 2)
    {
        return Err(Refusal::new(
            RefusalKind::InvalidAmount,
            format!(
                "Der offene Posten {} hat keinen offenen Betrag in Cent.",
                t.key
            ),
        ));
    }
    let named = |t: &Target| match purpose {
        Purpose::None => false,
        Purpose::Bill(number) => t.bill.as_deref() == Some(number.as_str()),
        Purpose::Contract(contract) => t.contract.as_ref() == Some(contract),
    };
    let (first, rest): (Vec<&Target>, Vec<&Target>) = targets.iter().partition(|t| named(t));
    let mut remaining = amount;
    let mut applied = Vec::new();
    apply(&mut remaining, &first, on, &mut applied)?;
    apply(&mut remaining, &rest, on, &mut applied)?;
    Ok(Allocation {
        applied,
        rest: remaining,
    })
}

#[cfg(test)]
mod tests {
    use konto_core::day;

    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn t(key: &str, bill: &str, due: &str, open: &str) -> Target {
        Target {
            key: key.into(),
            bill: Some(bill.into()),
            contract: None,
            due: day::parse(due).unwrap(),
            open: d(open),
        }
    }

    fn items() -> Vec<Target> {
        vec![
            t("a", "R-1", "2027-02-01", "50.00"),
            t("b", "R-2", "2027-03-01", "30.00"),
            t("c", "R-2", "2027-03-01", "10.00"),
        ]
    }

    #[test]
    fn oldest_first_then_proportional() {
        let a = allocate(
            d("70.00"),
            &Purpose::None,
            &items(),
            day::parse("2027-03-15").unwrap(),
        )
        .unwrap();
        assert_eq!(
            a.applied,
            [
                ("a".into(), d("50.00")),
                ("b".into(), d("15.00")),
                ("c".into(), d("5.00"))
            ]
        );
        assert_eq!(a.rest, Decimal::ZERO);
    }

    #[test]
    fn the_named_bill_first() {
        let a = allocate(
            d("70.00"),
            &Purpose::Bill("R-2".into()),
            &items(),
            day::parse("2027-03-15").unwrap(),
        )
        .unwrap();
        assert_eq!(
            a.applied,
            [
                ("b".into(), d("30.00")),
                ("c".into(), d("10.00")),
                ("a".into(), d("30.00"))
            ]
        );
    }

    #[test]
    fn overpayment_stays_a_credit() {
        let a = allocate(
            d("100.00"),
            &Purpose::None,
            &items(),
            day::parse("2027-03-15").unwrap(),
        )
        .unwrap();
        assert_eq!(a.rest, d("10.00"));
        assert_eq!(
            a.summary_de(),
            "90,00 € auf 3 offene Posten verteilt, 10,00 € bleiben als Guthaben."
        );
    }

    #[test]
    fn not_yet_due_comes_after_due() {
        let mut items = items();
        items[0].due = day::parse("2027-04-01").unwrap();
        let a = allocate(
            d("40.00"),
            &Purpose::None,
            &items,
            day::parse("2027-03-15").unwrap(),
        )
        .unwrap();
        assert_eq!(
            a.applied,
            [("b".into(), d("30.00")), ("c".into(), d("10.00"))]
        );
    }

    #[test]
    fn at_most_ten_thousand_items() {
        let due = day::parse("2027-03-01").unwrap();
        let many: Vec<Target> = (0..=MAX_TARGETS)
            .map(|i| Target {
                key: format!("k{i}"),
                bill: None,
                contract: None,
                due,
                open: d("1.00"),
            })
            .collect();
        assert_eq!(
            allocate(d("1.00"), &Purpose::None, &many, due)
                .unwrap_err()
                .kind,
            konto_core::RefusalKind::TooLarge
        );
        assert!(allocate(d("1.00"), &Purpose::None, &many[..MAX_TARGETS], due).is_ok());
    }
}
