//! Interop with a provider konto does not control: Keycloak in a container
//! (`just test-idp`), driven through its own login form. Skipped without
//! `KONTO_TEST_KEYCLOAK`.

mod common;

mod passkey;

mod browser;

use std::sync::Arc;

use axum::http::{StatusCode, header};
use common::{A, ACCOUNT, ORIGIN, service_on, sqlite};
use passkey::{invite, read, web};
use serde_json::json;

/// A browser at Keycloak: its cookies, no redirects followed.
struct AtKeycloak {
    http: reqwest::Client,
    cookies: Vec<String>,
}

impl AtKeycloak {
    fn new() -> Self {
        Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            cookies: vec![],
        }
    }

    fn keep(&mut self, answer: &reqwest::Response) {
        for set in answer.headers().get_all(header::SET_COOKIE) {
            let pair = set.to_str().unwrap().split(';').next().unwrap().to_owned();
            let name = pair.split('=').next().unwrap().to_owned();
            self.cookies.retain(|c| !c.starts_with(&format!("{name}=")));
            self.cookies.push(pair);
        }
    }

    /// Sign in at Keycloak's form; the address it sends the browser back to, on konto's
    /// origin.
    async fn sign_in(&mut self, url: &reqwest::Url) -> String {
        let page = self
            .http
            .get(url.clone())
            .header(header::COOKIE, self.cookies.join("; "))
            .send()
            .await
            .unwrap();
        self.keep(&page);
        assert_eq!(
            page.status(),
            StatusCode::OK,
            "Keycloak shows its login form"
        );
        let html = page.text().await.unwrap();
        let action = html
            .split("action=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("a login form")
            .replace("&amp;", "&");
        let answer = self
            .http
            .post(action)
            .header(header::COOKIE, self.cookies.join("; "))
            .form(&[("username", "erika"), ("password", "erika-password")])
            .send()
            .await
            .unwrap();
        self.keep(&answer);
        assert_eq!(
            answer.status(),
            StatusCode::FOUND,
            "{}",
            answer.text().await.unwrap()
        );
        answer.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .strip_prefix(ORIGIN)
            .expect("back to konto")
            .to_owned()
    }
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the provider for this test comes from the environment"
)]
async fn keycloak_signs_a_customer_in_confirms_and_signs_out() {
    let Ok(base) = std::env::var("KONTO_TEST_KEYCLOAK") else {
        eprintln!("KONTO_TEST_KEYCLOAK not set: skipped");
        return;
    };
    let issuer = format!("{base}/realms/konto");
    let dir = tempfile::tempdir().unwrap();
    // Keycloak signs on its own clock, so kontod reads the system's.
    let (app, _) = service_on(
        &sqlite(&dir),
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
            ("KONTO_SIGNIN_OIDC_ISSUER", &issuer),
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", "konto"),
            ("KONTO_SIGNIN_OIDC_CLIENT_SECRET", "konto-secret"),
        ],
        Arc::new(kontod::state::SystemClock),
    )
    .await;
    let mut keycloak = AtKeycloak::new();

    // Linked with an invitation through Keycloak's own form.
    let code = invite(&app, ACCOUNT).await;
    let started = browser::start(&app, &json!({ "invitation": code, "path": "/" })).await;
    let path = keycloak.sign_in(&started.url).await;
    assert!(
        path.contains("iss="),
        "Keycloak names its issuer (RFC 9207): {path}"
    );
    let (location, session) = browser::back(&app, &path, Some(&started.binding)).await;
    assert_eq!(location, format!("{ORIGIN}/"));
    let session = session.expect("a session");
    let (status, me) = read(&app, &session, "/v1/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["signin"]["method"], "oidc");
    assert_eq!(me["accounts"][0]["account"], ACCOUNT);

    // A fresh login: Keycloak asks again and states when.
    let started = browser::start(&app, &json!({ "fresh": true, "path": "/" })).await;
    let path = keycloak.sign_in(&started.url).await;
    let (location, fresh) = browser::back(&app, &path, Some(&started.binding)).await;
    assert_eq!(
        location,
        format!("{ORIGIN}/"),
        "auth_time after the request"
    );
    let fresh = fresh.expect("a confirmed session");

    // Sign-out names Keycloak's logout with konto's client and return address.
    let (status, out, _) = web(
        &app,
        "POST",
        "/v1/signout",
        Some(&fresh),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let logout = reqwest::Url::parse(out["end_session"].as_str().unwrap()).unwrap();
    assert!(
        logout
            .as_str()
            .starts_with(&format!("{issuer}/protocol/openid-connect/logout"))
    );
    let answer = keycloak.http.get(logout).send().await.unwrap();
    assert!(answer.status().is_success() || answer.status().is_redirection());
}
