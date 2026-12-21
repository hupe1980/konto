//! What a bill is composed from, and the checks it must pass first.

use std::collections::BTreeSet;

use konto_core::{AccountId, ChargeId, CreditorId, Period, Refusal, RefusalKind, day, format_eur};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::charge::{
    Charge, ChargeAmount, CorrectionKind, Exemption, PaymentReceived, Section, VatTreatment,
};
use crate::party::{Buyer, SelfBilling, Seller};

/// At most this many charges on one bill.
pub const MAX_CHARGES: usize = 10_000;
/// At most this many sections on one bill.
pub const MAX_SECTIONS: usize = 200;
/// At most this many payments on one bill.
pub const MAX_PAYMENTS: usize = 1_000;
/// At most this many bytes in any one text.
pub const MAX_TEXT: usize = 4_096;
/// At most this many earlier bills one bill names as corrected.
pub const MAX_PRECEDING: usize = 100;

/// An earlier bill this one corrects lines of (EN 16931 BG-3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecedingInvoice {
    /// Its number (BT-25).
    pub number: crate::InvoiceNumber,
    /// Its issue date (BT-26).
    #[serde(with = "day")]
    pub issue_date: Date,
    /// Its charges this bill corrects, sorted: what each correction line refers to.
    pub charges: Vec<ChargeId>,
}

/// Which charges a document takes: VAT may not be mixed with charges outside its scope on one
/// document [EN 16931 BR-O-11 … BR-O-14].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Charges in the scope of VAT (`S`, `Z`, `E`, `AE`): the bill.
    Taxed,
    /// Charges not subject to VAT (`O`): their own statement.
    OutOfScope,
}

impl Scope {
    /// The scope of a VAT treatment.
    #[must_use]
    pub const fn of(vat: &VatTreatment) -> Self {
        match vat {
            VatTreatment::OutOfScope { .. } => Self::OutOfScope,
            _ => Self::Taxed,
        }
    }
}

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
    /// The first day after the last service billed, when charges beyond the period are billed
    /// in advance; otherwise the period's end.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "konto_core::day_option"
    )]
    pub charges_end: Option<Date>,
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
    /// The earlier bills whose charges this one corrects, in the order first named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preceding: Vec<PrecedingInvoice>,
    /// Set when the bill is a Gutschrift: the creditor self-bills the holder's supply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_billing: Option<SelfBilling>,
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
    /// The first day whose service this bill no longer takes.
    #[must_use]
    pub fn charges_until(&self) -> Date {
        self.charges_end.unwrap_or(self.period.end())
    }

    /// What `charge` does to the line it corrects, as this bill carries it: its Storno, the
    /// first correction after a Storno on this bill (the line rated anew), or a difference.
    /// `None` for a regular charge.
    #[must_use]
    pub fn correction_kind(&self, charge: &Charge) -> Option<CorrectionKind> {
        charge.corrects.as_ref()?;
        Some(if charge.reversal {
            CorrectionKind::Reversal
        } else if self.storno_before(charge).is_some() {
            CorrectionKind::Rerating
        } else {
            CorrectionKind::Difference
        })
    }

    /// The Storno right before the correction `charge` on this bill, if it carries one.
    #[must_use]
    pub fn storno_before(&self, charge: &Charge) -> Option<&Charge> {
        self.previous_of(charge).filter(|c| c.reversal)
    }

    /// What the correction `charge` follows on this bill, if it carries it: the line it
    /// corrects for the first correction, else the correction at the position before.
    #[must_use]
    pub fn previous_of(&self, charge: &Charge) -> Option<&Charge> {
        previous_in(&self.charges, charge)
    }

    /// The earlier bill that carried the charge `charge` corrects, if it was billed before.
    #[must_use]
    pub fn corrected_on(&self, charge: &Charge) -> Option<&PrecedingInvoice> {
        let corrects = charge.corrects.as_ref()?;
        self.preceding.iter().find(|p| p.charges.contains(corrects))
    }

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
        if self.preceding.len() > MAX_PRECEDING {
            return Err(too_large("korrigierte Rechnungen", MAX_PRECEDING));
        }
        euro(&self.currency)?;
        self.seller.validate()?;
        self.buyer.validate()?;
        self.check_self_billing()?;
        if self.charges.is_empty() {
            return Err(Refusal::new(
                RefusalKind::NothingToBill,
                "Die Rechnung hat keine Position.",
            ));
        }
        self.check_dates()?;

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

        self.check_document()?;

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
        self.check_payments()
    }

    fn check_payments(&self) -> Result<(), Refusal> {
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
            if let Some(contract) = &payment.contract
                && !self.charges.iter().any(|c| c.contract == *contract)
            {
                return Err(Refusal::new(
                    RefusalKind::ForeignInput,
                    format!(
                        "Die Zahlung {} ist für den Vertrag {contract}, der auf dieser Rechnung keine Position hat.",
                        payment.id
                    ),
                )
                .about(payment.id.as_str()));
            }
            text("Zahlung", &payment.description)?;
            payment.check_tax()?;
            if !paid.insert(&payment.id) {
                return Err(duplicate("Zahlung", payment.id.as_str()));
            }
        }
        Ok(())
    }

    fn check_dates(&self) -> Result<(), Refusal> {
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

        if self.charges_end.is_some_and(|end| end <= self.period.end()) {
            return Err(Refusal::new(
                RefusalKind::InvalidPeriod,
                "Das Ende der abgerechneten Positionen muss nach dem Rechnungszeitraum liegen.",
            ));
        }
        Ok(())
    }

    /// A Gutschrift's agreement: complete, and made before the Gutschrift
    /// [UStG § 14 Abs. 2 Satz 5]. It deducts no payment: a payment settles what the holder
    /// owes, a Gutschrift states what they receive.
    fn check_self_billing(&self) -> Result<(), Refusal> {
        let Some(agreement) = &self.self_billing else {
            return Ok(());
        };
        agreement.validate()?;
        if let Some(payment) = self.payments.first() {
            return Err(Refusal::new(
                RefusalKind::ForeignInput,
                format!(
                    "Eine Gutschrift zieht keine Zahlung ab; {} bleibt im Vertragskonto offen.",
                    payment.id
                ),
            )
            .about(payment.id.as_str()));
        }
        if agreement.agreed_on > self.issue_date {
            return Err(Refusal::new(
                RefusalKind::SelfBillingMissing,
                "Die Gutschrift-Vereinbarung muss vor der Gutschrift getroffen sein \
                 (§ 14 Abs. 2 Satz 5 UStG).",
            ));
        }
        Ok(())
    }

    /// Every correction has its place in its line, and no two of one line share it.
    fn check_positions(&self) -> Result<(), Refusal> {
        let mut positions = BTreeSet::new();
        for c in &self.charges {
            if c.corrects.is_some() && c.position.is_none() {
                return Err(Refusal::new(
                    RefusalKind::InvalidAmount,
                    format!("Die Korrektur {} hat keine Stelle in ihrer Position.", c.id),
                )
                .about(c.id.as_str()));
            }
            if let (Some(line), Some(position)) = (&c.corrects, c.position)
                && !positions.insert((line, position))
            {
                return Err(duplicate(
                    "Korrekturstelle",
                    &format!("{line} Nr. {position}"),
                ));
            }
        }
        Ok(())
    }

    /// The rules of the document as a whole: the earlier bills it names, one VAT scope, a
    /// seller identifiable without its VAT ID on a statement, corrections keeping their VAT.
    fn check_document(&self) -> Result<(), Refusal> {
        let mut named = BTreeSet::new();
        let mut cited = BTreeSet::new();
        let corrected: BTreeSet<&ChargeId> = self
            .charges
            .iter()
            .filter_map(|c| c.corrects.as_ref())
            .collect();
        self.check_positions()?;
        for p in &self.preceding {
            text("Rechnungsnummer", &p.number.series)?;
            if !named.insert(&p.number) {
                return Err(duplicate("Korrigierte Rechnung", &p.number.to_string()));
            }
            if p.charges.is_empty() || !p.charges.is_sorted() {
                return Err(Refusal::new(
                    RefusalKind::InvalidId,
                    format!(
                        "Die korrigierte Rechnung {} nennt ihre Positionen nicht geordnet.",
                        p.number
                    ),
                )
                .about(p.number.to_string()));
            }
            for id in &p.charges {
                if !cited.insert(id) {
                    return Err(duplicate("Korrigierte Position", id.as_str()));
                }
                if !corrected.contains(id) {
                    return Err(Refusal::new(
                        RefusalKind::CorrectionUnknown,
                        format!(
                            "Keine Position dieser Rechnung korrigiert {id} aus Rechnung {}.",
                            p.number
                        ),
                    )
                    .about(id.as_str()));
                }
            }
            if p.issue_date > self.issue_date {
                return Err(Refusal::new(
                    RefusalKind::InvalidPeriod,
                    format!(
                        "Die korrigierte Rechnung {} ist jünger als diese Rechnung.",
                        p.number
                    ),
                )
                .about(p.number.to_string()));
            }
        }
        // One document holds charges of one scope: VAT and not subject to VAT never mix.
        if let Some(first) = self.charges.first() {
            let scope = Scope::of(&first.vat);
            if let Some(other) = self.charges.iter().find(|c| Scope::of(&c.vat) != scope) {
                let out = if scope == Scope::OutOfScope {
                    first
                } else {
                    other
                };
                return Err(Refusal::new(
                    RefusalKind::OutOfScopeMixed,
                    format!(
                        "Die Position {} ist nicht umsatzsteuerbar und steht nicht mit umsatzsteuerpflichtigen Positionen auf einem Beleg.",
                        out.id
                    ),
                )
                .about(out.id.as_str()));
            }
        }
        if self
            .charges
            .iter()
            .all(|c| Scope::of(&c.vat) == Scope::OutOfScope)
            && self.seller.register.is_none()
        {
            return Err(Refusal::new(
                RefusalKind::InvalidText,
                "Eine Aufstellung nicht steuerbarer Beträge nennt keine USt-IdNr. (EN 16931 BR-O-02); der Rechnungssteller braucht dafür seinen Registereintrag (register, BT-30).",
            ));
        }
        // A correction billed together with the charge it corrects keeps its VAT.
        for charge in &self.charges {
            if let Some(corrected) = charge
                .corrects
                .as_ref()
                .and_then(|id| self.charges.iter().find(|c| &c.id == id))
                && corrected.vat != charge.vat
            {
                return Err(Refusal::new(
                    RefusalKind::CorrectionVatChanged,
                    format!(
                        "Die Korrektur {} hat eine andere Umsatzsteuer als die Position {}.",
                        charge.id, corrected.id
                    ),
                )
                .about(charge.id.as_str()));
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
        if !charge.billable_until(self.charges_until()) {
            return Err(Refusal::new(
                RefusalKind::ChargeOutsidePeriod,
                format!(
                    "Die Position {} ({} bis {}) endet nach dem Rechnungszeitraum.",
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
    /// within limits, a non-negative unit price, no self-correction, and an exemption reason
    /// for every treatment without VAT [EN 16931 BR-E-10, BR-AE-10, BR-O-10].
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
        if (charge.position.is_some() || charge.reversal) && charge.corrects.is_none()
            || charge.position == Some(0)
        {
            return Err(Refusal::new(
                RefusalKind::InvalidAmount,
                format!(
                    "Die Position {} hat eine Korrekturstelle oder ein Storno, korrigiert aber nichts.",
                    charge.id
                ),
            )
            .about(about()));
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
            VatTreatment::Exempt { exemption }
            | VatTreatment::ReverseCharge { exemption }
            | VatTreatment::OutOfScope { exemption } => {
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

/// What the correction `charge` follows among `charges`: the line it corrects for its first
/// position, else the correction of the same line at the position before.
pub(crate) fn previous_in<'a>(charges: &'a [Charge], charge: &Charge) -> Option<&'a Charge> {
    let line = charge.corrects.as_ref()?;
    match charge.position? {
        1 => charges.iter().find(|c| &c.id == line),
        p => charges
            .iter()
            .find(|c| c.corrects.as_ref() == Some(line) && c.position == Some(p - 1)),
    }
}
