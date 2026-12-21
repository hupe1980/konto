//! A billed line and its corrections.
//!
//! Every correction names the original line, never another correction, and moves what the
//! line stands at. konto decides from that alone what a correction is: the one that brings
//! the line to zero is its Storno, every other one a difference. A line never crosses zero,
//! and it stands at one price at a time, so no quantity is billed twice.

use konto_core::{ChargeId, Refusal, RefusalKind};
use rust_decimal::Decimal;

use crate::{Charge, ChargeAmount};

/// The most corrections one line takes.
pub const MAX_CORRECTIONS: u32 = 100;

/// An original charge and what it stands at after the corrections applied so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    original: ChargeId,
    is_correction: bool,
    tax_included: bool,
    sign: i8,
    stands: Stands,
    next: u32,
}

/// What a line stands at: nothing, a quantity at one unit and price, or a fixed amount.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stands {
    Zero,
    Metered {
        unit: String,
        unit_price: Decimal,
        quantity: Decimal,
    },
    Fixed(Decimal),
}

/// Where a correction lands in its line's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Its position: 1 for the first correction of the line.
    pub position: u32,
    /// Whether it brings the line to zero.
    pub storno: bool,
}

impl Stands {
    fn of(amount: &ChargeAmount) -> Self {
        match amount {
            ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            } => Self::Metered {
                unit: unit.clone(),
                unit_price: *unit_price,
                quantity: *quantity,
            },
            ChargeAmount::Fixed { amount } => Self::Fixed(*amount),
        }
        .settled()
    }

    fn settled(self) -> Self {
        match self {
            Self::Metered { quantity, .. } | Self::Fixed(quantity) if quantity.is_zero() => {
                Self::Zero
            }
            other => other,
        }
    }

    /// The sign of what stands: a price is never negative, so a quantity's sign is its amount's.
    fn sign(&self) -> i8 {
        let value = match self {
            Self::Zero => return 0,
            Self::Metered { quantity, .. } => quantity,
            Self::Fixed(amount) => amount,
        };
        if value.is_sign_negative() { -1 } else { 1 }
    }
}

impl Line {
    /// The line of `original`, before any correction.
    #[must_use]
    pub fn of(original: &Charge) -> Self {
        let stands = Stands::of(&original.amount);
        Self {
            original: original.id.clone(),
            is_correction: original.is_correction(),
            tax_included: original.tax_included,
            sign: stands.sign(),
            stands,
            next: 1,
        }
    }

    /// Whether the line stands at zero.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.stands == Stands::Zero
    }

    /// Apply `correction`, the next of the line: its position, and whether it is the Storno.
    ///
    /// # Errors
    ///
    /// - [`RefusalKind::CorrectionUnknown`]: it corrects another line, or the line is itself
    ///   a correction.
    /// - [`RefusalKind::CorrectionUnbalanced`]: it would turn the line into its opposite, or
    ///   bill it at another unit or price, without quantity, or net instead of with VAT
    ///   included (and the reverse), while the line still stands.
    /// - [`RefusalKind::TooLarge`]: the line has [`MAX_CORRECTIONS`] already.
    /// - [`RefusalKind::Overflow`]: a quantity outside exact arithmetic.
    pub fn apply(&mut self, correction: &Charge) -> Result<Step, Refusal> {
        let refuse =
            |kind, message: String| Err(Refusal::new(kind, message).about(correction.id.as_str()));
        let (id, original) = (&correction.id, &self.original);
        if correction.corrects.as_ref() != Some(original) {
            return refuse(
                RefusalKind::CorrectionUnknown,
                format!("Die Position {id} korrigiert nicht die Position {original}."),
            );
        }
        if self.is_correction {
            return refuse(
                RefusalKind::CorrectionUnknown,
                format!(
                    "Die Position {id} korrigiert {original}, selbst eine Korrektur; eine Korrektur nennt die ursprüngliche Position."
                ),
            );
        }
        if self.next > MAX_CORRECTIONS {
            return refuse(
                RefusalKind::TooLarge,
                format!("Die Position {original} hat bereits {MAX_CORRECTIONS} Korrekturen."),
            );
        }
        if !self.is_zero() && self.tax_included != correction.tax_included {
            let basis = |included| if included { "mit" } else { "ohne" };
            return refuse(
                RefusalKind::CorrectionUnbalanced,
                format!(
                    "Die Position {id} nennt ihren Betrag {} Umsatzsteuer, {original} {}; eine Korrektur nennt ihn wie ihre Position.",
                    basis(correction.tax_included),
                    basis(self.tax_included)
                ),
            );
        }
        let stands = match (&self.stands, &correction.amount) {
            (Stands::Zero, amount) => Stands::of(amount),
            (
                Stands::Metered {
                    unit,
                    unit_price,
                    quantity,
                },
                ChargeAmount::Metered {
                    unit: u,
                    unit_price: p,
                    quantity: q,
                },
            ) if unit == u && unit_price == p => Stands::Metered {
                unit: unit.clone(),
                unit_price: *unit_price,
                quantity: quantity.checked_add(*q).ok_or_else(Refusal::overflow)?,
            }
            .settled(),
            (Stands::Fixed(amount), ChargeAmount::Fixed { amount: more }) => {
                Stands::Fixed(amount.checked_add(*more).ok_or_else(Refusal::overflow)?).settled()
            }
            _ => {
                return refuse(
                    RefusalKind::CorrectionUnbalanced,
                    format!(
                        "Die Position {id} berechnet {original} zu einem anderen Preis, während {original} noch zum bisherigen steht; zuerst {original} stornieren, in derselben Lieferung."
                    ),
                );
            }
        };
        if stands.sign() != 0 && self.sign != 0 && stands.sign() != self.sign {
            return refuse(
                RefusalKind::CorrectionUnbalanced,
                format!(
                    "Die Position {id} korrigiert {original} über null hinaus; höchstens bis null korrigieren."
                ),
            );
        }
        let step = Step {
            position: self.next,
            storno: !self.is_zero() && stands == Stands::Zero,
        };
        // A line that started at zero takes the sign of its first amount.
        if self.sign == 0 {
            self.sign = stands.sign();
        }
        self.stands = stands;
        self.tax_included = correction.tax_included;
        self.next += 1;
        Ok(step)
    }
}
