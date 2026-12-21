//! The PDF: archivable, accessible, the e-invoice inside, the GiroCode right, texts as text.

use en16931_formats::zugferd::{self, Limits};
use konto_bill::{BillRequest, ChargeAmount, InvoiceNumber, seal};
use konto_core::RefusalKind;
use konto_render::{girocode, notice, pdf, pdf_text};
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

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[test]
fn the_pdf_is_archivable_accessible_and_carries_the_einvoice() {
    let bill = sealed(&household());
    let bytes = pdf(&bill, None).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    for marker in [
        "<pdfaid:part>3</pdfaid:part>",
        "<pdfuaid:part>1</pdfuaid:part>",
        "/StructTreeRoot",
        "/Lang",
        "<fx:ConformanceLevel>XRECHNUNG</fx:ConformanceLevel>",
    ] {
        assert!(contains(&bytes, marker), "{marker}");
    }
    let embedded = zugferd::extract(&bytes, &Limits::default()).unwrap();
    assert_eq!(embedded.filename, "xrechnung.xml");
    assert!(embedded.divergence.is_empty(), "{:?}", embedded.divergence);
    let read = en16931_formats::read(&bytes).unwrap().invoice;
    assert_eq!(read.totals.gross_total.to_string(), "187.71");
    assert_eq!(read.totals.due.to_string(), "27.71");
    assert_eq!(read.number.as_deref(), Some("R-2027-000001"));
}

#[test]
fn the_same_bill_gives_the_same_bytes() {
    let bill = sealed(&household());
    let first = pdf(&bill, None).unwrap();
    assert_eq!(first, pdf(&bill, None).unwrap());
    // The embedded invoice is stamped with the issue date, never with the time of rendering.
    let stamp = "D:20270203000000+00'00'"
        .bytes()
        .fold(String::new(), |mut hex, b| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{b:02X}");
            hex
        });
    assert!(contains(&first, &format!("/ModDate <{stamp}>")), "ModDate");
}

#[test]
fn reads_like_the_html_bill() {
    let text = pdf_text(&sealed(&household())).unwrap();
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing in {text}"))
    };
    assert!(at("Zu zahlen:") < at("fällig am 17.02.2027"));
    assert!(at("fällig am") < at("Strom") && at("Strom") < at("Glasfaser"));
    assert!(
        at("Glasfaser") < at("Trinkwasser") && at("Trinkwasser") < at("Umsatzsteuer und Summen")
    );
    assert!(text.contains("Lastschrift") && text.contains("Prüfsumme"));
}

#[test]
fn a_girocode_only_for_a_transfer_with_something_to_pay() {
    let mut r = household();
    assert_eq!(girocode(&sealed(&r)), None, "direct debit");
    r.buyer.mandate = None;
    assert_eq!(
        girocode(&sealed(&r)).unwrap(),
        "BCD\n002\n1\nSCT\n\nStadtwerke Musterstadt GmbH\nDE89370400440532013000\nEUR27.71\n\n\nR-2027-000001"
    );
    assert!(pdf_text(&sealed(&r)).unwrap().contains("GiroCode"));
    for p in &mut r.payments {
        p.amount = Decimal::new(20_000, 2);
    }
    assert_eq!(girocode(&sealed(&r)), None, "Guthaben");
    assert_eq!(girocode(&konto_bill::preview(&r).unwrap()), None, "preview");
}

#[test]
fn producer_texts_are_text_for_the_typesetter() {
    let mut r = household();
    let evil = r#"#panic("x") *fett* $x^2$ <label> @ref #import "/etc/passwd" ]"#;
    r.charges[0].description = evil.into();
    r.sections[0].title = "#read(\"/view.json\")".into();
    r.buyer.name = "Erika \\ #set page(width: 1cm)".into();
    let bill = sealed(&r);
    let text = pdf_text(&bill).unwrap();
    assert!(text.contains("#panic(\"x\")"), "{text}");
    assert!(text.contains("#read(\"/view.json\")"));
    assert!(text.contains("#set page(width: 1cm)"));
    assert!(pdf(&bill, None).is_ok());
}

#[test]
fn a_long_bill_breaks_across_pages_with_its_header_repeated() {
    let mut r = household();
    let template = r.charges[1].clone();
    r.charges = (0..200)
        .map(|i| {
            let mut c = template.clone();
            c.id = konto_core::ChargeId::new(format!("c{i}")).unwrap();
            c.description = format!(
                "Position {i} mit einer langen Beschreibung, die umbricht und umbricht und umbricht"
            );
            c.amount = ChargeAmount::Fixed {
                amount: Decimal::new(100 + i, 2),
            };
            c
        })
        .collect();
    r.sections.truncate(1);
    r.payments.clear();
    let text = pdf_text(&sealed(&r)).unwrap();
    let pages: Vec<&str> = text.split('\u{c}').filter(|p| !p.is_empty()).collect();
    assert!(pages.len() >= 3, "{} pages", pages.len());
    assert!(pages[1].contains("Zeitraum") && pages[1].contains("Netto"));
    assert!(pdf(&sealed(&r), None).is_ok());
}

#[test]
fn a_preview_is_no_pdf_invoice() {
    let preview = konto_bill::preview(&household()).unwrap();
    assert_eq!(
        pdf(&preview, None).unwrap_err().kind,
        RefusalKind::NotSealed
    );
}

#[test]
fn the_notice_says_what_to_do() {
    let mut r = household();
    let n = notice(&sealed(&r));
    assert_eq!(n.subject, "Ihre Rechnung R-2027-000001");
    assert!(n.text.starts_with("Guten Tag Erika Mustermann,"));
    assert!(n.text.contains("Zu zahlen: 27,71\u{a0}€"));
    assert!(n.text.contains("fällig am 17.02.2027"));
    assert!(n.text.contains("SEPA-Lastschrift"));
    for p in &mut r.payments {
        p.amount = Decimal::new(20_000, 2);
    }
    let n = notice(&sealed(&r));
    assert!(
        n.text.contains("Ihr Guthaben: 212,29\u{a0}€")
            && n.text.contains("Sie müssen nichts zahlen.")
    );
    r.payments.truncate(1);
    r.payments[0].amount = Decimal::new(18_771, 2);
    let n = notice(&sealed(&r));
    assert!(
        n.text.contains("\nAusgeglichen\nSie müssen nichts zahlen."),
        "{}",
        n.text
    );
}

#[test]
fn a_household_billed_by_post_gets_a_pdf_with_an_en16931_invoice() {
    // No electronic address: XRechnung would refuse (PEPPOL-EN16931-R010); the core
    // profile carries the same invoice.
    let mut r = household();
    r.buyer.electronic_address = None;
    let bytes = pdf(&sealed(&r), None).unwrap();
    assert!(contains(
        &bytes,
        "<fx:ConformanceLevel>EN 16931</fx:ConformanceLevel>"
    ));
    let embedded = zugferd::extract(&bytes, &Limits::default()).unwrap();
    assert_eq!(embedded.filename, "factur-x.xml");
    assert!(embedded.divergence.is_empty(), "{:?}", embedded.divergence);
    let read = en16931_formats::read(&bytes).unwrap().invoice;
    assert_eq!(read.totals.due.to_string(), "27.71");
}
