//! German local time as arithmetic: what a quarter hour of a load profile is called.
//!
//! Metering intervals run in UTC, a bill runs in calendar days, and twice a year the two
//! disagree: the last Sunday of March has 23 hours and the last Sunday of October 25
//! [SoZV § 2 Abs. 1, 2]. The rule is arithmetic and not data, so it needs no time zone
//! database and gives the same answer in a browser.

use time::{Date, Month};

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// The last Sunday of a month with 31 days.
fn last_sunday(year: i32, month: Month) -> Option<Date> {
    let last = Date::from_calendar_date(year, month, 31).ok()?;
    let back = i64::from(last.weekday().number_days_from_sunday());
    last.checked_sub(time::Duration::days(back))
}

/// Seconds since 1970-01-01T00:00:00Z of `date` at 00:00 UTC.
fn utc_midnight(date: Date) -> i64 {
    // 2 440 588 is the Julian day of 1970-01-01.
    i64::from(date.to_julian_day() - 2_440_588) * DAY
}

/// The instants of one year between which summer time holds: 01:00 UTC on both Sundays.
fn summer(year: i32) -> Option<(i64, i64)> {
    Some((
        utc_midnight(last_sunday(year, Month::March)?) + HOUR,
        utc_midnight(last_sunday(year, Month::October)?) + HOUR,
    ))
}

/// The instant `date` begins in Germany, in seconds since 1970-01-01T00:00:00Z.
#[must_use]
pub fn day_start(date: Date) -> i64 {
    let winter = utc_midnight(date) - HOUR;
    match summer(date.year()) {
        Some((from, to)) if winter >= from && winter < to + HOUR => winter - HOUR,
        _ => winter,
    }
}

/// How an instant of `date` reads on a German clock: `14:45`, and in October's doubled hour
/// `02:15 (2A)`, then `02:15 (2B)` [SoZV § 2 Abs. 2 Satz 4].
///
/// `seconds` counts from [`day_start`] of `date`.
#[must_use]
pub fn clock_label(date: Date, seconds: i64) -> String {
    let start = day_start(date);
    let at = start + seconds;
    let in_summer = summer(date.year()).is_some_and(|(from, to)| at >= from && at < to);
    let offset = if in_summer { 2 * HOUR } else { HOUR };
    let minutes = (at + offset).rem_euclid(DAY) / 60;
    let doubled = minutes / 60 == 2
        && last_sunday(date.year(), Month::October).is_some_and(|sunday| sunday == date);
    let suffix = match (doubled, in_summer) {
        (false, _) => "",
        (true, true) => " (2A)",
        (true, false) => " (2B)",
    };
    format!("{:02}:{:02}{suffix}", minutes / 60, minutes % 60)
}

/// How far German clocks are ahead of UTC at `instant` (seconds since 1970-01-01T00:00:00Z):
/// 7,200 in summer time, else 3,600 [SoZV § 2 Abs. 1].
#[must_use]
pub fn utc_offset(instant: i64) -> i64 {
    let days = i32::try_from(instant.div_euclid(DAY)).unwrap_or(i32::MAX - 2_440_588);
    let year = Date::from_julian_day(days + 2_440_588).map_or(1970, Date::year);
    if summer(year).is_some_and(|(from, to)| instant >= from && instant < to) {
        2 * HOUR
    } else {
        HOUR
    }
}

/// The day an instant (seconds since 1970-01-01T00:00:00Z) falls on in Germany: a bank's
/// business day is a German one, so 23:30 UTC in summer is already tomorrow.
#[must_use]
pub fn german_date(instant: i64) -> Date {
    let local = instant + utc_offset(instant);
    let days = i32::try_from(local.div_euclid(DAY)).unwrap_or(i32::MAX - 2_440_588);
    Date::from_julian_day(days + 2_440_588).unwrap_or(Date::MIN)
}

/// `YYYY-MM-DDTHH:MM:SSZ` of an instant given in seconds since 1970-01-01T00:00:00Z.
#[must_use]
pub fn utc_text(instant: i64) -> String {
    let days = i32::try_from(instant.div_euclid(DAY)).unwrap_or(i32::MAX - 2_440_588);
    let date = Date::from_julian_day(days + 2_440_588).unwrap_or(Date::MAX);
    let s = instant.rem_euclid(DAY);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        crate::period::day::format(date),
        s / 3_600,
        s / 60 % 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::day;

    fn hours(text: &str) -> i64 {
        let date = day::parse(text).unwrap();
        (day_start(date.next_day().unwrap()) - day_start(date)) / HOUR
    }

    #[test]
    fn the_changes_of_three_years_make_the_short_and_the_long_day() {
        for (short, long) in [
            ("2026-03-29", "2026-10-25"),
            ("2027-03-28", "2027-10-31"),
            ("2028-03-26", "2028-10-29"),
        ] {
            assert_eq!((hours(short), hours(long)), (23, 25), "{short} {long}");
        }
        let mut date = day::parse("2026-01-01").unwrap();
        let mut odd = 0;
        while date.year() == 2026 {
            odd += i32::from(hours(&day::format(date)) != 24);
            date = date.next_day().unwrap();
        }
        assert_eq!(odd, 2);
    }

    #[test]
    fn the_offset_switches_at_one_utc_on_both_sundays() {
        let at = |text: &str| {
            let (date, time) = text.split_once('T').unwrap();
            let seconds: i64 = time
                .trim_end_matches('Z')
                .split(':')
                .zip([HOUR, 60, 1])
                .map(|(v, unit)| v.parse::<i64>().unwrap() * unit)
                .sum();
            utc_midnight(day::parse(date).unwrap()) + seconds
        };
        for (instant, offset) in [
            ("2027-03-28T00:59:59Z", HOUR),
            ("2027-03-28T01:00:00Z", 2 * HOUR),
            ("2027-10-31T00:59:59Z", 2 * HOUR),
            ("2027-10-31T01:00:00Z", HOUR),
            ("2027-01-15T12:00:00Z", HOUR),
        ] {
            assert_eq!(utc_offset(at(instant)), offset, "{instant}");
        }
    }

    #[test]
    fn a_day_begins_at_local_midnight() {
        for (date, instant) in [
            ("2026-10-01", "2026-09-30T22:00:00Z"),
            ("2026-10-25", "2026-10-24T22:00:00Z"),
            ("2026-10-26", "2026-10-25T23:00:00Z"),
            ("2026-03-29", "2026-03-28T23:00:00Z"),
            ("2026-03-30", "2026-03-29T22:00:00Z"),
            ("1970-01-01", "1969-12-31T23:00:00Z"),
        ] {
            assert_eq!(utc_text(day_start(day::parse(date).unwrap())), instant);
        }
    }

    #[test]
    fn the_doubled_hour_is_named_twice_and_the_lost_one_never() {
        let labels = |text: &str| -> Vec<String> {
            let date = day::parse(text).unwrap();
            (0..hours(text) * 4)
                .map(|i| clock_label(date, i * 900))
                .collect()
        };
        let october = labels("2026-10-25");
        assert_eq!(
            october[7..18],
            [
                "01:45",
                "02:00 (2A)",
                "02:15 (2A)",
                "02:30 (2A)",
                "02:45 (2A)",
                "02:00 (2B)",
                "02:15 (2B)",
                "02:30 (2B)",
                "02:45 (2B)",
                "03:00",
                "03:15"
            ]
        );
        let march = labels("2026-03-29");
        assert_eq!(march[6..10], ["01:30", "01:45", "03:00", "03:15"]);
        assert_eq!(labels("2026-06-01").last().unwrap(), "23:45");
    }

    #[test]
    fn a_german_day_begins_at_local_midnight() {
        // `seconds` after 00:00 UTC of `text`.
        let at = |text: &str, seconds: i64| {
            day::parse(text)
                .unwrap()
                .midnight()
                .assume_utc()
                .unix_timestamp()
                + seconds
        };
        let d = |text: &str| day::parse(text).unwrap();
        assert_eq!(
            german_date(at("2027-07-01", 22 * HOUR - 1)),
            d("2027-07-01")
        );
        assert_eq!(
            german_date(at("2027-07-01", 22 * HOUR)),
            d("2027-07-02"),
            "summer: +2"
        );
        assert_eq!(
            german_date(at("2027-01-01", 23 * HOUR - 1)),
            d("2027-01-01")
        );
        assert_eq!(
            german_date(at("2027-01-01", 23 * HOUR)),
            d("2027-01-02"),
            "winter: +1"
        );
    }
}
