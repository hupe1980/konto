//! What a bill is composed from, and the checks it must pass first.

use std::collections::BTreeSet;

use konto_core::{AccountId, CreditorId, Period, Refusal, RefusalKind, day, format_eur};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::charge::{Charge, ChargeAmount, Exemption, PaymentReceived, Section, VatTreatment};
use crate::party::{Buyer, Seller};

/// At most this many charges on one bill.
pub const MAX_CHARGES: usize = 10_000;
/// At most this many sections on one bill.
pub const MAX_SECTIONS: usize = 200;
/// At most this many payments on one bill.
pub const MAX_PAYMENTS: usize = 1_000;
/// At most this many bytes in any one text.
pub const MAX_TEXT: usize = 4_096;

/// Everything one bill of one contract account and creditor is composed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BillRequest {
    /// The contract account billed.
    pub account: AccountId,
    /// The creditor issuing the bill.
    pub creditor: CreditorId,
    /// ISO 4217 code; only `EUR`.
    pub currency: String,
    /// The billing period.
    pub period: Period,
    /// The issue date (Rechnungsdatum).
    #[serde(with = "day")]
    pub issue_date: Date,
    /// The due date (Fälligkeit).
    #[serde(with = "day")]
    pub due_date: Date,
    /// Who invoices: the creditor as it appears on its invoices.
    pub seller: Seller,
    /// Who is invoiced: the account holder.
    pub buyer: Buyer,
    /// The producers' sections.
    pub sections: Vec<Section>,
    /// The rated charges.
    pub charges: Vec<Charge>,
    /// Payments already received.
    #[serde(default)]
    pub payments: Vec<PaymentReceived>,
}

fn text(what: &str, value: &str) -> Result<(), Refusal> {
    if value.len() > MAX_TEXT || value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Refusal::new(
            RefusalKind::InvalidText,
            format!("Der Text „{what}“ ist zu lang oder enthält Steuerzeichen."),
        ));
    }
    Ok(())
}

fn too_large(what: &str, max: usize) -> Refusal {
    Refusal::new(
        RefusalKind::TooLarge,
        format!("Eine Rechnung darf höchstens {max} {what} enthalten."),
    )
}

fn euro(currency: &str) -> Result<(), Refusal> {
    if currency == "EUR" {
        Ok(())
    } else {
        Err(Refusal::new(
            RefusalKind::CurrencyNotSupported,
            format!("Die Währung {currency} wird nicht abgerechnet."),
        )
        .about(currency.chars().take(8).collect::<String>()))
    }
}

impl BillRequest {
    /// Check every rule a bill's inputs must meet, limits first and arithmetic last.
    ///
    /// # Errors
    ///
    /// The first rule broken, as a [`Refusal`] naming the input.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.charges.len() > MAX_CHARGES {
            return Err(too_large("Positionen", MAX_CHARGES));
        }
        if self.sections.len() > MAX_SECTIONS {
            return Err(too_large("Abschnitte", MAX_SECTIONS));
        }
        if self.payments.len() > MAX_PAYMENTS {
            return Err(too_large("Zahlungen", MAX_PAYMENTS));
        }
        euro(&self.currency)?;
        self.seller.validate()?;
        self.buyer.validate()?;
        if self.charges.is_empty() {
            return Err(Refusal::new(
                RefusalKind::EmptySection,
                "Die Rechnung hat keine Position.",
            ));
        }
        if self.due_date < self.issue_date {
            return Err(Refusal::new(
                RefusalKind::DueBeforeIssue,
                format!(
                    "Die Fälligkeit {} liegt vor dem Rechnungsdatum {}.",
                    day::format(self.due_date),
                    day::format(self.issue_date)
                ),
            ));
        }

        let mut keys = BTreeSet::new();
        for section in &self.sections {
            for (what, value) in [("Erzeuger", &section.producer), ("Titel", &section.title)] {
                text(what, value)?;
            }
            for block in &section.blocks {
                text("Textbaustein", &block.id)?;
                text("Textbaustein", &block.text)?;
            }
            for fact in &section.facts {
                for value in [&fact.id, &fact.label, &fact.value] {
                    text("Angabe", value)?;
                }
            }
            for norm in &section.legal_basis {
                text("Rechtsgrundlage", norm)?;
            }
            if !keys.insert(&section.key) {
                return Err(duplicate("Abschnitt", section.key.as_str()));
            }
        }

        let mut ids = BTreeSet::new();
        let mut used = BTreeSet::new();
        for charge in &self.charges {
            self.check_charge(charge)?;
            if !ids.insert(&charge.id) {
                return Err(duplicate("Position", charge.id.as_str()));
            }
            if !keys.contains(&charge.section) {
                return Err(Refusal::new(
                    RefusalKind::UnknownSection,
                    format!(
                        "Die Position {} nennt den Abschnitt {}, der nicht mitgeliefert wurde.",
                        charge.id, charge.section
                    ),
                )
                .about(charge.id.as_str()));
            }
            used.insert(&charge.section);
        }
        if let Some(empty) = self.sections.iter().find(|s| !used.contains(&s.key)) {
            return Err(Refusal::new(
                RefusalKind::EmptySection,
                format!("Der Abschnitt {} hat keine Position.", empty.key),
            )
            .about(empty.key.as_str()));
        }

        let mut paid = BTreeSet::new();
        for payment in &self.payments {
            if payment.account != self.account || payment.creditor != self.creditor {
                return Err(Refusal::new(
                    RefusalKind::ForeignInput,
                    format!(
                        "Die Zahlung {} gehört zu Vertragskonto {} bei {}, nicht zu dieser Rechnung.",
                        payment.id, payment.account, payment.creditor
                    ),
                )
                .about(payment.id.as_str()));
            }
            text("Zahlung", &payment.description)?;
            if !paid.insert(&payment.id) {
                return Err(duplicate("Zahlung", payment.id.as_str()));
            }
        }
        Ok(())
    }

    fn check_charge(&self, charge: &Charge) -> Result<(), Refusal> {
        let about = || charge.id.as_str().to_owned();
        if charge.account != self.account || charge.creditor != self.creditor {
            return Err(Refusal::new(
                RefusalKind::ForeignInput,
                format!(
                    "Die Position {} gehört zu Vertragskonto {} bei {}, nicht zu dieser Rechnung.",
                    charge.id, charge.account, charge.creditor
                ),
            )
            .about(about()));
        }
        charge.validate()?;
        if !charge.is_correction() && !self.period.contains(&charge.period) {
            return Err(Refusal::new(
                RefusalKind::ChargeOutsidePeriod,
                format!(
                    "Die Position {} ({} bis {}) liegt außerhalb des Rechnungszeitraums.",
                    charge.id,
                    day::format(charge.period.start()),
                    day::format(charge.period.end())
                ),
            )
            .about(about()));
        }
        Ok(())
    }
}

impl Charge {
    /// The rules a charge meets on its own, before it is placed on any bill: euro, texts
    /// within limits, a non-negative unit price, no self-correction, VAT that an invoice can
    /// carry.
    ///
    /// # Errors
    ///
    /// The first rule broken, naming the charge.
    pub fn validate(&self) -> Result<(), Refusal> {
        let charge = self;
        let about = || charge.id.as_str().to_owned();
        euro(&charge.currency).map_err(|r| r.about(about()))?;
        for (what, value) in [
            ("Produkt", &charge.product),
            ("Beschreibung", &charge.description),
            ("Herkunft", &charge.source),
        ] {
            text(what, value).map_err(|r| r.about(about()))?;
        }
        if charge.corrects.as_ref() == Some(&charge.id) {
            return Err(Refusal::new(
                RefusalKind::InvalidAmount,
                format!("Die Position {} korrigiert sich selbst.", charge.id),
            )
            .about(about()));
        }
        if let ChargeAmount::Metered {
            unit, unit_price, ..
        } = &charge.amount
        {
            text("Einheit", unit).map_err(|r| r.about(about()))?;
            if *unit_price < Decimal::ZERO {
                return Err(Refusal::new(
                    RefusalKind::InvalidAmount,
                    format!(
                        "Die Position {} hat einen negativen Preis ({}); eine Gutschrift ist eine negative Menge.",
                        charge.id,
                        format_eur(*unit_price)
                    ),
                )
                .about(about()));
            }
        }
        match &charge.vat {
            VatTreatment::OutOfScope { .. } => Err(Refusal::new(
                RefusalKind::OutOfScopeOnInvoice,
                format!(
                    "Die Position {} ist nicht umsatzsteuerbar und gehört auf einen Gebührenbescheid.",
                    charge.id
                ),
            )
            .about(about())),
            VatTreatment::Exempt { exemption } | VatTreatment::ReverseCharge { exemption } => {
                exemption_ok(exemption).map_err(|r| r.about(about()))
            }
            VatTreatment::Standard { .. } | VatTreatment::ZeroRated => Ok(()),
        }
    }
}

/// A reason in words, a VATEX code, or both.
fn exemption_ok(e: &Exemption) -> Result<(), Refusal> {
    if let Some(t) = &e.text {
        text("Steuerbefreiungsgrund", t)?;
    }
    if let Some(code) = &e.code {
        let vatex = code.len() <= 32
            && code.strip_prefix("VATEX-").is_some_and(|rest| {
                !rest.is_empty()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
            });
        if !vatex {
            return Err(Refusal::new(
                RefusalKind::InvalidText,
                format!("{code} ist kein Code der VATEX-Liste."),
            ));
        }
    }
    if e.text.is_none() && e.code.is_none() {
        return Err(Refusal::new(
            RefusalKind::InvalidText,
            "Eine steuerfreie Position braucht einen Befreiungsgrund oder einen VATEX-Code.",
        ));
    }
    Ok(())
}

fn duplicate(what: &str, id: &str) -> Refusal {
    Refusal::new(
        RefusalKind::DuplicateId,
        format!("{what} {id} ist doppelt übergeben."),
    )
    .about(id)
}
