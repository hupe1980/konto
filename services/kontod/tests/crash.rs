//! A crash after the effect ends in a known state. kontod commits a confirmation, then dies
//! before the `Idempotency-Key` stores its answer, or the client sent no key at all. The
//! retry is answered from what konto already holds, with `Idempotent-Replayed: true`, and
//! nothing is booked twice: not the bill, the debit run, its file or its debits, the payment,
//! or the ledger's report on an Übergabe.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// A POST under `key`, as the retrying clerk sends it.
async fn post(app: &Router, path: &str, key: &str, body: &Value) -> (StatusCode, Value, HeaderMap) {
    post_as(app, TOKEN_A, path, key, Some(body)).await
}

/// A POST under `key` with `token`, as a retrying system sends it.
async fn post_as(
    app: &Router,
    token: &str,
    path: &str,
    key: &str,
    body: Option<&Value>,
) -> (StatusCode, Value, HeaderMap) {
    let req = Request::post(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("idempotency-key", key)
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        parts.headers,
    )
}

async fn a_payment_and_a_ledger_outcome_after_a_crash_on(url: &str) {
    let ledger = ledgers(&ledger_mapping());
    let start = async || service_with(url, &[("KONTO_LEDGER", &ledger)]).await.0;
    let app = start().await;
    money_path(&app).await;

    // A payment, recorded; kontod dies before the key remembers the answer.
    let payment = json!({
        "id": "abschlag-2027-02-02", "account": ACCOUNT, "creditor": A,
        "date": "2027-02-02", "description": "Abschlag Februar Strom", "amount": "80.00"
    });
    let (status, paid, _) = post(&app, "/v1/payments", "abschlag-2027-02-02", &payment).await;
    assert_eq!(status, StatusCode::OK, "{paid}");
    let before = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    crash(url).await;
    let app = start().await;
    let (status, again, headers) =
        post(&app, "/v1/payments", "abschlag-2027-02-02", &payment).await;
    assert_eq!(
        (status, &again["entry"], &again["replayed"]),
        (StatusCode::OK, &paid["entry"], &json!(true))
    );
    assert_eq!(headers["idempotent-replayed"], "true");
    assert_eq!(
        ok(
            &app,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/statement"),
            None
        )
        .await,
        before,
        "booked once"
    );

    // The Übergabe posted by the bookkeeping; kontod dies again.
    let (status, cut, _) = post_as(
        &app,
        TOKEN_ACCOUNTING,
        "/v1/ledger/handovers",
        "cut-1",
        None,
    )
    .await;
    assert!(status.is_success(), "{cut}");
    let path = format!("/v1/ledger/handovers/{}/outcome", cut["number"]);
    let posted = json!({ "outcome": "posted", "reference": "FI-4711" });
    let (status, first, _) = post_as(&app, TOKEN_ACCOUNTING, &path, "post-1", Some(&posted)).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    crash(url).await;
    let app = start().await;
    let (status, again, headers) =
        post_as(&app, TOKEN_ACCOUNTING, &path, "post-1", Some(&posted)).await;
    assert_eq!((status, &again), (StatusCode::OK, &first));
    assert_eq!(headers["idempotent-replayed"], "true");
}

#[tokio::test]
async fn a_payment_and_a_ledger_outcome_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    a_payment_and_a_ledger_outcome_after_a_crash_on(&sqlite(&dir)).await;
}

/// The process dies after the commit: the key's claim and answer are gone with it.
async fn crash(url: &str) {
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(url).await.unwrap();
    sqlx::query("DELETE FROM idempotency")
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
}

async fn a_crash_after_the_effect_is_known_on(url: &str) {
    let (app, _) = service(url).await;

    // December's bill, sealed; kontod dies before the key remembers the answer.
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &december_charges()).await;
    deliver_sections(&app, &sections()).await;
    let period = december();
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&period, &json!({ "series": "R-2026" }))),
    )
    .await;
    let seal = with(
        &period,
        &json!({ "series": "R-2026", "number": review["number"], "review": review["review"] }),
    );
    let path = format!("/v1/accounts/{ACCOUNT}/bills/confirm");
    let (status, bill, headers) = post(&app, &path, "seal-december", &seal).await;
    assert_eq!(status, StatusCode::OK, "{bill}");
    assert!(headers.get("idempotent-replayed").is_none());
    crash(url).await;
    let (app, _) = service(url).await;

    // The retry gets that bill; the series moved once.
    let (status, again, headers) = post(&app, &path, "seal-december", &seal).await;
    assert_eq!((status, &again), (StatusCode::OK, &bill));
    assert_eq!(headers["idempotent-replayed"], "true");
    for (number, found) in [
        ("R-2026-000001", StatusCode::OK),
        ("R-2026-000002", StatusCode::NOT_FOUND),
    ] {
        let (status, _, _) = call(
            &app,
            "GET",
            &format!("/v1/bills/{number}"),
            Some(TOKEN_A),
            None,
        )
        .await;
        assert_eq!(status, found, "{number}");
    }

    // A debit run collecting it, confirmed; kontod dies again.
    let run = json!({ "collection": "2027-03-03" });
    let review = ok(&app, "POST", "/v1/debits/review", Some(&run)).await;
    let confirm = with(&run, &json!({ "review": review["review"] }));
    let (status, first, _) = post(&app, "/v1/debits", "run-0303", &confirm).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let id = first["id"].as_str().unwrap().to_owned();
    let stored = ok(&app, "GET", &format!("/v1/debit-runs/{id}"), None).await;
    crash(url).await;
    let (app, _) = service(url).await;

    // The retry under the same key, and one under a new key, answer that run.
    let (status, again, headers) = post(&app, "/v1/debits", "run-0303", &confirm).await;
    assert_eq!((status, &again), (StatusCode::OK, &first));
    assert_eq!(headers["idempotent-replayed"], "true");
    let (status, retried, _) = post(&app, "/v1/debits", "run-0303-retry", &confirm).await;
    assert_eq!((status, &retried), (StatusCode::OK, &first));
    let debits = ok(&app, "GET", &format!("/v1/debits?account={ACCOUNT}"), None).await;
    assert_eq!(debits["debits"].as_array().unwrap().len(), 1, "{debits}");
    assert_eq!(
        ok(&app, "GET", &format!("/v1/debit-runs/{id}"), None).await,
        stored
    );
}

#[tokio::test]
async fn a_crash_after_the_effect_is_known() {
    let dir = tempfile::tempdir().unwrap();
    a_crash_after_the_effect_is_known_on(&sqlite(&dir)).await;
}

/// The scenarios on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn a_crash_after_the_effect_is_known_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    sqlx::any::install_default_drivers();
    let fresh = async || {
        let raw = sqlx::AnyPool::connect(&url).await.unwrap();
        for table in kontod::store::TABLES {
            // `table` comes from the constant list of konto's own tables, never from input.
            sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
                .execute(&raw)
                .await
                .unwrap();
        }
        raw.close().await;
    };
    fresh().await;
    a_crash_after_the_effect_is_known_on(&url).await;
    fresh().await;
    a_payment_and_a_ledger_outcome_after_a_crash_on(&url).await;
}
