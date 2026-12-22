//! The sealed bill as an EN 16931 e-invoice: XRechnung 3.0 for a buyer with an electronic
//! address or a Leitweg-ID, the core EN 16931 for a consumer billed by post. XRechnung asks
//! for the buyer's electronic address (`PEPPOL-EN16931-R010`), which a household that gets
//! its bills by post has not given.
//!
//! The amounts come from the same `billing` document the bill was composed from, through
//! `en16931`'s billing adapter, so the e-invoice cannot state another amount than the bill.
//! Only an invoice that passes its profile is written.
//!
//! EN 16931 has net prices only. A line with an end price carries the net in it and names the
//! end price in its note (BT-127); the tax and the totals are the bill's, which took the tax
//! out of the end prices.
//!
//! A Gutschrift (self-billing, BT-3 `389`) is the generator's invoice issued by its
//! customer: the generator is the seller, the creditor the buyer, the amounts are the
//! generator's (the bill's negated) and payment goes to the generator's account. It is the
//! core EN 16931, since XRechnung asks a seller's phone number a household generator has
//! not given. A correction between two German parties is BT-3 `384` (XRechnung BR-DE-17;
//! Peppol BIS 3.1 allows it only then) and names the bills it corrects in BG-3.

use core::fmt::Write as _;

use en16931::billing_adapter::from_billing;
use en16931::invoice::{
    Contact, Party, PaymentInstructions, Period, PostalAddress, PrecedingInvoice,
};
use en16931::{
    Date, DocumentReference, En16931, Identifier, Invoice, InvoiceAmount, Profile, Validated,
    XRechnung, profiles,
};
use en16931_formats::{Syntax as Wire, write};
use konto_bill::{Address, Bill, BillStatus, Buyer, Computed, SelfBilling, Seller, document};
use konto_core::{Refusal, RefusalKind, day, format_eur};

/// Which XML syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// UN/CEFACT Cross Industry Invoice D16B.
    Cii,
    /// OASIS UBL 2.1.
    Ubl,
}

fn refuse(what: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        RefusalKind::InvalidAmount,
        format!("Die E-Rechnung ist nicht erstellbar: {what}."),
    )
}

fn date(d: time::Date) -> Result<Date, Refusal> {
    Date::try_from(d)
        .map_err(|_| refuse(format!("Datum {} außerhalb des Bereichs", day::format(d))))
}

fn address(a: &Address) -> Result<PostalAddress, Refusal> {
    let mut out = PostalAddress::new(
        a.lines[0].clone(),
        a.city.clone(),
        a.post_code.clone(),
        &a.country,
    )
    .map_err(|e| refuse(format!("Ländercode {}: {e}", a.country)))?;
    out.line2 = a.lines.get(1).cloned();
    out.line3 = a.lines.get(2).cloned();
    Ok(out)
}

fn seller(s: &Seller) -> Result<Party, Refusal> {
    let mut party = Party::new(s.name.clone(), address(&s.address)?)
        .with_contact(Contact::new(
            s.contact.name.clone(),
            s.contact.phone.clone(),
            s.contact.email.clone(),
        ))
        .with_electronic_address(Identifier::email(&s.electronic_address));
    party.vat_identifier.clone_from(&s.vat_id);
    party.tax_registration.clone_from(&s.tax_number);
    party.legal_registration = s.register.clone().map(Identifier::new);
    Ok(party)
}

fn buyer(b: &Buyer) -> Result<Party, Refusal> {
    let mut party = Party::new(b.name.clone(), address(&b.address)?);
    // BT-49: the PEPPOL participant, else the e-mail address, else a public buyer's
    // Leitweg-ID (EAS 0204).
    let address = match (&b.peppol_id, &b.electronic_address, &b.leitweg_id) {
        (Some(participant), _, _) => Some(peppol(participant)?),
        (None, Some(e), _) => Some(Identifier::email(e)),
        (None, None, Some(leitweg)) => Some(Identifier::schemed(leitweg, "0204")),
        (None, None, None) => None,
    };
    if let Some(address) = address {
        party = party.with_electronic_address(address);
    }
    party.vat_identifier.clone_from(&b.vat_id);
    Ok(party)
}

/// A PEPPOL participant `<scheme>:<id>` as BT-49, its scheme checked against the CEF EAS code
/// list and its value where the scheme has a checkable shape.
///
/// # Errors
///
/// [`RefusalKind::InvalidText`] for a malformed id, an unknown or withdrawn scheme, or a value
/// its scheme rejects.
pub fn peppol(participant: &str) -> Result<Identifier, Refusal> {
    let refused = |why: String| {
        Refusal::new(
            RefusalKind::InvalidText,
            format!("Die PEPPOL-Teilnehmerkennung {participant} ist ungültig: {why}"),
        )
    };
    let (scheme, value) = participant
        .split_once(':')
        .ok_or_else(|| refused("es fehlt das Schema, etwa 0088:4012345000009.".into()))?;
    Identifier::eas(value, scheme).map_err(|e| refused(e.to_string()))
}

/// The generator as the Gutschrift's seller: its name and address, the tax identification
/// of the agreement and its account at the creditor (BT-29).
fn generator(b: &Buyer, agreement: &SelfBilling, account: &str) -> Result<Party, Refusal> {
    let mut party = Party::new(b.name.clone(), address(&b.address)?);
    party.identifiers.push(Identifier::new(account));
    party.vat_identifier.clone_from(&agreement.vat_id);
    party.tax_registration = agreement
        .tax_number
        .clone()
        .or_else(|| agreement.small_business_id.clone());
    if let Some(e) = &b.electronic_address {
        party = party.with_electronic_address(Identifier::email(e));
    }
    Ok(party)
}

/// The creditor as the Gutschrift's buyer.
fn operator(s: &Seller) -> Result<Party, Refusal> {
    let mut party = Party::new(s.name.clone(), address(&s.address)?)
        .with_electronic_address(Identifier::email(&s.electronic_address));
    party.vat_identifier.clone_from(&s.vat_id);
    Ok(party)
}

/// BT-3: `389` for a Gutschrift, `384` for a correction between German parties, else `380`.
#[must_use]
pub fn type_code(bill: &Bill) -> &'static str {
    let r = &bill.request;
    if r.self_billing.is_some() {
        "389"
    } else if !r.preceding.is_empty()
        && r.seller.address.country == "DE"
        && r.buyer.address.country == "DE"
    {
        "384"
    } else {
        "380"
    }
}

/// Whether the bill's e-invoice is an XRechnung, for a buyer with an electronic address;
/// else it is the core EN 16931. A Gutschrift is always the core EN 16931.
#[must_use]
pub fn is_xrechnung(bill: &Bill) -> bool {
    let b = &bill.request.buyer;
    bill.request.self_billing.is_none()
        && (b.electronic_address.is_some() || b.leitweg_id.is_some() || b.peppol_id.is_some())
}

/// The e-invoice a sealed bill is: the profile its XML follows, for every reader to name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EinvoiceProfile {
    /// `XRechnung 3.0` or `EN 16931`.
    pub profile: &'static str,
    /// What the XML declares in BT-24.
    pub specification: &'static str,
    /// The syntaxes it is written in.
    pub syntaxes: [&'static str; 2],
    /// Whether the PDF carries it (ZUGFeRD): always.
    pub embedded_in_pdf: bool,
}

impl EinvoiceProfile {
    /// „E-Rechnung nach XRechnung 3.0 (EN 16931), als XML in CII und UBL; in der PDF
    /// eingebettet (ZUGFeRD).“
    #[must_use]
    pub fn sentence(&self) -> String {
        let profile = if self.profile == profiles::EN16931.id {
            "EN 16931".to_owned()
        } else {
            format!("{} (EN 16931)", self.profile)
        };
        format!(
            "E-Rechnung nach {profile}, als XML in CII und UBL; in der PDF eingebettet (ZUGFeRD)."
        )
    }
}

/// The e-invoice profile of a bill: XRechnung for a buyer with an electronic address or
/// Leitweg-ID, else the core EN 16931.
#[must_use]
pub fn einvoice_profile(bill: &Bill) -> EinvoiceProfile {
    let p = profile(bill);
    EinvoiceProfile {
        profile: p.id,
        specification: p.specification_id,
        syntaxes: ["cii", "ubl"],
        embedded_in_pdf: true,
    }
}

/// The profile the bill's e-invoice follows.
fn profile(bill: &Bill) -> &'static Profile {
    if is_xrechnung(bill) {
        &profiles::XRECHNUNG
    } else {
        &profiles::EN16931
    }
}

/// The EN 16931 invoice of a sealed bill.
///
/// # Errors
///
/// A refusal for a preview, or for a value the model cannot carry.
pub fn invoice(bill: &Bill) -> Result<Invoice, Refusal> {
    let BillStatus::Sealed { number } = &bill.status else {
        return Err(Refusal::new(
            RefusalKind::NotSealed,
            "Eine Vorschau ist keine Rechnung.",
        ));
    };
    let r = &bill.request;
    let shown = bill.as_read();
    let (doc, seller_party, buyer_party, payment) = if let Some(agreement) = &r.self_billing {
        (
            document(&shown.request)?,
            generator(&r.buyer, agreement, r.account.as_str())?,
            operator(&r.seller)?,
            PaymentInstructions::sepa_credit_transfer(agreement.payee_iban.clone(), None),
        )
    } else {
        // `Buyer::validate` refuses a mandate without the debited IBAN (BR-DE-31).
        let payment = match (&r.buyer.mandate, &r.seller.creditor_id, &r.buyer.iban) {
            (Some(mandate), Some(creditor_id), Some(iban)) => {
                PaymentInstructions::sepa_direct_debit(
                    mandate.clone(),
                    creditor_id.clone(),
                    iban.clone(),
                )
            }
            _ => PaymentInstructions::sepa_credit_transfer(r.seller.iban.clone(), None),
        };
        (document(r)?, seller(&r.seller)?, buyer(&r.buyer)?, payment)
    };
    let last_day = r
        .period
        .end()
        .previous_day()
        .ok_or_else(Refusal::overflow)?;
    // The profile sets BT-24, and for XRechnung the Peppol billing process (BT-23).
    let mut builder = Invoice::builder(
        profile(bill),
        number.to_string(),
        date(r.issue_date)?,
        type_code(bill),
        r.currency.clone(),
    )
    .due_date(date(r.due_date)?)
    .invoicing_period(Period {
        start: Some(date(r.period.start())?),
        end: Some(date(last_day)?),
    })
    .buyer_reference(
        r.buyer
            .leitweg_id
            .clone()
            .unwrap_or_else(|| r.account.to_string()),
    )
    .seller(seller_party)
    .buyer(buyer_party)
    .payment(payment)
    .payment_terms(format!(
        "Fällig am {}.",
        konto_core::format_date_de(r.due_date)
    ));
    if r.self_billing.is_some() {
        builder = builder.note(crate::view::GUTSCHRIFT);
    } else if !r.payments.is_empty() {
        // BT-113 carries only the sum, so BT-22 names what was deducted. One note, since a
        // buyer outside Germany may get no more than one (PEPPOL-EN16931-R002).
        let deducted: Vec<String> = r
            .payments
            .iter()
            .map(|p| format!("{}: {}", crate::view::instalment(p), format_eur(p.amount)))
            .collect();
        builder = builder.note(format!("Bereits gezahlt: {}.", deducted.join("; ")));
    }
    let header = builder.build();
    let mut invoice = from_billing(&doc, header).map_err(refuse)?;
    settle_tax(&shown.computed, &mut invoice)?;
    identify_lines(&shown, &mut invoice)?;
    // BG-3: the earlier bills whose charges this one corrects. CII carries one reference, so
    // its writer keeps the first; UBL and the documents a person reads carry all.
    for p in &r.preceding {
        invoice.preceding_invoices.push(PrecedingInvoice {
            reference: DocumentReference::new(p.number.to_string()),
            issue_date: Some(date(p.issue_date)?),
        });
    }
    // Charges not subject to VAT: no seller, representative or buyer VAT identifier
    // [EN 16931 BR-O-02].
    if bill.out_of_scope() {
        invoice.seller.vat_identifier = None;
        invoice.tax_representative = None;
        invoice.buyer.vat_identifier = None;
    }
    Ok(invoice)
}

/// The bill's tax and totals, where an end price states them: the document's own tax follows
/// from the nets, which misses an end price by up to a cent (39,99 € at 19 %).
fn settle_tax(computed: &Computed, invoice: &mut Invoice) -> Result<(), Refusal> {
    let amount = |value| InvoiceAmount::try_from(value).map_err(refuse);
    for group in computed.vat_groups.iter().filter(|g| g.gross.is_some()) {
        let stated = invoice.vat_breakdown.iter_mut().find(|v| {
            v.category.as_str() == group.category
                && v.rate.is_some_and(|r| r.into_decimal() == group.rate)
        });
        stated
            .ok_or_else(|| refuse(format!("USt-Gruppe {} fehlt", group.category)))?
            .tax_amount = amount(group.tax)?;
    }
    invoice.totals.vat_total = Some(amount(computed.vat_total)?);
    invoice.totals.gross_total = amount(computed.gross_total)?;
    invoice.totals.due = amount(computed.payable)?;
    Ok(())
}

/// The longest line note (BT-127) konto writes; a longer heading is cut, never refused.
pub const MAX_LINE_NOTE: usize = 512;

/// Make every line identify its service without the PDF: its period (BG-26), the contract
/// it was rated under (BT-128), the producer's product (BT-155) and a note (BT-127) with the
/// section's heading and, for a correction, what it does and the bill it corrects; for a
/// service outside the billing period, that it is billed late or in advance. The
/// lines are in the bill's order, which is the order of `computed`.
fn identify_lines(bill: &Bill, invoice: &mut Invoice) -> Result<(), Refusal> {
    let r = &bill.request;
    let order = bill.computed.sections.iter().flat_map(|s| &s.lines);
    for (line, computed) in invoice.lines.iter_mut().zip(order) {
        let charge = r
            .charges
            .iter()
            .find(|c| c.id == computed.charge)
            .ok_or_else(|| refuse(format!("Position {} fehlt", computed.charge)))?;
        let last = charge
            .period
            .end()
            .previous_day()
            .ok_or_else(Refusal::overflow)?;
        // A line period must lie within the invoice period (PEPPOL-EN16931-R110, R111), so a
        // line of another month names its period in the note instead.
        let inside = r.period.contains(&charge.period);
        if inside {
            line.period = Some(Period {
                start: Some(date(charge.period.start())?),
                end: Some(date(last)?),
            });
        }
        line.object_identifier = Some(Identifier::new(charge.contract.as_str()));
        line.item.seller_identifier = Some(charge.product.clone());
        let heading = r
            .sections
            .iter()
            .find(|s| s.key == charge.section)
            .map_or(charge.section.as_str(), |s| s.title.as_str());
        let mut note = heading.to_owned();
        if let Some(kind) = r.correction_kind(charge) {
            note.push_str(": ");
            note.push_str(crate::view::correction_tag(kind));
            if let Some(p) = r.corrected_on(charge) {
                let _ = write!(
                    note,
                    " zu Rechnung {} vom {}",
                    p.number,
                    konto_core::format_date_de(p.issue_date)
                );
            }
        } else if let Some(tag) = crate::view::place_tag(charge.placed(r.period)) {
            let _ = write!(note, ": {tag}");
        }
        if !inside {
            let _ = write!(
                note,
                "; Leistungszeitraum {} bis {}",
                konto_core::format_date_de(charge.period.start()),
                konto_core::format_date_de(last)
            );
        }
        if let Some(gross) = computed.gross {
            let _ = write!(
                note,
                "; Endpreis {} {}",
                format_eur(gross),
                crate::view::INCLUSIVE.replace('\u{a0}', " ")
            );
        }
        line.note = Some(cut(&note, MAX_LINE_NOTE));
    }
    Ok(())
}

/// `text` cut to at most `max` characters.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => text[..at].to_owned(),
        None => text.to_owned(),
    }
}

/// The sealed bill's e-invoice as XML: XRechnung 3.0, or EN 16931 for a consumer by post.
///
/// # Errors
///
/// A refusal naming every rule the invoice breaks; no XML is written then.
pub fn xrechnung(bill: &Bill, syntax: Syntax) -> Result<String, Refusal> {
    let wire = match syntax {
        Syntax::Cii => Wire::Cii,
        Syntax::Ubl => Wire::Ubl,
    };
    Ok(match validated(bill)? {
        Proof::XRechnung(proof) => write(&proof, wire).xml,
        Proof::En16931(proof) => write(&proof, wire).xml,
    })
}

/// The bill's invoice, proven to pass its profile.
pub(crate) enum Proof {
    XRechnung(Validated<XRechnung>),
    En16931(Validated<En16931>),
}

pub(crate) fn validated(bill: &Bill) -> Result<Proof, Refusal> {
    let invoice = invoice(bill)?;
    if is_xrechnung(bill) {
        Validated::<XRechnung>::new(invoice)
            .map(Proof::XRechnung)
            .map_err(|r| rejected(r.report(), "XRechnung 3.0"))
    } else {
        Validated::<En16931>::new(invoice)
            .map(Proof::En16931)
            .map_err(|r| rejected(r.report(), "EN 16931"))
    }
}

fn rejected(report: &en16931::ValidationReport, profile: &str) -> Refusal {
    let rules: Vec<String> = report
        .findings()
        .iter()
        .filter(|f| f.severity == en16931::Severity::Fatal)
        .map(|f| match &f.hint {
            Some(hint) => format!("{} ({}: {} {hint})", f.rule, f.path, f.message),
            None => format!("{} ({}: {})", f.rule, f.path, f.message),
        })
        .collect();
    Refusal::new(
        RefusalKind::EinvoiceRejected,
        format!(
            "Die Rechnung erfüllt {profile} nicht: {}.",
            rules.join("; ")
        ),
    )
}
