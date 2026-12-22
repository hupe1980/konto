//! The household bill as XRechnung, in both syntaxes, read back to the bill's totals.

use konto_bill::{BillRequest, ChargeAmount, InvoiceNumber, seal};
use konto_render::{Syntax, invoice, xrechnung};
use proptest::prelude::*;
use rust_decimal::Decimal;

fn household() -> BillRequest {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    serde_json::from_value(fixture["request"].clone()).unwrap()
}

fn sealed(r: &BillRequest) -> konto_bill::Bill {
    seal(
        r,
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap()
}

fn read_back(xml: &str) -> en16931::Invoice {
    en16931_formats::read(xml.as_bytes()).unwrap().invoice
}

#[test]
fn the_household_is_valid_xrechnung_in_both_syntaxes() {
    let bill = sealed(&household());
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let xml = xrechnung(&bill, syntax).unwrap();
        let back = read_back(&xml);
        assert_eq!(back.totals.gross_total.to_string(), "187.71", "{syntax:?}");
        assert_eq!(back.totals.due.to_string(), "27.71", "{syntax:?}");
        assert_eq!(back.number.as_deref(), Some("R-2027-000001"));
        assert!(
            en16931::profiles::XRECHNUNG.validate(&back).is_valid(),
            "{syntax:?} reads back valid"
        );
        let payment = back.payment.unwrap();
        assert_eq!(
            payment.means_code.as_ref().unwrap().as_str(),
            "59",
            "direct debit with the household mandate"
        );
        assert_eq!(payment.mandate_reference(), Some("MANDAT-VK-1000123"));
    }
}

/// The final bill names every instalment it deducts, with the tax its invoice stated.
#[test]
fn every_instalment_is_named_in_the_note_and_on_the_page() {
    let mut r = household();
    r.payments[0].tax = Some("12.77".parse().unwrap());
    let bill = sealed(&r);
    let page = konto_render::html(&bill, None);
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        assert_eq!(back.notes.len(), 1, "{syntax:?}");
        let note = back.notes[0].note.as_deref().unwrap();
        assert!(
            note.contains("darin 12,77\u{a0}€ Umsatzsteuer: 80,00 €"),
            "{note}"
        );
        assert_eq!(note.matches(": 80,00 €").count(), 2, "{note}");
        assert!(en16931::profiles::XRECHNUNG.validate(&back).is_valid());
    }
    assert!(page.contains("darin 12,77\u{a0}€ Umsatzsteuer"));
    let sum: Decimal = r.payments.iter().map(|p| p.amount).sum();
    assert_eq!(sum, bill.computed.prepaid);

    for tax in ["-0.01", "80.00"] {
        r.payments[0].tax = Some(tax.parse().unwrap());
        let refusal = konto_bill::preview(&r).unwrap_err();
        assert_eq!(
            refusal.kind,
            konto_core::RefusalKind::InvalidAmount,
            "{tax}"
        );
    }
    let mut part = r.payments[1].clone();
    part.tax = Some("12.77".parse().unwrap());
    let half = part.clone().part("40.00".parse().unwrap());
    assert_eq!(half.tax.unwrap().to_string(), "6.39");
    assert_ne!(
        part.revision(),
        r.payments[1].revision(),
        "the tax is digested"
    );
}

#[test]
fn without_a_mandate_it_is_a_credit_transfer_and_previews_are_no_invoices() {
    let mut r = household();
    r.buyer.mandate = None;
    let inv = invoice(&sealed(&r)).unwrap();
    let payment = inv.payment.unwrap();
    assert_eq!(payment.means_code.as_ref().unwrap().as_str(), "58");
    assert_eq!(payment.account_identifier(), Some("DE89370400440532013000"));
    assert_eq!(
        inv.buyer_reference.as_deref(),
        Some("VK-1000123"),
        "the account when no Leitweg-ID is given"
    );
    let preview = konto_bill::preview(&r).unwrap();
    assert_eq!(
        invoice(&preview).unwrap_err().kind,
        konto_core::RefusalKind::NotSealed
    );
}

#[test]
fn a_guthaben_bill() {
    let mut r = household();
    r.payments
        .iter_mut()
        .for_each(|p| p.amount = "200.00".parse().unwrap());
    let bill = sealed(&r);
    assert!(bill.computed.payable < Decimal::ZERO);
    // EN 16931 lets the amount due (BT-115) be negative on an invoice (type 380).
    let xml = xrechnung(&bill, Syntax::Cii).unwrap();
    assert_eq!(
        read_back(&xml).totals.due.to_string(),
        bill.computed.payable.to_string()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn the_einvoice_states_the_bills_totals(nets in prop::collection::vec((-2_000i64..90_000, prop::bool::ANY), 1..6)) {
        let mut r = household();
        r.payments.clear();
        let template = r.charges[1].clone();
        r.charges = nets.iter().enumerate().map(|(i, (net, reduced))| {
            let mut c = template.clone();
            c.id = konto_core::ChargeId::new(format!("c{i}")).unwrap();
            c.amount = ChargeAmount::Fixed { amount: Decimal::new(*net, 2) };
            c.vat = konto_bill::VatTreatment::Standard { rate: Decimal::from(if *reduced { 7 } else { 19 }) };
            c
        }).collect();
        r.sections.truncate(1);
        let bill = sealed(&r);
        // Every generated bill is a valid invoice, so a refusal is a failure, not a pass.
        let xml = xrechnung(&bill, Syntax::Ubl).map_err(|r| TestCaseError::fail(r.message))?;
        let back = read_back(&xml);
        prop_assert_eq!(back.totals.gross_total.to_string(), bill.computed.gross_total.to_string());
        prop_assert_eq!(back.totals.due.to_string(), bill.computed.payable.to_string());
        prop_assert_eq!(back.totals.vat_total.map(|v| v.to_string()), Some(bill.computed.vat_total.to_string()));
    }
}

#[test]
fn an_invoice_the_profile_rejects_names_the_rule_and_writes_nothing() {
    // Reverse charge without the buyer's VAT ID: a bill konto can seal, an e-invoice
    // EN 16931 forbids.
    let mut r = household();
    r.charges[1].vat = konto_bill::VatTreatment::ReverseCharge {
        exemption: konto_bill::Exemption {
            text: Some("Steuerschuldnerschaft des Leistungsempfängers".into()),
            code: Some("VATEX-EU-AE".into()),
        },
    };
    r.payments.clear();
    let bill = sealed(&r);
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let refusal = xrechnung(&bill, syntax).unwrap_err();
        assert_eq!(refusal.kind, konto_core::RefusalKind::EinvoiceRejected);
        // The path names the missing value, the buyer's VAT ID, so a clerk sees the fix.
        assert!(
            refusal.message.contains("BR-AE-02 (BG-7/BT-48"),
            "{}",
            refusal.message
        );
    }
    r.buyer.vat_id = Some("DE987654321".into());
    assert!(xrechnung(&sealed(&r), Syntax::Cii).is_ok());
}

#[test]
fn what_the_profile_would_reject_is_refused_at_the_bill() {
    let mut r = household();
    r.buyer.iban = None;
    assert!(
        konto_bill::preview(&r)
            .unwrap_err()
            .message
            .contains("IBAN")
    );
    let mut r = household();
    r.seller.vat_id = Some("123456789".into());
    assert!(
        konto_bill::preview(&r)
            .unwrap_err()
            .message
            .contains("Ländercode")
    );
}

#[test]
fn a_public_buyers_leitweg_id_is_the_buyer_reference() {
    let mut r = household();
    r.buyer.leitweg_id = Some("04011000-1234512345-06".into());
    let bill = sealed(&r);
    assert_eq!(
        invoice(&bill).unwrap().buyer_reference.as_deref(),
        Some("04011000-1234512345-06")
    );
    assert!(
        xrechnung(&bill, Syntax::Cii)
            .unwrap()
            .contains("04011000-1234512345-06")
    );
}

#[test]
fn a_business_over_peppol_is_addressed_by_its_participant_and_validates() {
    let mut r = household();
    r.buyer.name = "Bäckerei Korn GmbH".into();
    r.buyer.vat_id = Some("DE987654321".into());
    r.buyer.business = true;
    r.buyer.peppol_id = Some("0088:4012345000009".into());
    let bill = sealed(&r);
    let read = invoice(&bill).unwrap();
    let address = read.buyer.electronic_address.as_ref().unwrap();
    assert_eq!(
        (address.scheme(), address.content()),
        (Some("0088"), "4012345000009")
    );
    let xml = xrechnung(&bill, Syntax::Ubl).unwrap();
    assert!(xml.contains("xrechnung"), "{xml}");
    assert!(
        xml.contains(r#"<cbc:EndpointID schemeID="0088">4012345000009</cbc:EndpointID>"#),
        "{xml}"
    );
    let back = read_back(&xml);
    assert_eq!(
        back.buyer
            .electronic_address
            .as_ref()
            .and_then(|a| a.scheme()),
        Some("0088")
    );
}

#[test]
fn a_participant_needs_a_live_scheme_and_its_shape() {
    for (participant, says) in [
        ("4012345000009", "Schema"),
        ("9958:991-01234-56", "0204"),
        ("0088:51238696781", "13"),
        ("9999:abc", "9999"),
    ] {
        let refused = konto_render::peppol(participant).unwrap_err();
        assert!(
            refused.message.contains(says),
            "{participant}: {}",
            refused.message
        );
    }
    assert!(konto_render::peppol("0204:991-01234-56").is_ok());
    // The buyer refuses a participant with a space before any scheme is looked up.
    let mut r = household();
    r.buyer.peppol_id = Some("0204:991 01234".into());
    assert!(r.buyer.validate().is_err());
}

#[test]
fn a_household_billed_by_post_gets_an_en16931_invoice_not_xrechnung() {
    let mut r = household();
    r.buyer.electronic_address = None;
    let bill = sealed(&r);
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let xml = xrechnung(&bill, syntax).unwrap();
        assert!(xml.contains("urn:cen.eu:en16931:2017"), "{xml}");
        assert!(!xml.contains("xrechnung"), "{xml}");
    }
    // A public buyer by post still gets XRechnung, routed by its Leitweg-ID.
    r.buyer.leitweg_id = Some("04011000-1234512345-06".into());
    assert!(
        xrechnung(&sealed(&r), Syntax::Cii)
            .unwrap()
            .contains("xrechnung")
    );
}

fn gutschrift() -> BillRequest {
    let mut r = household();
    r.buyer.mandate = None;
    r.buyer.iban = None;
    r.buyer.electronic_address = None;
    r.payments.clear();
    for charge in &mut r.charges {
        charge.amount = match &charge.amount {
            ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            } => ChargeAmount::Metered {
                quantity: -*quantity,
                unit: unit.clone(),
                unit_price: *unit_price,
            },
            ChargeAmount::Fixed { amount } => ChargeAmount::Fixed { amount: -*amount },
        };
    }
    r.self_billing = Some(konto_bill::SelfBilling {
        agreed_on: konto_core::day::parse("2026-12-01").unwrap(),
        tax_number: None,
        vat_id: Some("DE987654321".into()),
        small_business_id: None,
        payee_iban: "DE02120300000000202051".into(),
    });
    r
}

#[test]
fn a_gutschrift_is_the_generators_invoice_paid_to_its_account() {
    let bill = sealed(&gutschrift());
    assert!(
        bill.computed.gross_total < Decimal::ZERO,
        "a credit in konto's books"
    );
    assert!(!konto_render::is_xrechnung(&bill));
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        assert!(
            en16931::profiles::EN16931.validate(&back).is_valid(),
            "{syntax:?}"
        );
        assert_eq!(
            back.type_code.as_ref().map(en16931::invoice::Code::as_str),
            Some("389")
        );
        assert_eq!(
            back.totals.gross_total.to_string(),
            (-bill.computed.gross_total).to_string(),
            "{syntax:?}"
        );
        assert_eq!(back.seller.name.as_deref(), Some("Erika Mustermann"));
        assert_eq!(back.seller.vat_identifier.as_deref(), Some("DE987654321"));
        assert_eq!(
            back.buyer.name.as_deref(),
            Some("Stadtwerke Musterstadt GmbH")
        );
        let payment = back.payment.unwrap();
        assert_eq!(payment.means_code.as_ref().unwrap().as_str(), "58");
    }
    let page = konto_render::html(&bill, None);
    assert!(page.contains("Gutschrift R-2027-000001"));
    assert!(page.contains("Gutschrift im Sinne des § 14 Abs. 2 Satz 5 UStG"));
    assert!(page.contains("Wir zahlen Ihnen"));
    assert!(
        konto_render::pdf_text(&bill)
            .unwrap()
            .contains("Gutschrift im Sinne des § 14 Abs. 2 Satz 5 UStG")
    );
}

/// Corrections took back more than the generator supplied: it pays like on an invoice.
#[test]
fn a_gutschrift_below_zero_is_paid_by_the_generator() {
    let mut r = gutschrift();
    for charge in &mut r.charges {
        match &mut charge.amount {
            ChargeAmount::Metered { quantity, .. } => *quantity = -*quantity,
            ChargeAmount::Fixed { amount } => *amount = -*amount,
        }
    }
    r.buyer.mandate = None;
    let bill = sealed(&r);
    assert!(bill.computed.payable > Decimal::ZERO);
    let owed = konto_core::format_eur(bill.computed.payable);
    let page = konto_render::html(&bill, None).replace('\u{a0}', " ");
    let text = konto_render::pdf_text(&bill)
        .unwrap()
        .replace('\u{a0}', " ");
    for shown in [&page, &text] {
        assert!(shown.contains("Zu zahlen") && shown.contains(&owed));
        assert!(shown.contains("Bitte überweisen Sie bis"));
        assert!(!shown.contains("Wir zahlen Ihnen") && !shown.contains("Wir überweisen"));
    }
    assert!(konto_render::girocode(&bill).is_some());
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        xrechnung(&bill, syntax).unwrap();
    }
}

#[test]
fn a_gutschrift_deducts_no_payment() {
    let mut r = gutschrift();
    r.payments = household().payments;
    let refused = konto_bill::preview(&r).unwrap_err();
    assert_eq!(refused.kind, konto_core::RefusalKind::ForeignInput);
}

#[test]
fn a_gutschrift_needs_the_generators_tax_identification() {
    let mut r = gutschrift();
    if let Some(a) = r.self_billing.as_mut() {
        a.vat_id = None;
    }
    let refused = konto_bill::seal(
        &r,
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap_err();
    assert_eq!(refused.kind, konto_core::RefusalKind::SelfBillingMissing);
}

/// The household with `charge` stating an end price instead.
fn with_end_prices(prices: &[(&str, &str)]) -> BillRequest {
    let mut r = household();
    r.payments.clear();
    let pattern = r.charges[0].clone();
    r.charges = prices
        .iter()
        .enumerate()
        .map(|(i, (price, rate))| {
            let mut c = pattern.clone();
            c.id = konto_core::ChargeId::new(format!("end-{i}")).unwrap();
            c.amount = ChargeAmount::Fixed {
                amount: price.parse().unwrap(),
            };
            c.vat = konto_bill::VatTreatment::Standard {
                rate: rate.parse().unwrap(),
            };
            c.tax_included = true;
            c
        })
        .collect();
    let used: Vec<_> = r.charges.iter().map(|c| c.section.clone()).collect();
    r.sections.retain(|s| used.contains(&s.key));
    r
}

#[test]
fn an_end_price_is_the_einvoices_gross_to_the_cent() {
    let bill = sealed(&with_end_prices(&[("39.99", "19")]));
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        assert!(en16931::profiles::XRECHNUNG.validate(&back).is_valid());
        let t = &back.totals;
        assert_eq!(
            (
                t.taxable_total.to_string(),
                t.vat_total.unwrap().to_string(),
                t.gross_total.to_string(),
                t.due.to_string()
            ),
            (
                "33.61".into(),
                "6.38".into(),
                "39.99".into(),
                "39.99".into()
            )
        );
        assert_eq!(back.vat_breakdown[0].tax_amount.to_string(), "6.38");
        let note = back.lines[0].note.as_deref().unwrap();
        assert!(note.ends_with("; Endpreis 39,99 € inkl. USt"), "{note}");
    }
}

#[test]
fn a_reader_sees_the_end_price_and_the_tax_in_it() {
    let bill = sealed(&with_end_prices(&[("39.99", "19")]));
    let html = konto_render::html(&bill, None).replace('\u{a0}', " ");
    assert!(html.contains(r#"33,61 €<span class="gross">39,99 € inkl. USt</span>"#));
    assert!(html.contains("Umsatzsteuer 19 % auf 33,61 €, in 39,99 € enthalten"));

    let mut mixed = with_end_prices(&[("39.99", "19"), ("100.00", "19")]);
    mixed.charges[1].tax_included = false;
    let html = konto_render::html(&sealed(&mixed), None).replace('\u{a0}', " ");
    assert!(html.contains("Umsatzsteuer 19 % auf 133,61 €, teils in 39,99 € enthalten"));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn end_prices_are_valid_in_every_profile(
        prices in prop::collection::vec((1_i64..90_000, prop::bool::ANY, prop::bool::ANY), 1..12)
    ) {
        let texts: Vec<(String, &str)> = prices
            .iter()
            .map(|(c, low, _)| (Decimal::new(*c, 2).to_string(), if *low { "7" } else { "19" }))
            .collect();
        let refs: Vec<(&str, &str)> = texts.iter().map(|(p, r)| (p.as_str(), *r)).collect();
        let mut r = with_end_prices(&refs);
        for (c, (_, _, end)) in r.charges.iter_mut().zip(&prices) {
            c.tax_included = *end;
        }
        let bill = sealed(&r);
        let back = read_back(&xrechnung(&bill, Syntax::Cii).unwrap());
        prop_assert_eq!(Decimal::from(back.totals.gross_total), bill.computed.gross_total);
        prop_assert_eq!(Decimal::from(back.totals.due), bill.computed.payable);
    }
}
