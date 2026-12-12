//! A line explained down to the interval.
//!
//! A charge carries the digest of its producer's evidence, and the sealed bill covers that
//! digest. So whoever holds the bill can ask for the document behind a line, prove that it is
//! the one the producer rated from, and follow the billed quantity through every quarter
//! hour. [`explain`] does that with the same code on the server, on the command line and in
//! the customer's browser.
//!
//! konto checks what it can without knowing the contract: the digest, that the intervals
//! cover the service period without a gap, and that they add up to the billed quantity. How
//! a producer came to each value stays its own rule, which konto shows and never evaluates.

use konto_core::{
    ChargeId, Digest, Period, Refusal, RefusalKind, day, format_date_de, format_decimal_de, jcs,
    local, unit_label,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::Date;

use crate::bill::{Bill, turned};
use crate::charge::{Charge, ChargeAmount, CorrectionKind};
use crate::verify::{Verdict, recompute};

/// At most this many intervals: a leap year of quarter hours.
pub const MAX_INTERVALS: usize = 35_136;
/// At most this many factors beside the values.
pub const MAX_FACTORS: usize = 4;
/// At most this many characters in the producer's rule.
pub const MAX_RULE: usize = 1_000;
/// At most this many characters in a factor's label or a unit.
const MAX_LABEL: usize = 80;
/// At most this many characters in one value.
const MAX_VALUE: usize = 32;

/// What a producer says about how a quantity came about, as the member `trace` of its
/// evidence document. An unknown member is refused, so a misspelt one is not lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    /// When the first interval begins: the service period's first local midnight, in UTC.
    pub from: String,
    /// How long an interval is: 15, 30 or 60 minutes.
    pub step_minutes: u32,
    /// The UN/ECE unit of `values`, the charge's.
    pub unit: String,
    /// The billed quantity of each interval, as decimal strings.
    pub values: Vec<String>,
    /// What the values were computed from, interval by interval, such as the member's
    /// consumption and the community's generation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub factors: Vec<Factor>,
    /// How a value follows from the factors, in the producer's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// One series the values were computed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Factor {
    /// What it is, as the customer reads it.
    pub label: String,
    /// Its UN/ECE unit.
    pub unit: String,
    /// One decimal string per interval.
    pub values: Vec<String>,
}

/// A charge's quantity, followed through its days and intervals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Explanation {
    /// The charge explained.
    pub charge: ChargeId,
    /// The billed quantity.
    pub quantity: Decimal,
    /// Its UN/ECE unit.
    pub unit: String,
    /// How many intervals were added up.
    pub intervals: usize,
    /// How long one is.
    pub step_minutes: u32,
    /// The producer's rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The factors, in the order of every interval's `factors`.
    pub factors: Vec<FactorHead>,
    /// Whether the charge corrects an earlier one: then only what changed is listed.
    pub correction: bool,
    /// What the correction does: adds a difference, cancels the line, or rates it anew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<CorrectionKind>,
    /// The unit price before and now, for a correction at another price.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices: Option<Prices>,
    /// How many intervals changed; every one for a first charge.
    pub changed: usize,
    /// The days in order; for a correction the days with a change.
    pub days: Vec<DayTrace>,
    /// The result in German.
    pub message: String,
}

/// A unit price before a correction and with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Prices {
    /// The corrected line's.
    pub before: Decimal,
    /// The correction's.
    pub now: Decimal,
}

/// A factor's name and unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactorHead {
    /// What it is.
    pub label: String,
    /// Its UN/ECE unit.
    pub unit: String,
}

/// One calendar day of a trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayTrace {
    /// The day.
    #[serde(with = "day")]
    pub date: Date,
    /// `So, 25.10.2026`.
    pub label: String,
    /// What the day adds to the billed quantity; for a correction its change.
    pub quantity: Decimal,
    /// Its intervals.
    pub intervals: Vec<Interval>,
}

/// One interval of a trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Interval {
    /// When it begins on a German clock: `14:45`, `02:15 (2A)`.
    pub time: String,
    /// Its value.
    pub value: Decimal,
    /// The value before the correction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<Decimal>,
    /// The factors' values.
    pub factors: Vec<Decimal>,
}

/// What a customer receives to follow one line of a sealed bill: everything the check needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    /// The producer's document for the line.
    pub document: Value,
    /// For a correction, the line it corrects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<Corrected>,
}

/// The line a correction corrects, with the sealed bill that carried it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corrected {
    /// The bill the corrected line was on, sealed.
    pub bill: Bill,
    /// The producer's document for that line.
    pub document: Value,
}

/// `3 Viertelstunden`, `1 halben Stunde`.
fn count(step_minutes: u32, n: usize) -> String {
    let what = match (step_minutes, n) {
        (15, 1) => "Viertelstunde",
        (15, _) => "Viertelstunden",
        (30, 1) => "halben Stunde",
        (30, _) => "halben Stunden",
        (_, 1) => "Stunde",
        (_, _) => "Stunden",
    };
    format!("{} {what}", format_decimal_de(Decimal::from(n)))
}

/// The message of a trace that is complete, with how it was measured.
fn message(quantity: Decimal, unit: &str, checked: &Checked, changed: Option<usize>) -> String {
    let count = |n: usize| count(checked.step_minutes, n);
    let total = format!("{} {}", format_decimal_de(quantity), unit_label(unit));
    match changed {
        None => format!(
            "{total} aus {}: Nachweis unverändert, Zeitraum lückenlos, Summe stimmt.",
            count(checked.values.len())
        ),
        Some(changed) => format!(
            "{total} Änderung in {}: Nachweise unverändert, Zeitraum lückenlos, Summe stimmt.",
            count(changed)
        ),
    }
}

/// A trace read and found to cover its charge's period.
struct Checked {
    step_minutes: u32,
    values: Vec<Decimal>,
    factors: Vec<(FactorHead, Vec<Decimal>)>,
    rule: Option<String>,
}

fn invalid(charge: &Charge, why: impl core::fmt::Display) -> Refusal {
    Refusal::new(
        RefusalKind::EvidenceInvalid,
        format!("Der Nachweis der Position {} passt nicht: {why}", charge.id),
    )
    .about(charge.id.as_str())
}

/// A decimal as a person writes it: digits, one point, a minus. No exponent, no plus.
fn decimal(text: &str) -> Option<Decimal> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    let plain = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if text.len() > MAX_VALUE || !plain(whole) || !plain(fraction) {
        return None;
    }
    // Exact or not at all: a digit more than a decimal holds is refused, not rounded away.
    Decimal::from_str_exact(text).ok()
}

/// A text a customer reads: short, without control characters and without the marks that
/// make a reader see another order than was written.
fn readable(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text.chars().any(|c| {
            (c.is_control() && c != '\n')
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn series(charge: &Charge, name: &str, texts: &[String]) -> Result<Vec<Decimal>, Refusal> {
    texts
        .iter()
        .enumerate()
        .map(|(i, text)| {
            decimal(text).ok_or_else(|| {
                let shown: String = text.chars().take(MAX_VALUE).collect();
                invalid(
                    charge,
                    format!(
                        "Wert {} in „{name}“ ist keine Dezimalzahl: „{shown}“.",
                        i + 1
                    ),
                )
            })
        })
        .collect()
}

fn sum(values: &[Decimal]) -> Result<Decimal, Refusal> {
    values
        .iter()
        .try_fold(Decimal::ZERO, |sum, v| sum.checked_add(*v))
        .ok_or_else(Refusal::overflow)
}

/// The quantity and unit a trace can explain.
fn metered(charge: &Charge) -> Result<(Decimal, &str), Refusal> {
    match &charge.amount {
        ChargeAmount::Metered { quantity, unit, .. } => Ok((*quantity, unit)),
        ChargeAmount::Fixed { .. } => Err(invalid(
            charge,
            "sie ist ein fester Betrag ohne Menge und braucht keine Reihe.",
        )),
    }
}

fn seconds(period: Period) -> i64 {
    local::day_start(period.end()) - local::day_start(period.start())
}

/// Digest, shape and coverage of one charge's document.
fn check(charge: &Charge, document: &Value) -> Result<Checked, Refusal> {
    let digest = jcs::digest(document)?;
    if digest != charge.evidence {
        return Err(foreign(charge, &digest));
    }
    let (_, unit) = metered(charge)?;
    let trace = document
        .get("trace")
        .ok_or_else(|| invalid(charge, "das Feld trace fehlt."))?;
    let trace = Trace::deserialize(trace).map_err(|e| invalid(charge, e))?;

    if !matches!(trace.step_minutes, 15 | 30 | 60) {
        return Err(invalid(
            charge,
            format!(
                "ein Intervall dauert 15, 30 oder 60 Minuten, nicht {}.",
                trace.step_minutes
            ),
        ));
    }
    if trace.unit != unit {
        let shown: String = trace.unit.chars().take(MAX_LABEL).collect();
        return Err(invalid(
            charge,
            format!("die Einheit ist „{shown}“, abgerechnet wurde „{unit}“."),
        ));
    }
    let from = local::utc_text(local::day_start(charge.period.start()));
    if trace.from != from {
        let shown: String = trace.from.chars().take(MAX_VALUE).collect();
        return Err(invalid(
            charge,
            format!("die Reihe beginnt „{shown}“, der Leistungszeitraum {from}."),
        ));
    }
    let expected = usize::try_from(seconds(charge.period) / (i64::from(trace.step_minutes) * 60))
        .unwrap_or(usize::MAX);
    if expected > MAX_INTERVALS {
        return Err(Refusal::new(
            RefusalKind::TooLarge,
            format!("Ein Nachweis umfasst höchstens {MAX_INTERVALS} Intervalle."),
        )
        .about(charge.id.as_str()));
    }
    if trace.factors.len() > MAX_FACTORS {
        return Err(invalid(charge, format!("mehr als {MAX_FACTORS} Faktoren.")));
    }
    let lengths = std::iter::once(("values", trace.values.len())).chain(
        trace
            .factors
            .iter()
            .map(|f| (f.label.as_str(), f.values.len())),
    );
    for (name, length) in lengths {
        if length != expected {
            let name: String = name.chars().take(MAX_LABEL).collect();
            return Err(invalid(
                charge,
                format!("„{name}“ hat {length} Intervalle, der Leistungszeitraum {expected}."),
            ));
        }
    }
    if trace
        .rule
        .as_deref()
        .is_some_and(|r| !readable(r, MAX_RULE))
        || trace
            .factors
            .iter()
            .any(|f| !readable(&f.label, MAX_LABEL) || !readable(&f.unit, MAX_LABEL))
    {
        return Err(invalid(
            charge,
            "eine Bezeichnung, eine Einheit oder die Regel ist leer, zu lang oder enthält Steuerzeichen.",
        ));
    }
    let values = series(charge, "values", &trace.values)?;
    let factors = trace
        .factors
        .into_iter()
        .map(|f| {
            let values = series(charge, &f.label, &f.values)?;
            Ok((
                FactorHead {
                    label: f.label,
                    unit: f.unit,
                },
                values,
            ))
        })
        .collect::<Result<_, Refusal>>()?;
    Ok(Checked {
        step_minutes: trace.step_minutes,
        values,
        factors,
        rule: trace.rule,
    })
}

fn foreign(charge: &Charge, digest: &Digest) -> Refusal {
    Refusal::new(
        RefusalKind::EvidenceForeign,
        format!(
            "Das Dokument ist nicht der Nachweis der Position {}: Es hat die Prüfsumme {digest}, die Position nennt {}.",
            charge.id, charge.evidence
        ),
    )
    .about(charge.id.as_str())
}

/// Follow a charge's quantity through the intervals of its evidence `document`.
///
/// A correction is explained by the difference from the charge it corrects, which
/// `corrected` holds with its own document; only what changed is listed.
///
/// # Errors
///
/// - [`RefusalKind::EvidenceForeign`]: the document is not the one the charge was rated from.
/// - [`RefusalKind::EvidenceInvalid`]: the trace is malformed, leaves a gap or does not add up.
/// - [`RefusalKind::EvidenceMissing`]: a correction without the corrected charge's document.
/// - [`RefusalKind::TooLarge`]: more than [`MAX_INTERVALS`].
pub fn explain(
    charge: &Charge,
    document: &Value,
    corrected: Option<(&Charge, &Value)>,
) -> Result<Explanation, Refusal> {
    trace(charge, document, corrected, false)
}

/// [`explain`], with the signs a Gutschrift's reader expects when `self_billed`: its quantities are
/// billed as negative and read as what the generator fed in.
fn trace(
    charge: &Charge,
    document: &Value,
    corrected: Option<(&Charge, &Value)>,
    self_billed: bool,
) -> Result<Explanation, Refusal> {
    let now = check(charge, document)?;
    let (quantity, unit) = metered(charge)?;
    let (old, before) = match (&charge.corrects, corrected) {
        (None, _) => (None, None),
        (Some(id), Some((old, document))) if &old.id == id => {
            if old.period != charge.period {
                return Err(invalid(
                    charge,
                    format!("die korrigierte Position {id} hat einen anderen Leistungszeitraum."),
                ));
            }
            let was = check(old, document)?;
            if was.step_minutes != now.step_minutes || metered(old)?.1 != unit {
                return Err(invalid(
                    charge,
                    format!(
                        "die korrigierte Position {id} hat eine andere Einheit oder Intervalldauer."
                    ),
                ));
            }
            (Some(old), Some(was.values))
        }
        (Some(id), _) => {
            return Err(Refusal::new(
                RefusalKind::EvidenceMissing,
                format!(
                    "Die Position {} korrigiert {id}, deren Nachweis fehlt.",
                    charge.id
                ),
            )
            .about(id.as_str()));
        }
    };

    let kind = classify(charge, old, quantity, unit, &now.values, before.as_deref())?;
    let mut days = days(charge.period, &now, before.as_deref())?;
    let quantity = if self_billed {
        turned(quantity)
    } else {
        quantity
    };
    if self_billed {
        for day in &mut days {
            day.quantity = turned(day.quantity);
            for i in &mut day.intervals {
                i.value = turned(i.value);
                i.was = i.was.map(turned);
            }
        }
    }
    let changed = days.iter().map(|d| d.intervals.len()).sum();
    let prices = old.and_then(|old| repriced(old, charge));
    let message = match kind {
        Some(kind @ (CorrectionKind::Reversal | CorrectionKind::Rerating)) => {
            corrected_message(kind, quantity, unit, prices, now.step_minutes, changed)
        }
        _ => message(quantity, unit, &now, before.is_some().then_some(changed)),
    };
    Ok(Explanation {
        charge: charge.id.clone(),
        quantity,
        unit: unit.to_owned(),
        intervals: now.values.len(),
        step_minutes: now.step_minutes,
        message,
        rule: now.rule,
        factors: now.factors.into_iter().map(|(head, _)| head).collect(),
        correction: before.is_some(),
        kind,
        prices,
        changed,
        days,
    })
}

/// How `charge` corrects `old`, once its quantity is what its kind demands of the traces.
fn classify(
    charge: &Charge,
    old: Option<&Charge>,
    quantity: Decimal,
    unit: &str,
    now: &[Decimal],
    before: Option<&[Decimal]>,
) -> Result<Option<CorrectionKind>, Refusal> {
    let total = sum(now)?;
    let was = before.map(sum).transpose()?;
    let difference = match was {
        Some(was) => total.checked_sub(was).ok_or_else(Refusal::overflow)?,
        None => total,
    };
    let kind = old.map(|old| {
        if charge.reversal {
            CorrectionKind::Reversal
        } else if charge.reprices(old) || (difference != quantity && total == quantity) {
            CorrectionKind::Rerating
        } else {
            CorrectionKind::Difference
        }
    });
    // A reversal cancels the old quantity with the old trace; a new rating holds the whole
    // quantity; a difference what changed.
    let expected = match kind {
        Some(CorrectionKind::Reversal) => {
            if before != Some(now) {
                return Err(invalid(
                    charge,
                    "eine Stornierung hat den Nachweis der stornierten Position.",
                ));
            }
            -total
        }
        Some(CorrectionKind::Rerating) => total,
        _ => difference,
    };
    if expected != quantity {
        let code = unit_label(unit);
        return Err(invalid(
            charge,
            format!(
                "die Intervalle ergeben {} {code}, abgerechnet sind {} {code}.",
                format_decimal_de(expected),
                format_decimal_de(quantity)
            ),
        ));
    }
    Ok(kind)
}

/// The unit price before and now, when `charge` bills `old`'s quantity at another one.
fn repriced(old: &Charge, charge: &Charge) -> Option<Prices> {
    match (&old.amount, &charge.amount) {
        (
            ChargeAmount::Metered {
                unit_price: before, ..
            },
            ChargeAmount::Metered {
                unit_price: now, ..
            },
        ) if before != now => Some(Prices {
            before: *before,
            now: *now,
        }),
        _ => None,
    }
}

/// The message of a reversal or a new rating.
fn corrected_message(
    kind: CorrectionKind,
    quantity: Decimal,
    unit: &str,
    prices: Option<Prices>,
    step_minutes: u32,
    changed: usize,
) -> String {
    let (amount, code) = (format_decimal_de(quantity), unit_label(unit));
    if kind == CorrectionKind::Reversal {
        return format!(
            "{amount} {code}: hebt die bisherige Berechnung auf; Nachweis wie bisher, Zeitraum lückenlos, Summe stimmt."
        );
    }
    let price = prices.map_or_else(String::new, |p| {
        format!(
            " zu {} statt bisher {} €/{code}",
            format_decimal_de(p.now),
            format_decimal_de(p.before)
        )
    });
    let what = if changed == 0 {
        "keine Menge hat sich geändert".to_owned()
    } else {
        format!("Änderung in {}", count(step_minutes, changed))
    };
    format!(
        "{amount} {code} neu berechnet{price}, {what}: Nachweise unverändert, Zeitraum lückenlos, Summe stimmt."
    )
}

/// Follow the line of `charge` on a sealed `bill` through its evidence.
///
/// The charge is taken from the bill, so the digest the document must have is the one the
/// bill's own digest covers. A corrected line is taken from its own sealed bill, which must
/// recompute and be one the bill says it corrects; no word of whoever delivers the evidence
/// is believed. On a Gutschrift the quantities have the sign the generator reads, as
/// [`Bill::as_read`] gives them.
///
/// # Errors
///
/// As [`explain`]; [`RefusalKind::ForeignInput`] for a charge that is not on the bill, and
/// [`RefusalKind::EvidenceForeign`] for a corrected line from another or an altered bill.
pub fn explain_line(
    bill: &Bill,
    charge: &ChargeId,
    evidence: &Evidence,
) -> Result<Explanation, Refusal> {
    let find = |bill: &Bill, id: &ChargeId| -> Option<Charge> {
        bill.request.charges.iter().find(|c| &c.id == id).cloned()
    };
    let line = find(bill, charge).ok_or_else(|| {
        Refusal::new(
            RefusalKind::ForeignInput,
            format!("Die Position {charge} steht nicht auf der Rechnung."),
        )
        .about(charge.as_str())
    })?;
    let corrected = match (&line.corrects, &evidence.corrected) {
        (Some(id), Some(c)) => {
            let named = c.bill.number().is_some_and(|n| {
                bill.number() == Some(n) || bill.request.preceding.iter().any(|p| &p.number == n)
            });
            let old = find(&c.bill, id).filter(|_| {
                named
                    && c.bill.request.account == bill.request.account
                    && c.bill.request.creditor == bill.request.creditor
                    && recompute(&c.bill) == Verdict::Matches
            });
            let old = old.ok_or_else(|| {
                Refusal::new(
                    RefusalKind::EvidenceForeign,
                    format!(
                        "Die korrigierte Position {id} stammt nicht von einer Rechnung, die diese Rechnung korrigiert."
                    ),
                )
                .about(id.as_str())
            })?;
            Some((old, &c.document))
        }
        _ => None,
    };
    trace(
        &line,
        &evidence.document,
        corrected
            .as_ref()
            .map(|(charge, document)| (charge, *document)),
        bill.self_billed(),
    )
}

/// The intervals by calendar day, without those a correction left as they were.
fn days(
    period: Period,
    now: &Checked,
    before: Option<&[Decimal]>,
) -> Result<Vec<DayTrace>, Refusal> {
    let step = i64::from(now.step_minutes) * 60;
    let mut days = Vec::new();
    let mut at = 0;
    let mut date = period.start();
    while date < period.end() {
        let next = date.next_day().ok_or_else(Refusal::overflow)?;
        let length = local::day_start(next) - local::day_start(date);
        let mut quantity = Decimal::ZERO;
        let mut intervals = Vec::new();
        for i in 0..length / step {
            let value = now.values[at];
            let was = before.map(|b| b[at]);
            if was != Some(value) {
                quantity = quantity
                    .checked_add(value)
                    .and_then(|q| q.checked_sub(was.unwrap_or_default()))
                    .ok_or_else(Refusal::overflow)?;
                intervals.push(Interval {
                    time: local::clock_label(date, i * step),
                    value,
                    was,
                    factors: now.factors.iter().map(|(_, values)| values[at]).collect(),
                });
            }
            at += 1;
        }
        if !intervals.is_empty() {
            let weekday = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"]
                [usize::from(date.weekday().number_days_from_monday())];
            days.push(DayTrace {
                date,
                label: format!("{weekday}, {}", format_date_de(date)),
                quantity,
                intervals,
            });
        }
        date = next;
    }
    Ok(days)
}
