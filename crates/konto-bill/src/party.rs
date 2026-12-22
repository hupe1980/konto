//! Who invoices whom: the seller and the buyer as the invoice names them.
//!
//! An invoice names the supplier and the recipient with full name and address and the
//! supplier's tax number or VAT ID [UStG § 14 Abs. 4 Satz 1 Nr. 1, 2]. They are part of the
//! bill request, so the sealed bill and its digest keep them as they were.

use konto_core::{Canon, Refusal, RefusalKind};
use serde::{Deserialize, Serialize};

/// A postal address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// One to three address lines (street and number first).
    pub lines: Vec<String>,
    /// The post code.
    pub post_code: String,
    /// The city.
    pub city: String,
    /// ISO 3166-1 alpha-2, such as `DE`.
    pub country: String,
}

/// A contact the buyer can reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contact {
    /// Who or which team.
    pub name: String,
    /// A phone number.
    pub phone: String,
    /// An e-mail address.
    pub email: String,
}

/// The creditor as it invoices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seller {
    /// Full name of the legal entity.
    pub name: String,
    /// Its address.
    pub address: Address,
    /// The tax number from the Finanzamt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_number: Option<String>,
    /// The VAT ID (USt-IdNr.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vat_id: Option<String>,
    /// Who answers questions about the bill.
    pub contact: Contact,
    /// The address electronic invoices come from (an e-mail address).
    pub electronic_address: String,
    /// The account customers pay into.
    pub iban: String,
    /// The SEPA creditor identifier (Gläubiger-ID), for direct debits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creditor_id: Option<String>,
    /// The register entry, such as `HRB 12345, Amtsgericht Musterstadt` (EN 16931 BT-30). A
    /// statement of charges not subject to VAT names the seller by it, since it may not carry
    /// the VAT ID (BR-O-02, BR-CO-26).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register: Option<String>,
}

/// The account holder as invoiced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Buyer {
    /// Full name.
    pub name: String,
    /// Address.
    pub address: Address,
    /// The buyer's VAT ID, for businesses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vat_id: Option<String>,
    /// Where electronic invoices go (an e-mail address).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electronic_address: Option<String>,
    /// The Leitweg-ID of a public buyer (BT-10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leitweg_id: Option<String>,
    /// The PEPPOL participant the e-invoice is sent to, `<EAS scheme>:<id>` (BT-49).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peppol_id: Option<String>,
    /// A business in the sense of VAT law: established in Germany, it receives an e-invoice,
    /// never paper alone [UStG § 14 Abs. 2 Satz 2 Nr. 1].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub business: bool,
    /// The SEPA mandate reference, when the buyer pays by direct debit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mandate: Option<String>,
    /// The debited IBAN, with a mandate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iban: Option<String>,
}

/// The generator's side of a Gutschrift: the bill is the recipient's self-billing of the
/// generator's supply, issued under their prior agreement [UStG § 14 Abs. 2 Satz 5], naming
/// the generator's tax number or VAT ID [UStG § 14 Abs. 4 Satz 1 Nr. 2] or, for a small
/// business, its identification number [UStDV § 34a Satz 1 Nr. 2].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfBilling {
    /// The day the generator agreed to self-billing.
    #[serde(with = "konto_core::day")]
    pub agreed_on: time::Date,
    /// The generator's tax number (Steuernummer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_number: Option<String>,
    /// The generator's VAT ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vat_id: Option<String>,
    /// A small business's identification number (Kleinunternehmer-Identifikationsnummer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small_business_id: Option<String>,
    /// The verified IBAN the remuneration is paid to.
    pub payee_iban: String,
}

impl SelfBilling {
    /// The agreement's rules: one tax identification of the generator and a payee IBAN.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::SelfBillingMissing`] without a tax identification or IBAN; the first
    /// invalid text otherwise.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.tax_number.is_none() && self.vat_id.is_none() && self.small_business_id.is_none() {
            return Err(Refusal::new(
                RefusalKind::SelfBillingMissing,
                "Für die Gutschrift fehlt die Steuernummer, USt-IdNr. oder \
                 Kleinunternehmer-Identifikationsnummer des Erzeugers (§ 14 Abs. 4 Satz 1 Nr. 2 UStG).",
            ));
        }
        optional("Die Steuernummer des Erzeugers", self.tax_number.as_ref())?;
        vat_id("Die USt-IdNr. des Erzeugers", self.vat_id.as_ref())?;
        optional(
            "Die Kleinunternehmer-Identifikationsnummer",
            self.small_business_id.as_ref(),
        )?;
        filled("Die IBAN des Erzeugers", &self.payee_iban)
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text("self-billing").date(self.agreed_on);
        encode_option(c, self.tax_number.as_ref());
        encode_option(c, self.vat_id.as_ref());
        encode_option(c, self.small_business_id.as_ref());
        c.text(&self.payee_iban);
    }
}

const MAX: usize = 256;

fn missing(what: &str) -> Refusal {
    Refusal::new(
        RefusalKind::InvalidText,
        format!("{what} fehlt oder ist ungültig; eine Rechnung braucht sie (§ 14 Abs. 4 UStG)."),
    )
}

fn filled(what: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() || value.len() > MAX || value.chars().any(char::is_control) {
        return Err(missing(what));
    }
    Ok(())
}

fn optional(what: &str, value: Option<&String>) -> Result<(), Refusal> {
    value.map_or(Ok(()), |v| filled(what, v))
}

/// A VAT ID begins with the issuing country's ISO 3166 code, as EN 16931 requires (BR-CO-09).
fn vat_id(what: &str, value: Option<&String>) -> Result<(), Refusal> {
    optional(what, value)?;
    match value {
        Some(v) if !v.bytes().take(2).all(|b| b.is_ascii_uppercase()) || v.len() < 3 => {
            Err(Refusal::new(
                RefusalKind::InvalidText,
                format!("{what} {v} beginnt nicht mit dem Ländercode, etwa DE."),
            ))
        }
        _ => Ok(()),
    }
}

impl Address {
    fn validate(&self, whose: &str) -> Result<(), Refusal> {
        if self.lines.is_empty() || self.lines.len() > 3 {
            return Err(missing(&format!("Die Anschrift von {whose}")));
        }
        for line in &self.lines {
            filled(&format!("Die Anschrift von {whose}"), line)?;
        }
        filled(&format!("Die Postleitzahl von {whose}"), &self.post_code)?;
        filled(&format!("Der Ort von {whose}"), &self.city)?;
        if self.country.len() != 2 || !self.country.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(missing(&format!(
                "Der Ländercode (ISO 3166, etwa DE) von {whose}"
            )));
        }
        Ok(())
    }

    fn encode(&self, c: &mut Canon) {
        c.len(self.lines.len());
        for line in &self.lines {
            c.text(line);
        }
        c.text(&self.post_code).text(&self.city).text(&self.country);
    }
}

fn encode_option(c: &mut Canon, value: Option<&String>) {
    c.option(value, |c, v| {
        c.text(v);
    });
}

impl Seller {
    /// The invoice rules for the seller: name, address and a tax number or VAT ID
    /// [UStG § 14 Abs. 4 Satz 1 Nr. 1, 2], a contact, an electronic address and an IBAN.
    ///
    /// # Errors
    ///
    /// The first missing or invalid item, in German.
    pub fn validate(&self) -> Result<(), Refusal> {
        filled("Der Name des Rechnungsstellers", &self.name)?;
        self.address.validate("dem Rechnungssteller")?;
        if self.tax_number.is_none() && self.vat_id.is_none() {
            return Err(Refusal::new(
                RefusalKind::InvalidText,
                "Der Rechnungssteller braucht eine Steuernummer oder USt-IdNr. (§ 14 Abs. 4 Nr. 2 UStG).",
            ));
        }
        optional("Die Steuernummer", self.tax_number.as_ref())?;
        vat_id("Die USt-IdNr.", self.vat_id.as_ref())?;
        filled("Der Ansprechpartner", &self.contact.name)?;
        filled(
            "Die Telefonnummer des Ansprechpartners",
            &self.contact.phone,
        )?;
        filled("Die E-Mail des Ansprechpartners", &self.contact.email)?;
        filled(
            "Die elektronische Adresse des Rechnungsstellers",
            &self.electronic_address,
        )?;
        filled("Die IBAN des Rechnungsstellers", &self.iban)?;
        optional("Die Gläubiger-ID", self.creditor_id.as_ref())?;
        optional("Der Registereintrag", self.register.as_ref())
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(&self.name);
        self.address.encode(c);
        encode_option(c, self.tax_number.as_ref());
        encode_option(c, self.vat_id.as_ref());
        c.text(&self.contact.name)
            .text(&self.contact.phone)
            .text(&self.contact.email);
        c.text(&self.electronic_address).text(&self.iban);
        encode_option(c, self.creditor_id.as_ref());
        encode_option(c, self.register.as_ref());
    }
}

impl Buyer {
    /// The invoice rules for the buyer: name and address [UStG § 14 Abs. 4 Satz 1 Nr. 1].
    ///
    /// # Errors
    ///
    /// The first missing or invalid item, in German.
    pub fn validate(&self) -> Result<(), Refusal> {
        filled("Der Name des Rechnungsempfängers", &self.name)?;
        self.address.validate("dem Rechnungsempfänger")?;
        vat_id("Die USt-IdNr. des Empfängers", self.vat_id.as_ref())?;
        for (what, value) in [
            (
                "Die elektronische Adresse des Empfängers",
                self.electronic_address.as_ref(),
            ),
            ("Die Leitweg-ID", self.leitweg_id.as_ref()),
            ("Die PEPPOL-Teilnehmerkennung", self.peppol_id.as_ref()),
            ("Die Mandatsreferenz", self.mandate.as_ref()),
            ("Die IBAN des Empfängers", self.iban.as_ref()),
        ] {
            optional(what, value)?;
        }
        if let Some(id) = &self.peppol_id {
            let well_formed = id.split_once(':').is_some_and(|(scheme, value)| {
                scheme.len() == 4
                    && scheme.bytes().all(|b| b.is_ascii_digit())
                    && (1..=128).contains(&value.chars().count())
                    && !value.chars().any(char::is_whitespace)
            });
            if !well_formed {
                return Err(Refusal::new(
                    RefusalKind::InvalidText,
                    "Die PEPPOL-Teilnehmerkennung hat die Form <Schema>:<Kennung>, etwa 0088:4012345000009.",
                ));
            }
        }
        if self.mandate.is_some() && self.iban.is_none() {
            // A direct debit names the debited account (EN 16931 BT-91, XRechnung BR-DE-31).
            return Err(Refusal::new(
                RefusalKind::InvalidText,
                "Zur Mandatsreferenz fehlt die IBAN des belasteten Kontos.",
            ));
        }
        Ok(())
    }

    pub(crate) fn encode(&self, c: &mut Canon) {
        c.text(&self.name);
        self.address.encode(c);
        for value in [
            &self.vat_id,
            &self.electronic_address,
            &self.leitweg_id,
            &self.mandate,
            &self.iban,
        ] {
            encode_option(c, value.as_ref());
        }
        // Only when set, under their own name: a bill without them keeps its digest.
        if self.peppol_id.is_some() || self.business {
            c.text("e-invoice");
            encode_option(c, self.peppol_id.as_ref());
            c.tag(u8::from(self.business));
        }
    }
}
