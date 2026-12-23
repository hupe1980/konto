//! The bank outbox: a run confirmed while a bank channel is configured waits for it, is
//! claimed once, and is sent, refused or uncertain; only a clerk sends it again. A run from
//! before the bank channel waits for a clerk.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use base64::Engine as _;
use common::*;
use http_body_util::BodyExt;
use kontod::store::TABLES;
use serde_json::{Value, json};
use sha2::Digest as _;
use tower::ServiceExt;

fn kind(problem: &Value) -> &str {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
}

async fn raw(app: &Router, token: &str, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

/// The household's December bill, collected on 03.03.2027; the run's id.
async fn collected(app: &Router) -> String {
    seal_december(app).await;
    let body = json!({ "collection": "2027-03-03" });
    let review = ok(app, "POST", "/v1/debits/review", Some(&body)).await;
    let run = ok(
        app,
        "POST",
        "/v1/debits",
        Some(&with(&body, &json!({ "review": review["review"] }))),
    )
    .await;
    run["id"].as_str().unwrap().to_owned()
}

async fn refused(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (StatusCode, String) {
    let (status, problem, _) = call(app, method, path, Some(token), body).await;
    (status, kind(&problem).to_owned())
}

#[expect(
    clippy::too_many_lines,
    reason = "one run from confirmation to the bank, through every state"
)]
async fn a_run_goes_to_the_bank_once_on(url: &str) {
    let tokens = tokens_with_bank();
    let (app, _, _) = service_with(url, &[("KONTO_TOKENS", &tokens)]).await;
    let run = collected(&app).await;
    let at = |step: &str| format!("/v1/bank/outbox/{run}/{step}");

    // Confirmed with a bank channel, the run waits in the outbox with its file's digest.
    let shown = ok(&app, "GET", &format!("/v1/debit-runs/{run}"), None).await;
    assert_eq!(shown["transmission"]["state"], "open", "{shown}");
    assert_eq!(
        shown["transmission"]["text_de"],
        "wartet auf die Übermittlung an die Bank"
    );
    let outbox = as_(&app, TOKEN_BANK, "GET", "/v1/bank/outbox", None).await;
    let open = &outbox["transmissions"][0];
    assert_eq!(
        (
            open["run"].as_str(),
            open["kind"].as_str(),
            open["due"].as_str(),
            open["count"].as_i64()
        ),
        (
            Some(run.as_str()),
            Some("pain.008"),
            Some("2027-03-03"),
            Some(1)
        ),
        "{outbox}"
    );
    let digest = open["digest"].as_str().unwrap().to_owned();

    // The file is the run's stored file, byte for byte, with its digest [RFC 9530].
    let (status, headers, file) = raw(&app, TOKEN_BANK, &format!("/v1/bank/outbox/{run}")).await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, clerks) = raw(&app, TOKEN_A, &format!("/v1/debit-runs/{run}/pain.008")).await;
    assert_eq!(file, clerks);
    assert_eq!(konto_core::Digest::of(&file).to_string(), digest);
    let sha = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(&file));
    assert_eq!(headers["repr-digest"], format!("sha-256=:{sha}:").as_str());

    // The bank channel reaches nothing else, and no other creditor's run.
    for (method, path) in [
        ("GET", format!("/v1/accounts/{ACCOUNT}/overview")),
        ("GET", format!("/v1/debit-runs/{run}")),
        ("POST", "/v1/debits/review".to_owned()),
        ("POST", "/v1/debits".to_owned()),
    ] {
        let (status, _) = refused(&app, TOKEN_BANK, method, &path, Some(&json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let (status, _, _) = raw(&app, TOKEN_BANK_B, &format!("/v1/bank/outbox/{run}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A claim names the digest of the file it fetched; another one leaves the run open.
    assert_eq!(
        refused(
            &app,
            TOKEN_BANK,
            "POST",
            &at("claim"),
            Some(&json!({ "digest": "00".repeat(32) }))
        )
        .await,
        (StatusCode::CONFLICT, "stale_evidence".into())
    );
    let claimed = as_(
        &app,
        TOKEN_BANK,
        "POST",
        &at("claim"),
        Some(&json!({ "digest": digest })),
    )
    .await;
    assert_eq!(claimed["state"], "sending");
    // Claimed once: a second claim, by anyone, is refused.
    assert_eq!(
        refused(
            &app,
            TOKEN_BANK,
            "POST",
            &at("claim"),
            Some(&json!({ "digest": digest }))
        )
        .await,
        (StatusCode::CONFLICT, "transmission_settled".into())
    );
    assert_eq!(
        as_(&app, TOKEN_BANK, "GET", "/v1/bank/outbox", None).await["transmissions"],
        json!([])
    );

    // The bank channel reports with the bank's order id, and never puts a run back.
    assert_eq!(
        refused(&app, TOKEN_BANK, "POST", &at("sent"), Some(&json!({}))).await,
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_id".into())
    );
    assert_eq!(
        refused(
            &app,
            TOKEN_BANK,
            "POST",
            &at("sent"),
            Some(&json!({ "order_id": "n0a1" }))
        )
        .await,
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_id".into())
    );
    // The bank was not reached: the run is open again, for the next pass.
    let unsent = json!({ "outcome": "unsent", "reason": "Die Bank antwortet nicht." });
    let back = as_(&app, TOKEN_BANK, "POST", &at("failed"), Some(&unsent)).await;
    assert_eq!(back["state"], "open", "{back}");
    as_(
        &app,
        TOKEN_BANK,
        "POST",
        &at("claim"),
        Some(&json!({ "digest": digest })),
    )
    .await;
    let failed = json!({ "outcome": "uncertain", "order_id": "N0A1", "reason": "Die Antwort der Bank blieb aus." });
    let uncertain = as_(&app, TOKEN_BANK, "POST", &at("failed"), Some(&failed)).await;
    assert_eq!(
        (uncertain["state"].as_str(), uncertain["order_id"].as_str()),
        (Some("uncertain"), Some("N0A1"))
    );
    assert!(
        uncertain["text_de"].as_str().unwrap().starts_with("Übermittlung am 01.03.2027 ungewiss, Auftrag N0A1: Die Antwort der Bank blieb aus; erst bei der Bank prüfen"),
        "{uncertain}"
    );
    let again = as_(&app, TOKEN_BANK, "POST", &at("failed"), Some(&failed)).await;
    assert_eq!(again["replayed"], true);
    assert_eq!(
        refused(&app, TOKEN_BANK, "POST", &at("requeue"), Some(&json!({}))).await,
        (StatusCode::FORBIDDEN, "role_forbidden".into())
    );
    // The bank channel never puts an uncertain run back by itself.
    let unsent = json!({ "outcome": "unsent", "reason": "Die Bank war nicht erreichbar." });
    assert_eq!(
        refused(&app, TOKEN_BANK, "POST", &at("failed"), Some(&unsent)).await,
        (StatusCode::CONFLICT, "transmission_settled".into())
    );

    // The Desk shows it with what to check; the clerk found it not at the bank.
    let work = ok(&app, "GET", "/v1/worklist", None).await;
    let item = work["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "transmission")
        .unwrap_or_else(|| panic!("{work}"));
    assert_eq!(
        (
            item["id"].as_str(),
            item["action"].as_str(),
            item["order_id"].as_str()
        ),
        (Some(run.as_str()), Some("resolve"), Some("N0A1"))
    );
    let requeued = ok(
        &app,
        "POST",
        &at("requeue"),
        Some(&json!({ "reason": "Bei der Bank geprüft: nicht erhalten" })),
    )
    .await;
    assert_eq!(requeued["state"], "open");

    // Sent: final, with who reported it and the bank's order id.
    as_(
        &app,
        TOKEN_BANK,
        "POST",
        &at("claim"),
        Some(&json!({ "digest": digest })),
    )
    .await;
    let sent = as_(
        &app,
        TOKEN_BANK,
        "POST",
        &at("sent"),
        Some(&json!({ "order_id": "N0B2" })),
    )
    .await;
    assert_eq!(
        (sent["state"].as_str(), sent["replayed"].as_bool()),
        (Some("sent"), Some(false))
    );
    let again = as_(
        &app,
        TOKEN_BANK,
        "POST",
        &at("sent"),
        Some(&json!({ "order_id": "N0B2" })),
    )
    .await;
    assert_eq!(again["replayed"], true);
    assert_eq!(
        refused(
            &app,
            TOKEN_BANK,
            "POST",
            &at("sent"),
            Some(&json!({ "order_id": "N0C3" }))
        )
        .await,
        (StatusCode::CONFLICT, "transmission_settled".into())
    );
    assert_eq!(
        refused(&app, TOKEN_A, "POST", &at("requeue"), Some(&json!({}))).await,
        (StatusCode::CONFLICT, "transmission_settled".into())
    );
    let shown = ok(&app, "GET", &format!("/v1/debit-runs/{run}"), None).await;
    let t = &shown["transmission"];
    assert_eq!(
        (
            t["state"].as_str(),
            t["by"].as_str(),
            t["order_id"].as_str(),
            t["text_de"].as_str()
        ),
        (
            Some("sent"),
            Some("bank:ebicsd"),
            Some("N0B2"),
            Some("am 01.03.2027 an die Bank übermittelt, Auftrag N0B2")
        ),
        "{shown}"
    );
    assert!(t["updated"].as_i64().is_some_and(|u| u > 0));
    let work = ok(&app, "GET", "/v1/worklist", None).await;
    assert!(
        !work["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "transmission"),
        "{work}"
    );
}

async fn a_run_from_before_the_bank_channel_waits_for_a_clerk_on(url: &str) {
    let (app, _, _) = service_with(url, &[]).await;
    let run = collected(&app).await;
    let shown = ok(&app, "GET", &format!("/v1/debit-runs/{run}"), None).await;
    assert_eq!(shown["transmission"], Value::Null, "{shown}");
    assert_eq!(
        ok(&app, "GET", "/v1/bank/outbox?state=all", None).await["transmissions"],
        json!([])
    );
    assert_eq!(
        refused(&app, TOKEN_A, "GET", "/v1/bank/outbox?state=lost", None)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // A clerk who took it to the bank by hand says so; the order id is optional then.
    let path = format!("/v1/bank/outbox/{run}/sent");
    let sent = ok(
        &app,
        "POST",
        &path,
        Some(&json!({ "reason": "Über das Online-Banking hochgeladen" })),
    )
    .await;
    assert_eq!(
        (
            sent["state"].as_str(),
            sent["by"].as_str(),
            sent["text_de"].as_str()
        ),
        (
            Some("sent"),
            Some("clerk:anna"),
            Some(
                "am 01.03.2027 als an die Bank übermittelt gemeldet: Über das Online-Banking hochgeladen"
            )
        ),
        "{sent}"
    );
}

async fn a_clerk_puts_an_earlier_run_in_the_outbox_on(url: &str) {
    let (app, _, _) = service_with(url, &[]).await;
    let run = collected(&app).await;
    let opened = ok(
        &app,
        "POST",
        &format!("/v1/bank/outbox/{run}/requeue"),
        Some(&json!({})),
    )
    .await;
    assert_eq!(
        (opened["state"].as_str(), opened["kind"].as_str()),
        (Some("open"), Some("pain.008"))
    );
    let listed = ok(&app, "GET", "/v1/bank/outbox", None).await;
    assert_eq!(listed["transmissions"][0]["run"], run.as_str(), "{listed}");
    let again = ok(
        &app,
        "POST",
        &format!("/v1/bank/outbox/{run}/requeue"),
        Some(&json!({})),
    )
    .await;
    assert_eq!(again["replayed"], true);
    let (status, _, _) = call(
        &app,
        "POST",
        "/v1/bank/outbox/DD-UNKNOWN/requeue",
        Some(TOKEN_A),
        Some(&json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

macro_rules! scenarios {
    ($($name:ident => $on:ident),+ $(,)?) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let dir = tempfile::tempdir().unwrap();
            $on(&sqlite(&dir)).await;
        }
    )+

    /// Every scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database; each
    /// starts from empty tables.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[expect(
        clippy::disallowed_methods,
        reason = "the database for this test comes from the environment"
    )]
    async fn the_outbox_on_postgres() {
        let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
            eprintln!("KONTO_TEST_POSTGRES not set: skipped");
            return;
        };
        $(
            empty(&url).await;
            $on(&url).await;
        )+
    }};
}

async fn empty(url: &str) {
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(url).await.unwrap();
    for table in TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;
}

scenarios! {
    a_run_goes_to_the_bank_once => a_run_goes_to_the_bank_once_on,
    a_run_from_before_the_bank_channel_waits_for_a_clerk => a_run_from_before_the_bank_channel_waits_for_a_clerk_on,
    a_clerk_puts_an_earlier_run_in_the_outbox => a_clerk_puts_an_earlier_run_in_the_outbox_on,
}
