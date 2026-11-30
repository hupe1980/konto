//! The browser's side of a sign-in at the provider: start at kontod, come back to kontod.

#![allow(dead_code, reason = "each test binary uses a different part")]

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use serde_json::Value;

use crate::common::ORIGIN;
use crate::passkey::web;

pub fn cookies(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect()
}

pub fn named<'a>(cookies: &'a [String], name: &str) -> Option<&'a str> {
    cookies
        .iter()
        .find(|c| c.starts_with(&format!("{name}=")) && !c.contains("Max-Age=0"))
        .map(String::as_str)
}

pub fn pair(cookie: &str) -> String {
    cookie.split(';').next().unwrap().to_owned()
}

/// A started sign-in: the provider's address and the binding cookie.
pub struct Started {
    /// The provider's authorization address.
    pub url: reqwest::Url,
    /// The binding cookie, as `name=value`.
    pub binding: String,
}

pub async fn start(app: &Router, body: &Value) -> Started {
    let (status, answer, headers) = web(
        app,
        "POST",
        "/v1/signin/oidc",
        None,
        Some(ORIGIN),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let set = cookies(&headers);
    let binding = named(&set, "__Host-konto-oidc").expect("a binding cookie");
    for attribute in [
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=300",
    ] {
        assert!(binding.contains(attribute), "{binding}");
    }
    Started {
        url: reqwest::Url::parse(answer["url"].as_str().unwrap()).unwrap(),
        binding: pair(binding),
    }
}

/// The browser back at konto: where it goes next, and the session cookie if one started.
pub async fn back(app: &Router, path: &str, binding: Option<&str>) -> (String, Option<String>) {
    let (status, _, headers) = web(app, "GET", path, binding, None, None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    let set = cookies(&headers);
    assert!(
        set.iter()
            .any(|c| c.starts_with("__Host-konto-oidc=;") && c.contains("Max-Age=0")),
        "the binding cookie is cleared: {set:?}"
    );
    (
        headers[header::LOCATION].to_str().unwrap().to_owned(),
        named(&set, "__Host-konto").map(pair),
    )
}
