//! The konto sandbox: kontod in memory with the household's December and January sealed,
//! and the built Kundenportal at `/portal/`. One command from clone to account screen:
//!
//! ```bash
//! just portal      # builds the recompute module and the portal, then runs this
//! ```
//!
//! Two companies share the sign-in: Stadtwerke Musterstadt and its fibre subsidiary,
//! Musterstadt Glasfaser, each with its own bill for Erika Muster.
//!
//! It listens on 127.0.0.1 only and prints two links and a code: a holder's invitation, so
//! the customer connects the demo login or sets up a passkey and signs in; the subsidiary's
//! invitation, to add its account; and a read-only portal token, as an operator's backend
//! reads kontod. The demo login at `/demo-login` plays the operator's provider. Passkeys need a name, not an address, so the links say
//! `localhost`. The tokens are the test suite's: never use them anywhere else.

#[path = "../tests/common/mod.rs"]
mod common;

use axum::Router;
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use serde_json::json;

const ADDRESS: &str = "127.0.0.1:8080";

/// Where the page is opened: a passkey binds to a host name, and browsers treat localhost as
/// a secure context.
const ORIGIN: &str = "http://localhost:8080";

/// The demo login, on another site than the portal, as a real provider is.
const DEMO_LOGIN: &str = "http://127.0.0.1:8080/demo-login";

/// Scripts and the WebAssembly module from this origin only, no inline script or style, no
/// framing: the page runs nothing it did not ship.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// The built portal (`web/dist`, from `npm run build`) and the recompute module. Only the
/// two pages, the module and the build's own asset names are served, never a path.
fn file(name: &str) -> Option<(&'static str, String)> {
    let root = env!("CARGO_MANIFEST_DIR");
    let dist = format!("{root}/../../web/dist");
    let html = "text/html; charset=utf-8";
    match name {
        "" | "index.html" => Some((html, format!("{dist}/index.html"))),
        "demo.html" => Some((html, format!("{dist}/demo.html"))),
        "konto_wasm.wasm" => Some((
            "application/wasm",
            format!("{root}/../../target/wasm32-unknown-unknown/wasm/konto_wasm.wasm"),
        )),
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
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            plain.then(|| (kind, format!("{dist}/assets/{asset}")))
        }
    }
}

async fn portal(name: Option<Path<String>>) -> Response {
    let name = name.map(|Path(n)| n).unwrap_or_default();
    let Some((kind, path)) = file(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CONTENT_SECURITY_POLICY, CSP),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) if name == "konto_wasm.wasm" => (
            StatusCode::NOT_FOUND,
            "Das Nachrechnen-Modul fehlt: erst `just wasm` ausführen.",
        )
            .into_response(),
        Err(_) if matches!(name.as_str(), "" | "index.html" | "demo.html") => (
            StatusCode::NOT_FOUND,
            "Das Kundenportal ist nicht gebaut: erst `just portal` oder `npm run build` in web/.",
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The fibre subsidiary: the test suite's second creditor, under its own name and IBAN.
const FIBRE: &str = "andere-gmbh";
const FIBRE_ACCOUNT: &str = "GF-2000777";

/// The subsidiary's December fibre bill for Erika, by post and transfer.
async fn seal_fibre(api: &Router) {
    let mut buyer = common::request()["buyer"].clone();
    for field in ["mandate", "iban", "electronic_address"] {
        buyer.as_object_mut().map(|b| b.remove(field));
    }
    let account = format!("/v1/accounts/{FIBRE_ACCOUNT}");
    let b = common::TOKEN_B;
    common::as_(
        api,
        b,
        "PUT",
        &format!("{account}/holder"),
        Some(&json!({ "buyer": buyer })),
    )
    .await;
    let charges: Vec<serde_json::Value> = common::december_charges()
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["section"] == "glasfaser")
        .cloned()
        .collect();
    common::as_(
        api,
        b,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": FIBRE_ACCOUNT, "charges": charges })),
    )
    .await;
    let sections: Vec<serde_json::Value> = common::sections()
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["key"] == "glasfaser")
        .cloned()
        .collect();
    common::as_(
        api,
        b,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": sections })),
    )
    .await;
    let period = common::with(&common::december(), &json!({ "series": "G-2026" }));
    let review = common::as_(
        api,
        b,
        "POST",
        &format!("{account}/bills/review"),
        Some(&period),
    )
    .await;
    let confirm = common::with(
        &period,
        &json!({ "number": review["number"], "review": review["review"] }),
    );
    common::as_(
        api,
        b,
        "POST",
        &format!("{account}/bills/confirm"),
        Some(&confirm),
    )
    .await;
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut fibre = common::request()["seller"].clone();
    fibre["name"] = json!("Musterstadt Glasfaser GmbH");
    fibre["iban"] = json!("DE12500105170648489890");
    let creditors = json!({ common::A: common::request()["seller"], FIBRE: fibre }).to_string();
    let group = format!("{},{FIBRE}", common::A);
    let (api, _) = common::service_on(
        "sqlite::memory:",
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", &group),
            ("KONTO_CREDITORS", &creditors),
            ("KONTO_SIGNIN_OIDC_ISSUER", DEMO_LOGIN),
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", common::idp::CLIENT_ID),
            (
                "KONTO_SIGNIN_OIDC_CLIENT_SECRET",
                common::idp::CLIENT_SECRET,
            ),
            ("KONTO_SIGNIN_OIDC_NAME", "Demo-Login"),
        ],
        std::sync::Arc::new(kontod::state::SystemClock),
    )
    .await;
    common::seal_december(&api).await;
    common::seal_january(&api).await;
    seal_fibre(&api).await;
    let (_, second, _) = common::call(
        &api,
        "POST",
        &format!("/v1/accounts/{FIBRE_ACCOUNT}/invitations"),
        Some(common::TOKEN_B),
        Some(&json!({})),
    )
    .await;
    let (_, invitation, _) = common::call(
        &api,
        "POST",
        &format!("/v1/accounts/{}/invitations", common::ACCOUNT),
        Some(common::TOKEN_A),
        Some(&json!({})),
    )
    .await;
    let app = Router::new()
        .route("/", get(|| async { Redirect::temporary("/portal/") }))
        .route("/portal/", get(|| portal(None)))
        .route("/portal/{*file}", get(|name| portal(Some(name))))
        .nest(
            "/demo-login",
            common::idp::router(common::idp::Shared::new(
                DEMO_LOGIN.to_owned(),
                std::sync::Arc::new(kontod::state::SystemClock),
                vec![("erika".to_owned(), "Erika Muster".to_owned())],
            )),
        )
        .merge(api);
    let listener = tokio::net::TcpListener::bind(ADDRESS).await?;
    println!(
        "konto Sandbox: Stadtwerke Musterstadt (VK-1000123, Dezember und Januar) und Musterstadt Glasfaser ({FIBRE_ACCOUNT}, Dezember)\n\n  Als Kundin:               {ORIGIN}/portal/#invitation={}\n  Dann „Konto eines weiteren Unternehmens hinzufügen“: {}\n  Als Kundenportal:         {ORIGIN}/portal/#token={}&account=VK-1000123\n",
        invitation["code"].as_str().unwrap_or_default(),
        second["code"].as_str().unwrap_or_default(),
        common::TOKEN_PORTAL
    );
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_on_this_machine_and_only_its_own_scripts() {
        assert!(ADDRESS.starts_with("127.0.0.1:"));
        assert!(
            ORIGIN.starts_with("http://localhost:"),
            "a passkey needs a host name"
        );
        assert!(CSP.contains("script-src 'self' 'wasm-unsafe-eval'"));
        assert!(!CSP.contains("unsafe-inline") && CSP.contains("frame-ancestors 'none'"));
    }

    #[test]
    fn only_the_page_and_its_files_are_served() {
        for name in [
            "",
            "index.html",
            "demo.html",
            "konto_wasm.wasm",
            "assets/portal-CzkAC6_S.js",
            "assets/tokens-MB1vPVpm.css",
        ] {
            assert!(file(name).is_some(), "{name}");
        }
        for name in [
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
            assert!(file(name).is_none(), "{name}");
        }
    }
}
