//! Two clerks never overwrite each other: a change of the holder or the settings names the
//! tag of the state it read [RFC 9110 § 13.1.1]. Without one it is `428` [RFC 6585 § 3], with
//! a stale or weak one `412`.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// A change sent by hand, with `tag` as `If-Match` or none: the status, the problem's code
/// and the answer's tag.
async fn change(
    app: &Router,
    method: &str,
    path: &str,
    tag: Option<&str>,
    body: Option<&Value>,
) -> (StatusCode, String, Option<String>) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN_A}"));
    if let Some(tag) = tag {
        req = req.header(header::IF_MATCH, tag);
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let etag = response
        .headers()
        .get(header::ETAG)
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let code = value["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned();
    (status, code, etag)
}

#[tokio::test]
async fn a_change_names_the_state_it_read() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let holder = format!("/v1/accounts/{ACCOUNT}/holder");

    // The first holder needs no tag: there is nothing to overwrite. Nor does `*` fit.
    let (status, code, _) = change(&app, "PUT", &holder, Some("*"), Some(&holder_body())).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_FAILED, "precondition_failed")
    );
    let (status, _, first) = change(&app, "PUT", &holder, None, Some(&holder_body())).await;
    assert_eq!(status, StatusCode::OK);
    let first = first.expect("a change answers its new tag");
    assert_eq!(
        current_tag(&app, &holder, Some(TOKEN_A)).await.as_ref(),
        Some(&first)
    );

    // From then on, a change without a tag, with a weak or a stale one is refused.
    let mut renamed = holder_body();
    renamed["buyer"]["name"] = json!("Erika Mustermann-Beispiel");
    let (status, code, _) = change(&app, "PUT", &holder, None, Some(&renamed)).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_REQUIRED, "precondition_required")
    );
    let weak = format!("W/{first}");
    let (status, code, _) = change(&app, "PUT", &holder, Some(&weak), Some(&renamed)).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_FAILED, "precondition_failed")
    );
    let (status, _, second) = change(&app, "PUT", &holder, Some(&first), Some(&renamed)).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(second.as_ref(), Some(&first), "the state changed");
    // The other clerk still holds the first tag: refused, and nothing lost.
    let (status, code, _) = change(&app, "PUT", &holder, Some(&first), Some(&holder_body())).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_FAILED, "precondition_failed")
    );
    let (_, now, _) = call(&app, "GET", &holder, Some(TOKEN_A), None).await;
    assert_eq!(now["buyer"]["name"], "Erika Mustermann-Beispiel");

    // The settings: payment, delivery and the payout account share their tag.
    let settings = format!("/v1/accounts/{ACCOUNT}/settings");
    let delivery = format!("/v1/accounts/{ACCOUNT}/delivery");
    let post = json!({ "channel": "post" });
    let (status, code, _) = change(&app, "PUT", &delivery, None, Some(&post)).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_REQUIRED, "precondition_required")
    );
    let read = current_tag(&app, &settings, Some(TOKEN_A)).await.unwrap();
    let (status, _, after) = change(&app, "PUT", &delivery, Some(&read), Some(&post)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current_tag(&app, &settings, Some(TOKEN_A)).await, after);
    let payout = format!("/v1/accounts/{ACCOUNT}/payout-account");
    let (status, code, _) = change(&app, "DELETE", &payout, None, None).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::PRECONDITION_REQUIRED, "precondition_required")
    );
}
