//! Money as a German reader sees it: `1.234,56 €`.

use rust_decimal::{Decimal, RoundingStrategy};

fn digits(amount: Decimal) -> String {
    let rounded = amount
        .abs()
        .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    let text = format!("{rounded:.2}");
    let (whole, cents) = text.split_once('.').unwrap_or((&text, "00"));
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    format!("{grouped},{cents} €")
}

fn is_negative(amount: Decimal) -> bool {
    amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero) < Decimal::ZERO
}

/// `1.234,56 €`, and `−1.234,56 €` below zero. Rounded half away from zero to the cent.
#[must_use]
pub fn format_eur(amount: Decimal) -> String {
    if is_negative(amount) {
        format!("−{}", digits(amount))
    } else {
        digits(amount)
    }
}

/// `+1.234,56 €`, `−3,20 €` or `0,00 €`: a change, with its sign.
#[must_use]
pub fn format_eur_signed(amount: Decimal) -> String {
    let rounded = amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    if rounded > Decimal::ZERO {
        format!("+{}", digits(amount))
    } else {
        format_eur(amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn german_grouping_and_sign() {
        assert_eq!(format_eur(d("1234.56")), "1.234,56 €");
        assert_eq!(format_eur(d("1234567.5")), "1.234.567,50 €");
        assert_eq!(format_eur(d("0")), "0,00 €");
        assert_eq!(format_eur(d("-3.2")), "−3,20 €");
        assert_eq!(format_eur(d("-0.001")), "0,00 €");
        assert_eq!(format_eur(d("0.005")), "0,01 €");
        assert_eq!(format_eur_signed(d("58.39")), "+58,39 €");
        assert_eq!(format_eur_signed(d("-3.2")), "−3,20 €");
        assert_eq!(format_eur_signed(d("0")), "0,00 €");
        assert_eq!(format_eur(d("999")), "999,00 €");
        assert_eq!(format_eur(d("100000")), "100.000,00 €");
    }
}
