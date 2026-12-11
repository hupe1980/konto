//! The Kundenportal from kontod itself: the built pages, the recompute module and the build's
//! assets out of one directory (`KONTO_PORTAL`), so a customer's browser meets one origin.

use std::path::{Path as Dir, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;

/// Scripts and the WebAssembly module from this origin only, no inline script or style, no
/// framing: the page runs nothing it did not ship.
pub const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

const HTML: &str = "text/html; charset=utf-8";

/// Every page asks again whether a newer build is there.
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
        "index.html" | "demo.html" => Some((HTML, FRESH)),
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

async fn serve(dir: &Dir, name: &str) -> Response {
    let Some((kind, caching)) = known(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(dir.join(name)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CONTENT_SECURITY_POLICY, CSP),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::REFERRER_POLICY, "no-referrer"),
                (header::CACHE_CONTROL, caching),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_runs_only_its_own_scripts() {
        assert!(CSP.contains("script-src 'self' 'wasm-unsafe-eval'"));
        assert!(!CSP.contains("unsafe-inline") && CSP.contains("frame-ancestors 'none'"));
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
