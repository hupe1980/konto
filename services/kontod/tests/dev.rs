//! The development clock: it exists only where configured, moves the business day and nothing
//! another machine judges; and the Kundenportal served by kontod itself.

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use kontod::state::{Clock, SimulatedClock, SystemClock};
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};
use tower::ServiceExt;

const CLOCK: &str = "/api/v1/dev/clock";
const ADVANCE: &str = "/api/v1/dev/clock/advance";

async fn ask(
    app: &Router,
    method: &str,
    path: &str,
    site: Option<&str>,
    body: &Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(site) = site {
        request = request.header("Sec-Fetch-Site", site);
    }
    let answer = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = answer.status();
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

fn at(answer: &Value) -> OffsetDateTime {
    OffsetDateTime::parse(answer["now"].as_str().unwrap(), &Rfc3339).unwrap()
}

const DEVELOPMENT: (&str, &str) = ("KONTO_ENVIRONMENT", "development");

async fn simulated(at: &str) -> (Router, Arc<SimulatedClock>) {
    let start = OffsetDateTime::parse(at, &Rfc3339).unwrap();
    let clock = Arc::new(SimulatedClock::new(start));
    let setting = format!("simulated:{at}");
    let (app, _) = service_on(
        "sqlite::memory:",
        &[DEVELOPMENT, ("KONTO_CLOCK", &setting)],
        clock.clone(),
    )
    .await;
    (app, clock)
}

#[tokio::test]
async fn the_clock_is_read_set_and_advanced() {
    let (app, clock) = simulated("2026-11-05T08:00:00Z").await;
    let near = |a: OffsetDateTime, text: &str| {
        (a - OffsetDateTime::parse(text, &Rfc3339).unwrap()).abs() < Duration::minutes(1)
    };
    let (status, now) = ask(&app, "GET", CLOCK, None, &json!(null)).await;
    assert_eq!(
        (status, now["simulated"].clone()),
        (StatusCode::OK, json!(true))
    );
    assert!(near(at(&now), "2026-11-05T08:00:00Z"), "{now}");
    let step = json!({ "days": 29, "hours": 1 });
    let (_, now) = ask(&app, "POST", ADVANCE, Some("same-origin"), &step).await;
    assert!(near(at(&now), "2026-12-04T09:00:00Z"), "{now}");
    let set = json!({ "now": "2027-01-05T09:00:00+01:00" });
    let (_, now) = ask(&app, "PUT", CLOCK, None, &set).await;
    assert!(near(at(&now), "2027-01-05T08:00:00Z"), "{now}");
    assert!(near(clock.now(), "2027-01-05T08:00:00Z"));
    for (method, path, body) in [
        ("PUT", CLOCK, json!({ "now": "gestern" })),
        ("PUT", CLOCK, json!({ "now": "9999-12-31T23:30:00-01:00" })),
        ("PUT", CLOCK, json!({ "now": "3000-01-01T00:00:00Z" })),
        ("PUT", CLOCK, json!({})),
        ("POST", ADVANCE, json!({ "days": 3_651 })),
        ("POST", ADVANCE, json!({ "weeks": 1 })),
    ] {
        let (status, why) = ask(&app, method, path, None, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {why}");
    }
}

#[tokio::test]
async fn another_site_never_reaches_the_clock_and_production_has_none() {
    let (app, _) = simulated("2026-11-05T08:00:00Z").await;
    let step = json!({ "days": 1 });
    for site in ["cross-site", "same-site", "none"] {
        let (status, why) = ask(&app, "POST", ADVANCE, Some(site), &step).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{site}");
        assert_eq!(why["type"], "urn:konto:refusal:foreign_origin");
    }
    let (real, _) = service_on("sqlite::memory:", &[DEVELOPMENT], Arc::new(SystemClock)).await;
    let (status, why) = ask(&real, "POST", ADVANCE, None, &step).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(why["type"], "urn:konto:refusal:clock_real");
    let (production, _) = service_on("sqlite::memory:", &[], Arc::new(SystemClock)).await;
    for (method, path) in [("GET", CLOCK), ("PUT", CLOCK), ("POST", ADVANCE)] {
        let (status, _) = ask(&production, method, path, None, &step).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
}

/// Signatures are judged by the real time, and what is written is kept from the real time on,
/// whatever month the business is in.
#[tokio::test]
async fn transport_stays_on_the_real_time() {
    let ahead = SystemClock.now() + Duration::days(61);
    let clock = Arc::new(SimulatedClock::new(ahead));
    let state = state_on("sqlite::memory:", &[], clock.clone()).await;
    let app = kontod::app(state.clone());
    for (signed, expected) in [
        (clock.now(), StatusCode::UNAUTHORIZED),
        (SystemClock.now(), StatusCode::OK),
    ] {
        let headers = kontod_headers(signed.unix_timestamp(), b"[]");
        let mut request = Request::builder()
            .method("POST")
            .uri("/v1/events")
            .header(header::CONTENT_TYPE, "application/cloudevents-batch+json");
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        let answer = app
            .clone()
            .oneshot(request.body(Body::from("[]")).unwrap())
            .await
            .unwrap();
        assert_eq!(answer.status(), expected);
    }
    seal_december(&app).await;
    let (stated, written): (String, i64) = {
        use sqlx::Row;
        let row = sqlx::query("SELECT event, written FROM outbox LIMIT 1")
            .fetch_one(state.store.pool())
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    let event: Value = serde_json::from_str(&stated).unwrap();
    let time = OffsetDateTime::parse(event["time"].as_str().unwrap(), &Rfc3339).unwrap();
    assert!((time - ahead).abs() < Duration::minutes(2), "{event}");
    assert!((written - SystemClock.now().unix_timestamp()).abs() < 120);
}

fn kontod_headers(at: i64, body: &[u8]) -> axum::http::HeaderMap {
    let keys: Vec<String> = senders()[0]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_owned())
        .collect();
    konto_service::webhook::Keys::parse(&keys)
        .unwrap()
        .headers("msg-1", at, body)
        .unwrap()
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test builds a portal to serve"
)]
#[tokio::test]
async fn kontod_serves_the_portal_with_its_policy_and_nothing_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    for (name, text) in [
        ("index.html", "<!doctype html>"),
        ("konto_wasm.wasm", "\0asm"),
        ("assets/portal-A_1.js", "1"),
        ("assets/.env", "secret"),
        (".env", "secret"),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let home = dir.path().to_str().unwrap();
    let (app, _) = service_on(
        "sqlite::memory:",
        &[("KONTO_PORTAL", home)],
        Arc::new(SystemClock),
    )
    .await;
    let get = async |path: &str| {
        app.clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    };
    let page = get("/portal/").await;
    assert_eq!(page.status(), StatusCode::OK);
    let policy = page.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.contains("frame-ancestors 'none'") && !policy.contains("unsafe-inline"));
    assert_eq!(
        get("/portal/konto_wasm.wasm").await.headers()[header::CONTENT_TYPE],
        "application/wasm"
    );
    let script = get("/portal/assets/portal-A_1.js").await;
    assert!(
        script.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    for way in ["/", "/portal"] {
        assert_eq!(get(way).await.headers()[header::LOCATION], "/portal/");
    }
    for path in [
        "/portal/.env",
        "/portal/assets/.env",
        "/portal/assets/..%2F.env",
        "/portal/..%2FCargo.toml",
        "/portal/%2e%2e/Cargo.toml",
        "/portal/assets/portal-A_1.js.map",
        "/portal/demo.html",
    ] {
        assert_eq!(get(path).await.status(), StatusCode::NOT_FOUND, "{path}");
    }
}
