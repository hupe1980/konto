//! Payment and delivery, kept by konto: a holder grants a SEPA mandate and chooses e-mail
//! with a real passkey session, a clerk records a paper mandate, every bill takes the
//! mandate current at sealing.

mod common;
mod passkey;

use axum::Router;
use axum::http::StatusCode;
use common::{
    A, ACCOUNT, ORIGIN, TOKEN_A, TOKEN_B, TOKEN_C, TOKEN_PORTAL, as_, call, holder_body, ok,
    request, seal_january, service_with, signin_service, sqlite,
};
use passkey::{Device, invite, kind, register, sign_in, web};
use serde_json::{Value, json};

const IBAN: &str = "DE89370400440532013000";
const OTHER_IBAN: &str = "DE02120300000000202051";

fn settings_path() -> String {
    format!("/v1/accounts/{ACCOUNT}/settings")
}

/// The household's holder without mandate (bills by post), and a holder session for it.
async fn signed_in_holder(app: &Router) -> (Device, String) {
    ok(
        app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(&holder_body()),
    )
    .await;
    let mut phone = Device::new();
    let (cookie, _, _) = register(app, &mut phone, &invite(app, ACCOUNT).await).await;
    (phone, cookie)
}

async fn put(app: &Router, cookie: &str, what: &str, body: &Value) -> (StatusCode, Value) {
    let path = format!("/v1/accounts/{ACCOUNT}/{what}");
    let (status, value, _) = web(app, "PUT", &path, Some(cookie), Some(ORIGIN), Some(body)).await;
    (status, value)
}

/// The January bill as the customer's browser gets it.
async fn raw_html(app: &Router, cookie: &str) -> (StatusCode, String) {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let req = Request::builder()
        .uri("/v1/bills/R-2027-000001/html")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn debit(iban: &str) -> Value {
    json!({ "method": "direct_debit", "iban": iban, "account_holder": "Erika Mustermann", "agree": true })
}

#[tokio::test]
async fn a_holder_grants_a_mandate_and_the_next_bill_debits_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let (_, cookie) = signed_in_holder(&app).await;

    let (status, before, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(status, StatusCode::OK, "{before}");
    assert_eq!(
        before["payment"],
        json!({ "method": "transfer", "ended": null })
    );
    assert_eq!(before["direct_debit_offered"], true);
    assert_eq!(before["next_mandate"], "VK-1000123-01");
    let text = before["mandate_text"].as_str().unwrap();
    let seller = &request()["seller"];
    for part in [
        seller["name"].as_str().unwrap(),
        seller["creditor_id"].as_str().unwrap(),
        "Mandatsreferenz: VK-1000123-01",
        "innerhalb von acht Wochen",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(
        before.get("changes").is_none(),
        "the history is the clerk's"
    );

    // Typed as on the bank card: spaces, lower case.
    let (status, after) = put(
        &app,
        &cookie,
        "payment",
        &debit("de89 3704 0044 0532 0130 00"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(
        after["payment"],
        json!({
            "method": "direct_debit", "mandate": "VK-1000123-01", "iban": "DE89 … 3000",
            "account_holder": "Erika Mustermann", "signed": "2027-03-01", "signed_de": "01.03.2027",
            "channel": "online",
        })
    );
    assert!(
        !after.to_string().contains("0532013000"),
        "the customer never sees the whole IBAN"
    );

    // The clerk sees it whole, with the text that was agreed to.
    let clerk = ok(&app, "GET", &settings_path(), None).await;
    assert_eq!(clerk["payment"]["iban"], IBAN);
    assert_eq!(clerk["changes"][0]["kind"], "payment");
    assert!(
        clerk["changes"][0]["actor"]
            .as_str()
            .unwrap()
            .starts_with("person:")
    );

    // The next bill debits that account under that mandate.
    seal_january(&app).await;
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    let buyer = &bill["bill"]["request"]["buyer"];
    assert_eq!(
        (buyer["mandate"].as_str(), buyer["iban"].as_str()),
        (Some("VK-1000123-01"), Some(IBAN))
    );
    let (status, html) = raw_html(&app, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains("per SEPA-Lastschrift")
            && html.contains("IBAN-Endung 3000")
            && html.contains("Mandat VK-1000123-01"),
        "{html}"
    );
}

#[tokio::test]
async fn a_new_iban_or_transfer_ends_the_mandate_and_a_sealed_bill_keeps_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store, _) = signin_service(&sqlite(&dir)).await;
    let (_, cookie) = signed_in_holder(&app).await;
    put(&app, &cookie, "payment", &debit(IBAN)).await;
    seal_january(&app).await;

    // The same IBAN again: the mandate stays.
    let (_, same) = put(&app, &cookie, "payment", &debit(IBAN)).await;
    assert_eq!(same["payment"]["mandate"], "VK-1000123-01");

    // A new IBAN: a new mandate, the old one ended and kept.
    let (_, new) = put(&app, &cookie, "payment", &debit(OTHER_IBAN)).await;
    assert_eq!(
        (
            new["payment"]["mandate"].as_str(),
            new["payment"]["iban"].as_str()
        ),
        (Some("VK-1000123-02"), Some("DE02 … 2051"))
    );
    let ended = store.ended_mandates(A, ACCOUNT).await.unwrap();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].0, "VK-1000123-01");
    assert!(ended[0].1.starts_with("person:"));

    // The sealed bill keeps the mandate it was sealed with.
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(bill["bill"]["request"]["buyer"]["mandate"], "VK-1000123-01");
    assert_eq!(bill["matches"], true);

    // Transfer: no mandate; the next bill asks for a transfer.
    let (_, transfer) = put(
        &app,
        &cookie,
        "payment",
        &json!({ "method": "transfer", "ended": null }),
    )
    .await;
    assert_eq!(
        transfer["payment"],
        json!({ "method": "transfer", "ended": null })
    );
    assert_eq!(store.ended_mandates(A, ACCOUNT).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_mandate_needs_a_sepa_iban_the_agreement_and_a_creditor_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut no_id = request()["seller"].clone();
    no_id.as_object_mut().unwrap().remove("creditor_id");
    let creditors =
        json!({ A: no_id, "andere-gmbh": request()["seller"], common::NORD: common::nord_seller() }).to_string();
    let (app, _, _) = service_with(
        &sqlite(&dir),
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
            ("KONTO_CREDITORS", &creditors),
        ],
    )
    .await;
    let (_, cookie) = signed_in_holder(&app).await;

    let (_, settings, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(
        (
            settings["direct_debit_offered"].as_bool(),
            settings["mandate_text"].is_null()
        ),
        (Some(false), true)
    );
    let (status, body) = put(&app, &cookie, "payment", &debit(IBAN)).await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:direct_debit_unavailable"
        )
    );
}

#[tokio::test]
async fn an_invalid_or_unagreed_mandate_is_refused_and_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let (_, cookie) = signed_in_holder(&app).await;
    let cases = [
        (
            debit("DE89370400440532013001"),
            "urn:konto:refusal:invalid_id",
        ),
        (
            debit("BR1500000000000010932840814P2"),
            "urn:konto:refusal:invalid_id",
        ),
        (
            json!({ "method": "direct_debit", "iban": IBAN, "account_holder": "Erika Mustermann" }),
            "urn:konto:refusal:consent_missing",
        ),
        (
            json!({ "method": "direct_debit", "iban": IBAN, "account_holder": " ", "agree": true }),
            "urn:konto:refusal:invalid_text",
        ),
        (
            json!({ "method": "direct_debit", "iban": IBAN, "account_holder": "Erika", "agree": true, "signed": "2026-11-02" }),
            "urn:konto:refusal:role_forbidden",
        ),
        (
            json!({ "method": "cheque" }),
            "urn:konto:refusal:unprocessable_body",
        ),
    ];
    for (body, expected) in cases {
        let (_, refused) = put(&app, &cookie, "payment", &body).await;
        assert_eq!(kind(&refused), expected, "{body}");
    }
    let (_, settings, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(
        settings["payment"],
        json!({ "method": "transfer", "ended": null })
    );
    assert_eq!(
        settings["next_mandate"], "VK-1000123-01",
        "no reference was used up"
    );
}

#[tokio::test]
async fn a_holder_enters_a_payout_account_and_sees_it_masked() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    let (mut phone, cookie) = signed_in_holder(&app).await;
    let body = json!({ "iban": OTHER_IBAN, "name": "Erika Mustermann" });

    let (status, entered) = put(&app, &cookie, "payout-account", &body).await;
    assert_eq!(status, StatusCode::OK, "{entered}");
    assert_eq!(
        entered["payout_account"],
        json!({ "iban": "DE02 … 2051", "name": "Erika Mustermann", "verified": false })
    );
    let (_, read, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(read["payout_account"]["iban"], "DE02 … 2051");
    assert!(!read.to_string().contains(OTHER_IBAN));

    // The clerk sees it whole, with who entered it; the holder's change needs a fresh sign-in.
    let clerk = ok(&app, "GET", &settings_path(), None).await;
    assert_eq!(clerk["payout_account"]["iban"], OTHER_IBAN);
    assert!(
        clerk["payout_account"]["entered_by"]
            .as_str()
            .unwrap()
            .starts_with("person:")
    );
    clock.advance(time::Duration::minutes(16));
    let (status, refused) = put(&app, &cookie, "payout-account", &body).await;
    assert_eq!(
        (status, kind(&refused)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:reauth_required")
    );
    let fresh = sign_in(&app, &mut phone).await;
    let named = json!({ "iban": OTHER_IBAN, "name": "Erika <script>" });
    let (status, refused) = put(&app, &fresh, "payout-account", &named).await;
    assert_eq!(
        (status, kind(&refused)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:invalid_text"
        )
    );
}

#[tokio::test]
async fn an_old_session_must_confirm_with_its_passkey_first() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = signin_service(&sqlite(&dir)).await;
    let (mut phone, cookie) = signed_in_holder(&app).await;
    let email = json!({ "channel": "email", "address": "erika@example.de", "consent": true });

    // From another origin: refused even when fresh.
    let path = format!("/v1/accounts/{ACCOUNT}/payment");
    let (status, body, _) = web(
        &app,
        "PUT",
        &path,
        Some(&cookie),
        Some("https://evil.example"),
        Some(&debit(IBAN)),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:foreign_origin")
    );

    clock.advance(time::Duration::minutes(15) + time::Duration::seconds(1));
    for (what, body) in [("payment", debit(IBAN)), ("delivery", email.clone())] {
        let (status, refused) = put(&app, &cookie, what, &body).await;
        assert_eq!(
            (status, kind(&refused)),
            (StatusCode::FORBIDDEN, "urn:konto:refusal:reauth_required"),
            "{what}"
        );
    }
    let (status, unchanged, _) =
        web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(status, StatusCode::OK, "reading needs no step-up");
    assert_eq!(
        (
            unchanged["payment"]["method"].as_str(),
            unchanged["delivery"]["channel"].as_str()
        ),
        (Some("transfer"), Some("post"))
    );

    // One more tap, and the change goes through.
    let fresh = sign_in(&app, &mut phone).await;
    assert_eq!(
        put(&app, &fresh, "payment", &debit(IBAN)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        put(&app, &fresh, "delivery", &email).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_holder_chooses_email_with_consent_and_the_next_bill_goes_there() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let (_, cookie) = signed_in_holder(&app).await;
    let (_, post, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(post["delivery"]["channel"], "post");
    assert!(
        post["delivery"]["address"]
            .as_str()
            .unwrap()
            .contains("Musterstraße 4")
    );

    for (body, expected) in [
        (
            json!({ "channel": "email", "address": "erika@example.de" }),
            "urn:konto:refusal:consent_missing",
        ),
        (
            json!({ "channel": "email", "address": "erika@", "consent": true }),
            "urn:konto:refusal:invalid_text",
        ),
        (
            json!({ "channel": "fax" }),
            "urn:konto:refusal:unprocessable_body",
        ),
    ] {
        assert_eq!(
            kind(&put(&app, &cookie, "delivery", &body).await.1),
            expected,
            "{body}"
        );
    }
    let (status, email) = put(
        &app,
        &cookie,
        "delivery",
        &json!({ "channel": "email", "address": " neu@example.de ", "consent": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{email}");
    assert_eq!(
        email["delivery"],
        json!({ "channel": "email", "address": "neu@example.de", "consent": "2027-03-01", "consent_de": "01.03.2027", "electronic_only": false })
    );

    // A clerk who records the holder again (a new address) keeps the chosen channel.
    let mut moved = holder_body();
    moved["buyer"]["address"]["lines"] = json!(["Neue Straße 1"]);
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(&moved),
    )
    .await;
    let (_, kept, _) = web(&app, "GET", &settings_path(), Some(&cookie), None, None).await;
    assert_eq!(kept["delivery"]["channel"], "email");

    seal_january(&app).await;
    // Without a mandate the bill asks for a transfer.
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert!(
        bill["bill"]["request"]["buyer"]
            .get("mandate")
            .is_none_or(Value::is_null)
    );
    assert!(
        raw_html(&app, &cookie)
            .await
            .1
            .contains("Bitte überweisen Sie")
    );
    let pending = as_(&app, TOKEN_C, "GET", "/v1/deliveries", None).await;
    assert_eq!(
        (
            pending["deliveries"][0]["channel"].as_str(),
            pending["deliveries"][0]["address"].as_str()
        ),
        (Some("email"), Some("neu@example.de"))
    );

    let (_, back) = put(&app, &cookie, "delivery", &json!({ "channel": "post" })).await;
    assert_eq!(back["delivery"]["channel"], "post");
}

#[tokio::test]
async fn a_clerk_records_a_paper_mandate_and_sees_every_change() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let (_, cookie) = signed_in_holder(&app).await;
    let path = format!("/v1/accounts/{ACCOUNT}/payment");
    let paper = |signed: &str| json!({ "method": "direct_debit", "iban": OTHER_IBAN, "account_holder": "Erika Mustermann", "signed": signed });

    let (status, refused, _) = call(
        &app,
        "PUT",
        &path,
        Some(TOKEN_A),
        Some(&paper("2027-03-02")),
    )
    .await;
    assert_eq!(
        (status, kind(&refused)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:invalid_period"
        )
    );
    let recorded = ok(&app, "PUT", &path, Some(&paper("2026-11-02"))).await;
    assert_eq!(
        (
            recorded["payment"]["channel"].as_str(),
            recorded["payment"]["signed_de"].as_str()
        ),
        (Some("paper"), Some("02.11.2026"))
    );

    put(&app, &cookie, "payment", &debit(IBAN)).await;
    let clerk = ok(&app, "GET", &settings_path(), None).await;
    let changes: Vec<(&str, &str)> = clerk["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["kind"].as_str().unwrap(), c["actor"].as_str().unwrap()))
        .collect();
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert_eq!(
        (changes[1], changes[2]),
        (("payment", "clerk:anna"), ("holder", "clerk:anna"))
    );
    assert!(changes[0].1.starts_with("person:"), "newest first");
    assert_eq!(clerk["changes"][1]["body"]["iban"], OTHER_IBAN);
    assert_eq!(clerk["changes"][0]["at"], "2027-03-01T09:00:00Z");
}

#[tokio::test]
async fn only_the_holder_and_the_clerk_see_or_change_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = signin_service(&sqlite(&dir)).await;
    let (_, holder) = signed_in_holder(&app).await;

    // A delegate reads the account, not its settings.
    let (_, issued, _) = web(
        &app,
        "POST",
        "/v1/me/delegations",
        Some(&holder),
        Some(ORIGIN),
        Some(&json!({ "account": ACCOUNT, "name": "Petra Muster", "ends": "2027-12-31" })),
    )
    .await;
    let mut tablet = Device::new();
    let (delegate, _, _) = register(&app, &mut tablet, issued["code"].as_str().unwrap()).await;
    let (status, body, _) = web(&app, "GET", &settings_path(), Some(&delegate), None, None).await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:role_forbidden")
    );
    let (status, body) = put(&app, &delegate, "payment", &debit(IBAN)).await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:role_forbidden")
    );

    // The holder of another account finds no such account.
    let mut other = Device::new();
    let (stranger, _, _) = register(&app, &mut other, &invite(&app, "VK-2000").await).await;
    assert_eq!(
        web(&app, "GET", &settings_path(), Some(&stranger), None, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // A portal token reads accounts, not settings; another creditor's clerk has no holder here.
    let (status, body, _) = call(&app, "GET", &settings_path(), Some(TOKEN_PORTAL), None).await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::FORBIDDEN, "urn:konto:refusal:role_forbidden")
    );
    let (_, body, _) = call(&app, "GET", &settings_path(), Some(TOKEN_B), None).await;
    assert_eq!(kind(&body), "urn:konto:refusal:holder_missing");
    assert_eq!(
        web(&app, "GET", &settings_path(), Some(&holder), None, None)
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn payment_and_delivery_on_postgres() {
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

    let (app, store, _) = signin_service(&url).await;
    let (_, cookie) = signed_in_holder(&app).await;
    let paper = json!({ "method": "direct_debit", "iban": OTHER_IBAN, "account_holder": "Erika Mustermann", "signed": "2026-11-02" });
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payment"),
        Some(&paper),
    )
    .await;
    let (status, online) = put(&app, &cookie, "payment", &debit(IBAN)).await;
    assert_eq!(
        (status, online["payment"]["mandate"].as_str()),
        (StatusCode::OK, Some("VK-1000123-02"))
    );
    let (status, _) = put(
        &app,
        &cookie,
        "delivery",
        &json!({ "channel": "email", "address": "erika@example.de", "consent": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(store.ended_mandates(A, ACCOUNT).await.unwrap().len(), 1);
    let clerk = ok(&app, "GET", &settings_path(), None).await;
    assert_eq!(
        clerk["changes"].as_array().unwrap().len(),
        4,
        "holder, paper, online, delivery"
    );
    seal_january(&app).await;
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(bill["bill"]["request"]["buyer"]["mandate"], "VK-1000123-02");
}
