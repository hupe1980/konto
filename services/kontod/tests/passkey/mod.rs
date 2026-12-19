//! A passkey device and a browser, for tests: real ceremonies with an independent client
//! and authenticator (1Password's `passkey` crates) against kontod's routes.

#![allow(dead_code, reason = "each test binary uses a different part")]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use passkey_authenticator::{
    Authenticator, CredentialStore, DiscoverabilitySupport, StoreInfo, UiHint, UserCheck,
    UserValidationMethod,
};
use passkey_client::{Client, DefaultClientData};
use passkey_crypto::AvailableBackend;
use passkey_types::{Passkey, ctap2, webauthn};
use serde_json::{Value, json};
use tower::ServiceExt;
use webauthn_rs::prelude::Url;

use crate::common::{ORIGIN, TOKEN_A, call};

/// A person at their device who always confirms with their fingerprint.
pub struct Verified;

#[async_trait::async_trait]
impl UserValidationMethod for Verified {
    type PasskeyItem = Passkey;

    async fn check_user<'a>(
        &self,
        _hint: UiHint<'a, Passkey>,
        _presence: bool,
        _verification: bool,
    ) -> Result<UserCheck, ctap2::Ctap2Error> {
        Ok(UserCheck {
            presence: true,
            verification: true,
        })
    }

    fn is_presence_enabled(&self) -> bool {
        true
    }

    fn is_verification_enabled(&self) -> Option<bool> {
        Some(true)
    }
}

/// A passkey manager: it finds a site's passkeys by the site alone, as sign-in without a
/// name needs. (The crate's `MemoryStore` finds them only by id.)
#[derive(Default)]
pub struct Keychain(Vec<Passkey>);

#[async_trait::async_trait]
impl CredentialStore for Keychain {
    type PasskeyItem = Passkey;

    async fn find_credentials(
        &self,
        ids: Option<&[webauthn::PublicKeyCredentialDescriptor]>,
        rp_id: &str,
        _user_handle: Option<&[u8]>,
    ) -> Result<Vec<Passkey>, ctap2::StatusCode> {
        let found: Vec<Passkey> = self
            .0
            .iter()
            .filter(|p| p.rp_id == rp_id)
            .filter(|p| {
                ids.is_none_or(|ids| ids.is_empty() || ids.iter().any(|d| d.id == p.credential_id))
            })
            .cloned()
            .collect();
        if found.is_empty() {
            Err(ctap2::Ctap2Error::NoCredentials.into())
        } else {
            Ok(found)
        }
    }

    async fn save_credential(
        &mut self,
        cred: Passkey,
        _user: ctap2::make_credential::PublicKeyCredentialUserEntity,
        _rp: ctap2::make_credential::PublicKeyCredentialRpEntity,
        _options: ctap2::make_credential::Options,
    ) -> Result<(), ctap2::StatusCode> {
        self.0.push(cred);
        Ok(())
    }

    async fn update_credential(&mut self, cred: &Passkey) -> Result<(), ctap2::StatusCode> {
        for p in &mut self.0 {
            if p.credential_id == cred.credential_id {
                *p = cred.clone();
            }
        }
        Ok(())
    }

    async fn get_info(&self) -> StoreInfo {
        StoreInfo {
            discoverability: DiscoverabilitySupport::Full,
        }
    }
}

/// A phone with a passkey manager, opened at one origin.
pub struct Device {
    client: Client<Keychain, Verified, AvailableBackend, public_suffix::PublicSuffixList, ()>,
    origin: Url,
}

impl Device {
    pub fn at(origin: &str) -> Self {
        Self {
            client: Client::new(Authenticator::new(
                ctap2::Aaguid::new_empty(),
                Keychain::default(),
                Verified,
                AvailableBackend,
            )),
            origin: Url::parse(origin).unwrap(),
        }
    }

    pub fn new() -> Self {
        Self::at(ORIGIN)
    }

    /// `navigator.credentials.create` with the server's options, as `toJSON()` sends it.
    pub async fn create(&mut self, options: &Value) -> Value {
        let options: webauthn::CredentialCreationOptions =
            serde_json::from_value(options.clone()).unwrap();
        let created = self
            .client
            .register(&self.origin, options, DefaultClientData)
            .await
            .unwrap();
        serde_json::to_value(created).unwrap()
    }

    /// `navigator.credentials.get` with the server's options.
    pub async fn get(&mut self, options: &Value) -> Value {
        let options: webauthn::CredentialRequestOptions =
            serde_json::from_value(options.clone()).unwrap();
        let got = self
            .client
            .authenticate(&self.origin, options, DefaultClientData)
            .await
            .unwrap();
        serde_json::to_value(got).unwrap()
    }
}

/// A browser call: the session cookie and the page's origin, as a browser sends them.
pub async fn web(
    app: &Router,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    body: Option<&Value>,
) -> (StatusCode, Value, HeaderMap) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, format!("theme=dark; {c}"));
    }
    if let Some(o) = origin {
        req = req.header(header::ORIGIN, o);
    }
    // As the portal does: a change names the tag of the state it read.
    if let Some(source) = crate::common::tag_source(method, path) {
        let mut read = Request::get(&source);
        if let Some(c) = cookie {
            read = read.header(header::COOKIE, c);
        }
        let answer = app
            .clone()
            .oneshot(read.body(Body::empty()).unwrap())
            .await
            .unwrap();
        if let Some(tag) = answer.headers().get(header::ETAG) {
            req = req.header(header::IF_MATCH, tag.clone());
        }
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (parts.status, value, parts.headers)
}

pub fn session(headers: &HeaderMap) -> String {
    let set = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

/// A clerk's holder invitation for `account`.
pub async fn invite(app: &Router, account: &str) -> String {
    let (status, body, _) = call(
        app,
        "POST",
        &format!("/v1/accounts/{account}/invitations"),
        Some(TOKEN_A),
        Some(&json!({ "name": "Erika Muster" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["code"].as_str().unwrap().to_owned()
}

/// Set up a passkey with an invitation; the session cookie and the answer.
pub async fn register(app: &Router, device: &mut Device, code: &str) -> (String, Value, HeaderMap) {
    let (status, start, _) = web(
        app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{start}");
    assert_eq!(
        start["options"]["publicKey"]["authenticatorSelection"]["residentKey"],
        "required"
    );
    let credential = device.create(&start["options"]).await;
    let (status, me, headers) = web(
        app,
        "POST",
        "/v1/signin/register/finish",
        None,
        Some(ORIGIN),
        Some(&json!({ "ceremony": start["ceremony"], "credential": credential })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    (session(&headers), me, headers)
}

/// Start a sign-in and let the device answer it: `(ceremony, credential)`.
pub async fn answer(app: &Router, device: &mut Device) -> (Value, Value) {
    let (status, start, _) = web(app, "POST", "/v1/signin", None, Some(ORIGIN), None).await;
    assert_eq!(status, StatusCode::OK, "{start}");
    assert!(start["options"].get("mediation").is_none());
    assert!(
        start["options"]["publicKey"]
            .get("allowCredentials")
            .is_none_or(|a| a.as_array().is_some_and(Vec::is_empty)),
        "a discoverable sign-in names no credential"
    );
    let credential = device.get(&start["options"]).await;
    (start["ceremony"].clone(), credential)
}

pub async fn finish(
    app: &Router,
    ceremony: &Value,
    credential: &Value,
) -> (StatusCode, Value, HeaderMap) {
    web(
        app,
        "POST",
        "/v1/signin/finish",
        None,
        Some(ORIGIN),
        Some(&json!({ "ceremony": ceremony, "credential": credential })),
    )
    .await
}

pub async fn sign_in(app: &Router, device: &mut Device) -> String {
    let (ceremony, credential) = answer(app, device).await;
    let (status, me, headers) = finish(app, &ceremony, &credential).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    session(&headers)
}

pub async fn read(app: &Router, cookie: &str, path: &str) -> (StatusCode, Value) {
    let (status, body, _) = web(app, "GET", path, Some(cookie), None, None).await;
    (status, body)
}

pub fn kind(body: &Value) -> &str {
    body["type"].as_str().unwrap_or_default()
}
