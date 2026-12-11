//! Quantities and units as a German reader sees them: `1.234,5 kWh`.

use rust_decimal::Decimal;

/// A decimal the German way: `312,4`, `1.234,5678`, every digit kept.
#[must_use]
pub fn format_decimal_de(value: Decimal) -> String {
    let text = value.normalize().abs().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(c);
    }
    let sign = if value < Decimal::ZERO { "−" } else { "" };
    if fraction.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped},{fraction}")
    }
}

/// The reader-facing unit of a UN/ECE code.
#[must_use]
pub fn unit_label(code: &str) -> &str {
    match code {
        "KWH" => "kWh",
        "MTQ" => "m³",
        "HUR" => "h",
        "MIN" => "min",
        "DAY" => "Tage",
        "MON" => "Monate",
        "KMT" => "km",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_numbers_and_units() {
        for (value, text) in [
            ("1234.5678", "1.234,5678"),
            ("312.40", "312,4"),
            ("-2", "−2"),
            ("0.000", "0"),
        ] {
            assert_eq!(format_decimal_de(value.parse().unwrap()), text);
        }
        assert_eq!((unit_label("MTQ"), unit_label("H87")), ("m³", "H87"));
    }
}
