//! The headers every answer carries, set in one place so no route can forget them.
//!
//! Each answer gets `nosniff`, a referrer policy, a cross-origin opener policy and a
//! permissions policy that allows only passkeys. Anything but a page loads nothing and is
//! framed nowhere. `/v1` is never stored, since it is personal or authenticated. HTTPS
//! answers carry `Strict-Transport-Security` of a year: kontod knows it is reached over HTTPS
//! from its configured public URL, never from `X-Forwarded-Proto`, so no request can switch it
//! off.

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::state::AppState;

/// What a page may use: passkeys, nothing else. Only features browsers know are named, so
/// none of them logs a console error.
pub const PERMISSIONS: &str = "accelerometer=(), camera=(), display-capture=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=(), publickey-credentials-create=(self), publickey-credentials-get=(self)";

/// Anything that is not a page: load nothing, be framed nowhere.
pub const NOTHING: &str = "default-src 'none'; frame-ancestors 'none'";

/// A year, the least the stack asks for.
const YEAR: u32 = 31_536_000;

/// The `Strict-Transport-Security` value for a deployment, or `None` when it is not reached
/// over HTTPS.
#[must_use]
pub fn hsts(public_url: Option<&str>, additions: Option<&str>) -> Option<String> {
    public_url?
        .starts_with("https://")
        .then(|| match additions {
            Some(more) if !more.is_empty() => format!("max-age={YEAR}; {more}"),
            _ => format!("max-age={YEAR}"),
        })
}

fn set_default(headers: &mut HeaderMap, name: header::HeaderName, value: &str) {
    if !headers.contains_key(&name)
        && let Ok(value) = HeaderValue::from_str(value)
    {
        headers.insert(name, value);
    }
}

/// The layer.
pub(crate) async fn layer(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let personal = request.uri().path().starts_with("/v1/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // A route that must not leak its URL at all (a sign-in return) keeps its stricter policy.
    set_default(
        headers,
        header::REFERRER_POLICY,
        "strict-origin-when-cross-origin",
    );
    headers.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert("permissions-policy", HeaderValue::from_static(PERMISSIONS));
    // A page sets its own policy with its nonce; everything else gets none at all.
    set_default(headers, header::CONTENT_SECURITY_POLICY, NOTHING);
    if personal {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if let Some(value) = hsts(state.public_url.as_deref(), state.hsts.as_deref())
        && let Ok(value) = HeaderValue::from_str(&value)
    {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_transport_only_where_the_public_url_is_https() {
        assert_eq!(hsts(None, None), None);
        assert_eq!(hsts(Some("http://localhost:8080"), None), None);
        assert_eq!(
            hsts(Some("https://konto.example"), None).as_deref(),
            Some("max-age=31536000")
        );
        assert_eq!(
            hsts(Some("https://konto.example"), Some("includeSubDomains")).as_deref(),
            Some("max-age=31536000; includeSubDomains")
        );
    }
}
