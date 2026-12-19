//! The Kundenportal from kontod itself: the built pages, the recompute module and the build's
//! assets out of one directory (`KONTO_PORTAL`), so a customer's browser meets one origin.

use std::path::{Path as Dir, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;

/// A page's policy: only the scripts it carries a fresh nonce for, and what they load
/// [CSP Level 3 'strict-dynamic']; no plugin, no base change, no framing; forms only to itself;
/// no string ever becomes script (Trusted Types).
#[must_use]
pub fn csp(nonce: &str) -> String {
    format!(
        "default-src 'self'; script-src 'nonce-{nonce}' 'strict-dynamic' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; require-trusted-types-for 'script'"
    )
}

/// The policy for what is not a page: the module and the build's assets.
const ASSET_CSP: &str = "default-src 'none'; frame-ancestors 'none'";

const HTML: &str = "text/html; charset=utf-8";

/// A page carries a nonce of its own, so it is never kept.
const PAGE: &str = "no-store";

/// The module may change with a build; the browser asks again.
const FRESH: &str = "no-cache";

/// The build names an asset after its content, so a browser may keep it.
const KEPT: &str = "public, max-age=31536000, immutable";

/// `/portal/` from `dir`, and the way there from `/`.
pub(crate) fn router<S: Clone + Send + Sync + 'static>(dir: PathBuf) -> Router<S> {
    let dir: Arc<Dir> = dir.into();
    let home = dir.clone();
    let there = || async { Redirect::temporary("/portal/") };
    Router::new()
        .route("/", get(there))
        .route("/portal", get(there))
        .route(
            "/portal/",
            get(move || async move { serve(&home, "index.html").await }),
        )
        .route(
            "/portal/{*file}",
            get(move |Path(name): Path<String>| async move { serve(&dir, &name).await }),
        )
}

/// The type and caching of `name`. Only the two pages, the module and the build's own asset
/// names are served, never a path.
fn known(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "index.html" | "demo.html" => Some((HTML, PAGE)),
        "konto_wasm.wasm" => Some(("application/wasm", FRESH)),
        _ => {
            let asset = name.strip_prefix("assets/")?;
            let (stem, kind) = asset
                .strip_suffix(".js")
                .map(|s| (s, "text/javascript; charset=utf-8"))
                .or_else(|| {
                    asset
                        .strip_suffix(".css")
                        .map(|s| (s, "text/css; charset=utf-8"))
                })?;
            let plain = !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            plain.then_some((kind, KEPT))
        }
    }
}

/// `page` with `nonce` on every script and module preload it loads.
fn nonced(page: &str, nonce: &str) -> String {
    page.replace("<script", &format!("<script nonce=\"{nonce}\""))
        .replace(
            "<link rel=\"modulepreload\"",
            &format!("<link rel=\"modulepreload\" nonce=\"{nonce}\""),
        )
}

async fn serve(dir: &Dir, name: &str) -> Response {
    let Some((kind, caching)) = known(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(bytes) = tokio::fs::read(dir.join(name)).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if kind != HTML {
        return (
            [
                (header::CONTENT_TYPE, kind),
                (header::CONTENT_SECURITY_POLICY, ASSET_CSP),
                (header::CACHE_CONTROL, caching),
            ],
            bytes,
        )
            .into_response();
    }
    let (Ok(page), Ok(nonce)) = (String::from_utf8(bytes), crate::access::random::<16>()) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let nonce = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, nonce);
    (
        [
            (header::CONTENT_TYPE, kind.to_owned()),
            (header::CONTENT_SECURITY_POLICY, csp(&nonce)),
            (header::CACHE_CONTROL, caching.to_owned()),
        ],
        nonced(&page, &nonce),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_runs_only_its_own_scripts() {
        let policy = csp("bm9uY2U=");
        assert!(policy.contains("script-src 'nonce-bm9uY2U=' 'strict-dynamic' 'wasm-unsafe-eval'"));
        assert!(!policy.contains("unsafe-inline") && policy.contains("frame-ancestors 'none'"));
        assert!(
            policy.contains("object-src 'none'")
                && policy.contains("require-trusted-types-for 'script'")
        );
        let page = nonced(
            r#"<script type="module" src="./a.js"></script><link rel="modulepreload" href="./b.js"><link rel="stylesheet" href="./c.css">"#,
            "n",
        );
        assert_eq!(page.matches(r#"nonce="n""#).count(), 2, "{page}");
    }

    #[test]
    fn only_the_pages_and_their_files_are_served() {
        for name in [
            "index.html",
            "demo.html",
            "konto_wasm.wasm",
            "assets/portal-CzkAC6_S.js",
            "assets/tokens-MB1vPVpm.css",
        ] {
            assert!(known(name).is_some(), "{name}");
        }
        for name in [
            "",
            "../Cargo.toml",
            "assets/../index.html",
            "assets/..%2Fx.js",
            "assets/.js",
            "assets/a/b.js",
            "assets/portal.js.map",
            "src/main.tsx",
            ".env",
            "index.html/",
        ] {
            assert!(known(name).is_none(), "{name}");
        }
    }
}
