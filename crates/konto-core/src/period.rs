//! Days and periods. A period is half-open: `[start, end)`.

use serde::{Deserialize, Serialize};
use time::Date;

use crate::refusal::{Refusal, RefusalKind};

/// `time::Date` as `YYYY-MM-DD`, without the `time` crate's formatting features.
pub mod day {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};
    use time::Date;

    /// `YYYY-MM-DD`.
    #[must_use]
    pub fn format(date: Date) -> String {
        format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        )
    }

    /// Parse `YYYY-MM-DD` (years 1–9999).
    #[must_use]
    pub fn parse(text: &str) -> Option<Date> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let digits = |range: core::ops::Range<usize>| -> Option<u32> {
            text.get(range.clone())
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse().ok())
        };
        let year = i32::try_from(digits(0..4)?).ok().filter(|y| *y >= 1)?;
        let month = time::Month::try_from(u8::try_from(digits(5..7)?).ok()?).ok()?;
        let day = u8::try_from(digits(8..10)?).ok()?;
        Date::from_calendar_date(year, month, day).ok()
    }

    /// Serialise as `YYYY-MM-DD`.
    ///
    /// # Errors
    ///
    /// Only the serializer's own.
    pub fn serialize<S: Serializer>(date: &Date, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format(*date))
    }

    /// Deserialise from `YYYY-MM-DD`.
    ///
    /// # Errors
    ///
    /// A text that is not a valid calendar date.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse(&text).ok_or_else(|| D::Error::custom(format!("kein Datum (JJJJ-MM-TT): {text}")))
    }
}

/// An optional `time::Date` as `YYYY-MM-DD` or `null`.
pub mod day_option {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};
    use time::Date;

    use super::day;

    /// Serialise as `YYYY-MM-DD` or `null`.
    ///
    /// # Errors
    ///
    /// Only the serializer's own.
    pub fn serialize<S: Serializer>(date: &Option<Date>, serializer: S) -> Result<S::Ok, S::Error> {
        match date {
            Some(d) => serializer.serialize_some(&day::format(*d)),
            None => serializer.serialize_none(),
        }
    }

    /// Deserialise from `YYYY-MM-DD` or `null`.
    ///
    /// # Errors
    ///
    /// A text that is not a valid calendar date.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Date>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| {
                day::parse(&text)
                    .ok_or_else(|| D::Error::custom(format!("kein Datum (JJJJ-MM-TT): {text}")))
            })
            .transpose()
    }
}

/// A list of `time::Date` as `YYYY-MM-DD` texts.
pub mod day_list {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _, ser::SerializeSeq as _};
    use time::Date;

    use super::day;

    /// Serialise as a list of `YYYY-MM-DD`.
    ///
    /// # Errors
    ///
    /// Only the serializer's own.
    pub fn serialize<S: Serializer>(dates: &[Date], serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(dates.len()))?;
        for d in dates {
            seq.serialize_element(&day::format(*d))?;
        }
        seq.end()
    }

    /// Deserialise from a list of `YYYY-MM-DD`.
    ///
    /// # Errors
    ///
    /// Any text that is not a valid calendar date.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Date>, D::Error> {
        Vec::<String>::deserialize(deserializer)?
            .iter()
            .map(|text| {
                day::parse(text)
                    .ok_or_else(|| D::Error::custom(format!("kein Datum (JJJJ-MM-TT): {text}")))
            })
            .collect()
    }
}

/// A half-open period of whole days: from `start` (inclusive) to `end` (exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawPeriod", into = "RawPeriod")]
pub struct Period {
    start: Date,
    end: Date,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPeriod {
    #[serde(with = "day")]
    start: Date,
    #[serde(with = "day")]
    end: Date,
}

impl TryFrom<RawPeriod> for Period {
    type Error = Refusal;
    fn try_from(raw: RawPeriod) -> Result<Self, Refusal> {
        Self::new(raw.start, raw.end)
    }
}

impl From<Period> for RawPeriod {
    fn from(p: Period) -> Self {
        Self {
            start: p.start,
            end: p.end,
        }
    }
}

impl Period {
    /// `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::InvalidPeriod`] unless `start < end`.
    pub fn new(start: Date, end: Date) -> Result<Self, Refusal> {
        if start >= end {
            return Err(Refusal::new(
                RefusalKind::InvalidPeriod,
                format!(
                    "Der Zeitraum {} bis {} endet nicht nach seinem Beginn.",
                    day::format(start),
                    day::format(end)
                ),
            ));
        }
        Ok(Self { start, end })
    }

    /// The first day.
    #[must_use]
    pub const fn start(&self) -> Date {
        self.start
    }

    /// The day after the last.
    #[must_use]
    pub const fn end(&self) -> Date {
        self.end
    }

    /// The number of days, at least 1.
    #[must_use]
    pub fn days(&self) -> u32 {
        u32::try_from(self.end.to_julian_day() - self.start.to_julian_day()).unwrap_or(u32::MAX)
    }

    /// Whether `other` lies entirely within this period.
    #[must_use]
    pub fn contains(&self, other: &Self) -> bool {
        other.start >= self.start && other.end <= self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_across_a_leap_february_and_the_year_end() {
        let feb = Period::new(
            day::parse("2028-02-01").unwrap(),
            day::parse("2028-03-01").unwrap(),
        );
        assert_eq!(feb.unwrap().days(), 29);
        let dec = Period::new(
            day::parse("2027-12-01").unwrap(),
            day::parse("2028-01-01").unwrap(),
        );
        assert_eq!(dec.unwrap().days(), 31);
    }

    #[test]
    fn json_round_trip_and_refusal() {
        let p: Period =
            serde_json::from_str(r#"{"start":"2027-01-01","end":"2027-02-01"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&p).unwrap(),
            r#"{"start":"2027-01-01","end":"2027-02-01"}"#
        );
        assert!(
            serde_json::from_str::<Period>(r#"{"start":"2027-02-01","end":"2027-02-01"}"#).is_err()
        );
        assert!(day::parse("2027-02-30").is_none());
        assert!(day::parse("27-02-01").is_none());
    }
}
