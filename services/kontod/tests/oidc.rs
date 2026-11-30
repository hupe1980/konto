//! Sign-in with the operator's OpenID Connect provider, end to end: kontod's routes against
//! a provider on a loopback port, the browser played by the test, on a test clock.

mod common;

mod passkey;

mod browser;

use std::sync::Arc;

use axum::Router;
use axum::http::{StatusCode, header};
use browser::{Started, back, start};
use common::idp::{self, Shared, Signer};
use common::{A, ACCOUNT, ORIGIN, TOKEN_A, TOKEN_B, call, holder, ok, service_on, sqlite};
use kontod::Store;
use kontod::state::TestClock;
use passkey::{invite, kind, read, web};
use serde_json::{Value, json};
use sqlx::Row as _;

/// One thing the provider gets wrong.
type Fault = Box<dyn Fn(&mut idp::Faults)>;

struct Setup {
    app: Router,
    store: Store,
    clock: Arc<TestClock>,
    idp: Arc<Shared>,
}

async fn setup(url: &str) -> Setup {
    let clock = Arc::new(TestClock::new(
        time::OffsetDateTime::from_unix_timestamp(1_803_891_600).unwrap(),
    ));
    let idp = idp::start(clock.clone()).await;
    let (app, store) = service_on(
        url,
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
            ("KONTO_SIGNIN_OIDC_ISSUER", &idp.issuer),
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", idp::CLIENT_ID),
            ("KONTO_SIGNIN_OIDC_CLIENT_SECRET", idp::CLIENT_SECRET),
            ("KONTO_SIGNIN_OIDC_NAME", "Stadtwerke-Login"),
        ],
        clock.clone(),
    )
    .await;
    Setup {
        app,
        store,
        clock,
        idp,
    }
}

/// The person at the provider: signs in as `sub`, or cancels. Returns the path and query
/// the browser is sent back to on konto's origin.
async fn at_provider(started: &Started, sub: Option<&str>) -> String {
    let mut form: Vec<(String, String)> = started.url.query_pairs().into_owned().collect();
    match sub {
        Some(sub) => form.push(("sub".into(), sub.into())),
        None => form.push(("cancel".into(), "1".into())),
    }
    let mut authorize = started.url.clone();
    authorize.set_query(None);
    let answer = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(authorize)
        .form(&form)
        .send()
        .await
        .unwrap();
    let location = answer.headers()[header::LOCATION].to_str().unwrap();
    location
        .strip_prefix(ORIGIN)
        .expect("the provider sends the browser back to konto")
        .to_owned()
}

/// A whole sign-in as `sub`; where the browser lands and the session cookie.
async fn login(s: &Setup, sub: &str, body: &Value) -> (String, Option<String>) {
    let started = start(&s.app, body).await;
    let path = at_provider(&started, Some(sub)).await;
    back(&s.app, &path, Some(&started.binding)).await
}

fn portal(fragment: &str) -> String {
    format!("{ORIGIN}/portal/{fragment}")
}

async fn the_login_links_with_an_invitation_and_then_signs_in_alone(s: &Setup) {
    let code = invite(&s.app, ACCOUNT).await;
    let started = start(&s.app, &json!({ "invitation": code, "path": "/portal/" })).await;
    let query: std::collections::HashMap<_, _> = started.url.query_pairs().into_owned().collect();
    assert_eq!(
        query["scope"], "openid",
        "nothing but the subject is asked for"
    );
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["response_type"], "code");
    assert_eq!(
        query["redirect_uri"],
        format!("{ORIGIN}/v1/signin/oidc/callback")
    );
    assert!(query["nonce"].len() >= 22 && query["code_challenge"].len() == 43);
    assert!(!query.contains_key("prompt") && !query.contains_key("max_age"));

    let path = at_provider(&started, Some("erika-1")).await;
    let (location, session) = back(&s.app, &path, Some(&started.binding)).await;
    assert_eq!(location, portal(""));
    let session = session.expect("linking starts a session");
    let me = read(&s.app, &session, "/v1/me").await.1;
    assert_eq!(
        me["name"], "Erika Muster",
        "the invitation's name, not the provider's"
    );
    assert_eq!(me["accounts"][0]["account"], ACCOUNT);
    assert_eq!(me["signin"]["method"], "oidc");
    assert_eq!(me["signin"]["confirmed_until"], "2027-03-01T09:15:00Z");
    let overview = format!("/v1/accounts/{ACCOUNT}/overview");
    assert_eq!(read(&s.app, &session, &overview).await.0, StatusCode::OK);
    assert_eq!(
        read(&s.app, &session, "/v1/accounts/VK-9999999/overview")
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // The same login again, without a code.
    let (location, again) = login(s, "erika-1", &json!({ "path": "/portal/" })).await;
    assert_eq!(location, portal(""));
    assert_eq!(
        read(&s.app, &again.unwrap(), &overview).await.0,
        StatusCode::OK
    );

    // The invitation is used up: a second login cannot take it.
    let started = start(&s.app, &json!({ "path": "/" })).await;
    let path = at_provider(&started, Some("mallory")).await;
    let (location, none) = back(&s.app, &path, Some(&started.binding)).await;
    assert_eq!(location, format!("{ORIGIN}/#signin_error=signin_unlinked"));
    assert!(none.is_none());
    let (status, refused, _) = web(
        &s.app,
        "POST",
        "/v1/signin/oidc",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_eq!(
        (status, kind(&refused)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:invitation_invalid"
        )
    );

    // Of the provider konto keeps the issuer and the subject; no e-mail, name or token.
    for table in ["identities", "sessions", "ceremonies", "people"] {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT * FROM {table}")))
            .fetch_all(s.store.pool())
            .await
            .unwrap();
        for row in rows {
            for i in 0..row.len() {
                let text: Option<String> = row.try_get(i).ok().flatten();
                let text = text.unwrap_or_default();
                assert!(
                    !text.contains("@example.org") && !text.contains("eyJ"),
                    "{table}: {text}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_login_links_with_an_invitation_and_then_signs_in_alone() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    the_login_links_with_an_invitation_and_then_signs_in_alone(&s).await;
}

#[tokio::test]
async fn an_unlinked_login_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    // The token claims a holder's e-mail address; konto does not read it.
    s.idp.fault(|f| {
        f.claims
            .insert("email".into(), json!("erika@stadtwerke.example"));
    });
    let (location, session) = login(&s, "someone", &json!({ "path": "/portal/" })).await;
    assert_eq!(location, portal("#signin_error=signin_unlinked"));
    assert!(session.is_none());
    let people: i64 = sqlx::query("SELECT COUNT(*) FROM people")
        .fetch_one(s.store.pool())
        .await
        .unwrap()
        .get(0);
    let links: i64 = sqlx::query("SELECT COUNT(*) FROM identities")
        .fetch_one(s.store.pool())
        .await
        .unwrap()
        .get(0);
    assert_eq!((people, links), (0, 0));
}

#[tokio::test]
async fn every_forged_or_foreign_return_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    let invitation = || async { invite(&s.app, ACCOUNT).await };
    let failed = portal("#signin_error=signin_failed");

    let mut cases: Vec<(&str, Fault)> = vec![
        ("a foreign key", Box::new(|f| f.signer = Signer::Foreign)),
        (
            "another key under the published id",
            Box::new(|f| f.signer = Signer::SameKidOtherKey),
        ),
        (
            "HS256 with the public key",
            Box::new(|f| f.signer = Signer::SharedSecret),
        ),
        (
            "another client",
            Box::new(|f| {
                f.claims.insert("aud".into(), json!("other"));
            }),
        ),
        (
            "two audiences, another azp",
            Box::new(|f| {
                f.claims.insert("aud".into(), json!(["konto", "other"]));
                f.claims.insert("azp".into(), json!("other"));
            }),
        ),
        (
            "expired 61 seconds ago",
            Box::new(|f| {
                f.claims.insert("exp".into(), json!(1_803_891_600 - 61));
            }),
        ),
        (
            "another nonce",
            Box::new(|f| {
                f.claims.insert("nonce".into(), json!("replayed"));
            }),
        ),
        (
            "another issuer",
            Box::new(|f| {
                f.claims.insert("iss".into(), json!("https://evil.example"));
            }),
        ),
        (
            "a refused code",
            Box::new(|f| f.token = idp::Token::Refuses),
        ),
        (
            "another iss",
            Box::new(|f| f.iss = idp::Iss::Other("https://evil.example".into())),
        ),
    ];
    for (why, fault) in cases.drain(..) {
        *s.idp.faults.lock().unwrap() = idp::Faults::default();
        s.idp.fault(|f| fault(f));
        let (location, session) = login(
            &s,
            "erika",
            &json!({ "invitation": invitation().await, "path": "/portal/" }),
        )
        .await;
        assert_eq!(location, failed, "{why}");
        assert!(session.is_none(), "{why}");
    }
    *s.idp.faults.lock().unwrap() = idp::Faults::default();
    let links: i64 = sqlx::query("SELECT COUNT(*) FROM identities")
        .fetch_one(s.store.pool())
        .await
        .unwrap()
        .get(0);
    assert_eq!(links, 0, "no refused return linked anything");
}

#[tokio::test]
async fn a_return_is_bound_to_its_issuer_its_browser_and_five_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    let invitation = || async { invite(&s.app, ACCOUNT).await };
    let failed = portal("#signin_error=signin_failed");

    // A provider that announces `iss` in its responses must send it (RFC 9207). Its
    // metadata is read anew after an hour.
    s.clock.advance(time::Duration::seconds(3601));
    s.idp.fault(|f| {
        f.announce_iss = true;
        f.iss = idp::Iss::Missing;
    });
    let (location, session) = login(
        &s,
        "erika",
        &json!({ "invitation": invitation().await, "path": "/portal/" }),
    )
    .await;
    assert_eq!(
        (location, session),
        (failed.clone(), None),
        "iss announced, none sent"
    );
    *s.idp.faults.lock().unwrap() = idp::Faults::default();
    s.idp.fault(|f| f.announce_iss = true);
    s.clock.advance(time::Duration::seconds(3601));
    let (location, session) = login(
        &s,
        "erika",
        &json!({ "invitation": invitation().await, "path": "/portal/" }),
    )
    .await;
    assert_eq!(location, portal(""), "iss announced and sent");
    assert!(session.is_some());
    *s.idp.faults.lock().unwrap() = idp::Faults::default();
    s.clock.advance(time::Duration::seconds(3601));
    sqlx::query("DELETE FROM identities")
        .execute(s.store.pool())
        .await
        .unwrap();

    // Another browser, or none, cannot finish the ceremony; and it finishes once.
    let started = start(
        &s.app,
        &json!({ "invitation": invitation().await, "path": "/portal/" }),
    )
    .await;
    let path = at_provider(&started, Some("erika")).await;
    let other = start(&s.app, &json!({})).await;
    assert_eq!(
        back(&s.app, &path, Some(&other.binding)).await,
        (failed.clone(), None)
    );
    let started = start(
        &s.app,
        &json!({ "invitation": invitation().await, "path": "/portal/" }),
    )
    .await;
    let path = at_provider(&started, Some("erika")).await;
    assert_eq!(back(&s.app, &path, None).await, (failed.clone(), None));
    let started = start(
        &s.app,
        &json!({ "invitation": invitation().await, "path": "/portal/" }),
    )
    .await;
    let path = at_provider(&started, Some("erika")).await;
    assert!(
        back(&s.app, &path, Some(&started.binding))
            .await
            .1
            .is_some()
    );
    assert_eq!(
        back(&s.app, &path, Some(&started.binding)).await,
        (format!("{ORIGIN}/#signin_error=signin_failed"), None),
        "a ceremony finishes once"
    );

    // A ceremony older than 5 minutes is gone.
    let started = start(&s.app, &json!({ "path": "/portal/" })).await;
    let path = at_provider(&started, Some("erika")).await;
    s.clock.advance(time::Duration::seconds(301));
    assert_eq!(
        back(&s.app, &path, Some(&started.binding)).await,
        (format!("{ORIGIN}/#signin_error=signin_failed"), None)
    );
}

#[tokio::test]
async fn a_provider_naming_another_issuer_or_unreachable_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    s.idp
        .fault(|f| f.discovery_issuer = Some("https://evil.example".into()));
    let (status, refused, _) = web(
        &s.app,
        "POST",
        "/v1/signin/oidc",
        None,
        Some(ORIGIN),
        Some(&json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(kind(&refused), "urn:konto:refusal:signin_unavailable");

    let clock = Arc::new(TestClock::new(time::OffsetDateTime::UNIX_EPOCH));
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let (app, _) = service_on(
        &sqlite(&dir).replace("konto.db", "other.db"),
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
            ("KONTO_SIGNIN_OIDC_ISSUER", &issuer),
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", "konto"),
            ("KONTO_SIGNIN_OIDC_CLIENT_SECRET", "x"),
        ],
        clock,
    )
    .await;
    let (status, refused, _) = web(
        &app,
        "POST",
        "/v1/signin/oidc",
        None,
        Some(ORIGIN),
        Some(&json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{refused}");
    // Passkeys keep working.
    let (status, _, _) = web(&app, "POST", "/v1/signin", None, Some(ORIGIN), None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_cancel_or_a_foreign_path_goes_nowhere_else() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    let started = start(&s.app, &json!({ "path": "/portal/" })).await;
    let path = at_provider(&started, None).await;
    assert!(
        path.contains("error_description="),
        "the provider sent markup along"
    );
    assert_eq!(
        back(&s.app, &path, Some(&started.binding)).await,
        (portal("#signin_error=signin_cancelled"), None)
    );
    for path in [
        "//evil.example/",
        "/\\evil.example",
        "https://evil.example/",
        "/a\nb",
        "/#x",
    ] {
        let (status, refused, _) = web(
            &s.app,
            "POST",
            "/v1/signin/oidc",
            None,
            Some(ORIGIN),
            Some(&json!({ "path": path })),
        )
        .await;
        assert_eq!(kind(&refused), "urn:konto:refusal:invalid_text", "{path}");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // A return without any ceremony goes to the origin's root.
    let (location, _) = back(
        &s.app,
        "/v1/signin/oidc/callback?code=x&state=unknown",
        None,
    )
    .await;
    assert_eq!(location, format!("{ORIGIN}/#signin_error=signin_failed"));
}

async fn put_payment(s: &Setup, cookie: &str) -> (StatusCode, Value) {
    let body = json!({
        "method": "direct_debit",
        "iban": "DE89 3704 0044 0532 0130 00",
        "account_holder": "Erika Muster",
        "agree": true,
    });
    let (status, answer, _) = web(
        &s.app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payment"),
        Some(cookie),
        Some(ORIGIN),
        Some(&body),
    )
    .await;
    (status, answer)
}

#[tokio::test]
async fn a_change_needs_a_fresh_login_at_the_provider() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    holder(&s.app).await;
    let code = invite(&s.app, ACCOUNT).await;
    let (_, session) = login(&s, "erika", &json!({ "invitation": code })).await;
    let session = session.unwrap();
    s.clock.advance(time::Duration::minutes(16));
    let (status, refused) = put_payment(&s, &session).await;
    assert_eq!(
        kind(&refused),
        "urn:konto:refusal:reauth_required",
        "{refused}"
    );
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("erneuten Anmeldung")
    );

    // A silent single sign-on is not a confirmation: the provider's login is 16 minutes old.
    s.idp.fault(|f| {
        f.claims.insert("auth_time".into(), json!(1_803_891_600));
    });
    let (_, silent) = login(&s, "erika", &json!({})).await;
    let (status, _) = put_payment(&s, &silent.unwrap()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // A confirmation whose token says no fresh login is refused.
    let started = start(&s.app, &json!({ "fresh": true, "path": "/portal/" })).await;
    let query: std::collections::HashMap<_, _> = started.url.query_pairs().into_owned().collect();
    assert_eq!(
        (query["prompt"].as_str(), query["max_age"].as_str()),
        ("login", "0")
    );
    let path = at_provider(&started, Some("erika")).await;
    assert_eq!(
        back(&s.app, &path, Some(&started.binding)).await,
        (portal("#signin_error=signin_failed"), None)
    );
    s.idp.fault(|f| {
        f.claims.insert("auth_time".into(), Value::Null);
    });
    let (location, none) = login(&s, "erika", &json!({ "fresh": true, "path": "/portal/" })).await;
    assert_eq!(
        (location, none),
        (portal("#signin_error=signin_failed"), None)
    );

    // A fresh login confirms.
    s.idp.fault(|f| f.claims.clear());
    let (location, fresh) = login(&s, "erika", &json!({ "fresh": true, "path": "/portal/" })).await;
    assert_eq!(location, portal(""));
    let (status, saved) = put_payment(&s, &fresh.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

#[tokio::test]
async fn signing_out_names_the_providers_logout() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    let code = invite(&s.app, ACCOUNT).await;
    let (_, session) = login(&s, "erika", &json!({ "invitation": code })).await;
    let session = session.unwrap();
    let (status, answer, _) = web(
        &s.app,
        "POST",
        "/v1/signout",
        Some(&session),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let logout = reqwest::Url::parse(answer["end_session"].as_str().unwrap()).unwrap();
    assert_eq!(logout.path(), "/logout");
    let query: std::collections::HashMap<_, _> = logout.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], "konto");
    assert_eq!(query["post_logout_redirect_uri"], format!("{ORIGIN}/"));
    assert_eq!(
        read(&s.app, &session, "/v1/me").await.0,
        StatusCode::UNAUTHORIZED
    );

    let methods = ok(&s.app, "GET", "/v1/signin", None).await;
    assert_eq!(
        methods,
        json!({ "methods": ["oidc", "passkey"], "oidc": { "name": "Stadtwerke-Login" } })
    );
}

#[tokio::test]
async fn a_clerk_sees_and_removes_a_link_and_erasure_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    holder(&s.app).await;
    let code = invite(&s.app, ACCOUNT).await;
    let (_, session) = login(&s, "erika", &json!({ "invitation": code })).await;
    let session = session.unwrap();
    let access = ok(
        &s.app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/access"),
        None,
    )
    .await;
    let link = &access["people"][0]["identities"][0];
    assert_eq!(link["issuer"], s.idp.issuer.as_str());
    assert!(
        link["created"].is_string() && link["used"].is_string(),
        "{link}"
    );
    assert!(
        !access.to_string().contains("\"erika\""),
        "no subject in the answer"
    );
    let id = link["id"].as_str().unwrap().to_owned();

    let (status, _, _) = call(
        &s.app,
        "DELETE",
        &format!("/v1/identities/{id}"),
        Some(TOKEN_B),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another creditor's clerk");
    let (status, _, _) = call(
        &s.app,
        "DELETE",
        &format!("/v1/identities/{id}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        read(&s.app, &session, "/v1/me").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (location, none) = login(&s, "erika", &json!({ "path": "/portal/" })).await;
    assert_eq!(
        (location, none),
        (portal("#signin_error=signin_unlinked"), None)
    );

    // Linked again, then the account is erased: the person goes, and their link with them.
    let code = invite(&s.app, ACCOUNT).await;
    assert!(
        login(&s, "erika", &json!({ "invitation": code }))
            .await
            .1
            .is_some()
    );
    let (status, _, _) = call(
        &s.app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/erasure"),
        Some(TOKEN_A),
        Some(&json!({ "basis": "request" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let links: i64 = sqlx::query("SELECT COUNT(*) FROM identities")
        .fetch_one(s.store.pool())
        .await
        .unwrap()
        .get(0);
    assert_eq!(links, 0);
}

#[tokio::test]
async fn keys_are_read_again_for_an_unknown_key_at_most_once_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    s.idp.fault(|f| f.signer = Signer::Foreign);
    for _ in 0..3 {
        let code = invite(&s.app, ACCOUNT).await;
        login(&s, "erika", &json!({ "invitation": code })).await;
    }
    assert_eq!(
        *s.idp.key_reads.lock().unwrap(),
        1,
        "read once, then not within the minute"
    );
    s.clock.advance(time::Duration::seconds(61));
    let code = invite(&s.app, ACCOUNT).await;
    login(&s, "erika", &json!({ "invitation": code })).await;
    assert_eq!(*s.idp.key_reads.lock().unwrap(), 2);
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures how long kontod waits"
)]
async fn a_slow_or_oversized_provider_is_cut_off() {
    let dir = tempfile::tempdir().unwrap();
    let s = setup(&sqlite(&dir)).await;
    s.idp.fault(|f| f.huge = true);
    let (status, refused, _) = web(
        &s.app,
        "POST",
        "/v1/signin/oidc",
        None,
        Some(ORIGIN),
        Some(&json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{refused}");

    *s.idp.faults.lock().unwrap() = idp::Faults::default();
    let started = start(&s.app, &json!({ "path": "/portal/" })).await;
    let path = at_provider(&started, Some("erika")).await;
    s.idp.fault(|f| f.token = idp::Token::Hangs);
    let begun = std::time::Instant::now();
    let (location, session) = back(&s.app, &path, Some(&started.binding)).await;
    assert_eq!(
        (location, session),
        (portal("#signin_error=signin_failed"), None)
    );
    let waited = begun.elapsed();
    assert!(waited < std::time::Duration::from_secs(15), "{waited:?}");
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_provider_path_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(&url).await.unwrap();
    for table in kontod::store::TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;
    let s = setup(&url).await;
    the_login_links_with_an_invitation_and_then_signs_in_alone(&s).await;
}
