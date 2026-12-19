//! The clerk's Desk: staff sign in like customers and act as clerks in their own name; they
//! find an account by what a customer says, and work a list of what waits for a person.

mod common;

mod passkey;

use axum::Router;
use axum::http::StatusCode;
use common::{
    A, ACCOUNT, NORD, ORIGIN, TOKEN_A, TOKEN_C, TOKEN_NORD, call, december, december_charges,
    deliver_rated, deliver_sections, holder, ok, sections, signin_service, sqlite, with,
};
use passkey::{Device, invite, kind, read, register, web};
use serde_json::{Value, json};
use sqlx::Row as _;

/// A colleague redeems a staff invitation with a new passkey: their session cookie.
async fn staff(app: &Router, name: &str) -> (String, Device) {
    let mut device = Device::new();
    let code = common::desk::staff_invitation(app, name).await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let (cookie, me, _) = register(app, &mut device, &code).await;
    assert_eq!(me["staff"][0]["creditor"], A, "{me}");
    (cookie, device)
}

/// What the staff list says about a grant ended at `name`.
fn ended<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["ended"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .unwrap()
}

#[expect(
    clippy::too_many_lines,
    reason = "one colleague's life at the Desk, from invitation to the end of the grant"
)]
async fn staff_sign_in_act_and_end_on(url: &str) {
    let (app, store, clock) = signin_service(url).await;
    holder(&app).await;

    // Anna redeems her invitation; the portal knows her as staff of Stadtwerke Musterstadt.
    let (anna, _) = staff(&app, "Anna Beispiel").await;
    let (status, me) = read(&app, &anna, "/v1/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&me["name"], &me["working_at"]["creditor"], &me["accounts"]),
        (&json!("Anna Beispiel"), &json!(A), &json!([]))
    );

    // From another site she invites nobody; from the portal she invites Bert.
    let bert = json!({ "name": "Bert Beispiel" });
    for origin in [Some("https://evil.example"), None] {
        let (status, body, _) = web(
            &app,
            "POST",
            "/v1/staff/invitations",
            Some(&anna),
            origin,
            Some(&bert),
        )
        .await;
        assert_eq!(
            (status, kind(&body)),
            (StatusCode::FORBIDDEN, "urn:konto:refusal:foreign_origin")
        );
    }
    let (_, listed) = read(&app, &anna, "/v1/staff").await;
    assert_eq!(listed["invitations"], json!([]), "nothing issued");
    let (status, issued, _) = web(
        &app,
        "POST",
        "/v1/staff/invitations",
        Some(&anna),
        Some(ORIGIN),
        Some(&bert),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let code = issued["code"].as_str().unwrap().to_owned();
    let mut bert_device = Device::new();
    let (bert, _, _) = register(&app, &mut bert_device, &code).await;

    // The code works once.
    let (status, _, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": code })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "an invitation redeemed is used up");

    // Anna enters a payout account; she cannot verify it herself, Bert can, in his name.
    let settings = format!("/v1/accounts/{ACCOUNT}/settings");
    let (status, body, _) = web(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payout-account"),
        Some(&anna),
        Some(ORIGIN),
        Some(&json!({ "iban": "DE02120300000000202051", "name": "Erika Mustermann" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, read_back) = read(&app, &anna, &settings).await;
    let revision = read_back["payout_account"]["revision"].clone();
    let verification = format!("/v1/accounts/{ACCOUNT}/payout-account/verification");
    let (status, body, _) = web(
        &app,
        "POST",
        &verification,
        Some(&anna),
        Some(ORIGIN),
        Some(&json!({ "revision": revision })),
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::CONFLICT, "urn:konto:refusal:four_eyes"),
        "{body}"
    );
    let (status, body, _) = web(
        &app,
        "POST",
        &verification,
        Some(&bert),
        Some(ORIGIN),
        Some(&json!({ "revision": revision })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = sqlx::query("SELECT entered_by, verified_by FROM payout_accounts")
        .fetch_one(store.pool())
        .await
        .unwrap();
    let (entered, verified): (String, String) = (row.get(0), row.get(1));
    assert!(entered.starts_with("person:") && verified.starts_with("person:"));
    assert_ne!(entered, verified, "two people, each recorded");

    // A withdrawn invitation is refused.
    let carla = common::desk::staff_invitation(&app, "Carla Beispiel").await;
    let (status, _, _) = web(
        &app,
        "DELETE",
        &format!("/v1/staff/{}", carla["id"].as_str().unwrap()),
        Some(&anna),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": carla["code"] })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "a withdrawn invitation");

    // A customer reaches nothing of the Desk.
    let mut phone = Device::new();
    let (customer, _, _) = register(&app, &mut phone, &invite(&app, ACCOUNT).await).await;
    for path in ["/v1/worklist", "/v1/search?q=muster", "/v1/staff"] {
        let (status, body) = read(&app, &customer, path).await;
        assert_eq!(
            (status, kind(&body)),
            (StatusCode::FORBIDDEN, "urn:konto:refusal:role_forbidden"),
            "{path}"
        );
    }
    // Staff of one creditor reach nothing of another's.
    let (status, _) = read(&app, &anna, &format!("/v1/worklist?creditor={NORD}")).await;
    assert_ne!(status, StatusCode::OK);

    // Bert ends Anna's grant: her next request is refused, and the list says who ended it.
    let (_, listed) = read(&app, &bert, "/v1/staff").await;
    let grant = listed["staff"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Anna Beispiel")
        .unwrap()["grant"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, _) = web(
        &app,
        "DELETE",
        &format!("/v1/staff/{grant}"),
        Some(&bert),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = read(&app, &anna, "/v1/worklist").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an ended grant reaches nothing"
    );
    let (_, listed) = read(&app, &bert, "/v1/staff").await;
    let anna_ended = ended(&listed, "Anna Beispiel");
    assert_eq!(
        (&anna_ended["granted_by"], &anna_ended["ended_by"]),
        (&json!("Anna (Schnittstelle)"), &json!("Bert Beispiel"))
    );

    // Bert is the last: he cannot end himself; a clerk token still can.
    let own = listed["staff"][0]["grant"].as_str().unwrap().to_owned();
    let (status, body, _) = web(
        &app,
        "DELETE",
        &format!("/v1/staff/{own}"),
        Some(&bert),
        Some(ORIGIN),
        None,
    )
    .await;
    assert_eq!(
        (status, kind(&body)),
        (StatusCode::CONFLICT, "urn:konto:refusal:staff_last")
    );
    assert_eq!(read(&app, &bert, "/v1/worklist").await.0, StatusCode::OK);

    // After 14 days an invitation is refused.
    let late = common::desk::staff_invitation(&app, "Dora Beispiel").await;
    clock.advance(time::Duration::days(15));
    let (status, _, _) = web(
        &app,
        "POST",
        "/v1/signin/register",
        None,
        Some(ORIGIN),
        Some(&json!({ "invitation": late["code"] })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "an expired invitation");
}

async fn search_finds_on(url: &str) {
    let (app, _, _) = signin_service(url).await;
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &december_charges()).await;
    deliver_sections(&app, &sections()).await;
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&december(), &json!({ "series": "R-2026" }))),
    )
    .await;
    ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(
            &december(),
            &json!({ "series": "R-2026", "number": review["number"], "review": review["review"] }),
        )),
    )
    .await;
    // Another creditor's Erika is never found here.
    let (status, body, _) = call(
        &app,
        "PUT",
        "/v1/accounts/VK-77/holder",
        Some(TOKEN_NORD),
        Some(&json!({ "buyer": { "name": "Erika Nordmann", "address": { "lines": ["Nordweg 1"], "post_code": "20095", "city": "Hamburg", "country": "DE" } } })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (anna, _) = staff(&app, "Anna Beispiel").await;

    let find = async |q: &str| {
        let (status, body) = read(&app, &anna, &format!("/v1/search?q={q}")).await;
        assert_eq!(status, StatusCode::OK, "{q}: {body}");
        body
    };
    for (q, matched) in [
        ("muster", "name"),
        ("M%C3%9CSTER", "name"),
        ("erika%20mustermann", "name"),
        ("1000123", "account"),
        ("r-2026-000001", "bill"),
        (&format!("{ACCOUNT}-01"), "mandate"),
    ] {
        let found = find(q).await;
        assert_eq!(
            found["results"].as_array().unwrap().len(),
            1,
            "{q}: {found}"
        );
        let hit = &found["results"][0];
        assert_eq!(
            (&hit["account"], &hit["name"], &hit["matched"]),
            (&json!(ACCOUNT), &json!("Erika Mustermann"), &json!(matched)),
            "{q}"
        );
        assert!(
            hit["open_de"].as_str().unwrap().starts_with("offen "),
            "{hit}"
        );
        assert!(hit["due"].is_string(), "{hit}");
    }
    assert_eq!(find("erika").await["results"].as_array().unwrap().len(), 1);
    for q in ["%25%25", "__", "nobody"] {
        assert_eq!(find(q).await["results"], json!([]), "{q}");
    }
    for q in ["m".to_owned(), "m".repeat(101)] {
        let (status, body) = read(&app, &anna, &format!("/v1/search?q={q}")).await;
        assert_eq!(
            (status, kind(&body)),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "urn:konto:refusal:query_too_short"
            ),
            "{} characters",
            q.len()
        );
    }

    // A renamed holder is found by the new name only; an erased one by none.
    let mut renamed = common::holder_body();
    renamed["buyer"]["name"] = json!("Erika Beispiel");
    let (status, body, _) = call(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(TOKEN_A),
        Some(&renamed),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(find("mustermann").await["results"], json!([]));
    assert_eq!(find("beispiel").await["results"][0]["account"], ACCOUNT);
}

fn kinds(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "one item of each kind, then each settled through its own route"
)]
async fn the_worklist_holds_what_waits_on(url: &str) {
    let (app, _, clock) = signin_service(url).await;
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &december_charges()).await;
    deliver_sections(&app, &sections()).await;
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&december(), &json!({ "series": "R-2026" }))),
    )
    .await;
    let bill = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(
            &december(),
            &json!({ "series": "R-2026", "number": review["number"], "review": review["review"] }),
        )),
    )
    .await;
    let number = bill["number"]
        .as_str()
        .unwrap_or("R-2026-000001")
        .to_owned();

    // The bill was collected and came back for want of funds.
    let run = json!({ "collection": "2027-03-03" });
    let reviewed = ok(&app, "POST", "/v1/debits/review", Some(&run)).await;
    let confirmed = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(&run, &json!({ "review": reviewed["review"] }))),
    )
    .await;
    let debit = confirmed["debits"][0]["id"].as_str().unwrap().to_owned();
    clock.advance(time::Duration::days(5));
    ok(
        &app,
        "POST",
        &format!("/v1/debits/{debit}/return"),
        Some(&json!({ "on": "2027-03-05", "reason": "AM04", "fee": "3.00" })),
    )
    .await;
    // A stranger's transfer, a payout account to check, and a bill the courier could not send.
    common::desk::upload(&app, &common::desk::stranger()).await;
    let (status, body, _) = call(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payout-account"),
        Some(TOKEN_A),
        Some(&json!({ "iban": "DE02120300000000202051", "name": "Erika Mustermann" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let failed = format!("/v1/deliveries/{number}/failed");
    let (status, body, _) = call(
        &app,
        "POST",
        &failed,
        Some(TOKEN_C),
        Some(&json!({ "reason": "Postfach existiert nicht" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Another creditor's payout account to check is not this Desk's.
    let nord = json!({ "buyer": { "name": "Erika Nordmann", "address": { "lines": ["Nordweg 1"], "post_code": "20095", "city": "Hamburg", "country": "DE" } } });
    let (status, body, _) = call(
        &app,
        "PUT",
        "/v1/accounts/VK-77/holder",
        Some(TOKEN_NORD),
        Some(&nord),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body, _) = call(
        &app,
        "PUT",
        "/v1/accounts/VK-77/payout-account",
        Some(TOKEN_NORD),
        Some(&json!({ "iban": "DE02120300000000202051", "name": "Nord" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (paula, _) = staff(&app, "Paula Prüfer").await;
    let (_, list) = read(&app, &paula, "/v1/worklist").await;
    assert_eq!(
        kinds(&list),
        ["return", "bank_line", "payout_account", "delivery"],
        "{list}"
    );
    let items = list["items"].as_array().unwrap();
    assert!(
        items[0]["sentence"]
            .as_str()
            .unwrap()
            .contains("Deckung unzureichend (AM04)"),
        "{}",
        items[0]
    );
    assert_eq!(items[0]["account"], ACCOUNT);
    assert_eq!(
        (&items[1]["amount"], &items[1]["action"]),
        (&json!("42.00"), &json!("assign_or_dismiss"))
    );
    assert!(items[1]["sentence"].as_str().unwrap().contains("Max Fremd"));
    assert_eq!(items[2]["action"], "verify");
    assert!(
        items[3]["sentence"]
            .as_str()
            .unwrap()
            .contains("Postfach existiert nicht")
    );

    // Each settled through its own route leaves the list; the others stay.
    let line = items[1]["id"].as_str().unwrap().to_owned();
    let assign = format!("/v1/bank/lines/{line}/assign");
    let to = json!({ "account": ACCOUNT });
    // Two colleagues settle the same line at once: one wins, the other is told it is done.
    let (paul, _) = staff(&app, "Paul Prüfer").await;
    let (first, second) = tokio::join!(
        web(&app, "POST", &assign, Some(&paula), Some(ORIGIN), Some(&to)),
        web(&app, "POST", &assign, Some(&paul), Some(ORIGIN), Some(&to)),
    );
    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CONFLICT],
        "{} / {}",
        first.1,
        second.1
    );
    let lines = ok(&app, "GET", "/v1/bank/lines?state=booked", None).await;
    let placed: Vec<_> = lines["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["id"] == line.as_str())
        .collect();
    assert_eq!(placed.len(), 1, "{lines}");
    assert_eq!(placed[0]["account"], ACCOUNT);
    let (_, list) = read(&app, &paula, "/v1/worklist").await;
    assert_eq!(kinds(&list), ["return", "payout_account", "delivery"]);

    let (status, body, _) = web(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/payout-account/verification"),
        Some(&paula),
        Some(ORIGIN),
        Some(&json!({ "revision": items[2]["revision"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body, _) = web(
        &app,
        "POST",
        &format!("/v1/deliveries/{number}/requeue"),
        Some(&paula),
        Some(ORIGIN),
        Some(&json!({ "channel": "post" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, list) = read(&app, &paula, "/v1/worklist").await;
    assert_eq!(kinds(&list), ["return"], "{list}");
}

#[tokio::test]
async fn staff_sign_in_act_and_end() {
    let dir = tempfile::tempdir().unwrap();
    staff_sign_in_act_and_end_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn search_finds_by_name_number_bill_and_mandate() {
    let dir = tempfile::tempdir().unwrap();
    search_finds_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn the_worklist_holds_what_waits() {
    let dir = tempfile::tempdir().unwrap();
    the_worklist_holds_what_waits_on(&sqlite(&dir)).await;
}

/// The Desk on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_desk_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    sqlx::any::install_default_drivers();
    let fresh = async || {
        let raw = sqlx::AnyPool::connect(&url).await.unwrap();
        for table in kontod::store::TABLES {
            // `table` comes from the constant list of konto's own tables, never from input.
            sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
                .execute(&raw)
                .await
                .unwrap();
        }
        raw.close().await;
    };
    fresh().await;
    staff_sign_in_act_and_end_on(&url).await;
    fresh().await;
    search_finds_on(&url).await;
    fresh().await;
    the_worklist_holds_what_waits_on(&url).await;
}
