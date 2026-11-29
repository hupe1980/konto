//! Zahlung aufteilen: a payment plan inside the producer's and the tenant's range.

use konto_core::{ContractRef, Refusal, RefusalKind, day, format_date_de, format_eur};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::{Date, Month};

use crate::terms::CollectionTerms;

/// What the tenant offers, independent of sector law.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    /// At most this many monthly instalments.
    pub max_months: u32,
}

/// One instalment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instalment {
    /// When it falls due.
    #[serde(with = "day")]
    pub due: Date,
    /// How much.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// A payment plan for one contract's arrears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The contract.
    pub contract: ContractRef,
    /// The arrears it settles.
    #[serde(with = "rust_decimal::serde::str")]
    pub arrears: Decimal,
    /// Monthly instalments, earliest first; earlier ones carry any extra cent.
    pub instalments: Vec<Instalment>,
    /// Whether it carries no interest.
    pub interest_free: bool,
    /// One German sentence.
    pub summary_de: String,
}

fn add_months(first: Date, k: u32) -> Option<Date> {
    let months = i32::from(u8::from(first.month())) - 1 + i32::try_from(k).ok()?;
    let year = first.year().checked_add(months.div_euclid(12))?;
    let month = Month::try_from(u8::try_from(months.rem_euclid(12) + 1).ok()?).ok()?;
    let day = first.day().min(month.length(year));
    Date::from_calendar_date(year, month, day).ok()
}

/// The allowed range of plan lengths for `arrears`: the terms' range for it (when the
/// terms name one), capped by the tenant's envelope.
#[must_use]
pub fn allowed_months(
    terms: &CollectionTerms,
    envelope: &Envelope,
    arrears: Decimal,
) -> (u32, u32) {
    match terms.plan_range(arrears) {
        Some(r) => (r.min_months, r.max_months.min(envelope.max_months)),
        None => (1, envelope.max_months),
    }
}

/// Split `arrears` into `months` monthly instalments from `first_due`.
///
/// # Errors
///
/// [`RefusalKind::PlanOutOfRange`] naming the allowed range;
/// [`RefusalKind::InvalidAmount`] for arrears that are not a positive amount in cents.
pub fn plan(
    terms: &CollectionTerms,
    envelope: &Envelope,
    arrears: Decimal,
    months: u32,
    first_due: Date,
) -> Result<Plan, Refusal> {
    let about = terms.contract.as_str();
    if arrears <= Decimal::ZERO || arrears.normalize().scale() > 2 {
        return Err(Refusal::new(
            RefusalKind::InvalidAmount,
            format!("Ein Ratenplan braucht einen positiven Betrag in Cent, nicht {arrears}."),
        )
        .about(about));
    }
    let (min, max) = allowed_months(terms, envelope, arrears);
    if months < min || months > max || min > max {
        return Err(Refusal::new(
            RefusalKind::PlanOutOfRange,
            format!(
                "Für {} sind {min} bis {max} Monatsraten möglich, nicht {months}.",
                format_eur(arrears)
            ),
        )
        .about(about));
    }
    let count = usize::try_from(months).map_err(|_| Refusal::overflow())?;
    let amounts =
        billing::split(arrears, &vec![Decimal::ONE; count], 2).map_err(|_| Refusal::overflow())?;
    let instalments = amounts
        .into_iter()
        .zip(0..months)
        .map(|(amount, k)| {
            Some(Instalment {
                due: add_months(first_due, k)?,
                amount,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(Refusal::overflow)?;
    let interest_free = terms.plan.as_ref().is_some_and(|p| p.interest_free);
    let first = &instalments[0].amount;
    let last = &instalments[instalments.len() - 1].amount;
    let amounts = if first == last {
        format!("{months} Raten zu je {}", format_eur(*first))
    } else {
        let higher = instalments.iter().filter(|i| &i.amount == first).count();
        format!(
            "{months} Raten: {higher} × {} und {} × {}",
            format_eur(*first),
            instalments.len() - higher,
            format_eur(*last)
        )
    };
    let summary_de = format!(
        "{amounts}, monatlich ab {}{}. Zusammen {}.",
        format_date_de(first_due),
        if interest_free { ", zinsfrei" } else { "" },
        format_eur(arrears)
    );
    Ok(Plan {
        contract: terms.contract.clone(),
        arrears,
        instalments,
        interest_free,
        summary_de,
    })
}

#[cfg(test)]
mod tests {
    use konto_core::day;

    use super::*;

    #[test]
    fn months_clamp_to_the_month_end() {
        let jan31 = day::parse("2027-01-31").unwrap();
        assert_eq!(add_months(jan31, 1), day::parse("2027-02-28"));
        assert_eq!(add_months(jan31, 13), day::parse("2028-02-29"));
        assert_eq!(add_months(jan31, 11), day::parse("2027-12-31"));
    }
}
