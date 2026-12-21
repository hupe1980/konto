//! Nachrechnen: recompute a bill from its own inputs and name the first difference.

use konto_core::{Digest, format_eur};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::bill::{Bill, digest};
use crate::compose::{Computed, compose};

/// The first element where a bill and its recomputation differ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// What differs, in German: „Zeile strom-1“, „Zahlbetrag“, „Prüfsumme“.
    pub element: String,
    /// What the bill states.
    pub stated: String,
    /// What the recomputation gives.
    pub recomputed: String,
}

/// The outcome of recomputing a bill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// Every line, group, total and the digest match.
    Matches,
    /// The first difference.
    Differs(Difference),
}

impl Verdict {
    /// The verdict as a German sentence for the customer.
    #[must_use]
    pub fn message_de(&self) -> String {
        match self {
            Self::Matches => "Stimmt auf den Cent.".to_owned(),
            Self::Differs(d) => format!(
                "Abweichung bei {}: angegeben {}, nachgerechnet {}.",
                d.element, d.stated, d.recomputed
            ),
        }
    }
}

fn differs(
    element: impl Into<String>,
    stated: impl Into<String>,
    recomputed: impl Into<String>,
) -> Verdict {
    Verdict::Differs(Difference {
        element: element.into(),
        stated: stated.into(),
        recomputed: recomputed.into(),
    })
}

fn amount(element: &str, stated: Decimal, recomputed: Decimal) -> Option<Verdict> {
    (stated != recomputed).then(|| differs(element, format_eur(stated), format_eur(recomputed)))
}

fn end_price(of: &str, stated: Option<Decimal>, recomputed: Option<Decimal>) -> Option<Verdict> {
    let shown = |v: Option<Decimal>| v.map_or_else(|| "keiner".to_owned(), format_eur);
    (stated != recomputed)
        .then(|| differs(format!("{of}, Endpreis"), shown(stated), shown(recomputed)))
}

fn compare(stated: &Computed, again: &Computed) -> Option<Verdict> {
    if stated.sections.len() != again.sections.len() {
        return Some(differs(
            "Anzahl der Abschnitte",
            stated.sections.len().to_string(),
            again.sections.len().to_string(),
        ));
    }
    for (s, a) in stated.sections.iter().zip(&again.sections) {
        if s.key != a.key {
            return Some(differs("Abschnittsfolge", s.key.as_str(), a.key.as_str()));
        }
        if s.lines.len() != a.lines.len() {
            return Some(differs(
                format!("Abschnitt {}", s.key),
                format!("{} Zeilen", s.lines.len()),
                format!("{} Zeilen", a.lines.len()),
            ));
        }
        for (sl, al) in s.lines.iter().zip(&a.lines) {
            if sl.charge != al.charge {
                return Some(differs(
                    format!("Abschnitt {}", s.key),
                    sl.charge.as_str(),
                    al.charge.as_str(),
                ));
            }
            if sl.revision != al.revision {
                return Some(differs(
                    format!("Position {}", sl.charge),
                    sl.revision.to_string(),
                    al.revision.to_string(),
                ));
            }
            if let Some(v) = amount(&format!("Zeile {}", sl.charge), sl.net, al.net)
                .or_else(|| end_price(&format!("Zeile {}", sl.charge), sl.gross, al.gross))
            {
                return Some(v);
            }
            if sl.correction != al.correction {
                let kind = |c: bool| if c { "Korrektur" } else { "reguläre Position" };
                return Some(differs(
                    format!("Zeile {}", sl.charge),
                    kind(sl.correction),
                    kind(al.correction),
                ));
            }
        }
        if let Some(v) = amount(&format!("Abschnitt {}", s.key), s.net, a.net) {
            return Some(v);
        }
    }
    if stated.vat_groups.len() != again.vat_groups.len() {
        return Some(differs(
            "Anzahl der USt-Gruppen",
            stated.vat_groups.len().to_string(),
            again.vat_groups.len().to_string(),
        ));
    }
    for (s, a) in stated.vat_groups.iter().zip(&again.vat_groups) {
        let name = format!("USt-Gruppe {} {} %", a.category, a.rate);
        if s.category != a.category || s.rate != a.rate {
            return Some(differs(
                name,
                format!("{} {} %", s.category, s.rate),
                format!("{} {} %", a.category, a.rate),
            ));
        }
        if let Some(v) = amount(&format!("{name}, Bemessungsgrundlage"), s.base, a.base)
            .or_else(|| amount(&format!("{name}, Steuer"), s.tax, a.tax))
            .or_else(|| end_price(&name, s.gross, a.gross))
        {
            return Some(v);
        }
    }
    amount("Nettosumme", stated.net_total, again.net_total)
        .or_else(|| amount("Umsatzsteuer", stated.vat_total, again.vat_total))
        .or_else(|| amount("Bruttosumme", stated.gross_total, again.gross_total))
        .or_else(|| amount("Vorauszahlungen", stated.prepaid, again.prepaid))
        .or_else(|| amount("Zahlbetrag", stated.payable, again.payable))
}

/// Recompute `bill` from its own inputs, exactly as konto composed it.
///
/// Runs anywhere, also in a browser: it needs nothing but the bill.
#[must_use]
pub fn recompute(bill: &Bill) -> Verdict {
    let again = match compose(&bill.request) {
        Ok(again) => again,
        Err(refusal) => return differs("Eingaben", "gültig", refusal.message),
    };
    if let Some(verdict) = compare(&bill.computed, &again) {
        return verdict;
    }
    let recomputed: Digest = digest(&bill.status, &bill.request, &again);
    if recomputed != bill.digest {
        return differs("Prüfsumme", bill.digest.to_string(), recomputed.to_string());
    }
    Verdict::Matches
}
