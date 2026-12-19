//! Erasure with konto as the emitter: the account's personal data goes, the bills and books
//! stay for their retention periods, every engine contract is named, and the engines'
//! confirmations are collected.

mod common;
mod passkey;

use axum::http::StatusCode;
use common::{
    A, ACCOUNT, ORIGIN, TOKEN_A, TOKEN_ADAPTER, TOKEN_P, TOKEN_PORTAL, TOKEN_SUBSCRIBER,
    TOKEN_TELCO, as_, call, holder, ok, seal_january, service_with, sqlite,
};
use passkey::{Device, invite, kind, read, register};
use serde_json::{Value, json};

fn confirmation(erasure: &str) -> Value {
    json!({
        "profile": "erasure@1",
        "subject": { "kind": "contract", "id": "mako:vertrag/V-77", "scheme": "mako" },
        "erasure": erasure,
        "consumer": "mako",
        "done_at": "2027-03-01T10:00:00Z",
        "outcome": "anonymised"
    })
}

#[tokio::test]
async fn an_erased_account_keeps_its_bills_names_every_contract_and_collects_confirmations() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = service_with(
        &sqlite(&dir),
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
            ("KONTO_PUBLIC_URL", "https://konto.example/"),
        ],
    )
    .await;
    holder(&app).await;
    seal_january(&app).await;
    let mut phone = Device::new();
    let (cookie, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let found = async |q: &str| {
        let path = format!("/v1/search?q={q}");
        let (status, body, _) = call(&app, "GET", &path, Some(TOKEN_A), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["results"].as_array().unwrap().len()
    };
    assert_eq!(found("mustermann").await, 1);

    let path = format!("/v1/accounts/{ACCOUNT}/erasure");
    let body = json!({ "basis": "request", "client_reference": "dsar-2027-03-0001" });
    let (status, erased, _) = call(&app, "POST", &path, Some(TOKEN_A), Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{erased}");
    let id = erased["id"].as_str().unwrap();
    let doc = &erased["document"];
    assert_eq!(
        doc["subject"],
        json!({ "kind": "account", "id": ACCOUNT, "scheme": "konto" })
    );
    let contracts: Vec<&str> = doc["also_known_as"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert!(contracts.contains(&"mako:vertrag/V-77"), "{doc}");
    assert_eq!(
        doc["retained"][0]["until"], "2035-12-31",
        "the January 2027 bill for eight years"
    );
    assert_eq!(doc["retained"][1]["category"], "bookings");
    assert_eq!(
        doc["confirm_to"],
        format!("https://konto.example/v1/erasures/{id}/confirmations")
    );
    assert_eq!(doc["client_reference"], "dsar-2027-03-0001");

    // The customer's sign-in and the account's personal records are gone …
    let (status, body) = read(&app, &cookie, "/v1/me").await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::UNAUTHORIZED, "urn:konto:refusal:not_signed_in")
    );
    let (_, settings, _) = call(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(
        settings["type"], "urn:konto:refusal:holder_missing",
        "{settings}"
    );
    assert_eq!(found("mustermann").await, 0, "the Desk forgets the name");
    // … the bill and the books stay.
    ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
}

#[tokio::test]
async fn the_engines_confirmations_are_collected() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = service_with(&sqlite(&dir), &[]).await;
    holder(&app).await;
    let site = json!({
        "account": ACCOUNT, "engine": "mako", "contract": "mako:vertrag/V-77",
        "component": "V-77/1", "product": "p-77",
    });
    call(&app, "POST", "/v1/sites", Some(TOKEN_ADAPTER), Some(&site)).await;
    let (status, erased, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/erasure"),
        Some(TOKEN_A),
        Some(&json!({ "basis": "request" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{erased}");
    let id = erased["id"].as_str().unwrap();
    // The operator and the engine that held a site learn of it; telco never did.
    for (token, told) in [
        (TOKEN_SUBSCRIBER, true),
        (TOKEN_P, true),
        (TOKEN_TELCO, false),
    ] {
        let feed = as_(&app, token, "GET", "/v1/feed", None).await;
        let event = feed["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["type"] == "de.konto.account.erased");
        assert_eq!(event.is_some(), told, "{token}");
        if let Some(e) = event {
            assert_eq!(e["subject"], id);
            assert_eq!(e["dataschema"], "urn:open-utility-stack:erasure:1");
            assert!(
                e.get("partitionkey").is_none(),
                "an erasure outlives its account's order"
            );
            assert_eq!(e["data"], erased["document"]);
        }
    }
    let confirmations = format!("/v1/erasures/{id}/confirmations");
    let (status, _, _) = call(
        &app,
        "POST",
        &confirmations,
        Some(TOKEN_P),
        Some(&confirmation(id)),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, wrong, _) = call(
        &app,
        "POST",
        &confirmations,
        Some(TOKEN_P),
        Some(&confirmation("other")),
    )
    .await;
    assert_eq!(
        (status, wrong["type"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("urn:konto:refusal:invalid_text")
        )
    );
    let record = as_(&app, TOKEN_A, "GET", &format!("/v1/erasures/{id}"), None).await;
    assert_eq!(record["confirmations"][0]["outcome"], "anonymised");
    let (status, _, _) = call(
        &app,
        "GET",
        &format!("/v1/erasures/{id}"),
        Some(TOKEN_PORTAL),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_unknown_account_or_basis_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = service_with(&sqlite(&dir), &[]).await;
    let (status, _, _) = call(
        &app,
        "POST",
        "/v1/accounts/VK-404/erasure",
        Some(TOKEN_A),
        Some(&json!({ "basis": "request" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    holder(&app).await;
    let (status, body, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/erasure"),
        Some(TOKEN_A),
        Some(&json!({ "basis": "whim" })),
    )
    .await;
    assert_eq!(
        (status, body["type"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("urn:konto:refusal:invalid_text")
        )
    );
    let (status, _, _) = call(
        &app,
        "POST",
        "/v1/erasures/nothing/confirmations",
        Some(TOKEN_P),
        Some(&confirmation("nothing")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
