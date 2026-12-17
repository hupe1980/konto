//! The TARGET2 calendar: the days on which SEPA direct debits settle.
//!
//! Every day except Saturday, Sunday, New Year's Day, Good Friday, Easter Monday, 1 May,
//! Christmas Day and 26 December is a TARGET business day [Guideline (EU) 2022/912, Annex I,
//! Appendix V, para. 2]; Easter is that of the calendar at the seat of the ECB, the Gregorian.
//! The SDD rulebook counts its business days on this calendar [EPC016-06 2025 v1.1, §4.3].

use time::{Date, Duration, Month, Weekday};

/// Easter Sunday of `year`, by the anonymous Gregorian computus.
#[must_use]
#[expect(
    clippy::many_single_char_names,
    reason = "the computus as published names its terms a to m"
)]
pub fn easter(year: i32) -> Option<Date> {
    let a = year.rem_euclid(19);
    let b = year.div_euclid(100);
    let c = year.rem_euclid(100);
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15).rem_euclid(30);
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k).rem_euclid(7);
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
    Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()
}

/// Whether `date` is a TARGET business day.
#[must_use]
pub fn is_target_day(date: Date) -> bool {
    if matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
        return false;
    }
    let fixed = matches!(
        (date.month(), date.day()),
        (Month::January | Month::May, 1) | (Month::December, 25 | 26)
    );
    if fixed {
        return false;
    }
    easter(date.year()).is_none_or(|easter| {
        date != easter - Duration::days(2) && date != easter + Duration::days(1)
    })
}

/// The first TARGET business day after `date`.
#[must_use]
pub fn next_target_day(date: Date) -> Date {
    let mut day = date;
    loop {
        match day.next_day() {
            Some(next) => day = next,
            None => return date,
        }
        if is_target_day(day) {
            return day;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        crate::day::parse(text).expect("a test date")
    }

    #[test]
    fn easter_matches_the_published_dates() {
        for (year, expected) in [
            (2024, date("2024-03-31")),
            (2025, date("2025-04-20")),
            (2026, date("2026-04-05")),
            (2027, date("2027-03-28")),
            (2028, date("2028-04-16")),
            (2029, date("2029-04-01")),
            (2030, date("2030-04-21")),
        ] {
            assert_eq!(easter(year), Some(expected), "{year}");
        }
    }

    #[test]
    fn closing_days_are_not_target_days() {
        for day in [
            date("2027-01-01"),
            date("2027-03-26"),
            date("2027-03-29"),
            date("2027-05-01"),
            date("2026-12-25"),
            date("2026-12-26"),
            date("2026-12-19"),
            date("2026-12-20"),
        ] {
            assert!(!is_target_day(day), "{day}");
        }
        assert!(is_target_day(date("2026-12-24")), "Christmas Eve settles");
        assert!(is_target_day(date("2026-12-31")), "New Year's Eve settles");
        assert!(!is_target_day(date("2027-10-03")), "a Sunday");
        assert!(!is_target_day(date("2026-10-03")), "a Saturday");
        assert!(
            is_target_day(date("2025-10-03")),
            "German Unity Day settles"
        );
    }

    #[test]
    fn the_next_target_day_skips_holidays_and_weekends() {
        assert_eq!(next_target_day(date("2026-12-24")), date("2026-12-28"));
        assert_eq!(next_target_day(date("2026-12-31")), date("2027-01-04"));
        assert_eq!(next_target_day(date("2027-03-25")), date("2027-03-30"));
    }
}
