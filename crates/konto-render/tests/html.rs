//! The HTML bill: reading order, German formatting, escaping, structure.

use konto_bill::{BillRequest, InvoiceNumber, preview, seal, variance};
use konto_render::html;

fn household() -> BillRequest {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    serde_json::from_value(fixture["request"].clone()).unwrap()
}

fn position(page: &str, needle: &str) -> usize {
    page.find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?}"))
}

#[test]
fn amount_and_due_date_come_first_then_the_sections_in_order() {
    let bill = seal(
        &household(),
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let page = html(&bill, None);
    let due = position(&page, "Zu zahlen: <strong>27,71\u{a0}€</strong>");
    assert!(page.contains("fällig am 17.02.2027"));
    assert!(
        page.contains("SEPA-Lastschrift von Ihrem Konto mit der IBAN-Endung 2051"),
        "the full IBAN is not printed"
    );
    assert!(!page.contains("DE02120300000000202051"));
    let (strom, glasfaser, wasser) = (
        position(&page, ">Strom</h2>"),
        position(&page, ">Glasfaser</h2>"),
        position(&page, ">Trinkwasser</h2>"),
    );
    assert!(due < strom && strom < glasfaser && glasfaser < wasser);
    assert!(
        page.contains("312,4 kWh") && page.contains("0,312\u{a0}€/kWh") && page.contains("6,2 m³")
    );
    assert!(page.contains(r#"<span class="tag">Korrektur</span>"#));
    assert!(
        page.contains("Umsatzsteuer 19 % auf 145,76\u{a0}€")
            && page.contains("Umsatzsteuer 7 % auf 13,33\u{a0}€")
    );
    assert!(page.contains("Bereits gezahlt (Abschläge)") && page.contains("−160,00\u{a0}€"));
    assert!(
        page.contains(&bill.digest.to_string()),
        "the digest to recompute"
    );
    assert!(page.contains("Steuernummer 123/456/78901") && page.contains("USt-IdNr. DE123456789"));
}

#[test]
fn structure_for_assistive_technology_and_no_script() {
    let bill = seal(
        &household(),
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let page = html(&bill, None);
    assert!(page.starts_with(r#"<!doctype html><html lang="de">"#));
    assert_eq!(page.matches("<h1>").count(), 1);
    assert_eq!(page.matches("<main>").count(), 1);
    assert_eq!(
        page.matches("<th scope=").count(),
        page.matches("<th ").count() + page.matches("<th>").count(),
        "every header cell has a scope"
    );
    assert!(!page.to_lowercase().contains("<script"));
    assert!(page.contains("@media print"));
    assert!(page.contains("<caption"), "tables are captioned");
}

#[test]
fn producer_texts_are_text() {
    let mut r = household();
    r.charges[0].description = r#"<script>alert(1)</script>" onmouseover="x"#.into();
    r.sections[0].title = "<img src=x onerror=alert(1)>".into();
    r.sections[0].blocks[0].text = "</p><iframe>".into();
    r.buyer.name = "Erika <b>Mustermann</b> & Co.".into();
    let bill = seal(
        &r,
        InvoiceNumber {
            series: "R".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let page = html(&bill, None);
    for raw in ["<script", "<img", "<iframe", "<b>", "\" onmouseover"] {
        assert!(!page.contains(raw), "{raw} must be escaped");
    }
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(page.contains("Erika &lt;b&gt;Mustermann&lt;/b&gt; &amp; Co."));
}

#[test]
fn what_changed_guthaben_and_preview() {
    let older = seal(
        &household(),
        InvoiceNumber {
            series: "R".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let mut r = household();
    r.payments
        .iter_mut()
        .for_each(|p| p.amount = "200.00".parse().unwrap());
    let newer = preview(&r).unwrap();
    let change = variance(&older, &newer).unwrap();
    let page = html(&newer, Some(&change));
    assert!(
        page.contains("<h1>Rechnungsvorschau</h1>"),
        "a preview has no number to show"
    );
    assert!(page.contains("Was hat sich geändert?"));
    assert!(
        page.contains("Ihr Guthaben: <strong>212,29\u{a0}€</strong>"),
        "400,00 € paid on 187,71 €"
    );
    assert!(page.contains("Sie müssen nichts zahlen."));
}
