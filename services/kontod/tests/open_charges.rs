//! No charge is left behind: a bill takes what earlier bills missed, names what waits, and
//! takes that too when asked.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// A base fee of 10,00 € net for `start` to `end`, the last day included.
fn charge(id: &str, start: &str, end: &str) -> Value {
    let mut c = january_charges()
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["quantity"].is_null() && c["corrects"].is_null())
        .unwrap()
        .clone();
    c["client_reference"] = json!(id);
    c["service_period"]["from"] = json!(start);
    c["service_period"]["to"] = json!(end);
    c["net_amount"] = json!({ "currency": "EUR", "value": "10.00", "scale": 2 });
    c
}

fn bill(start: &str, end: &str, extra: &Value) -> Value {
    with(
        &json!({ "period": { "start": start, "end": end }, "issue_date": end, "due_date": end, "series": "R-2027" }),
        extra,
    )
}

async fn at(app: &Router, step: &str, body: &Value) -> (StatusCode, Value) {
    let path = format!("/v1/accounts/{ACCOUNT}/bills/{step}");
    let (status, answer, _) = call(app, "POST", &path, Some(TOKEN_A), Some(body)).await;
    (status, answer)
}

fn taken(answer: &Value) -> Vec<&str> {
    answer["bill"]["request"]["charges"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"))
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect()
}

fn later(answer: &Value) -> Vec<&str> {
    answer["later"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["charge"].as_str().unwrap())
        .collect()
}

/// How many charges wait; the lines to read are the same ones, the earliest end first.
async fn waiting(app: &Router) -> usize {
    let path = format!("/v1/accounts/{ACCOUNT}/charges");
    let inbox = ok(app, "GET", &path, None).await;
    let lines = inbox["lines"].as_array().unwrap();
    assert!(lines.is_sorted_by_key(|l| l["end"].as_str().unwrap()));
    let net = rust_decimal::Decimal::from(10 * lines.len());
    assert_eq!(inbox["net_de"], konto_core::format_eur(net), "{inbox}");
    let charges = inbox["charges"].as_array().unwrap().len();
    assert_eq!(lines.len(), charges);
    charges
}

#[tokio::test]
async fn late_charges_are_taken_and_later_ones_are_named_and_taken_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    let charges = json!([
        charge("late", "2026-12-01", "2026-12-31"),
        charge("now", "2027-01-01", "2027-01-31"),
        charge("across", "2027-01-15", "2027-02-14"),
        charge("next", "2027-02-01", "2027-02-28"),
    ]);
    deliver_rated(&app, ACCOUNT, &charges).await;
    deliver_sections(&app, &sections()).await;

    // December, whose charge arrived after January began, is not lost.
    let january = bill("2027-01-01", "2027-02-01", &json!({}));
    let (status, plain) = at(&app, "review", &january).await;
    assert_eq!(status, StatusCode::OK, "{plain}");
    assert_eq!(taken(&plain), ["mako:late", "mako:now"]);
    assert_eq!(later(&plain), ["mako:across", "mako:next"]);
    assert_eq!(plain["later"][0]["end"], "2027-02-15");
    assert_eq!(plain["later"][0]["net_de"], "10,00 €");

    // Taken along on request, up to the day named.
    let all = with(&january, &json!({ "charges_end": "2027-03-01" }));
    let (_, preview) = at(&app, "preview", &all).await;
    assert_eq!(
        taken(&preview),
        ["mako:across", "mako:late", "mako:next", "mako:now"]
    );
    assert_eq!(later(&preview), Vec::<&str>::new());
    let (_, some) = at(
        &app,
        "preview",
        &with(&january, &json!({ "charges_end": "2027-02-15" })),
    )
    .await;
    assert_eq!((taken(&some).len(), later(&some)), (3, vec!["mako:next"]));
    let (status, _) = at(
        &app,
        "preview",
        &with(&january, &json!({ "charges_end": "2027-01-31" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A review binds how far the bill reaches: confirming another reach is refused.
    let confirm = |body: &Value, reviewed: &Value| {
        with(
            body,
            &json!({ "number": reviewed["number"], "review": reviewed["review"] }),
        )
    };
    let (status, problem) = at(&app, "confirm", &confirm(&all, &plain)).await;
    assert_eq!(
        (status, problem["type"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("urn:konto:refusal:stale_evidence")
        ),
        "{problem}"
    );
    assert_eq!(waiting(&app).await, 4);
    let (_, reviewed) = at(&app, "review", &all).await;
    let (status, sealed) = at(&app, "confirm", &confirm(&all, &reviewed)).await;
    assert_eq!(status, StatusCode::OK, "{sealed}");
    assert_eq!(waiting(&app).await, 0);

    // The customer reads which lines are not January's.
    let read = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(read["labels"]["mako:late"]["tag"], "Nachberechnet");
    assert_eq!(read["labels"]["mako:next"]["tag"], "Im Voraus");
    assert_eq!(read["labels"]["mako:now"], Value::Null);
    let (status, _, _) = call(
        &app,
        "GET",
        "/v1/bills/R-2027-000001/pdf",
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn an_empty_bill_says_what_waits_and_how_to_take_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    let charges = json!([
        charge("next", "2027-02-01", "2027-02-28"),
        charge("then", "2027-03-01", "2027-03-31"),
    ]);
    deliver_rated(&app, ACCOUNT, &charges).await;
    deliver_sections(&app, &sections()).await;
    let january = bill("2027-01-01", "2027-02-01", &json!({}));
    let says = |text: &Value| {
        let text = text.as_str().unwrap();
        assert!(
            text.contains("2 Positionen enden später")
                && text.contains("am 28.02.2027")
                && text.contains("charges_end 2027-03-01"),
            "{text}"
        );
    };
    // Looking is no error: there is no bill yet, and why.
    let (status, preview) = at(&app, "preview", &january).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["bill"], Value::Null);
    assert_eq!(later(&preview), ["mako:next", "mako:then"]);
    says(&preview["message"]);
    // Asking for one is.
    let (status, problem) = at(&app, "review", &january).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem["type"], "urn:konto:refusal:nothing_to_bill");
    assert_eq!(problem["subject"], "mako:next");
    says(&problem["detail"]);
}

#[tokio::test]
async fn a_bill_over_nothing_is_sealed() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    let mut nothing = charge("nothing", "2027-01-01", "2027-01-31");
    nothing["net_amount"]["value"] = json!("0.00");
    deliver_rated(&app, ACCOUNT, &json!([nothing])).await;
    deliver_sections(&app, &sections()).await;

    let january = bill("2027-01-01", "2027-02-01", &json!({}));
    let (_, review) = at(&app, "review", &january).await;
    let seal = json!({ "number": review["number"], "review": review["review"] });
    let (status, sealed) = at(&app, "confirm", &with(&january, &seal)).await;
    assert_eq!(status, StatusCode::OK, "{sealed}");
    assert_eq!(waiting(&app).await, 0);
}
