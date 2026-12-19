//! One customer, several creditors: a Stadtwerk and its fibre subsidiary share the sign-in.
//! The person links their accounts with each creditor's invitation; every request names
//! the creditor it means; each clerk sees only its own creditor's grants.

mod common;
mod passkey;

use axum::Router;
use axum::http::StatusCode;
use common::{
    A, ACCOUNT, ORIGIN, TOKEN_A, TOKEN_B, as_, call, december, december_charges, request,
    seal_december, sections, service_with, sqlite, with,
};
use passkey::{Device, invite, kind, read, register, sign_in, web};
use serde_json::{Value, json};

/// The fibre subsidiary: creditor B of the test deployment.
const B: &str = "andere-gmbh";
const B_IBAN: &str = "DE12500105170648489890";

/// Both creditors share the sign-in; B is the fibre subsidiary, with its own name and IBAN.
async fn group(url: &str) -> Router {
    let mut fibre = request()["seller"].clone();
    fibre["name"] = json!("Musterstadt Glasfaser GmbH");
    fibre["iban"] = json!(B_IBAN);
    let creditors =
        json!({ A: request()["seller"], B: fibre, common::NORD: common::nord_seller() })
            .to_string();
    let group = format!("{A},{B}");
    let (app, _, _) = service_with(
        url,
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", &group),
            ("KONTO_CREDITORS", &creditors),
        ],
    )
    .await;
    app
}

/// B bills the same account number with the same bill number as A: December, by transfer.
async fn seal_at_b(app: &Router) {
    let mut buyer = request()["buyer"].clone();
    for field in ["mandate", "iban", "electronic_address"] {
        buyer.as_object_mut().unwrap().remove(field);
    }
    let account = format!("/v1/accounts/{ACCOUNT}");
    as_(
        app,
        TOKEN_B,
        "PUT",
        &format!("{account}/holder"),
        Some(&json!({ "buyer": buyer })),
    )
    .await;
    as_(
        app,
        TOKEN_B,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": december_charges() })),
    )
    .await;
    as_(
        app,
        TOKEN_B,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": sections() })),
    )
    .await;
    let review = as_(
        app,
        TOKEN_B,
        "POST",
        &format!("{account}/bills/review"),
        Some(&with(&december(), &json!({ "series": "R-2026" }))),
    )
    .await;
    as_(
        app,
        TOKEN_B,
        "POST",
        &format!("{account}/bills/confirm"),
        Some(&with(
            &december(),
            &json!({ "series": "R-2026", "number": review["number"], "review": review["review"] }),
        )),
    )
    .await;
}

/// A holder invitation of B, named as B knows the person.
async fn invite_at_b(app: &Router, name: &str) -> String {
    let (status, body, _) = call(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/invitations"),
        Some(TOKEN_B),
        Some(&json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["code"].as_str().unwrap().to_owned()
}

/// Erika set up her passkey with A's invitation and, signed in, added B's.
async fn erika(app: &Router) -> (Device, String) {
    let mut phone = Device::new();
    let (cookie, me, _) = register(app, &mut phone, &invite(app, ACCOUNT).await).await;
    assert_eq!(me["accounts"].as_array().unwrap().len(), 1, "{me}");
    let code = invite_at_b(app, "E. Muster").await;
    let (status, me, _) = web(
        app,
        "POST",
        "/v1/me/invitations",
        Some(&cookie),
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    (phone, cookie)
}

fn companies(me: &Value) -> Vec<(String, String)> {
    me["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["creditor"].as_str().unwrap().to_owned(),
                a["company"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn one_passkey_reaches_both_creditors(url: &str) {
    let app = group(url).await;
    seal_december(&app).await;
    seal_at_b(&app).await;
    let (_, cookie) = erika(&app).await;

    let (status, me) = read(&app, &cookie, "/v1/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        companies(&me),
        [
            (B.to_owned(), "Musterstadt Glasfaser GmbH".to_owned()),
            (A.to_owned(), "Stadtwerke Musterstadt GmbH".to_owned()),
        ],
        "{me}"
    );

    // The same account and bill number at both: without a creditor nothing is guessed.
    let number = "R-2026-000001";
    for path in [
        format!("/v1/accounts/{ACCOUNT}/overview"),
        format!("/v1/accounts/{ACCOUNT}/statement"),
        format!("/v1/accounts/{ACCOUNT}/settings"),
        format!("/v1/bills/{number}"),
        format!("/v1/bills/{number}/pdf"),
    ] {
        let (status, body) = read(&app, &cookie, &path).await;
        assert_eq!(
            (status, kind(&body)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "urn:konto:refusal:creditor_required"
            ),
            "{path}"
        );
    }
    for (creditor, seller) in [
        (A, "Stadtwerke Musterstadt GmbH"),
        (B, "Musterstadt Glasfaser GmbH"),
    ] {
        let (status, overview) = read(
            &app,
            &cookie,
            &format!("/v1/accounts/{ACCOUNT}/overview?creditor={creditor}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overview}");
        assert_eq!(overview["last_bill"]["number"], number);
        let (status, bill) = read(
            &app,
            &cookie,
            &format!("/v1/bills/{number}?creditor={creditor}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{bill}");
        assert_eq!(bill["bill"]["request"]["seller"]["name"], seller);
        let (status, body) = read(
            &app,
            &cookie,
            &format!("/v1/bills/{number}/xrechnung?creditor={creditor}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{creditor}: {body}");
    }

    // A creditor the person holds nothing at, real or not, answers like an unknown account.
    let (_, unknown) = read(
        &app,
        &cookie,
        "/v1/accounts/VK-404/overview?creditor=stadtwerke-musterstadt",
    )
    .await;
    for creditor in ["netz-gmbh", "x"] {
        let (status, body) = read(
            &app,
            &cookie,
            &format!("/v1/accounts/{ACCOUNT}/overview?creditor={creditor}"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{creditor}");
        assert_eq!(body["type"], unknown["type"], "{creditor}");
    }

    // A token acts for its creditor only.
    let path = format!("/v1/accounts/{ACCOUNT}/overview");
    let (status, _, _) = call(
        &app,
        "GET",
        &format!("{path}?creditor={B}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(
        &app,
        "GET",
        &format!("{path}?creditor={A}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn one_passkey_reaches_both_creditors_and_each_request_names_one() {
    let dir = tempfile::tempdir().unwrap();
    one_passkey_reaches_both_creditors(&sqlite(&dir)).await;
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn several_creditors_on_postgres() {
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
    one_passkey_reaches_both_creditors(&url).await;
}

#[tokio::test]
async fn the_overview_says_what_is_open_with_whom_and_how_it_is_paid() {
    let dir = tempfile::tempdir().unwrap();
    let app = group(&sqlite(&dir)).await;
    seal_december(&app).await; // A: the paper mandate of the household
    seal_at_b(&app).await; // B: by transfer
    let (_, cookie) = erika(&app).await;

    let (_, me) = read(&app, &cookie, "/v1/me").await;
    let debtor = request()["buyer"]["iban"].as_str().unwrap().to_owned();
    assert!(!me.to_string().contains(&debtor), "{me}");
    let [fibre, power] = me["accounts"].as_array().unwrap().as_slice() else {
        panic!("{me}");
    };
    assert!(
        power["payment_de"].as_str().unwrap().contains(&format!(
            "SEPA-Lastschrift von {} … {}",
            &debtor[..4],
            &debtor[debtor.len() - 4..]
        )),
        "{power}"
    );
    assert_eq!(
        fibre["payment_de"],
        "Per Überweisung auf DE12 5001 0517 0648 4898 90, Verwendungszweck: die Rechnungsnummer."
    );
    for account in [fibre, power] {
        assert!(
            account["open"]["amount"]
                .as_str()
                .unwrap()
                .parse::<rust_decimal::Decimal>()
                .unwrap()
                > rust_decimal::Decimal::ZERO,
            "{account}"
        );
        assert!(
            account["open"]["hint_de"]
                .as_str()
                .unwrap()
                .starts_with("fällig am"),
            "{account}"
        );
    }

    shares_at_both_companies(&app, &cookie, &debtor).await;
}

/// Erika shares each company's account with her partner; he sees no IBAN, and revoking at
/// one company leaves the other.
async fn shares_at_both_companies(app: &Router, cookie: &str, debtor: &str) {
    // Erika shares each company's account with her partner; he sees no IBAN.
    let mut ids = Vec::new();
    for creditor in [A, B] {
        let (status, shared, _) = web(
            app,
            "POST",
            &format!("/v1/me/delegations?creditor={creditor}"),
            Some(cookie),
            Some(ORIGIN),
            Some(&json!({ "account": ACCOUNT, "name": "Max Muster", "ends": "2027-06-30" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{shared}");
        ids.push(shared["code"].as_str().unwrap().to_owned());
    }
    let mut tablet = Device::new();
    let (max, _, _) = register(app, &mut tablet, &ids[0]).await;
    let (status, me, _) = web(
        app,
        "POST",
        "/v1/me/invitations",
        Some(&max),
        Some(ORIGIN),
        Some(&json!({ "invitation": ids[1] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert!(
        !me.to_string().contains(&debtor[debtor.len() - 4..]),
        "{me}"
    );
    let delegated: Vec<&str> = me["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["payment_de"].as_str().unwrap())
        .collect();
    assert!(
        delegated.contains(&"Wird per SEPA-Lastschrift eingezogen."),
        "{me}"
    );

    // Erika's list covers both companies; revoking at B ends Max's access there only.
    let (_, list) = read(app, cookie, "/v1/me/delegations").await;
    let active: Vec<(&str, &str)> = list["delegations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["creditor"].as_str().unwrap(), d["id"].as_str().unwrap()))
        .collect();
    assert_eq!(active.len(), 2, "{list}");
    let at_b = active.iter().find(|(c, _)| *c == B).unwrap().1;
    let (status, _, _) = web(
        app,
        "DELETE",
        &format!("/v1/me/delegations/{at_b}"),
        Some(cookie),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, me) = read(app, &max, "/v1/me").await;
    assert_eq!(
        companies(&me),
        [(A.to_owned(), "Stadtwerke Musterstadt GmbH".to_owned())]
    );
    // With grants at one creditor again, Max needs no ?creditor=.
    let (status, _) = read(app, &max, &format!("/v1/accounts/{ACCOUNT}/overview")).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn each_clerk_sees_only_its_own_grants_and_removes_only_its_peoples_passkeys() {
    let dir = tempfile::tempdir().unwrap();
    let app = group(&sqlite(&dir)).await;
    seal_december(&app).await;
    seal_at_b(&app).await;
    let (_, cookie) = erika(&app).await;
    // Karl is a customer of B only.
    let mut tablet = Device::new();
    register(&app, &mut tablet, &invite_at_b(&app, "Karl Fremd").await).await;

    let access = format!("/v1/accounts/{ACCOUNT}/access");
    let at_a = as_(&app, TOKEN_A, "GET", &access, None).await;
    let names: Vec<&str> = at_a["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Erika Muster"], "{at_a}");
    for theirs in ["E. Muster", "Karl Fremd"] {
        assert!(!at_a.to_string().contains(theirs), "{at_a}");
    }
    let at_b = as_(&app, TOKEN_B, "GET", &access, None).await;
    let mut names: Vec<&str> = at_b["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["E. Muster", "Karl Fremd"], "{at_b}");

    // A's clerk cannot reach Karl's passkey: he has nothing at A.
    let karl = at_b["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Karl Fremd")
        .unwrap()["passkeys"][0]["id"]
        .as_str()
        .unwrap();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/passkeys/{karl}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    sign_in(&app, &mut tablet).await;

    // Erika's lost phone: A's clerk removes it, and her session ends at B too.
    let phone = at_a["people"][0]["passkeys"][0]["id"].as_str().unwrap();
    let (status, _, _) = call(
        &app,
        "DELETE",
        &format!("/v1/passkeys/{phone}"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = read(
        &app,
        &cookie,
        &format!("/v1/accounts/{ACCOUNT}/overview?creditor={B}"),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::UNAUTHORIZED, "urn:konto:refusal:not_signed_in")
    );
}

#[tokio::test]
async fn staff_of_both_creditors_name_the_one_they_work_for() {
    let dir = tempfile::tempdir().unwrap();
    let app = group(&sqlite(&dir)).await;
    let staff_code = async |token: &str| {
        let (status, issued, _) = call(
            &app,
            "POST",
            "/v1/staff/invitations",
            Some(token),
            Some(&json!({ "name": "Anna Beispiel" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{issued}");
        issued["code"].as_str().unwrap().to_owned()
    };

    // Anna works for A; signed in, she joins B's staff too.
    let mut phone = Device::new();
    let (cookie, _, _) = register(&app, &mut phone, &staff_code(TOKEN_A).await).await;
    let (status, me, _) = web(
        &app,
        "POST",
        "/v1/me/invitations",
        Some(&cookie),
        Some(ORIGIN),
        Some(&json!({ "invitation": staff_code(TOKEN_B).await })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["staff"].as_array().unwrap().len(), 2, "{me}");

    // Her worklist is one company's: without a creditor nothing is guessed.
    let (status, body) = read(&app, &cookie, "/v1/worklist").await;
    assert_eq!(
        (status, kind(&body)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "urn:konto:refusal:creditor_required"
        ),
        "{body}"
    );
    for creditor in [A, B] {
        let (status, body) =
            read(&app, &cookie, &format!("/v1/worklist?creditor={creditor}")).await;
        assert_eq!(status, StatusCode::OK, "{creditor}: {body}");
    }
}
