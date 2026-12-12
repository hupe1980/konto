//! A statement of charges not subject to VAT, and a bill naming the bills it corrects: in
//! the e-invoice (both syntaxes), the HTML, the PDF and the notice.

use konto_bill::{BillRequest, Exemption, InvoiceNumber, PrecedingInvoice, VatTreatment, seal};
use konto_core::day;
use konto_render::{Syntax, html, invoice, notice, pdf, pdf_text, xrechnung};

fn household() -> BillRequest {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    serde_json::from_value(fixture["request"].clone()).unwrap()
}

/// The household's water line as a dunning fee not subject to VAT, alone on its statement.
fn statement_request() -> BillRequest {
    let mut r = household();
    r.payments.clear();
    let mut fee = r
        .charges
        .iter()
        .find(|c| c.section.as_str() == "wasser")
        .unwrap()
        .clone();
    fee.description = "Mahngebühr".into();
    fee.vat = VatTreatment::OutOfScope {
        exemption: Exemption {
            text: Some("Nicht steuerbar: Schadensersatz, kein Leistungsaustausch".into()),
            code: Some("VATEX-EU-O".into()),
        },
    };
    r.charges = vec![fee];
    r.sections.retain(|s| s.key.as_str() == "wasser");
    r
}

fn sealed(r: &BillRequest, sequence: u64) -> konto_bill::Bill {
    let number = |sequence| InvoiceNumber {
        series: "R-2027".into(),
        sequence,
    };
    let previous = (sequence > 1).then(|| number(sequence - 1));
    seal(r, number(sequence), previous.as_ref()).unwrap()
}

fn read_back(xml: &str) -> en16931::Invoice {
    en16931_formats::read(xml.as_bytes()).unwrap().invoice
}

#[test]
fn a_statement_is_valid_without_vat_identifiers_in_both_syntaxes() {
    let bill = sealed(&statement_request(), 2);
    assert!(bill.out_of_scope());
    let inv = invoice(&bill).unwrap();
    assert!(inv.seller.vat_identifier.is_none(), "BR-O-02");
    assert!(inv.buyer.vat_identifier.is_none(), "BR-O-02");
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        assert!(
            en16931::profiles::XRECHNUNG.validate(&back).is_valid(),
            "{syntax:?}"
        );
        assert_eq!(back.lines[0].vat.rate, None, "BR-O-05: no rate on the line");
        assert_eq!(
            back.totals.vat_total.map(|v| v.to_string()).as_deref(),
            Some("0.00")
        );
    }
}

#[test]
fn a_statement_needs_the_sellers_register_entry() {
    let mut r = statement_request();
    r.seller.register = None;
    let refused = konto_bill::preview(&r).unwrap_err();
    assert!(refused.message.contains("Registereintrag"), "{refused:?}");
}

#[test]
fn a_statement_reads_as_one() {
    let bill = sealed(&statement_request(), 2);
    let page = html(&bill, None);
    assert!(page.contains("<h1>Aufstellung nicht steuerbarer Beträge R-2027-000002</h1>"));
    assert!(page.contains("Nicht umsatzsteuerbar: Nicht steuerbar: Schadensersatz"));
    assert!(
        !page.contains("USt-IdNr."),
        "no VAT identifier on the statement"
    );
    assert!(!page.contains("Rechnungsbetrag"));
    let text = pdf_text(&bill).unwrap();
    assert!(
        text.contains("Aufstellung nicht steuerbarer Beträge"),
        "{text}"
    );
    assert!(pdf(&bill, None).unwrap().starts_with(b"%PDF-"));
    let n = notice(&bill);
    assert_eq!(
        n.subject,
        "Ihre Aufstellung nicht steuerbarer Beträge R-2027-000002"
    );
}

#[test]
fn a_bill_names_the_bills_it_corrects() {
    let mut r = household();
    // A second correction, of a line on November's bill.
    let mut november = r
        .charges
        .iter()
        .find(|c| c.is_correction())
        .unwrap()
        .clone();
    november.id = konto_core::ChargeId::new("strom-2026-11-korrektur").unwrap();
    november.corrects = Some(konto_core::ChargeId::new("strom-2026-11-arbeit").unwrap());
    r.charges.push(november);
    r.preceding = vec![
        PrecedingInvoice {
            number: konto_bill::InvoiceNumber {
                series: "R-2026".into(),
                sequence: 12,
            },
            issue_date: day::parse("2026-12-31").unwrap(),
            charges: vec![konto_core::ChargeId::new("strom-2026-12-arbeit").unwrap()],
        },
        PrecedingInvoice {
            number: konto_bill::InvoiceNumber {
                series: "R-2026".into(),
                sequence: 11,
            },
            issue_date: day::parse("2026-11-30").unwrap(),
            charges: vec![konto_core::ChargeId::new("strom-2026-11-arbeit").unwrap()],
        },
    ];
    let bill = sealed(&r, 13);
    let ubl = read_back(&xrechnung(&bill, Syntax::Ubl).unwrap());
    let numbers: Vec<_> = ubl
        .preceding_invoices
        .iter()
        .map(|p| p.reference.as_str().to_owned())
        .collect();
    assert_eq!(numbers, ["R-2026-000012", "R-2026-000011"]);
    assert_eq!(
        ubl.preceding_invoices[0]
            .issue_date
            .map(|d| d.to_string())
            .as_deref(),
        Some("2026-12-31")
    );
    assert_eq!(
        ubl.type_code.as_ref().map(en16931::invoice::Code::as_str),
        Some("384"),
        "a correction between German parties"
    );
    let cii = read_back(&xrechnung(&bill, Syntax::Cii).unwrap());
    assert_eq!(
        cii.preceding_invoices[0].reference.as_str(),
        "R-2026-000012",
        "CII carries the first"
    );
    let page = html(&bill, None);
    assert!(page.contains("Korrigiert Rechnung R-2026-000012 vom 31.12.2026."));
    assert!(page.contains("Korrigiert Rechnung R-2026-000011 vom 30.11.2026."));
    assert!(
        pdf_text(&bill)
            .unwrap()
            .contains("Korrigiert Rechnung R-2026-000012 vom 31.12.2026.")
    );
}
