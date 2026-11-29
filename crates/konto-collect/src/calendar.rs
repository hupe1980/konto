//! Counting leads in the unit the terms name. Public holidays are the caller's: they
//! differ per Land, and konto keeps no calendar of law.

use std::collections::BTreeSet;

use time::{Date, Weekday};

use crate::terms::{Lead, LeadUnit};

/// The date `lead` after `from`: `from` itself does not count; the last counted day is the
/// result. `None` only beyond the calendar's range.
#[must_use]
pub fn add_lead(from: Date, lead: &Lead, holidays: &[Date]) -> Option<Date> {
    if lead.unit == LeadUnit::CalendarDays {
        return Date::from_julian_day(
            from.to_julian_day()
                .checked_add(i32::try_from(lead.days).ok()?)?,
        )
        .ok();
    }
    let holidays: BTreeSet<&Date> = holidays.iter().collect();
    let mut day = from;
    let mut counted = 0;
    while counted < lead.days {
        day = day.next_day()?;
        let skipped = holidays.contains(&day)
            || day.weekday() == Weekday::Sunday
            || (lead.unit == LeadUnit::BusinessDays && day.weekday() == Weekday::Saturday);
        if !skipped {
            counted += 1;
        }
    }
    Some(day)
}

#[cfg(test)]
mod tests {
    use konto_core::day;

    use super::*;

    fn d(text: &str) -> Date {
        day::parse(text).unwrap()
    }

    fn lead(days: u32, unit: LeadUnit) -> Lead {
        Lead { days, unit }
    }

    #[test]
    fn working_days_across_christmas_and_new_year() {
        let holidays = [d("2027-12-25"), d("2027-12-26"), d("2028-01-01")];
        assert_eq!(
            add_lead(d("2027-12-23"), &lead(8, LeadUnit::WorkingDays), &holidays),
            Some(d("2028-01-04"))
        );
    }

    #[test]
    fn saturday_counts_as_a_working_day_not_a_business_day() {
        assert_eq!(
            add_lead(d("2027-03-05"), &lead(2, LeadUnit::WorkingDays), &[]),
            Some(d("2027-03-08"))
        );
        assert_eq!(
            add_lead(d("2027-03-05"), &lead(2, LeadUnit::BusinessDays), &[]),
            Some(d("2027-03-09"))
        );
    }

    #[test]
    fn calendar_days() {
        assert_eq!(
            add_lead(d("2027-03-01"), &lead(28, LeadUnit::CalendarDays), &[]),
            Some(d("2027-03-29"))
        );
        assert_eq!(
            add_lead(d("2027-03-01"), &lead(0, LeadUnit::WorkingDays), &[]),
            Some(d("2027-03-01"))
        );
    }
}
