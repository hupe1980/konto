//! What a person reads on a bill, as plain German strings in reading order.
//!
//! The HTML bill, the PDF and the delivery notice are drawn from this one view, so they
//! cannot say different things. Values are unescaped text; each renderer makes them safe
//! for its own syntax.

use konto_bill::{Bill, BillStatus, ChargeAmount, Variance};
use konto_core::{format_date_de, format_eur};
use rust_decimal::Decimal;
use serde::Serialize;

/// An amount whose `€` never wraps onto its own line.
pub(crate) fn eur(amount: Decimal) -> String {
    format_eur(amount).replace(' ', "\u{a0}")
}

/// A decimal the German way: `312,4`, `1.234,5678`.
pub(crate) fn decimal_de(value: Decimal) -> String {
    let text = value.normalize().abs().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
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
pub(crate) fn unit(code: &str) -> &str {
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

/// `DE89 3704 0044 0532 0130 00`.
pub(crate) fn iban_grouped(iban: &str) -> String {
    let compact: String = iban.chars().filter(|c| !c.is_whitespace()).collect();
    compact
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The last four characters, so a bill on paper does not carry a full account number.
pub(crate) fn iban_tail(iban: &str) -> String {
    let compact: Vec<char> = iban.chars().filter(|c| !c.is_whitespace()).collect();
    compact[compact.len().saturating_sub(4)..].iter().collect()
}

/// A name and the lines of its postal address, the city line last.
#[derive(Debug, Clone, Serialize)]
pub struct Party {
    /// The name.
    pub name: String,
    /// Street lines, then `PLZ Ort`.
    pub lines: Vec<String>,
}

/// What is due, the first thing a reader sees.
#[derive(Debug, Clone, Serialize)]
pub struct Due {
    /// `Zu zahlen`, `Ihr Guthaben` or `Ausgeglichen`.
    pub label: String,
    /// The amount, absent when settled.
    pub amount: Option<String>,
    /// What happens next: due date and payment, or that nothing is to be paid.
    pub lines: Vec<String>,
}

/// One line of a section.
#[derive(Debug, Clone, Serialize)]
pub struct Line {
    /// What was billed.
    pub description: String,
    /// Whether it corrects an earlier bill.
    pub correction: bool,
    /// `01.01.2027 – 31.01.2027`.
    pub period: String,
    /// `312,4 kWh`, empty for a fixed amount.
    pub quantity: String,
    /// `0,312 €/kWh`, empty for a fixed amount.
    pub price: String,
    /// Net amount.
    pub net: String,
}

/// One section as its producer titled it.
#[derive(Debug, Clone, Serialize)]
pub struct Section {
    /// The section key, stable for anchors.
    pub key: String,
    /// The title.
    pub title: String,
    /// The producer's mandatory figures: label and value.
    pub facts: Vec<(String, String)>,
    /// The producer's mandatory texts.
    pub blocks: Vec<String>,
    /// Its lines.
    pub lines: Vec<Line>,
    /// `Summe Strom (netto)`.
    pub total_label: String,
    /// The section's net total.
    pub total: String,
}

/// A labelled amount.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// The label.
    pub label: String,
    /// The amount.
    pub amount: String,
}

/// The bill as read.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// `R-2027-000001`, or `Vorschau`.
    pub number: String,
    /// What the document is: `Rechnung`, `Gutschrift`, or for charges not subject to VAT
    /// only `Aufstellung nicht steuerbarer Beträge`.
    pub title: String,
    /// `Rechnung R-2027-000001`, or `Rechnungsvorschau`.
    pub heading: String,
    /// Notes under the heading: „Korrigiert Rechnung R-2026-000012 vom 31.12.2026.“ per
    /// earlier bill, and a Gutschrift's marking and the generator's tax identification.
    pub notes: Vec<String>,
    /// The seller.
    pub seller: Party,
    /// The buyer.
    pub buyer: Party,
    /// Issue date, period and account in one line.
    pub meta: String,
    /// What is due.
    pub due: Due,
    /// „Was hat sich geändert?“, when compared with the previous bill.
    pub change: Option<String>,
    /// The sections in order.
    pub sections: Vec<Section>,
    /// One row per VAT group.
    pub vat: Vec<Row>,
    /// Net, VAT, gross and prepaid.
    pub totals: Vec<Row>,
    /// What is to be paid, or the Guthaben.
    pub total: Row,
    /// The digest, hex.
    pub digest: String,
    /// Who answers questions.
    pub contact: String,
    /// Seller name, tax identifiers and IBAN.
    pub legal: String,
}

fn party(name: &str, lines: &[String], post_code: &str, city: &str) -> Party {
    let mut all = lines.to_vec();
    all.push(format!("{post_code} {city}"));
    Party {
        name: name.to_owned(),
        lines: all,
    }
}

pub(crate) fn number(bill: &Bill) -> String {
    match &bill.status {
        BillStatus::Sealed { number } => number.to_string(),
        BillStatus::Preview => "Vorschau".to_owned(),
    }
}

/// The payment the buyer makes: by direct debit when a mandate and creditor id exist.
pub(crate) fn pays_by_transfer(bill: &Bill) -> bool {
    let r = &bill.request;
    r.buyer.mandate.is_none() || r.seller.creditor_id.is_none()
}

fn due(bill: &Bill) -> Due {
    let r = &bill.request;
    let c = &bill.computed;
    let date = format_date_de(r.due_date);
    if let Some(agreement) = &r.self_billing {
        return Due {
            label: "Wir zahlen Ihnen".to_owned(),
            amount: Some(eur(c.payable)),
            lines: vec![format!(
                "Wir überweisen den Betrag auf Ihr Konto mit der IBAN-Endung {}.",
                iban_tail(&agreement.payee_iban)
            )],
        };
    }
    match c.payable.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Greater => {
            let how = match (&r.buyer.mandate, &r.seller.creditor_id) {
                (Some(mandate), Some(creditor)) => {
                    let tail = r
                        .buyer
                        .iban
                        .as_deref()
                        .map(|i| format!(" von Ihrem Konto mit der IBAN-Endung {}", iban_tail(i)))
                        .unwrap_or_default();
                    format!(
                        "Wir ziehen den Betrag frühestens am {date} per SEPA-Lastschrift{tail} ein (Mandat {mandate}, Gläubiger-ID {creditor})."
                    )
                }
                _ => format!(
                    "Bitte überweisen Sie bis {date} auf die IBAN {} mit dem Verwendungszweck {}.",
                    iban_grouped(&r.seller.iban),
                    number(bill)
                ),
            };
            Due {
                label: "Zu zahlen".to_owned(),
                amount: Some(eur(c.payable)),
                lines: vec![format!("fällig am {date}"), how],
            }
        }
        std::cmp::Ordering::Less => Due {
            label: "Ihr Guthaben".to_owned(),
            amount: Some(eur(-c.payable)),
            lines: vec!["Sie müssen nichts zahlen.".to_owned()],
        },
        std::cmp::Ordering::Equal => Due {
            label: "Ausgeglichen".to_owned(),
            amount: None,
            lines: vec!["Sie müssen nichts zahlen.".to_owned()],
        },
    }
}

fn sections(bill: &Bill) -> Vec<Section> {
    let r = &bill.request;
    let mut out = Vec::new();
    for total in &bill.computed.sections {
        let Some(section) = r.sections.iter().find(|s| s.key == total.key) else {
            continue;
        };
        let mut lines = Vec::new();
        for line in &total.lines {
            let Some(charge) = r.charges.iter().find(|c| c.id == line.charge) else {
                continue;
            };
            let last = charge
                .period
                .end()
                .previous_day()
                .unwrap_or(charge.period.end());
            let (quantity, price) = match &charge.amount {
                ChargeAmount::Metered {
                    quantity,
                    unit: code,
                    unit_price,
                } => (
                    format!("{} {}", decimal_de(*quantity), unit(code)),
                    format!("{}\u{a0}€/{}", decimal_de(*unit_price), unit(code)),
                ),
                ChargeAmount::Fixed { .. } => (String::new(), String::new()),
            };
            lines.push(Line {
                description: charge.description.clone(),
                correction: line.correction,
                period: format!(
                    "{} – {}",
                    format_date_de(charge.period.start()),
                    format_date_de(last)
                ),
                quantity,
                price,
                net: eur(line.net),
            });
        }
        out.push(Section {
            key: section.key.as_str().to_owned(),
            title: section.title.clone(),
            facts: section
                .facts
                .iter()
                .map(|f| (f.label.clone(), f.value.clone()))
                .collect(),
            blocks: section.blocks.iter().map(|b| b.text.clone()).collect(),
            lines,
            total_label: format!("Summe {} (netto)", section.title),
            total: eur(total.net),
        });
    }
    out
}

/// One row per VAT group.
fn vat_rows(bill: &Bill) -> Vec<Row> {
    bill.computed
        .vat_groups
        .iter()
        .map(|g| Row {
            label: match g.category.as_str() {
                "S" => format!("Umsatzsteuer {} % auf {}", decimal_de(g.rate), eur(g.base)),
                "O" => format!("Nicht umsatzsteuerbar: {}", not_subject_reason(bill)),
                other => format!("Steuerfrei ({other}) auf {}", eur(g.base)),
            },
            amount: eur(g.tax),
        })
        .collect()
}

/// Net, VAT, gross and prepaid; a statement of charges not subject to VAT has no VAT rows.
fn total_rows(bill: &Bill, out_of_scope: bool) -> Vec<Row> {
    let c = &bill.computed;
    let totals: &[(&str, Decimal)] = if out_of_scope {
        &[
            ("Gesamtbetrag", c.gross_total),
            ("Bereits gezahlt", -c.prepaid),
        ]
    } else {
        &[
            ("Nettobetrag", c.net_total),
            ("Umsatzsteuer", c.vat_total),
            (
                if bill.request.self_billing.is_some() {
                    "Gutschriftsbetrag"
                } else {
                    "Rechnungsbetrag"
                },
                c.gross_total,
            ),
            ("Bereits gezahlt (Abschläge)", -c.prepaid),
        ]
    };
    totals
        .iter()
        .copied()
        .map(|(label, amount)| Row {
            label: label.to_owned(),
            amount: eur(amount),
        })
        .collect()
}

/// The request from the generator's side: every amount negated, payments left out.
pub(crate) fn generator_side(r: &konto_bill::BillRequest) -> konto_bill::BillRequest {
    let mut out = r.clone();
    out.payments.clear();
    for charge in &mut out.charges {
        charge.amount = match &charge.amount {
            konto_bill::ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            } => konto_bill::ChargeAmount::Metered {
                quantity: -*quantity,
                unit: unit.clone(),
                unit_price: *unit_price,
            },
            konto_bill::ChargeAmount::Fixed { net } => {
                konto_bill::ChargeAmount::Fixed { net: -*net }
            }
        };
    }
    out
}

/// The marking a Gutschrift carries [UStG § 14 Abs. 4 Satz 1 Nr. 10].
pub(crate) const GUTSCHRIFT: &str = "Gutschrift im Sinne des § 14 Abs. 2 Satz 5 UStG";

/// A Gutschrift is read by the generator: its amounts are shown from the generator's side.
fn shown(bill: &Bill) -> std::borrow::Cow<'_, Bill> {
    if bill.request.self_billing.is_none() {
        return std::borrow::Cow::Borrowed(bill);
    }
    let request = generator_side(&bill.request);
    konto_bill::compose(&request).map_or(std::borrow::Cow::Borrowed(bill), |computed| {
        std::borrow::Cow::Owned(Bill {
            request,
            computed,
            ..bill.clone()
        })
    })
}

/// The notes under the heading: the bills corrected, and a Gutschrift's marking.
fn notes(r: &konto_bill::BillRequest) -> Vec<String> {
    let mut notes: Vec<String> = r
        .preceding
        .iter()
        .map(|p| {
            format!(
                "Korrigiert Rechnung {} vom {}.",
                p.number,
                format_date_de(p.issue_date)
            )
        })
        .collect();
    if let Some(agreement) = &r.self_billing {
        let id = agreement
            .vat_id
            .as_ref()
            .map(|v| format!("USt-IdNr. {v}"))
            .or_else(|| {
                agreement
                    .tax_number
                    .as_ref()
                    .map(|t| format!("Steuernummer {t}"))
            })
            .or_else(|| {
                agreement
                    .small_business_id
                    .as_ref()
                    .map(|k| format!("Kleinunternehmer-Identifikationsnummer {k}"))
            })
            .unwrap_or_default();
        notes.push(format!(
            "{GUTSCHRIFT}, vereinbart am {}. Leistender: {}, {id}.",
            format_date_de(agreement.agreed_on),
            r.buyer.name
        ));
    }
    notes
}

/// The view of a bill, with the variance against the previous bill when given.
#[must_use]
pub fn view(bill: &Bill, change: Option<&Variance>) -> View {
    let shown = shown(bill);
    let bill = shown.as_ref();
    let r = &bill.request;
    let c = &bill.computed;
    let s = &r.seller;
    let b = &r.buyer;
    let number = number(bill);
    let out_of_scope = bill.out_of_scope();
    let title = if r.self_billing.is_some() {
        "Gutschrift"
    } else if out_of_scope {
        "Aufstellung nicht steuerbarer Beträge"
    } else {
        "Rechnung"
    };
    let heading = match &bill.status {
        BillStatus::Sealed { .. } => format!("{title} {number}"),
        BillStatus::Preview if out_of_scope => format!("{title} (Vorschau)"),
        BillStatus::Preview => "Rechnungsvorschau".to_owned(),
    };
    let notes = notes(r);
    let last = r.period.end().previous_day().unwrap_or(r.period.end());
    let vat = vat_rows(bill);
    let totals = total_rows(bill, out_of_scope);
    let total = if r.self_billing.is_some() {
        Row {
            label: "Wir zahlen Ihnen".to_owned(),
            amount: eur(c.payable),
        }
    } else if c.payable < Decimal::ZERO {
        Row {
            label: "Ihr Guthaben".to_owned(),
            amount: eur(-c.payable),
        }
    } else {
        Row {
            label: "Zu zahlen".to_owned(),
            amount: eur(c.payable),
        }
    };
    let mut legal = vec![s.name.clone()];
    legal.extend(s.register.clone());
    legal.extend(s.tax_number.as_ref().map(|t| format!("Steuernummer {t}")));
    // A statement of charges not subject to VAT names no VAT identifier [EN 16931 BR-O-02].
    if !out_of_scope {
        legal.extend(s.vat_id.as_ref().map(|v| format!("USt-IdNr. {v}")));
    }
    legal.push(format!("IBAN {}", iban_grouped(&s.iban)));
    View {
        heading,
        seller: party(
            &s.name,
            &s.address.lines,
            &s.address.post_code,
            &s.address.city,
        ),
        buyer: party(
            &b.name,
            &b.address.lines,
            &b.address.post_code,
            &b.address.city,
        ),
        meta: format!(
            "{} {} · Zeitraum {} bis {} · Vertragskonto {}",
            if r.self_billing.is_some() {
                "Gutschriftsdatum"
            } else if out_of_scope {
                "Datum"
            } else {
                "Rechnungsdatum"
            },
            format_date_de(r.issue_date),
            format_date_de(r.period.start()),
            format_date_de(last),
            r.account.as_str()
        ),
        due: due(bill),
        change: change.map(Variance::summary_de),
        sections: sections(bill),
        vat,
        totals,
        total,
        digest: bill.digest.to_string(),
        contact: format!(
            "Fragen: {}, {} · {}",
            s.contact.name, s.contact.phone, s.contact.email
        ),
        legal: legal.join(" · "),
        number,
        title: title.to_owned(),
        notes,
    }
}

/// Why the charges are not subject to VAT, as the first of them says.
fn not_subject_reason(bill: &Bill) -> String {
    bill.request
        .charges
        .iter()
        .find_map(|c| match &c.vat {
            konto_bill::VatTreatment::OutOfScope { exemption } => {
                exemption.text.clone().or_else(|| exemption.code.clone())
            }
            _ => None,
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_numbers_units_and_ibans() {
        assert_eq!(decimal_de("1234.5678".parse().unwrap()), "1.234,5678");
        assert_eq!(decimal_de("312.40".parse().unwrap()), "312,4");
        assert_eq!(decimal_de("-2".parse().unwrap()), "−2");
        assert_eq!(unit("MTQ"), "m³");
        assert_eq!(
            iban_grouped("DE89370400440532013000"),
            "DE89 3704 0044 0532 0130 00"
        );
        assert_eq!(iban_tail("DE02120300000000202051"), "2051");
    }
}
