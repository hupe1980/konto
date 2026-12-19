//! The pages-and-HTTP baseline: every answer carries the same security headers, the portal's
//! page a fresh nonce, `Strict-Transport-Security` only behind https, and the operator's legal
//! texts are served as written.

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use kontod::state::SystemClock;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn get(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::get(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        parts.headers,
        String::from_utf8_lossy(&bytes).into(),
    )
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test is the operator placing the portal and the legal texts"
)]
fn files(dir: &tempfile::TempDir) -> (String, String) {
    let portal = dir.path().join("portal");
    let legal = dir.path().join("legal");
    std::fs::create_dir_all(portal.join("assets")).unwrap();
    std::fs::create_dir_all(&legal).unwrap();
    std::fs::write(
        portal.join("index.html"),
        r#"<!doctype html><link rel="modulepreload" href="/portal/assets/a.js"><script type="module" src="/portal/assets/a.js"></script>"#,
    )
    .unwrap();
    std::fs::write(portal.join("assets/a.js"), "1").unwrap();
    std::fs::write(legal.join("impressum.txt"), "Stadtwerke Musterstadt GmbH\n").unwrap();
    std::fs::write(
        legal.join("barrierefreiheit.txt"),
        "Weitgehend barrierefrei.\n",
    )
    .unwrap();
    (
        portal.to_str().unwrap().to_owned(),
        legal.to_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn every_answer_carries_the_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let (portal, legal) = files(&dir);
    let (app, _) = service_on(
        "sqlite::memory:",
        &[
            ("KONTO_PORTAL", &portal),
            ("KONTO_LEGAL", &legal),
            ("KONTO_PUBLIC_URL", "https://konto.example"),
            ("KONTO_HSTS", "includeSubDomains"),
        ],
        Arc::new(SystemClock),
    )
    .await;
    for (path, token) in [
        ("/health", None),
        ("/openapi.json", None),
        ("/v1/legal", None),
        ("/v1/me", None),
        ("/v1/nothing-here", None),
        ("/.well-known/api-catalog", None),
        ("/portal/", None),
        ("/portal/assets/a.js", None),
        ("/v1/sites", Some(TOKEN_A)),
    ] {
        let (_, headers, _) = get(&app, path, token).await;
        for (name, value) in [
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "strict-origin-when-cross-origin"),
            ("cross-origin-opener-policy", "same-origin"),
            (
                "strict-transport-security",
                "max-age=31536000; includeSubDomains",
            ),
        ] {
            assert_eq!(headers[name], value, "{path}: {name}");
        }
        assert!(
            headers["permissions-policy"]
                .to_str()
                .unwrap()
                .contains("camera=()"),
            "{path}"
        );
        let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        if path.starts_with("/portal/") {
            assert!(
                policy.contains("frame-ancestors 'none'"),
                "{path}: {policy}"
            );
        } else {
            assert_eq!(
                policy, "default-src 'none'; frame-ancestors 'none'",
                "{path}"
            );
        }
        if path.starts_with("/v1/") {
            assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{path}");
        }
    }
}

#[tokio::test]
async fn the_portal_page_runs_only_its_own_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let (portal, _) = files(&dir);
    let (app, _) = service_on(
        "sqlite::memory:",
        &[("KONTO_PORTAL", &portal)],
        Arc::new(SystemClock),
    )
    .await;
    let mut nonces = Vec::new();
    for _ in 0..2 {
        let (status, headers, page) = get(&app, "/portal/", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        for part in [
            "'strict-dynamic'",
            "require-trusted-types-for 'script'",
            "object-src 'none'",
            "base-uri 'none'",
        ] {
            assert!(policy.contains(part), "{part} missing from {policy}");
        }
        assert!(!policy.contains("unsafe-inline"), "{policy}");
        let nonce = policy
            .split("'nonce-")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .unwrap()
            .to_owned();
        assert_eq!(
            page.matches(&format!(r#"nonce="{nonce}""#)).count(),
            2,
            "{page}"
        );
        nonces.push(nonce);
    }
    assert_ne!(nonces[0], nonces[1], "a fresh nonce on every load");
    // Without https, no Strict-Transport-Security: a browser would pin plain HTTP.
    let (_, headers, _) = get(&app, "/health", None).await;
    assert!(headers.get("strict-transport-security").is_none());
}

#[tokio::test]
async fn the_legal_texts_are_the_operators() {
    let dir = tempfile::tempdir().unwrap();
    let (portal, legal) = files(&dir);
    let (app, _) = service_on(
        "sqlite::memory:",
        &[("KONTO_PORTAL", &portal), ("KONTO_LEGAL", &legal)],
        Arc::new(SystemClock),
    )
    .await;
    let (status, _, body) = get(&app, "/v1/legal", None).await;
    assert_eq!(status, StatusCode::OK);
    let texts: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(texts["imprint"], "Stadtwerke Musterstadt GmbH");
    assert_eq!(texts["privacy"], Value::Null, "never invented");
    assert_eq!(texts["accessibility"], "Weitgehend barrierefrei.");
    assert_eq!(
        texts["authority"]["url"],
        json!("https://www.mlbf-barrierefrei.de/Kontakt/")
    );
}

#[tokio::test]
async fn the_catalog_names_the_api() {
    let (app, _) = service_on(
        "sqlite::memory:",
        &[("KONTO_PUBLIC_URL", "https://konto.example")],
        Arc::new(SystemClock),
    )
    .await;
    let (status, headers, body) = get(&app, "/.well-known/api-catalog", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/linkset+json")
    );
    assert_eq!(
        headers[header::LINK],
        r#"<https://konto.example/.well-known/api-catalog>; rel="api-catalog""#
    );
    let linkset: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(linkset["linkset"].as_array().unwrap().len(), 1, "one API");
    let api = &linkset["linkset"][0];
    let mut relations: Vec<&str> = api
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    relations.sort_unstable();
    assert_eq!(
        relations,
        ["anchor", "service-desc", "service-doc", "service-meta"],
        "nothing else is listed"
    );
    // Every document kontod serves for it is public: readable without a token.
    for relation in ["service-desc", "service-meta"] {
        let href = api[relation][0]["href"].as_str().unwrap();
        let path = href.strip_prefix("https://konto.example").unwrap();
        assert_eq!(get(&app, path, None).await.0, StatusCode::OK, "{href}");
    }
    assert_eq!(api["anchor"], "https://konto.example/v1");
    assert_eq!(
        api["service-desc"][0]["href"],
        "https://konto.example/openapi.json"
    );
    assert_eq!(
        api["service-meta"][0]["href"],
        "https://konto.example/v1/event-types"
    );
    // HEAD answers the same headers without the body [RFC 9727 § 3.1].
    let head = app
        .clone()
        .oneshot(
            Request::head("/.well-known/api-catalog")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert!(head.headers().contains_key(header::LINK));
}

#[tokio::test]
async fn readiness_names_each_missing_legal_text() {
    let dir = tempfile::tempdir().unwrap();
    let (portal, legal) = files(&dir);
    let ready = async |extra: &[(&str, &str)]| {
        let state = state_on(&sqlite(&dir), extra, Arc::new(SystemClock)).await;
        let ops = konto_service::ops::router(kontod::operations::Ops {
            state,
            delivery: Arc::default(),
        });
        let (status, _, text) = get(&ops, "/readyz", None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "missing texts never make kontod unready"
        );
        text
    };
    // No directory: all three texts are named, and the setting that gives them.
    let text = ready(&[("KONTO_PORTAL", &portal)]).await;
    for name in [
        "Anbieterkennzeichnung (Impressum)",
        "Datenschutzerklärung",
        "Erklärung zur Barrierefreiheit",
    ] {
        assert!(
            text.contains(name) && text.contains("KONTO_LEGAL"),
            "{name}: {text}"
        );
    }
    // A directory without the privacy notice: only that one, with its file.
    let text = ready(&[("KONTO_PORTAL", &portal), ("KONTO_LEGAL", &legal)]).await;
    assert!(text.contains("datenschutz.txt"), "{text}");
    assert!(
        !text.contains("Impressum") && !text.contains("Barrierefreiheit"),
        "{text}"
    );
    // Without the portal there is no page to carry them.
    assert!(!ready(&[]).await.contains("Datenschutz"));
}
