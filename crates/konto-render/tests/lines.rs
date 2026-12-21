//! Every line of an e-invoice names its service without the PDF, a price corrected late reads
//! as reversal and new rating, and every bill names the e-invoice it is.

use konto_bill::{BillRequest, Charge, ChargeAmount, InvoiceNumber, PrecedingInvoice, seal};
use konto_core::{ChargeId, day};
use konto_render::{MAX_LINE_NOTE, Syntax, html, label, pdf_text, xrechnung};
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

fn id(text: &str) -> ChargeId {
    ChargeId::new(text).unwrap()
}

/// December's energy, billed on R-2026-000012 at 0,312 €/kWh, reversed and rated anew at
/// 0,318 €/kWh on January's bill.
fn repriced() -> BillRequest {
    let mut r = household();
    let template = r.charges[0].clone();
    r.charges.retain(|c| !c.is_correction());
    let december = |id_text: &str, quantity: &str, price: &str| Charge {
        id: id(id_text),
        period: konto_core::Period::new(
            day::parse("2026-12-01").unwrap(),
            day::parse("2027-01-01").unwrap(),
        )
        .unwrap(),
        description: "Arbeitspreis Dezember".into(),
        amount: ChargeAmount::Metered {
            quantity: quantity.parse().unwrap(),
            unit: "KWH".into(),
            unit_price: price.parse().unwrap(),
        },
        corrects: Some(id("strom-2026-12-arbeit")),
        ..template.clone()
    };
    let mut reversal = december("strom-2026-12-storno", "-312.4", "0.312");
    reversal.position = Some(1);
    reversal.reversal = true;
    r.charges.push(reversal);
    let mut neu = december("strom-2026-12-neu", "312.4", "0.318");
    neu.position = Some(2);
    r.charges.push(neu);
    r.preceding = vec![PrecedingInvoice {
        number: InvoiceNumber {
            series: "R-2026".into(),
            sequence: 12,
        },
        issue_date: day::parse("2026-12-31").unwrap(),
        charges: vec![id("strom-2026-12-arbeit")],
    }];
    r
}

#[test]
fn every_line_names_its_period_contract_product_and_section() {
    let bill = sealed(&household());
    let order: Vec<_> = bill
        .computed
        .sections
        .iter()
        .flat_map(|s| &s.lines)
        .map(|l| {
            bill.request
                .charges
                .iter()
                .find(|c| c.id == l.charge)
                .unwrap()
        })
        .collect();
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        assert_eq!(back.lines.len(), order.len());
        for (line, charge) in back.lines.iter().zip(&order) {
            let title = &bill
                .request
                .sections
                .iter()
                .find(|s| s.key == charge.section)
                .unwrap()
                .title;
            assert_eq!(
                line.object_identifier
                    .as_ref()
                    .map(en16931::Identifier::content),
                Some(charge.contract.as_str()),
                "{syntax:?} BT-128"
            );
            assert_eq!(
                line.item.seller_identifier.as_deref(),
                Some(charge.product.as_str()),
                "{syntax:?} BT-155"
            );
            let note = line.note.as_deref().unwrap();
            assert!(note.starts_with(title.as_str()), "{syntax:?} BT-127 {note}");
            if bill.request.period.contains(&charge.period) {
                let period = line.period.as_ref().unwrap();
                assert_eq!(
                    period.start.map(|d| d.to_string()),
                    Some(day::format(charge.period.start())),
                    "{syntax:?} BG-26"
                );
            } else {
                // An earlier month's correction: outside the invoice period, so in the note.
                assert!(line.period.is_none(), "{syntax:?} PEPPOL-EN16931-R110");
                assert_eq!(
                    note,
                    "Strom: Korrektur; Leistungszeitraum 01.12.2026 bis 31.12.2026"
                );
            }
        }
    }
}

#[test]
fn a_late_price_reads_as_reversal_and_new_rating() {
    let r = repriced();
    let bill = sealed(&r);
    let storno = r.charges.iter().find(|c| c.reversal).unwrap();
    let neu = r
        .charges
        .iter()
        .find(|c| c.id.as_str() == "strom-2026-12-neu")
        .unwrap();
    let storno_label = label(&r, storno).unwrap();
    assert_eq!(storno_label.tag, "Storno");
    assert_eq!(
        storno_label.note.as_deref(),
        Some("hebt die bisherige Berechnung auf; zu Rechnung R-2026-000012 vom 31.12.2026")
    );
    let neu_label = label(&r, neu).unwrap();
    assert_eq!(neu_label.tag, "Neu berechnet");
    assert_eq!(
        neu_label.note.as_deref(),
        Some(
            "0,318\u{a0}€/kWh statt bisher 0,312\u{a0}€/kWh; zu Rechnung R-2026-000012 vom 31.12.2026"
        )
    );

    // The pair nets the new line's billed net minus the old one's, exactly.
    let net = |charge: &str| {
        bill.computed
            .sections
            .iter()
            .flat_map(|s| &s.lines)
            .find(|l| l.charge.as_str() == charge)
            .unwrap()
            .net
    };
    assert_eq!(net("strom-2026-12-storno"), Decimal::new(-9747, 2));
    assert_eq!(net("strom-2026-12-neu"), Decimal::new(9934, 2));
    assert_eq!(
        net("strom-2026-12-storno") + net("strom-2026-12-neu"),
        Decimal::new(187, 2)
    );

    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        let notes: Vec<_> = back
            .lines
            .iter()
            .filter_map(|l| l.note.as_deref())
            .filter(|n| n.contains("zu Rechnung"))
            .collect();
        assert_eq!(
            notes,
            [
                "Strom: Storno zu Rechnung R-2026-000012 vom 31.12.2026; Leistungszeitraum 01.12.2026 bis 31.12.2026",
                "Strom: Neu berechnet zu Rechnung R-2026-000012 vom 31.12.2026; Leistungszeitraum 01.12.2026 bis 31.12.2026",
            ],
            "{syntax:?}"
        );
    }
    let page = html(&bill, None);
    assert!(page.contains(r#"<span class="tag">Storno</span>"#));
    assert!(page.contains("0,318\u{a0}€/kWh statt bisher 0,312\u{a0}€/kWh"));
    let text = pdf_text(&bill).unwrap();
    assert!(text.contains("Neu berechnet"), "{text}");
}

#[test]
fn a_hostile_heading_is_escaped_cut_and_valid() {
    let mut r = household();
    r.sections[0].title = format!("<b>&\"'{}", "x".repeat(2_000));
    let bill = sealed(&r);
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let xml = xrechnung(&bill, syntax).unwrap();
        assert!(!xml.contains("<b>"), "{syntax:?}");
        let back = read_back(&xml);
        for line in &back.lines {
            let note = line.note.as_deref().unwrap();
            assert!(note.chars().count() <= MAX_LINE_NOTE, "{syntax:?}");
        }
        assert!(
            back.lines
                .iter()
                .any(|l| l.note.as_deref().unwrap().starts_with("<b>&\"'xxx")),
            "{syntax:?}"
        );
    }
}

#[test]
fn line_fields_carry_no_personal_data() {
    let r = household();
    let bill = sealed(&r);
    let b = &r.buyer;
    let personal: Vec<&str> = [
        Some(b.name.as_str()),
        b.address.lines.first().map(String::as_str),
        b.iban.as_deref(),
        b.electronic_address.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        for line in &back.lines {
            let fields = [
                line.note.clone().unwrap_or_default(),
                line.object_identifier
                    .as_ref()
                    .map(|i| i.content().to_owned())
                    .unwrap_or_default(),
                line.item.seller_identifier.clone().unwrap_or_default(),
            ];
            for field in &fields {
                for p in &personal {
                    assert!(!field.contains(p), "{syntax:?}: {field} holds {p}");
                }
            }
        }
    }
}

#[test]
fn every_bill_names_its_einvoice() {
    let bill = sealed(&household());
    let xrechnung_sentence = "E-Rechnung nach XRechnung 3.0 (EN 16931), als XML in CII und UBL; in der PDF eingebettet (ZUGFeRD).";
    assert!(html(&bill, None).contains(xrechnung_sentence));
    assert!(
        pdf_text(&bill)
            .unwrap()
            .contains("E-Rechnung nach XRechnung 3.0")
    );

    let mut by_post = household();
    by_post.buyer.electronic_address = None;
    let bill = sealed(&by_post);
    assert!(html(&bill, None).contains(
        "E-Rechnung nach EN 16931, als XML in CII und UBL; in der PDF eingebettet (ZUGFeRD)."
    ));
    let profile = konto_render::einvoice_profile(&bill);
    assert_eq!(profile.profile, "EN 16931");
    assert_eq!(profile.specification, "urn:cen.eu:en16931:2017");
}

#[test]
fn a_line_billed_late_or_in_advance_says_so() {
    let mut r = household();
    r.charges.retain(|c| !c.is_correction());
    let line = |name: &str, start: &str, end: &str| Charge {
        id: id(name),
        period: konto_core::Period::new(day::parse(start).unwrap(), day::parse(end).unwrap())
            .unwrap(),
        ..r.charges[0].clone()
    };
    let (late, next) = (
        line("late", "2026-12-01", "2027-01-01"),
        line("next", "2027-02-01", "2027-03-01"),
    );
    r.charges.extend([late.clone(), next.clone()]);
    r.charges_end = Some(next.period.end());
    assert_eq!(label(&r, &r.charges[0]), None);
    assert_eq!(label(&r, &late).unwrap().tag, "Nachberechnet");
    assert_eq!(label(&r, &next).unwrap().tag, "Im Voraus");
    let bill = sealed(&r);
    let page = html(&bill, None);
    assert!(page.contains("Nachberechnet") && page.contains("Im Voraus"));
    for syntax in [Syntax::Cii, Syntax::Ubl] {
        let back = read_back(&xrechnung(&bill, syntax).unwrap());
        let notes: Vec<&str> = back
            .lines
            .iter()
            .filter(|l| l.period.is_none())
            .map(|l| l.note.as_deref().unwrap())
            .collect();
        assert_eq!(
            notes,
            [
                "Strom: Nachberechnet; Leistungszeitraum 01.12.2026 bis 31.12.2026",
                "Strom: Im Voraus; Leistungszeitraum 01.02.2027 bis 28.02.2027"
            ]
        );
    }
}
