//! The API catalog [RFC 9727]: one linkset naming kontod's HTTP API, its `OpenAPI`
//! description, its guide and the event types it emits, so a client finds all of them from
//! the host alone.

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::state::AppState;

/// Where the catalog is served [RFC 9727 § 2].
pub const PATH: &str = "/.well-known/api-catalog";

const GUIDE: &str = "https://hupe1980.github.io/konto/docs/api/";

/// `GET` (and `HEAD`) `/.well-known/api-catalog`: a linkset with one entry for `/v1`
/// [RFC 9727 § 4.2]. Without a configured public URL the links are relative to the host.
/// The `Link` header names the catalog itself [RFC 9727 § 3.1].
pub async fn serve(State(state): State<AppState>) -> Response {
    let base = state.public_url.as_deref().unwrap_or_default();
    let linkset = json!({
        "linkset": [{
            "anchor": format!("{base}/v1"),
            "service-desc": [{
                "href": format!("{base}/openapi.json"),
                "type": "application/vnd.oai.openapi+json",
            }],
            "service-doc": [{ "href": GUIDE, "type": "text/html" }],
            "service-meta": [{
                "href": format!("{base}/v1/event-types"),
                "type": "application/json",
            }],
        }]
    });
    (
        [
            (
                header::CONTENT_TYPE,
                r#"application/linkset+json; profile="https://www.rfc-editor.org/info/rfc9727""#
                    .to_owned(),
            ),
            (
                header::LINK,
                format!(r#"<{base}{PATH}>; rel="api-catalog""#),
            ),
        ],
        linkset.to_string(),
    )
        .into_response()
}
