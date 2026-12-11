//! Sign-in with the operator's OpenID Connect provider; kontod is its confidential client.
//!
//! The browser only follows redirects. The start answers the provider's authorization
//! address and binds the ceremony to the browser with a cookie of its own. The provider
//! sends the browser back with a code, which kontod exchanges with the PKCE verifier and
//! its client secret; the ID token is checked on kontod's clock. A login is its issuer and
//! subject, linked to a person by an invitation, as a passkey is. No token and no claim
//! besides the subject is kept.

use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header::{CACHE_CONTROL, COOKIE, LOCATION, REFERRER_POLICY, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use jsonwebtoken::jwk::{AlgorithmParameters, Jwk, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use konto_core::{Digest, RefusalKind};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use webauthn_rs::prelude::Uuid;

use crate::access::{hash, hex, random};
use crate::config::{OidcConfig, secure_url};
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::AppState;
use crate::store::{IdentityRow, NewCredential, NewSession, Registration};

/// The cookie that binds a ceremony to the browser that started it. `Lax`, because the
/// provider sends the browser back with a cross-site navigation.
const BINDING_COOKIE: &str = "__Host-konto-oidc";
/// How long the provider's metadata and keys are kept.
const CACHE_SECONDS: i64 = 3600;
/// The least time between two fetches of the keys for a key id konto does not hold.
const REFETCH_SECONDS: i64 = 60;
/// Clock skew allowed between kontod and the provider.
const LEEWAY: i64 = 60;
/// The longest answer read from the provider.
const MAX_ANSWER: usize = 256 * 1024;
/// The longest return path the portal may name.
const MAX_PATH: usize = 200;

/// What the provider publishes at `/.well-known/openid-configuration`.
#[derive(Debug, Clone, Deserialize)]
struct Metadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    end_session_endpoint: Option<String>,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    code_challenge_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

#[derive(Default)]
struct Cache {
    metadata: Option<(Metadata, i64)>,
    keys: Option<(JwkSet, i64)>,
}

/// The configured provider, its client, and what kontod last read from it.
pub struct Provider {
    config: OidcConfig,
    http: reqwest::Client,
    redirect_uri: String,
    logout_return: String,
    cache: tokio::sync::Mutex<Cache>,
}

impl Provider {
    /// The provider for `config`, whose browsers come back to `origin`.
    ///
    /// # Panics
    ///
    /// When the TLS backend cannot start, which a build with its features never does.
    #[must_use]
    pub fn new(config: OidcConfig, origin: &str) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .user_agent("kontod")
            .build()
            .expect("the HTTP client builds");
        Self {
            config,
            http,
            redirect_uri: format!("{origin}/v1/signin/oidc/callback"),
            logout_return: format!("{origin}/"),
            cache: tokio::sync::Mutex::new(Cache::default()),
        }
    }

    /// What the portal calls the login.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.config.name
    }

    async fn fetch<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, String> {
        let mut answer = request.send().await.map_err(|e| e.to_string())?;
        let status = answer.status();
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
            if body.len() + chunk.len() > MAX_ANSWER {
                return Err("the answer is larger than 256 KiB".into());
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(format!(
                "{status}: {}",
                String::from_utf8_lossy(&body).escape_debug()
            ));
        }
        serde_json::from_slice(&body).map_err(|e| e.to_string())
    }

    async fn metadata_in(&self, cache: &mut Cache, now: i64) -> Result<Metadata, String> {
        if let Some((m, at)) = &cache.metadata
            && now - at < CACHE_SECONDS
        {
            return Ok(m.clone());
        }
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.config.issuer.trim_end_matches('/')
        );
        let m: Metadata = self.fetch(self.http.get(&url)).await?;
        if m.issuer != self.config.issuer {
            return Err(format!(
                "the discovery document names the issuer {:?}, configured is {:?}",
                m.issuer, self.config.issuer
            ));
        }
        let endpoints = [
            Some(&m.authorization_endpoint),
            Some(&m.token_endpoint),
            Some(&m.jwks_uri),
            m.end_session_endpoint.as_ref(),
        ];
        for endpoint in endpoints.into_iter().flatten() {
            if !reqwest::Url::parse(endpoint).is_ok_and(|u| secure_url(&u)) {
                return Err(format!("the endpoint {endpoint:?} is not https"));
            }
        }
        if m.code_challenge_methods_supported
            .as_ref()
            .is_some_and(|methods| !methods.iter().any(|x| x == "S256"))
        {
            return Err("the provider does not offer PKCE with S256".into());
        }
        cache.metadata = Some((m.clone(), now));
        Ok(m)
    }

    async fn metadata(&self, now: i64) -> Result<Metadata, String> {
        let mut cache = self.cache.lock().await;
        self.metadata_in(&mut cache, now).await
    }

    /// The key that signed a token: by its key id, fetching the keys again for an unknown
    /// one at most once a minute.
    async fn key(&self, header: &jsonwebtoken::Header, now: i64) -> Result<DecodingKey, String> {
        let mut cache = self.cache.lock().await;
        let metadata = self.metadata_in(&mut cache, now).await?;
        let stale = cache
            .keys
            .as_ref()
            .is_none_or(|(_, at)| now - at >= CACHE_SECONDS);
        if stale {
            let keys = self.fetch(self.http.get(&metadata.jwks_uri)).await?;
            cache.keys = Some((keys, now));
        }
        if let Some(key) = cache.keys.as_ref().and_then(|(keys, _)| pick(keys, header)) {
            return key;
        }
        if cache
            .keys
            .as_ref()
            .is_some_and(|(_, at)| now - at >= REFETCH_SECONDS)
        {
            let keys = self.fetch(self.http.get(&metadata.jwks_uri)).await?;
            cache.keys = Some((keys, now));
            if let Some(key) = cache.keys.as_ref().and_then(|(keys, _)| pick(keys, header)) {
                return key;
            }
        }
        Err(format!("no published key for {:?}", header.kid))
    }

    /// The provider's logout address for a session it signed in, if it offers one.
    pub(crate) async fn end_session(&self, now: i64) -> Option<String> {
        let metadata = self
            .metadata(now)
            .await
            .inspect_err(|e| eprintln!("kontod: sign-in provider: {e}"))
            .ok()?;
        let mut url = reqwest::Url::parse(metadata.end_session_endpoint.as_deref()?).ok()?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id)
            .append_pair("post_logout_redirect_uri", &self.logout_return);
        Some(url.into())
    }

    /// Exchange the code for the ID token, with the verifier and the client's credentials.
    async fn exchange(
        &self,
        metadata: &Metadata,
        code: &str,
        verifier: &str,
    ) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Tokens {
            id_token: String,
        }
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect_uri),
            ("code_verifier", verifier),
        ];
        // `client_secret_basic` is the default [OpenID Connect Discovery 1.0 § 3].
        let basic = metadata
            .token_endpoint_auth_methods_supported
            .as_ref()
            .is_none_or(|m| m.iter().any(|x| x == "client_secret_basic"));
        let mut request = self.http.post(&metadata.token_endpoint);
        if basic {
            // Both parts are form-encoded before they are joined [RFC 6749 § 2.3.1].
            let credentials = format!(
                "{}:{}",
                form_encode(&self.config.client_id),
                form_encode(&self.config.client_secret)
            );
            request = request.header(
                "Authorization",
                format!("Basic {}", STANDARD.encode(credentials)),
            );
        } else {
            form.push(("client_id", &self.config.client_id));
            form.push(("client_secret", &self.config.client_secret));
        }
        let tokens: Tokens = self
            .fetch(request.header("Accept", "application/json").form(&form))
            .await?;
        Ok(tokens.id_token)
    }
}

/// The one published key a token's header can name: by key id, of the header's algorithm
/// and key type, never a shared secret.
fn pick(keys: &JwkSet, header: &jsonwebtoken::Header) -> Option<Result<DecodingKey, String>> {
    let fits = |jwk: &&Jwk| {
        let family = matches!(
            (&jwk.algorithm, header.alg),
            (
                AlgorithmParameters::RSA(_),
                Algorithm::RS256
                    | Algorithm::RS384
                    | Algorithm::RS512
                    | Algorithm::PS256
                    | Algorithm::PS384
                    | Algorithm::PS512
            ) | (
                AlgorithmParameters::EllipticCurve(_),
                Algorithm::ES256 | Algorithm::ES384
            ) | (AlgorithmParameters::OctetKeyPair(_), Algorithm::EdDSA)
        );
        let alg = jwk.common.key_algorithm.is_none_or(|a| {
            a.to_string()
                .parse::<Algorithm>()
                .is_ok_and(|a| a == header.alg)
        });
        let kid = header
            .kid
            .as_deref()
            .is_none_or(|kid| jwk.common.key_id.as_deref() == Some(kid));
        family && alg && kid
    };
    let mut candidates = keys.keys.iter().filter(fits);
    let key = candidates.next()?;
    if header.kid.is_none() && candidates.next().is_some() {
        return Some(Err("several keys fit a token without a key id".into()));
    }
    Some(DecodingKey::from_jwk(key).map_err(|e| e.to_string()))
}

/// `application/x-www-form-urlencoded`, for the parts of HTTP basic credentials.
fn form_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'*' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// The ID token's claims konto reads.
#[derive(Debug, Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: i64,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    azp: Option<String>,
    #[serde(default)]
    auth_time: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn all(&self) -> &[String] {
        match self {
            Self::One(one) => std::slice::from_ref(one),
            Self::Many(many) => many,
        }
    }
}

/// What a verified ID token says: who, and when they authenticated.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Login {
    subject: String,
    auth_time: Option<i64>,
}

/// What the ceremony expects of the ID token.
struct Expected<'a> {
    issuer: &'a str,
    client_id: &'a str,
    nonce: &'a str,
    /// For a confirmation: the earliest acceptable `auth_time`.
    fresh_since: Option<i64>,
}

/// The claim checks of OpenID Connect Core 1.0 § 3.1.3.7, on kontod's clock.
fn check(claims: Claims, expected: &Expected<'_>, now: i64) -> Result<Login, &'static str> {
    if claims.iss != expected.issuer {
        return Err("another issuer");
    }
    let audiences = claims.aud.all();
    if !audiences.iter().any(|a| a == expected.client_id) {
        return Err("another audience");
    }
    if (audiences.len() > 1 || claims.azp.is_some())
        && claims.azp.as_deref() != Some(expected.client_id)
    {
        return Err("another authorized party");
    }
    if claims.exp + LEEWAY <= now {
        return Err("expired");
    }
    if claims.nonce.as_deref() != Some(expected.nonce) {
        return Err("another nonce");
    }
    if claims.sub.is_empty() || claims.sub.len() > 255 {
        return Err("no usable subject");
    }
    if let Some(since) = expected.fresh_since
        && claims.auth_time.is_none_or(|t| t + LEEWAY < since)
    {
        return Err("no fresh authentication");
    }
    Ok(Login {
        subject: claims.sub,
        auth_time: claims.auth_time,
    })
}

/// The signature algorithms konto accepts: asymmetric only, so no `none` and no shared
/// secret keyed with a public key.
fn allowed(alg: Algorithm) -> bool {
    matches!(
        alg,
        Algorithm::RS256
            | Algorithm::RS384
            | Algorithm::RS512
            | Algorithm::PS256
            | Algorithm::PS384
            | Algorithm::PS512
            | Algorithm::ES256
            | Algorithm::ES384
            | Algorithm::EdDSA
    )
}

/// Verify an ID token's signature and claims.
async fn verify(
    provider: &Provider,
    token: &str,
    expected: &Expected<'_>,
    now: i64,
) -> Result<Login, String> {
    let header = jsonwebtoken::decode_header(token).map_err(|e| e.to_string())?;
    if !allowed(header.alg) {
        return Err(format!("the algorithm {:?} is not allowed", header.alg));
    }
    let key = provider.key(&header, now).await?;
    let mut validation = Validation::new(header.alg);
    // Expiry and audience are checked below, on kontod's clock.
    validation.validate_exp = false;
    validation.validate_nbf = false;
    validation.validate_aud = false;
    validation.required_spec_claims.clear();
    let claims = jsonwebtoken::decode::<Claims>(token, &key, &validation)
        .map_err(|e| e.to_string())?
        .claims;
    check(claims, expected, now).map_err(str::to_owned)
}

/// A return path inside the sign-in origin: one leading slash, no scheme, host, backslash,
/// fragment or control character.
fn return_path(path: &str) -> Result<String, Problem> {
    let ok = path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= MAX_PATH
        && !path
            .chars()
            .any(|c| c == '\\' || c == '#' || c.is_control());
    if ok {
        Ok(path.to_owned())
    } else {
        Err(Problem::Refused(konto_core::Refusal::new(
            RefusalKind::InvalidText,
            "Die Rücksprungadresse muss ein Pfad dieser Seite sein.",
        )))
    }
}

/// What a provider ceremony keeps on the server.
#[derive(Serialize, Deserialize)]
struct Ceremony {
    verifier: String,
    nonce: String,
    binding: String,
    path: String,
    fresh: bool,
    started: i64,
}

/// The body of a start.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Start {
    /// An invitation code that links the login on its first sign-in.
    #[serde(default)]
    invitation: Option<String>,
    /// The portal's path to return to; `/` when absent.
    #[serde(default)]
    path: Option<String>,
    /// Ask the provider for a fresh login, to confirm a change.
    #[serde(default)]
    fresh: bool,
}

fn provider(state: &AppState) -> Result<&Provider, Problem> {
    state.signin()?.oidc.as_ref().ok_or_else(|| {
        Problem::Refused(konto_core::Refusal::new(
            RefusalKind::SigninOff,
            "Die Anmeldung mit dem Kunden-Login ist hier nicht eingerichtet.",
        ))
    })
}

fn unavailable(error: &str) -> Problem {
    eprintln!("kontod: sign-in provider: {error}");
    Problem::Refused(konto_core::Refusal::new(
        RefusalKind::SigninUnavailable,
        "Der Kunden-Login ist gerade nicht erreichbar; bitte später erneut versuchen.",
    ))
}

/// `GET /v1/signin`: which ways of signing in the portal offers.
pub(crate) async fn methods(State(state): State<AppState>) -> Json<Value> {
    let Some(signin) = state.signin.as_ref() else {
        return Json(json!({ "methods": [], "oidc": null }));
    };
    Json(match &signin.oidc {
        Some(p) => json!({ "methods": ["oidc", "passkey"], "oidc": { "name": p.name() } }),
        None => json!({ "methods": ["passkey"], "oidc": null }),
    })
}

/// `POST /v1/signin/oidc`: start a sign-in at the provider. Answers the address to send the
/// browser to and binds the ceremony to this browser.
pub(crate) async fn start(
    State(state): State<AppState>,
    Body(body): Body<Start>,
) -> Result<Response, Problem> {
    let provider = provider(&state)?;
    let path = return_path(body.path.as_deref().unwrap_or("/"))?;
    let invitation = match body.invitation.as_deref() {
        Some(code) => Some(state.valid_invitation(code).await?.hash),
        None => None,
    };
    let now = state.transport();
    let metadata = provider.metadata(now).await.map_err(|e| unavailable(&e))?;
    let verifier = URL_SAFE_NO_PAD.encode(random::<32>()?);
    let challenge = URL_SAFE_NO_PAD.encode(Digest::of(verifier.as_bytes()).as_bytes());
    let nonce = URL_SAFE_NO_PAD.encode(random::<16>()?);
    let binding = hex(&random::<32>()?);
    let ceremony = Ceremony {
        verifier,
        nonce: nonce.clone(),
        binding: hash(&binding),
        path,
        fresh: body.fresh,
        started: now,
    };
    let id = state.open("oidc", invitation.as_deref(), &ceremony).await?;
    let mut url = reqwest::Url::parse(&metadata.authorization_endpoint)
        .map_err(|e| unavailable(&e.to_string()))?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &provider.config.client_id)
            .append_pair("redirect_uri", &provider.redirect_uri)
            .append_pair("scope", "openid")
            .append_pair("state", &id)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if body.fresh {
            // `max_age=0` makes the provider re-authenticate and state `auth_time`
            // [OpenID Connect Core 1.0 § 3.1.2.1].
            query
                .append_pair("prompt", "login")
                .append_pair("max_age", "0");
        }
    }
    let cookie = format!(
        "{BINDING_COOKIE}={binding}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={}",
        crate::access::CEREMONY_SECONDS
    );
    Ok((
        [(SET_COOKIE, cookie)],
        Json(json!({ "url": String::from(url) })),
    )
        .into_response())
}

/// The provider's redirect back: a code and the state, or an error and the state.
#[derive(Debug, Deserialize)]
pub(crate) struct Return {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    iss: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// Where the browser goes after a return: the portal, with a refusal code on failure.
fn back(origin: &str, path: &str, cookies: Vec<String>, refused: Option<RefusalKind>) -> Response {
    let fragment =
        refused.map_or_else(String::new, |kind| format!("#signin_error={}", kind.code()));
    let mut response = (
        StatusCode::SEE_OTHER,
        [
            (LOCATION, format!("{origin}{path}{fragment}")),
            (CACHE_CONTROL, "no-store".to_owned()),
            (REFERRER_POLICY, "no-referrer".to_owned()),
        ],
    )
        .into_response();
    let cleared = format!("{BINDING_COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0");
    for cookie in cookies.into_iter().chain([cleared]) {
        if let Ok(value) = cookie.parse() {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
    response
}

fn binding_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == BINDING_COOKIE)
        .map(|(_, value)| value.to_owned())
}

/// Why a return failed: the code the portal shows, and what the log says.
struct Failed(RefusalKind, String);

fn failed(why: impl Into<String>) -> Failed {
    Failed(RefusalKind::SigninFailed, why.into())
}

/// `GET /v1/signin/oidc/callback`: finish a sign-in at the provider and go back to the
/// portal.
pub(crate) async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(answer): Query<Return>,
) -> Result<Response, Problem> {
    let provider = provider(&state)?;
    let origin = state.signin()?.origin.clone();
    let taken = match answer.state.as_deref() {
        Some(id) => state.take::<Ceremony>(id, "oidc").await.ok(),
        None => None,
    };
    let Some((invitation, ceremony)) = taken else {
        eprintln!("kontod: sign-in provider: a return without an open ceremony");
        return Ok(back(&origin, "/", vec![], Some(RefusalKind::SigninFailed)));
    };
    match finish(&state, provider, &headers, &answer, invitation, &ceremony).await {
        Ok(cookie) => Ok(back(&origin, &ceremony.path, vec![cookie], None)),
        Err(Failed(kind, why)) => {
            eprintln!("kontod: sign-in provider: {why}");
            Ok(back(&origin, &ceremony.path, vec![], Some(kind)))
        }
    }
}

async fn finish(
    state: &AppState,
    provider: &Provider,
    headers: &HeaderMap,
    answer: &Return,
    invitation: Option<String>,
    ceremony: &Ceremony,
) -> Result<String, Failed> {
    if binding_cookie(headers).is_none_or(|b| hash(&b) != ceremony.binding) {
        return Err(failed("the return reached another browser than the start"));
    }
    if let Some(error) = &answer.error {
        let kind = if error == "access_denied" {
            RefusalKind::SigninCancelled
        } else {
            RefusalKind::SigninFailed
        };
        return Err(Failed(kind, format!("the provider answered {error:?}")));
    }
    let now = state.transport();
    let metadata = provider.metadata(now).await.map_err(failed)?;
    // A mix-up defence: the response names its issuer [RFC 9207 § 2.4].
    let iss_required = metadata.authorization_response_iss_parameter_supported;
    if answer
        .iss
        .as_deref()
        .map_or(iss_required, |iss| iss != provider.config.issuer)
    {
        return Err(failed("the return names another issuer, or none"));
    }
    let code = answer
        .code
        .as_deref()
        .ok_or_else(|| failed("a return without a code"))?;
    let token = provider
        .exchange(&metadata, code, &ceremony.verifier)
        .await
        .map_err(|e| failed(format!("the code exchange failed: {e}")))?;
    let expected = Expected {
        issuer: &provider.config.issuer,
        client_id: &provider.config.client_id,
        nonce: &ceremony.nonce,
        fresh_since: ceremony.fresh.then_some(ceremony.started),
    };
    let login = verify(provider, &token, &expected, now)
        .await
        .map_err(|e| failed(format!("the ID token: {e}")))?;
    state
        .sign_in_with(&provider.config.issuer, login, invitation)
        .await
}

impl AppState {
    /// Sign a verified login in: its linked person, or a new person linked by the
    /// invitation. Returns the session cookie.
    async fn sign_in_with(
        &self,
        issuer: &str,
        login: Login,
        invitation: Option<String>,
    ) -> Result<String, Failed> {
        let db = |e: sqlx::Error| failed(format!("database: {e}"));
        let now = self.now().unix_timestamp();
        let (token_hash, cookie, expires) = self.new_session().map_err(|_| failed("random"))?;
        let session = NewSession {
            hash: token_hash,
            expires,
            method: "oidc",
            // How long ago the provider saw the customer, on the sessions' own clock; a
            // provider clock ahead of kontod's must not lengthen the confirmation.
            authenticated: login
                .auth_time
                .map_or(0, |t| now - (self.transport() - t).max(0)),
        };
        let invitation = match invitation {
            Some(hash) => Some(
                self.store
                    .invitation(&hash)
                    .await
                    .map_err(db)?
                    .filter(|i| i.ended.is_none() && i.expires > now)
                    .ok_or_else(|| Failed(RefusalKind::InvitationInvalid, "invitation".into()))?,
            ),
            None => None,
        };
        let linked = self
            .store
            .identity(issuer, &login.subject)
            .await
            .map_err(db)?;
        match (linked, invitation) {
            (Some(link), invitation) => {
                if let Some(invitation) = invitation {
                    self.join(&link, invitation, now).await?;
                }
                self.store
                    .signed_in_with(&link, &session, now)
                    .await
                    .map_err(db)?;
            }
            (None, Some(invitation)) => {
                let registration = Registration {
                    invitation,
                    person: Uuid::from_bytes(random::<16>().map_err(|_| failed("random"))?)
                        .to_string(),
                    new_person: true,
                    credential: Some(NewCredential::Identity {
                        id: hex(&random::<16>().map_err(|_| failed("random"))?),
                        issuer: issuer.to_owned(),
                        subject: login.subject,
                    }),
                    session: Some(session),
                    now,
                };
                if !self.store.register(&registration).await.map_err(db)? {
                    return Err(Failed(
                        RefusalKind::InvitationInvalid,
                        "the invitation or the login was taken meanwhile".into(),
                    ));
                }
            }
            (None, None) => {
                return Err(Failed(
                    RefusalKind::SigninUnlinked,
                    "a login no person is linked to, without an invitation".into(),
                ));
            }
        }
        Ok(cookie)
    }

    /// Add an invitation's grant to a linked person.
    async fn join(
        &self,
        link: &IdentityRow,
        invitation: crate::store::Invitation,
        now: i64,
    ) -> Result<(), Failed> {
        let registration = Registration {
            invitation,
            person: link.person.clone(),
            new_person: false,
            credential: None,
            session: None,
            now,
        };
        match self.store.register(&registration).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(Failed(
                RefusalKind::InvitationInvalid,
                "the invitation was used meanwhile".into(),
            )),
            Err(e) => Err(failed(format!("database: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(value: Value) -> Claims {
        serde_json::from_value(value).unwrap()
    }

    const NOW: i64 = 1_800_000_000;

    fn good() -> Value {
        json!({
            "iss": "https://login.example",
            "sub": "248289761001",
            "aud": "konto",
            "exp": NOW + 300,
            "nonce": "n-0S6",
            "auth_time": NOW - 10,
        })
    }

    fn expected(fresh_since: Option<i64>) -> Expected<'static> {
        Expected {
            issuer: "https://login.example",
            client_id: "konto",
            nonce: "n-0S6",
            fresh_since,
        }
    }

    fn with(key: &str, value: Value) -> Claims {
        let mut v = good();
        if value.is_null() {
            v.as_object_mut().unwrap().remove(key);
        } else {
            v[key] = value;
        }
        claims(v)
    }

    #[test]
    fn a_token_for_konto_from_the_issuer_with_the_nonce_is_a_login() {
        let login = check(claims(good()), &expected(None), NOW).unwrap();
        assert_eq!(login.subject, "248289761001");
        assert_eq!(login.auth_time, Some(NOW - 10));
        let many = with("aud", json!(["konto", "other"]));
        assert!(
            check(many, &expected(None), NOW).is_err(),
            "several audiences need azp"
        );
        let mut v = good();
        v["aud"] = json!(["konto", "other"]);
        v["azp"] = json!("konto");
        assert!(check(claims(v), &expected(None), NOW).is_ok());
    }

    #[test]
    fn every_claim_check_refuses() {
        for (key, value, why) in [
            ("iss", json!("https://evil.example"), "another issuer"),
            ("aud", json!("other"), "another audience"),
            ("azp", json!("other"), "another authorized party"),
            ("exp", json!(NOW - LEEWAY), "expired"),
            ("nonce", json!("replayed"), "another nonce"),
            ("nonce", Value::Null, "another nonce"),
            ("sub", json!(""), "no usable subject"),
        ] {
            assert_eq!(
                check(with(key, value), &expected(None), NOW).unwrap_err(),
                why,
                "{key}"
            );
        }
        assert!(check(with("exp", json!(NOW - LEEWAY + 1)), &expected(None), NOW).is_ok());
    }

    #[test]
    fn a_confirmation_needs_an_auth_time_after_its_start() {
        let started = NOW - 30;
        assert!(check(claims(good()), &expected(Some(started)), NOW).is_ok());
        for auth_time in [Value::Null, json!(started - LEEWAY - 1)] {
            assert_eq!(
                check(with("auth_time", auth_time), &expected(Some(started)), NOW).unwrap_err(),
                "no fresh authentication"
            );
        }
    }

    #[test]
    fn only_asymmetric_algorithms_are_allowed() {
        for alg in [Algorithm::HS256, Algorithm::HS384, Algorithm::HS512] {
            assert!(!allowed(alg), "{alg:?}");
        }
        for alg in [
            Algorithm::RS256,
            Algorithm::PS256,
            Algorithm::ES256,
            Algorithm::EdDSA,
        ] {
            assert!(allowed(alg), "{alg:?}");
        }
        assert!(
            jsonwebtoken::decode_header("eyJhbGciOiJub25lIn0.e30.").is_err(),
            "alg none is not even a header"
        );
    }

    #[test]
    fn a_shared_secret_key_is_never_picked() {
        let keys: JwkSet = serde_json::from_value(json!({ "keys": [
            { "kty": "oct", "kid": "k", "k": "c2VjcmV0" }
        ]}))
        .unwrap();
        let mut header = jsonwebtoken::Header::new(Algorithm::RS256);
        header.kid = Some("k".into());
        assert!(pick(&keys, &header).is_none());
    }

    #[test]
    fn a_return_path_stays_on_the_origin() {
        for path in ["/", "/kunden/", "/kunden/?tab=1"] {
            assert_eq!(return_path(path).unwrap(), path);
        }
        let long = format!("/{}", "a".repeat(MAX_PATH));
        for path in [
            "//evil.example/",
            "/\\evil.example",
            "https://evil.example/",
            "evil",
            "/a\nb",
            "/#x",
            long.as_str(),
        ] {
            assert!(return_path(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn basic_credentials_are_form_encoded() {
        assert_eq!(form_encode("konto client"), "konto+client");
        assert_eq!(form_encode("a:b%c"), "a%3Ab%25c");
    }
}
