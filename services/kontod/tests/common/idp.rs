//! An OpenID Connect provider for the tests and the sandbox: discovery, keys, an
//! authorization page, the token endpoint and logout, signing ES256 with a key made at
//! start. Faults are switched per test, one verification step each.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine as _;
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use kontod::state::Clock;
use p256::pkcs8::EncodePrivateKey as _;
use serde_json::{Map, Value, json};

/// konto's client at this provider.
pub const CLIENT_ID: &str = "konto";
/// Its secret.
pub const CLIENT_SECRET: &str = "konto-secret";

/// How the ID token is signed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Signer {
    /// With the published key.
    #[default]
    Published,
    /// With a key the provider does not publish, under its own key id.
    Foreign,
    /// With a key the provider does not publish, under the published key's id.
    SameKidOtherKey,
    /// HS256, keyed with the published key's public coordinates.
    SharedSecret,
}

/// What the provider gets wrong, per test.
#[derive(Debug, Clone, Default)]
pub struct Faults {
    /// Claims to set in the ID token; `null` removes one.
    pub claims: Map<String, Value>,
    /// How the ID token is signed.
    pub signer: Signer,
    /// Another issuer in the discovery document.
    pub discovery_issuer: Option<String>,
    /// Announce `authorization_response_iss_parameter_supported`.
    pub announce_iss: bool,
    /// The `iss` of the authorization response.
    pub iss: Iss,
    /// How the token endpoint answers.
    pub token: Token,
    /// The discovery document is larger than konto reads.
    pub huge: bool,
}

/// How the token endpoint answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Token {
    /// With an ID token for a valid code.
    #[default]
    Answers,
    /// Refusing every code.
    Refuses,
    /// Never.
    Hangs,
}

/// What the authorization response says about its issuer.
#[derive(Debug, Clone, Default)]
pub enum Iss {
    /// The issuer, when the discovery document announces it.
    #[default]
    AsAnnounced,
    /// Nothing.
    Missing,
    /// Another issuer.
    Other(String),
}

struct Pending {
    sub: String,
    nonce: Option<String>,
    challenge: String,
    redirect_uri: String,
}

/// The provider's state.
pub struct Shared {
    /// The issuer, as configured at konto.
    pub issuer: String,
    key: EncodingKey,
    foreign: EncodingKey,
    jwk: Jwk,
    clock: Arc<dyn Clock>,
    codes: Mutex<HashMap<String, Pending>>,
    /// Switched per test.
    pub faults: Mutex<Faults>,
    /// How often the keys were read.
    pub key_reads: Mutex<u32>,
    /// The people the sign-in page offers, as `(subject, name)`.
    pub people: Vec<(String, String)>,
}

fn p256_key() -> EncodingKey {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).unwrap();
        if let Ok(secret) = p256::SecretKey::from_slice(&bytes) {
            return EncodingKey::from_ec_der(secret.to_pkcs8_der().unwrap().as_bytes());
        }
    }
}

fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

impl Shared {
    /// A provider at `issuer` on `clock`, offering `people` on its sign-in page.
    #[must_use]
    pub fn new(issuer: String, clock: Arc<dyn Clock>, people: Vec<(String, String)>) -> Arc<Self> {
        let key = p256_key();
        let mut jwk = Jwk::from_encoding_key(&key, Algorithm::ES256).unwrap();
        jwk.common.key_id = Some("key-1".into());
        Arc::new(Self {
            issuer,
            key,
            foreign: p256_key(),
            jwk,
            clock,
            codes: Mutex::new(HashMap::new()),
            faults: Mutex::new(Faults::default()),
            key_reads: Mutex::new(0),
            people,
        })
    }

    /// Change the faults.
    pub fn fault(&self, change: impl FnOnce(&mut Faults)) {
        change(&mut self.faults.lock().unwrap());
    }

    fn now(&self) -> i64 {
        self.clock.now().unix_timestamp()
    }

    fn id_token(&self, pending: &Pending) -> String {
        let faults = self.faults.lock().unwrap().clone();
        let now = self.now();
        let mut claims = json!({
            "iss": self.issuer,
            "sub": pending.sub,
            "aud": CLIENT_ID,
            "exp": now + 300,
            "iat": now,
            "auth_time": now,
            "email": format!("{}@example.org", pending.sub),
            "name": "Erika Muster",
        });
        if let Some(nonce) = &pending.nonce {
            claims["nonce"] = json!(nonce);
        }
        for (k, v) in faults.claims {
            if v.is_null() {
                claims.as_object_mut().unwrap().remove(&k);
            } else {
                claims[k] = v;
            }
        }
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("key-1".into());
        match faults.signer {
            Signer::Published => jsonwebtoken::encode(&header, &claims, &self.key).unwrap(),
            Signer::Foreign => {
                header.kid = Some("key-2".into());
                jsonwebtoken::encode(&header, &claims, &self.foreign).unwrap()
            }
            Signer::SameKidOtherKey => {
                jsonwebtoken::encode(&header, &claims, &self.foreign).unwrap()
            }
            Signer::SharedSecret => {
                let public = serde_json::to_vec(&self.jwk).unwrap();
                let mut header = Header::new(Algorithm::HS256);
                header.kid = Some("key-1".into());
                jsonwebtoken::encode(
                    &header,
                    &claims,
                    &EncodingKey::from_secret(&public).unwrap(),
                )
                .unwrap()
            }
        }
    }
}

/// The provider's routes, for a server at its issuer.
pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/keys", get(keys))
        .route("/authorize", get(page).post(authorize))
        .route("/token", axum::routing::post(token))
        .route("/logout", get(logout))
        .with_state(shared)
}

/// A provider served on its own loopback port, for the tests.
pub async fn start(clock: Arc<dyn Clock>) -> Arc<Shared> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    let shared = Shared::new(issuer, clock, vec![]);
    let app = router(shared.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    shared
}

async fn discovery(State(s): State<Arc<Shared>>) -> Json<Value> {
    let faults = s.faults.lock().unwrap().clone();
    let i = &s.issuer;
    let padding = if faults.huge {
        "x".repeat(300 * 1024)
    } else {
        String::new()
    };
    Json(json!({
        "padding": padding,
        "issuer": faults.discovery_issuer.as_deref().unwrap_or(i),
        "authorization_endpoint": format!("{i}/authorize"),
        "token_endpoint": format!("{i}/token"),
        "jwks_uri": format!("{i}/keys"),
        "end_session_endpoint": format!("{i}/logout"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["ES256"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
        "authorization_response_iss_parameter_supported": faults.announce_iss,
    }))
}

async fn keys(State(s): State<Arc<Shared>>) -> Json<JwkSet> {
    *s.key_reads.lock().unwrap() += 1;
    Json(JwkSet {
        keys: vec![s.jwk.clone()],
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The sign-in page: one button per person, and a cancel.
async fn page(
    State(s): State<Arc<Shared>>,
    Query(query): Query<HashMap<String, String>>,
) -> Html<String> {
    let mut hidden = String::new();
    for (k, v) in &query {
        let _ = write!(
            hidden,
            r#"<input type="hidden" name="{}" value="{}">"#,
            escape(k),
            escape(v)
        );
    }
    let mut buttons = String::new();
    for (sub, name) in &s.people {
        let _ = write!(
            buttons,
            r#"<button name="sub" value="{}">Als {} anmelden</button>"#,
            escape(sub),
            escape(name)
        );
    }
    Html(format!(
        r#"<!doctype html><html lang="de"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Demo-Login</title>
<style>body{{font:16px/1.5 system-ui,sans-serif;max-width:28rem;margin:3rem auto;padding:0 1rem}}button{{display:block;width:100%;margin:.5rem 0;padding:.75rem;font:inherit;border-radius:.5rem;border:1px solid #888;background:#0a5;color:#fff;cursor:pointer}}button[name=cancel]{{background:transparent;color:inherit}}</style>
<main><h1>Demo-Login</h1><p>Ein Anmeldedienst wie der Kunden-Login eines Stadtwerks, nur für die Sandbox.</p>
<form method="post" action="authorize">{hidden}{buttons}<button name="cancel" value="1">Abbrechen</button></form></main>"#
    ))
}

/// The browser's answer to the sign-in page: a code for the chosen person, or a cancel.
async fn authorize(
    State(s): State<Arc<Shared>>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let faults = s.faults.lock().unwrap().clone();
    let (Some(redirect_uri), Some(state)) = (form.get("redirect_uri"), form.get("state")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mut target = reqwest::Url::parse(redirect_uri).unwrap();
    {
        let mut q = target.query_pairs_mut();
        q.append_pair("state", state);
        if form.contains_key("cancel") {
            q.append_pair("error", "access_denied")
                .append_pair("error_description", "<b>cancelled</b>");
        } else {
            let code = random_hex();
            s.codes.lock().unwrap().insert(
                code.clone(),
                Pending {
                    sub: form.get("sub").cloned().unwrap_or_else(|| "erika".into()),
                    nonce: form.get("nonce").cloned(),
                    challenge: form.get("code_challenge").cloned().unwrap_or_default(),
                    redirect_uri: redirect_uri.clone(),
                },
            );
            q.append_pair("code", &code);
        }
        let iss = match faults.iss {
            Iss::AsAnnounced => faults.announce_iss.then(|| s.issuer.clone()),
            Iss::Missing => None,
            Iss::Other(iss) => Some(iss),
        };
        if let Some(iss) = iss {
            q.append_pair("iss", &iss);
        }
    }
    Redirect::to(target.as_str()).into_response()
}

/// The code exchange: client credentials, the redirect address and the PKCE verifier.
async fn token(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let refused = |why: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant", "error_description": why })),
        )
            .into_response()
    };
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"))
    );
    if headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some(basic.as_str())
    {
        return refused("client");
    }
    let how = s.faults.lock().unwrap().token;
    match how {
        Token::Answers => {}
        Token::Refuses => return refused("refused"),
        Token::Hangs => tokio::time::sleep(std::time::Duration::from_secs(60)).await,
    }
    let Some(pending) = form
        .get("code")
        .and_then(|c| s.codes.lock().unwrap().remove(c))
    else {
        return refused("code");
    };
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(konto_core::Digest::of(verifier.as_bytes()).as_bytes());
    if challenge != pending.challenge || form.get("redirect_uri") != Some(&pending.redirect_uri) {
        return refused("verifier or redirect");
    }
    Json(json!({
        "access_token": random_hex(),
        "token_type": "Bearer",
        "expires_in": 300,
        "id_token": s.id_token(&pending),
    }))
    .into_response()
}

/// Logout: back to where konto asked.
async fn logout(Query(query): Query<HashMap<String, String>>) -> Response {
    match (
        query.get("client_id"),
        query.get("post_logout_redirect_uri"),
    ) {
        (Some(client), Some(back)) if client == CLIENT_ID => Redirect::to(back).into_response(),
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}
