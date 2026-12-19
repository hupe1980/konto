//! Customer sign-in end to end: real passkey ceremonies with an independent client and
//! authenticator (1Password's `passkey` crates), against kontod's routes, on a test clock.

mod common;

mod passkey;

use axum::Router;
use axum::http::{StatusCode, header};
use common::{
    A, ACCOUNT, ORIGIN, TOKEN_A, TOKEN_B, call, holder, ok, seal_december, signin_service, sqlite,
};
use kontod::routes::{PUBLIC, ROUTES};
use passkey::{Device, answer, finish, invite, kind, read, register, sign_in, web};
use serde_json::{Value, json};
use sqlx::Row as _;

async fn bill_number(app: &Router) -> String {
    let overview = ok(
        app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await;
    overview["last_bill"]["number"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_holder_sets_up_a_passkey_signs_in_by_tap_and_reads_only_their_account() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    seal_december(&app).await;
    let number = bill_number(&app).await;

    let code = invite(&app, ACCOUNT).await;
    let mut phone = Device::new();
    let (_, me, headers) = register(&app, &mut phone, &code).await;
    assert_eq!(me["name"], "Erika Muster");
    let only = &me["accounts"][0];
    assert_eq!(me["accounts"].as_array().unwrap().len(), 1, "{me}");
    for (field, value) in [
        ("creditor", json!(A)),
        ("account", json!(ACCOUNT)),
        ("kind", json!("holder")),
        ("ends", Value::Null),
    ] {
        assert_eq!(only[field], value, "{field}: {me}");
    }
    assert!(
        only["company"].is_string() && only["open"]["hint_de"].is_string(),
        "{me}"
    );
    let set = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    for attribute in [
        "__Host-konto=",
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
        "Max-Age=28800",
    ] {
        assert!(set.contains(attribute), "{set}");
    }

    // Later, on the same phone: one tap, no name, no number.
    let cookie = sign_in(&app, &mut phone).await;
    let (status, overview) = read(&app, &cookie, &format!("/v1/accounts/{ACCOUNT}/overview")).await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    assert_eq!(overview["last_bill"]["number"], number.as_str());
    for path in [
        format!("/v1/accounts/{ACCOUNT}/statement"),
        format!("/v1/accounts/{ACCOUNT}/items"),
        format!("/v1/bills/{number}"),
        format!("/v1/bills/{number}/html"),
        format!("/v1/bills/{number}/xrechnung"),
    ] {
        assert_eq!(read(&app, &cookie, &path).await.0, StatusCode::OK, "{path}");
    }

    // Another account of the same creditor answers like one that does not exist.
    for view in ["overview", "statement", "items"] {
        let (status, other) = read(&app, &cookie, &format!("/v1/accounts/VK-2000/{view}")).await;
        let (_, unknown) = read(&app, &cookie, &format!("/v1/accounts/VK-404/{view}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{view}");
        assert_eq!(other["type"], unknown["type"], "{view}");
    }

    // A holder of another account cannot read this account's bill or its documents.
    let mut tablet = Device::new();
    let (bert, _, _) = register(&app, &mut tablet, &invite(&app, "VK-2000").await).await;
    for suffix in ["", "/html", "/pdf", "/xrechnung"] {
        let (status, body) = read(&app, &bert, &format!("/v1/bills/{number}{suffix}")).await;
        let (_, unknown) = read(&app, &bert, &format!("/v1/bills/R-1999-000001{suffix}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{suffix}");
        assert_eq!(body["type"], unknown["type"], "{suffix}");
    }
}

#[tokio::test]
async fn a_creditor_outside_the_sign_in_group_neither_invites_nor_redeems() {
    let dir = tempfile::tempdir().unwrap();
    // The test deployment's sign-in group is A alone; B keeps its own brand.
    let (app, store, _) = signin_service(&sqlite(&dir)).await;
    let (status, body, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/invitations"),
        Some(TOKEN_B),
        Some(&json!({ "name": "Karl Fremd" })),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:signin_off"
        ),
        "{body}"
    );
    // An invitation B issued while it was in the group is no code once it has left.
    let code = "0000-0000-0000-0000-0000-0000-0000-0000";
    store
        .put_invitation(&kontod::store::Invitation {
            hash: konto_core::Digest::of(code.as_bytes()).to_string(),
            id: "b-earlier".into(),
            creditor: "andere-gmbh".into(),
            account: ACCOUNT.into(),
            kind: "holder".into(),
            name: "Karl Fremd".into(),
            ends: None,
            issued_by: "clerk:bob".into(),
            issued: 1_803_891_600,
            expires: 1_803_891_600 + 3600,
            ended: None,
        })
        .await
        .unwrap();
    let (status, body, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:invitation_invalid"
        )
    );
}

#[tokio::test]
async fn an_invitation_works_once_for_14_days_and_a_newer_one_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    holder(&app).await;
    let start = |code: String| {
        let app = app.clone();
        async move {
            let (status, body, _) = web(
                &app,
                "POST",
                "/v1/signin/register",
                None,
                Some(ORIGIN),
                Some(&json!({ "invitation": code })),
            )
            .await;
            (status, kind(&body).to_owned())
        }
    };
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        "urn:konto:refusal:invitation_invalid".to_owned(),
    );

    // Without a name the recorded holder's is used; the code is typed from paper.
    let (status, issued, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/invitations"),
        Some(TOKEN_A),
        Some(&json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = issued["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 39);
    let typed = code.to_lowercase().replace('-', " ");
    let mut phone = Device::new();
    let (cookie, me, _) = register(&app, &mut phone, &typed).await;
    assert_eq!(me["name"], common::request()["buyer"]["name"]);
    let token = cookie.trim_start_matches("__Host-konto=").to_owned();
    assert_eq!(token.len(), 64);
    assert_eq!(start(code.clone()).await, invalid, "used once");

    // No column holds a code or a session token.
    let pool = sqlx::AnyPool::connect(&sqlite(&dir)).await.unwrap();
    for (table, column) in [("invitations", "hash"), ("sessions", "hash")] {
        for row in sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {column} FROM {table}")))
            .fetch_all(&pool)
            .await
            .unwrap()
        {
            let stored: String = row.get(0);
            assert_eq!(stored.len(), 64, "a SHA-256");
            assert_ne!(stored, code);
            assert_ne!(stored, token, "the session token itself is never stored");
        }
    }
    for row in
        sqlx::query("SELECT hash, id, creditor, account, kind, name, issued_by FROM invitations")
            .fetch_all(&pool)
            .await
            .unwrap()
    {
        for i in 0..7 {
            let text: String = row.get(i);
            assert!(!text.contains(&code) && !text.contains(&code.replace('-', "")));
        }
    }

    // A newer holder invitation ends the pending one.
    let older = invite(&app, ACCOUNT).await;
    let newer = invite(&app, ACCOUNT).await;
    assert_eq!(start(older).await, invalid, "replaced");
    assert_eq!(start(newer.clone()).await.0, StatusCode::OK);

    // 14 days and one second later it has expired.
    clock.advance(time::Duration::days(14) + time::Duration::seconds(1));
    assert_eq!(start(newer).await, invalid, "expired");
}

#[tokio::test]
async fn a_ceremony_finishes_once_within_5_minutes_and_only_for_its_origin() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    let code = invite(&app, ACCOUNT).await;
    let mut phone = Device::new();
    register(&app, &mut phone, &code).await;
    let failed = "urn:konto:refusal:signin_failed";

    // Replayed: the same answer a second time.
    let (ceremony, credential) = answer(&app, &mut phone).await;
    assert_eq!(finish(&app, &ceremony, &credential).await.0, StatusCode::OK);
    let (status, body, headers) = finish(&app, &ceremony, &credential).await;
    assert_eq!((status, kind(&body)), (StatusCode::UNAUTHORIZED, failed));
    assert!(headers.get(header::SET_COOKIE).is_none());

    // Stale: finished after 5 minutes.
    let (ceremony, credential) = answer(&app, &mut phone).await;
    clock.advance(time::Duration::minutes(5) + time::Duration::seconds(1));
    assert_eq!(kind(&finish(&app, &ceremony, &credential).await.1), failed);

    // Foreign origin: a page on a subdomain gets a valid signature for the wrong origin.
    let mut phished = Device::at("https://login.kunden.example");
    let (_, start, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        None,
        Some(&json!({ "invitation": invite(&app, "VK-3000").await })),
    )
    .await;
    let credential = phished.create(&start["options"]).await;
    let (status, body, _) = web(
        &app,
        "POST",
        "/v1/signin/register/finish",
        None,
        None,
        Some(&json!({ "ceremony": start["ceremony"], "credential": credential })),
    )
    .await;
    assert_eq!((status, kind(&body)), (StatusCode::UNAUTHORIZED, failed));

    // A finish for a ceremony that never existed.
    let (_, credential) = answer(&app, &mut phone).await;
    let (status, body, _) = finish(&app, &json!("0".repeat(32)), &credential).await;
    assert_eq!((status, kind(&body)), (StatusCode::UNAUTHORIZED, failed));
}

#[tokio::test]
async fn a_session_lasts_8_hours_and_ends_at_sign_out() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    let mut phone = Device::new();
    let (cookie, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let path = format!("/v1/accounts/{ACCOUNT}/overview");
    clock.advance(time::Duration::hours(8) - time::Duration::seconds(1));
    assert_eq!(read(&app, &cookie, &path).await.0, StatusCode::OK);
    clock.advance(time::Duration::seconds(2));
    let (status, body) = read(&app, &cookie, &path).await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::UNAUTHORIZED, "urn:konto:refusal:not_signed_in")
    );

    let cookie = sign_in(&app, &mut phone).await;
    let (status, out, headers) = web(
        &app,
        "POST",
        "/v1/signout",
        Some(&cookie),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        out,
        json!({ "end_session": null }),
        "a passkey session has no provider to sign out of"
    );
    assert!(
        headers
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    // The browser forgets what the session left behind [Clear Site Data § 3.1].
    assert_eq!(
        headers["clear-site-data"],
        r#""cache", "cookies", "storage""#
    );
    assert_eq!(read(&app, &cookie, &path).await.0, StatusCode::UNAUTHORIZED);
    // A made-up cookie is no session.
    assert_eq!(
        read(&app, "__Host-konto=00", &path).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one delegation from share to revocation to its end date"
)]
async fn a_holder_shares_read_only_until_a_date_and_revokes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    seal_december(&app).await;
    let mut phone = Device::new();
    let (holder, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let overview = format!("/v1/accounts/{ACCOUNT}/overview");
    let share = |ends: &str| json!({ "account": ACCOUNT, "name": "Petra Muster", "ends": ends });

    // From another origin, or without one: refused, nothing issued.
    for origin in [Some("https://evil.example"), None] {
        let (status, body, _) = web(
            &app,
            "POST",
            "/v1/me/delegations",
            Some(&holder),
            origin,
            Some(&share("2027-12-31")),
        )
        .await;
        assert_eq!(
            (status, kind(&body)),
            (StatusCode::FORBIDDEN, "urn:konto:refusal:foreign_origin")
        );
    }
    let (_, listed, _) = web(&app, "GET", "/v1/me/delegations", Some(&holder), None, None).await;
    assert_eq!(listed["delegations"], json!([]));

    // An end date today, or more than 366 days ahead: refused.
    for ends in ["2027-03-01", "2028-03-02"] {
        let (status, body, _) = web(
            &app,
            "POST",
            "/v1/me/delegations",
            Some(&holder),
            Some(ORIGIN),
            Some(&share(ends)),
        )
        .await;
        assert_eq!(
            (status, kind(&body)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "urn:konto:refusal:invalid_period"
            ),
            "{ends}"
        );
    }

    let (status, issued, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&holder),
        Some(ORIGIN),
        Some(&share("2027-12-31")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let (_, listed, _) = web(&app, "GET", "/v1/me/delegations", Some(&holder), None, None).await;
    assert_eq!(listed["delegations"][0]["status"], "pending");

    let mut petra = Device::new();
    let (delegate, me, _) = register(&app, &mut petra, issued["code"].as_str().unwrap()).await;
    assert_eq!(me["accounts"][0]["kind"], "delegate");
    assert_eq!(me["accounts"][0]["ends_de"], "31.12.2027");
    assert_eq!(read(&app, &delegate, &overview).await.0, StatusCode::OK);
    let (_, listed, _) = web(&app, "GET", "/v1/me/delegations", Some(&holder), None, None).await;
    assert_eq!(listed["delegations"][0]["status"], "active");
    assert_eq!(listed["delegations"][0]["name"], "Petra Muster");

    // A delegate does not share on.
    let (status, body, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&delegate),
        Some(ORIGIN),
        Some(&share("2027-06-30")),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:role_forbidden")
    );

    // Revoked: the delegate's next read, in the same session, answers unknown.
    let id = issued["id"].as_str().unwrap();
    let (status, _, _) = web(
        &app,
        "DELETE",
        &format!("/v1/me/delegations/{id}"),
        Some(&holder),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        read(&app, &delegate, &overview).await.0,
        StatusCode::NOT_FOUND
    );

    // Ended: shared until 31.03.2027, read on 31.03., gone on 01.04.
    let (_, again, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&holder),
        Some(ORIGIN),
        Some(&share("2027-03-31")),
    )
    .await;
    let (_, _, _) = web(
        &app,
        "POST",
        "/v1/me/invitations",
        Some(&delegate),
        Some(ORIGIN),
        Some(&json!({ "invitation": again["code"] })),
    )
    .await;
    assert_eq!(read(&app, &delegate, &overview).await.0, StatusCode::OK);
    clock.advance(time::Duration::days(30) + time::Duration::hours(11));
    let holder = sign_in(&app, &mut phone).await;
    let delegate = sign_in(&app, &mut petra).await;
    assert_eq!(
        read(&app, &delegate, &overview).await.0,
        StatusCode::OK,
        "31.03.2027, 20:00"
    );
    clock.advance(time::Duration::hours(4));
    assert_eq!(
        read(&app, &delegate, &overview).await.0,
        StatusCode::NOT_FOUND,
        "01.04.2027, 00:00"
    );
    assert_eq!(read(&app, &holder, &overview).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_clerk_sees_who_has_access_and_locks_a_lost_device_out() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store, _) = signin_service(&sqlite(&dir)).await;
    let mut phone = Device::new();
    let (holder, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let (_, issued, _) = web(&app, "POST", "/v1/me/delegations", Some(&holder), Some(ORIGIN), Some(&json!({ "account": ACCOUNT, "name": "<img src=x onerror=alert(1)>", "ends": "2027-12-31" }))).await;
    invite(&app, ACCOUNT).await;

    let access = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/access"), None).await;
    assert_eq!(access["people"].as_array().unwrap().len(), 1);
    let person = &access["people"][0];
    assert_eq!(
        (person["kind"].as_str(), person["name"].as_str()),
        (Some("holder"), Some("Erika Muster"))
    );
    assert_eq!(person["passkeys"].as_array().unwrap().len(), 1);
    assert_eq!(person["passkeys"][0]["used"], "2027-03-01T09:00:00Z");
    let mut kinds: Vec<(&str, &str)> = access["invitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap(), i["name"].as_str().unwrap()))
        .collect();
    kinds.sort_unstable();
    assert_eq!(
        kinds,
        [
            ("delegate", "<img src=x onerror=alert(1)>"),
            ("holder", "Erika Muster")
        ],
        "names stored as text"
    );

    // The phone is lost: the clerk removes its passkey; its session ends and it signs in no more.
    let passkey = person["passkeys"][0]["id"].as_str().unwrap();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/passkeys/{passkey}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = read(&app, &holder, "/v1/me").await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::UNAUTHORIZED, "urn:konto:refusal:not_signed_in")
    );
    let (ceremony, credential) = answer(&app, &mut phone).await;
    assert_eq!(
        kind(&finish(&app, &ceremony, &credential).await.1),
        "urn:konto:refusal:signin_failed"
    );

    // Revoking the grant keeps its record.
    let grant = person["grant"].as_str().unwrap();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/accounts/{ACCOUNT}/access/{grant}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        store.revocation(grant).await.unwrap(),
        Some(("clerk:anna".to_owned(), 1_803_891_600))
    );
    let access = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/access"), None).await;
    assert_eq!(access["people"], json!([]));
    // Ending the pending delegate invitation the same way.
    let id = issued["id"].as_str().unwrap();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/accounts/{ACCOUNT}/access/{id}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Another creditor's clerk finds nothing.
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/accounts/{ACCOUNT}/access/{id}"),
        Some(TOKEN_B),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_invitation_redeemed_in_a_session_adds_its_account() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let mut phone = Device::new();
    let (cookie, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let code = invite(&app, "VK-2000").await;
    let (status, me, _) = web(
        &app,
        "POST",
        "/v1/me/invitations",
        Some(&cookie),
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let accounts: Vec<&str> = me["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["account"].as_str().unwrap())
        .collect();
    assert_eq!(accounts, [ACCOUNT, "VK-2000"]);
    assert_eq!(
        read(&app, &cookie, "/v1/accounts/VK-2000/overview").await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn without_an_origin_sign_in_is_off_and_tokens_work_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = common::service(&sqlite(&dir)).await;
    for (path, body) in [
        ("/v1/signin", None),
        ("/v1/signin/register", Some(json!({ "invitation": "AAAA" }))),
    ] {
        let (status, body, _) = web(&app, "POST", path, None, None, body.as_ref()).await;
        assert_eq!(
            (status, kind(&body)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "urn:konto:refusal:signin_off"
            ),
            "{path}"
        );
    }
    ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await;
}

#[tokio::test]
async fn open_ceremonies_are_bounded_and_capacity_returns() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    let pool = sqlx::AnyPool::connect(&sqlite(&dir)).await.unwrap();
    let expires = 1_803_891_600 + 300;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10000) \
         INSERT INTO ceremonies (id, kind, invitation, state, expires) SELECT 'flood-' || i, 'signin', NULL, '{}', $1 FROM n",
    )
    .bind(expires)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body, _) = web(&app, "POST", "/v1/signin", None, Some(ORIGIN), None).await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "urn:konto:refusal:signin_unavailable"
        )
    );
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("in wenigen Minuten")
    );
    clock.advance(time::Duration::minutes(5));
    let (status, _, _) = web(&app, "POST", "/v1/signin", None, Some(ORIGIN), None).await;
    assert_eq!(status, StatusCode::OK, "the flood expired");
}

#[tokio::test]
async fn a_customer_session_reaches_only_its_routes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let mut phone = Device::new();
    let (holder, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let customer = [
        "/v1/accounts/{account}/overview",
        "/v1/accounts/{account}/statement",
        "/v1/accounts/{account}/items",
        "/v1/bills/{number}",
        "/v1/bills/{number}/document",
        "/v1/bills/{number}/evidence/{charge}",
        "/v1/bills/{number}/html",
        "/v1/bills/{number}/pdf",
        "/v1/bills/{number}/xrechnung",
        "/v1/signout",
        "/v1/me",
        "/v1/me/invitations",
        "/v1/me/delegations",
        "/v1/me/delegations/{id}",
        "/v1/accounts/{account}/settings",
        "/v1/accounts/{account}/payment",
        "/v1/accounts/{account}/delivery",
        "/v1/accounts/{account}/payout-account",
    ];
    for (method, route) in ROUTES
        .iter()
        .filter(|(_, p)| p.starts_with("/v1") && !PUBLIC.contains(p))
    {
        if *route == "/v1/signout" {
            continue;
        }
        let path = route
            .replace("{account}", ACCOUNT)
            .replace("{number}", "R-1")
            .replace("{charge}", "x")
            .replace("{id}", "x");
        let body = (*method != "GET").then(|| json!({}));
        let (status, problem, _) = web(
            &app,
            method,
            &path,
            Some(&holder),
            Some(ORIGIN),
            body.as_ref(),
        )
        .await;
        let forbidden =
            status == StatusCode::FORBIDDEN && kind(&problem) == "urn:konto:refusal:role_forbidden";
        assert_eq!(
            forbidden,
            !customer.contains(route),
            "{method} {route}: {status} {problem}"
        );
    }
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_access_path_on_postgres() {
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

    let (app, store, clock) = signin_service(&url).await;
    let mut phone = Device::new();
    let (_, me, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    assert_eq!(me["accounts"][0]["kind"], "holder");
    let holder = sign_in(&app, &mut phone).await;
    let overview = format!("/v1/accounts/{ACCOUNT}/overview");
    assert_eq!(read(&app, &holder, &overview).await.0, StatusCode::OK);

    let share = json!({ "account": ACCOUNT, "name": "Petra Muster", "ends": "2027-12-31" });
    let (status, issued, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&holder),
        Some(ORIGIN),
        Some(&share),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let mut petra = Device::new();
    let (delegate, _, _) = register(&app, &mut petra, issued["code"].as_str().unwrap()).await;
    assert_eq!(read(&app, &delegate, &overview).await.0, StatusCode::OK);
    let id = issued["id"].as_str().unwrap();
    let (status, _, _) = web(
        &app,
        "DELETE",
        &format!("/v1/me/delegations/{id}"),
        Some(&holder),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        read(&app, &delegate, &overview).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        store.revocation(id).await.unwrap().map(|r| r.1),
        Some(1_803_891_600)
    );

    let access = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/access"), None).await;
    let passkey = access["people"][0]["passkeys"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/passkeys/{passkey}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        read(&app, &holder, &overview).await.0,
        StatusCode::UNAUTHORIZED
    );

    clock.advance(time::Duration::days(15));
    let (status, body, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": issued["code"] })),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:invitation_invalid"
        )
    );
}

/// The account screen announces a confirmed debit; the holder reads which IBAN it comes
/// from, a delegate only the day and the amount.
#[tokio::test]
async fn an_announced_debit_shows_the_payers_iban_to_the_holder_only() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    seal_december(&app).await;
    let run = json!({ "collection": "2027-03-03" });
    let review = ok(&app, "POST", "/v1/debits/review", Some(&run)).await;
    let mut confirm = run.clone();
    confirm["review"] = review["review"].clone();
    ok(&app, "POST", "/v1/debits", Some(&confirm)).await;

    let mut phone = Device::new();
    let (holder, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    let (_, issued, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&holder),
        Some(ORIGIN),
        Some(&json!({ "account": ACCOUNT, "name": "Petra Muster", "ends": "2027-12-31" })),
    )
    .await;
    let mut petra = Device::new();
    let (delegate, _, _) = register(&app, &mut petra, issued["code"].as_str().unwrap()).await;

    let overview = format!("/v1/accounts/{ACCOUNT}/overview");
    let (_, theirs) = read(&app, &holder, &overview).await;
    let notice = theirs["open"]["notice"].clone();
    assert_eq!(notice["status"], "info", "{theirs}");
    let text = notice["text_de"].as_str().unwrap();
    assert!(
        text.starts_with("Wird am 03.03.2027 von DE02 … 2051 abgebucht: "),
        "{text}"
    );
    assert_eq!(theirs["open"]["hint_de"], text);

    let (_, shared) = read(&app, &delegate, &overview).await;
    let text = shared["open"]["notice"]["text_de"].as_str().unwrap();
    assert!(text.starts_with("Wird am 03.03.2027 abgebucht: "), "{text}");
    assert_eq!(shared["open"]["debit"]["iban"], Value::Null);
    assert!(!shared.to_string().contains("2051"), "{shared}");
}
