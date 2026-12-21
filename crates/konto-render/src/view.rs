//! What a person reads on a bill, as plain German strings in reading order.
//!
//! The HTML bill, the PDF and the delivery notice are drawn from this one view, so they
//! cannot say different things. Values are unescaped text; each renderer makes them safe
//! for its own syntax.

use konto_bill::{
    Bill, BillRequest, BillStatus, Charge, ChargeAmount, CorrectionKind, PaymentReceived, Place,
    Variance,
};
use konto_core::{format_date_de, format_decimal_de, format_eur, unit_label};
use rust_decimal::Decimal;
use serde::Serialize;

/// An amount whose `€` never wraps onto its own line.
pub(crate) fn eur(amount: Decimal) -> String {
    format_eur(amount).replace(' ', "\u{a0}")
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
    /// `Zu zahlen`, `Ihr Guthaben`, `Wir zahlen Ihnen` or `Ausgeglichen`.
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
    /// For a correction what it does: „Korrektur“, „Storno“ or „Neu berechnet“.
    pub tag: Option<String>,
    /// For a correction what the reader needs beside it: the earlier price, the bill it
    /// corrects.
    pub note: Option<String>,
    /// `01.01.2027 – 31.01.2027`.
    pub period: String,
    /// `312,4 kWh`, empty for a fixed amount.
    pub quantity: String,
    /// `0,312 €/kWh`, for an end price `0,10 €/Min. inkl. USt`, empty for a fixed amount.
    pub price: String,
    /// Net amount.
    pub net: String,
    /// `39,99 € inkl. USt`, when the charge states an end price.
    pub gross: Option<String>,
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
    /// Net, VAT, gross and each payment deducted.
    pub totals: Vec<Row>,
    /// What is to be paid, or the Guthaben.
    pub total: Row,
    /// The digest, hex.
    pub digest: String,
    /// The e-invoice the bill is, named: „E-Rechnung nach XRechnung 3.0 …“; none for a
    /// preview.
    pub einvoice: Option<String>,
    /// Who answers questions.
    pub contact: String,
    /// Seller name, tax identifiers and IBAN.
    pub legal: String,
}

/// How a line that is not simply this period's reads: its tag and what the reader needs beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineLabel {
    /// „Korrektur“, „Storno“ or „Neu berechnet“ for a correction; „Nachberechnet“ or „Im
    /// Voraus“ for a service before or after the billing period.
    pub tag: &'static str,
    /// „0,318 €/kWh statt bisher 0,312 €/kWh; zu Rechnung E-2026-000004 vom 05.11.2026“.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The tag of a correction kind.
#[must_use]
pub const fn correction_tag(kind: CorrectionKind) -> &'static str {
    match kind {
        CorrectionKind::Difference => "Korrektur",
        CorrectionKind::Reversal => "Storno",
        CorrectionKind::Rerating => "Neu berechnet",
    }
}

/// The tag of a regular line whose service is not within the billing period.
#[must_use]
pub const fn place_tag(place: Place) -> Option<&'static str> {
    match place {
        Place::Within => None,
        Place::Earlier => Some("Nachberechnet"),
        Place::Later => Some("Im Voraus"),
    }
}

/// The label of `charge` on the bill of `request`; `None` for a regular line of the period.
#[must_use]
pub fn label(request: &BillRequest, charge: &Charge) -> Option<LineLabel> {
    let Some(kind) = request.correction_kind(charge) else {
        return Some(LineLabel {
            tag: place_tag(charge.placed(request.period))?,
            note: None,
        });
    };
    let mut note = Vec::new();
    match kind {
        CorrectionKind::Reversal => note.push("hebt die bisherige Berechnung auf".to_owned()),
        CorrectionKind::Rerating => {
            let before = request.storno_before(charge).and_then(price);
            if let (Some(before), Some(now)) = (before, price(charge))
                && before != now
            {
                note.push(format!("{now} statt bisher {before}"));
            }
        }
        CorrectionKind::Difference => {}
    }
    if let Some(p) = request.corrected_on(charge) {
        note.push(format!(
            "zu Rechnung {} vom {}",
            p.number,
            format_date_de(p.issue_date)
        ));
    }
    Some(LineLabel {
        tag: correction_tag(kind),
        note: (!note.is_empty()).then(|| note.join("; ")),
    })
}

/// `0,318 €/kWh`, for an end price `0,10 €/Min. inkl. USt`; none for a fixed amount.
fn price(charge: &Charge) -> Option<String> {
    let ChargeAmount::Metered {
        unit, unit_price, ..
    } = &charge.amount
    else {
        return None;
    };
    let price = format!(
        "{}\u{a0}€/{}",
        format_decimal_de(*unit_price),
        unit_label(unit)
    );
    Some(if charge.tax_included {
        format!("{price} {INCLUSIVE}")
    } else {
        price
    })
}

/// How an end price reads beside its amount.
pub(crate) const INCLUSIVE: &str = "inkl.\u{a0}USt";

/// Every labelled line's label by charge, for a reader that draws the bill itself.
#[must_use]
pub fn labels(bill: &Bill) -> std::collections::BTreeMap<String, LineLabel> {
    let r = &bill.request;
    r.charges
        .iter()
        .filter_map(|c| label(r, c).map(|l| (c.id.to_string(), l)))
        .collect()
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

/// What is due on a bill [as read](Bill::as_read). A Gutschrift whose corrections exceed the
/// supply is paid by the generator like an invoice.
fn due(bill: &Bill) -> Due {
    let r = &bill.request;
    let c = &bill.computed;
    let date = format_date_de(r.due_date);
    let owed = match &r.self_billing {
        Some(agreement) if c.payable > Decimal::ZERO => {
            return Due {
                label: "Wir zahlen Ihnen".to_owned(),
                amount: Some(eur(c.payable)),
                lines: vec![format!(
                    "Wir überweisen den Betrag auf Ihr Konto mit der IBAN-Endung {}.",
                    iban_tail(&agreement.payee_iban)
                )],
            };
        }
        Some(_) => -c.payable,
        None => c.payable,
    };
    match owed.cmp(&Decimal::ZERO) {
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
                amount: Some(eur(owed)),
                lines: vec![format!("fällig am {date}"), how],
            }
        }
        std::cmp::Ordering::Less => Due {
            label: "Ihr Guthaben".to_owned(),
            amount: Some(eur(-owed)),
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
            let quantity = match &charge.amount {
                ChargeAmount::Metered { quantity, unit, .. } => {
                    format!("{} {}", format_decimal_de(*quantity), unit_label(unit))
                }
                ChargeAmount::Fixed { .. } => String::new(),
            };
            lines.push(Line {
                description: charge.description.clone(),
                tag: label(r, charge).map(|l| l.tag.to_owned()),
                note: label(r, charge).and_then(|l| l.note),
                period: format!(
                    "{} – {}",
                    format_date_de(charge.period.start()),
                    format_date_de(last)
                ),
                quantity,
                price: price(charge).unwrap_or_default(),
                net: eur(line.net),
                gross: line.gross.map(|g| format!("{} {INCLUSIVE}", eur(g))),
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

/// One row per VAT group: its rate, the Entgelt and the tax on it
/// [UStG § 14 Abs. 4 Satz 1 Nr. 7 und 8], and the end prices that tax is part of.
fn vat_rows(bill: &Bill) -> Vec<Row> {
    bill.computed
        .vat_groups
        .iter()
        .map(|g| Row {
            label: match g.category.as_str() {
                "S" => {
                    let row = format!(
                        "Umsatzsteuer {} % auf {}",
                        format_decimal_de(g.rate),
                        eur(g.base)
                    );
                    match g.gross {
                        Some(gross) if g.base + g.tax == gross => {
                            format!("{row}, in {} enthalten", eur(gross))
                        }
                        Some(gross) => format!("{row}, teils in {} enthalten", eur(gross)),
                        None => row,
                    }
                }
                "O" => format!("Nicht umsatzsteuerbar: {}", not_subject_reason(bill)),
                other => format!("Steuerfrei ({other}) auf {}", eur(g.base)),
            },
            amount: eur(g.tax),
        })
        .collect()
}

/// What a payment deducted from the bill was, with its day and the tax in it where an
/// invoice had stated it [UStG § 14 Abs. 5 Satz 2]: „Abschlag Januar, gezahlt am 15.01.2027,
/// darin 12,77 € Umsatzsteuer“.
pub(crate) fn instalment(p: &PaymentReceived) -> String {
    let paid = format!("{}, gezahlt am {}", p.description, format_date_de(p.date));
    match p.tax {
        Some(tax) => format!("{paid}, darin {} Umsatzsteuer", eur(tax)),
        None => paid,
    }
}

/// Net, VAT, gross and every payment deducted; a statement of charges not subject to VAT has
/// no VAT rows.
fn total_rows(bill: &Bill, out_of_scope: bool) -> Vec<Row> {
    let c = &bill.computed;
    let row = |label: &str, amount| Row {
        label: label.to_owned(),
        amount: eur(amount),
    };
    let mut rows = if out_of_scope {
        vec![row("Gesamtbetrag", c.gross_total)]
    } else {
        let gross = if bill.self_billed() {
            "Gutschriftsbetrag"
        } else {
            "Rechnungsbetrag"
        };
        vec![
            row("Nettobetrag", c.net_total),
            row("Umsatzsteuer", c.vat_total),
            row(gross, c.gross_total),
        ]
    };
    rows.extend(
        bill.request
            .payments
            .iter()
            .map(|p| row(&instalment(p), -p.amount)),
    );
    rows
}

/// The marking a Gutschrift carries [UStG § 14 Abs. 4 Satz 1 Nr. 10].
pub(crate) const GUTSCHRIFT: &str = "Gutschrift im Sinne des § 14 Abs. 2 Satz 5 UStG";

/// The notes under the heading: the bills corrected, and a Gutschrift's marking.
fn notes(r: &konto_bill::BillRequest) -> Vec<String> {
    let mut notes: Vec<String> = r
        .preceding
        .iter()
        .map(|p| {
            format!(
                "Korrigiert {} {} vom {}.",
                if r.self_billing.is_some() {
                    "Gutschrift"
                } else {
                    "Rechnung"
                },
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

/// What the document is to its reader: `Rechnung`, `Gutschrift`, or `Aufstellung nicht
/// steuerbarer Beträge`.
#[must_use]
pub fn title(bill: &Bill) -> &'static str {
    if bill.self_billed() {
        "Gutschrift"
    } else if bill.out_of_scope() {
        "Aufstellung nicht steuerbarer Beträge"
    } else {
        "Rechnung"
    }
}

/// The view of a bill, with the variance against the previous bill when given.
#[must_use]
pub fn view(bill: &Bill, change: Option<&Variance>) -> View {
    let shown = bill.as_read();
    let bill = shown.as_ref();
    let r = &bill.request;
    let s = &r.seller;
    let b = &r.buyer;
    let number = number(bill);
    let out_of_scope = bill.out_of_scope();
    let title = title(bill);
    let heading = match &bill.status {
        BillStatus::Sealed { .. } => format!("{title} {number}"),
        BillStatus::Preview if out_of_scope => format!("{title} (Vorschau)"),
        BillStatus::Preview => "Rechnungsvorschau".to_owned(),
    };
    let notes = notes(r);
    let last = r.period.end().previous_day().unwrap_or(r.period.end());
    let vat = vat_rows(bill);
    let totals = total_rows(bill, out_of_scope);
    let due = due(bill);
    let total = Row {
        label: due.label.clone(),
        amount: due.amount.clone().unwrap_or_else(|| eur(Decimal::ZERO)),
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
        due,
        change: change.map(Variance::summary_de),
        sections: sections(bill),
        vat,
        totals,
        total,
        digest: bill.digest.to_string(),
        einvoice: matches!(bill.status, BillStatus::Sealed { .. })
            .then(|| crate::einvoice::einvoice_profile(bill).sentence()),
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
    fn german_ibans() {
        assert_eq!(
            iban_grouped("DE89370400440532013000"),
            "DE89 3704 0044 0532 0130 00"
        );
        assert_eq!(iban_tail("DE02120300000000202051"), "2051");
    }
}
