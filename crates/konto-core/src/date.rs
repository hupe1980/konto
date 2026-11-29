//! Dates as a German reader sees them: `31.12.2026`.

use time::Date;

/// `31.12.2026`.
#[must_use]
pub fn format_date_de(date: Date) -> String {
    format!(
        "{:02}.{:02}.{:04}",
        date.day(),
        u8::from(date.month()),
        date.year()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::day;

    #[test]
    fn german_date() {
        assert_eq!(
            format_date_de(day::parse("2026-12-31").unwrap()),
            "31.12.2026"
        );
        assert_eq!(
            format_date_de(day::parse("2027-03-09").unwrap()),
            "09.03.2027"
        );
    }
}
