//! security.txt as the operator's signed file [RFC 9116]: served byte for byte, checked at
//! every readiness probe, never invented, and never a reason to take kontod out of service.

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{sqlite, state_on};
use http_body_util::BodyExt;
use kontod::operations::Ops;
use kontod::state::TestClock;
use tower::ServiceExt;

const SIGNED: &str = include_str!("fixtures/security.txt.asc");

async fn get(app: &Router, path: &str, host: Option<&str>) -> (StatusCode, String, Option<String>) {
    let mut request = Request::get(path);
    if let Some(host) = host {
        request = request
            .header(header::HOST, host)
            .header("forwarded", format!("host={host}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .or_else(|| response.headers().get(header::LOCATION))
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap(), kind)
}

/// kontod and its operations listener with `file` as its security.txt (when given), reached at
/// `https://konto.example`, on 01.03.2027.
async fn kontod(
    dir: &tempfile::TempDir,
    file: Option<&str>,
) -> (Router, Router, Arc<TestClock>, std::path::PathBuf) {
    let path = dir.path().join("security.txt.asc");
    if let Some(file) = file {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test is the operator placing the file"
        )]
        std::fs::write(&path, file).unwrap();
    }
    let clock = Arc::new(TestClock::new(
        time::OffsetDateTime::from_unix_timestamp(1_803_891_600).unwrap(),
    ));
    let mut extra = vec![("KONTO_PUBLIC_URL", "https://konto.example")];
    let named = path.to_str().unwrap().to_owned();
    if file.is_some() {
        extra.push(("KONTO_SECURITY_TXT", named.as_str()));
    }
    let state = state_on(&sqlite(dir), &extra, clock.clone()).await;
    let ops = konto_service::ops::router(Ops {
        state: state.clone(),
        delivery: Arc::default(),
    });
    (kontod::app(state), ops, clock, path)
}

#[tokio::test]
async fn the_signed_file_is_served_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ops, _, _) = kontod(&dir, Some(SIGNED)).await;
    let (status, text, kind) = get(&app, "/.well-known/security.txt", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, SIGNED, "verbatim, signature included");
    assert_eq!(kind.as_deref(), Some("text/plain; charset=utf-8"));
    let (status, _, location) = get(&app, "/security.txt", None).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(location.as_deref(), Some("/.well-known/security.txt"));
    assert_eq!(
        get(&ops, "/readyz", None).await.1,
        "ok\n",
        "nothing to warn about"
    );
}

#[tokio::test]
async fn without_a_file_there_is_none_and_readiness_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ops, _, _) = kontod(&dir, None).await;
    assert_eq!(
        get(&app, "/.well-known/security.txt", None).await.0,
        StatusCode::NOT_FOUND
    );
    let (status, text, _) = get(&ops, "/readyz", None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a missing contact never makes kontod unready"
    );
    assert!(text.contains("KONTO_SECURITY_TXT"), "{text}");
}

#[tokio::test]
async fn a_file_that_fails_the_check_is_not_served() {
    let unsigned = |text: &str| text.to_owned();
    let body = SIGNED
        .split_once("\n\n")
        .unwrap()
        .1
        .split("-----BEGIN PGP SIGNATURE-----")
        .next()
        .unwrap()
        .to_owned();
    for (file, why) in [
        (body.replace("Contact:", "# Contact:"), "Contact"),
        (
            body.replace("https://konto.example/", "https://kunden.example/"),
            "https://konto.example/.well-known/security.txt",
        ),
        (body.replace("2027-12-31", "2028-12-31"), "Jahr"),
        (unsigned(&"# x\n".repeat(9_000)), "Bytes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, ops, _, _) = kontod(&dir, Some(&file)).await;
        // A forged Host or Forwarded header changes nothing: the public URL is configured.
        let (status, _, _) = get(&app, "/.well-known/security.txt", Some("kunden.example")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{why}");
        let (status, text, _) = get(&ops, "/readyz", None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            text.contains("wird nicht ausgeliefert") && text.contains(why),
            "{text}"
        );
    }
}

#[tokio::test]
async fn readiness_warns_ahead_and_an_expired_file_stays_served() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ops, clock, path) = kontod(&dir, Some(SIGNED)).await;
    // 21 days before Expires.
    clock.advance(time::Duration::days(285));
    let (status, text, _) = get(&ops, "/readyz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(text.contains("läuft am 31.12.2027 ab"), "{text}");
    // After Expires: still served, readiness says so, kontod stays ready.
    clock.advance(time::Duration::days(30));
    assert_eq!(get(&app, "/.well-known/security.txt", None).await.1, SIGNED);
    let (status, text, _) = get(&ops, "/readyz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(text.contains("seit 31.12.2027 abgelaufen"), "{text}");
    // The renewed file is served at once, without a restart.
    let renewed = SIGNED.replace("2027-12-31", "2028-06-30");
    #[expect(
        clippy::disallowed_methods,
        reason = "the test is the operator renewing the file"
    )]
    std::fs::write(&path, &renewed).unwrap();
    assert_eq!(
        get(&app, "/.well-known/security.txt", None).await.1,
        renewed
    );
    assert_eq!(get(&ops, "/readyz", None).await.1, "ok\n");
}
