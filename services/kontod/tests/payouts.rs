//! Feed-in: a generator's site resolves charges to its account, its bill is a Gutschrift,
//! and its credit is paid out once, in a reviewed run, to a payout account a second clerk
//! verified; the bank's outcome is recorded and a return reopens the credit.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const GEN: &str = "VK-3000789";
const CONTRACT: &str = "mako:einspeisung/E-1";
const PAYEE: &str = "DE02120300000000202051";

fn kind(problem: &Value) -> String {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned()
}

fn site(account: &str, contract: &str, component: &str, purpose: &str) -> Value {
    json!({
        "account": account, "engine": "mako", "contract": contract,
        "component": component, "product": "p-e1", "purpose": purpose,
    })
}

fn feed_in(reference: &str, net: &str, corrects: Option<&str>) -> Value {
    let mut charge = json!({
        "profile": "rated-charge@1",
        "client_reference": reference,
        "source_reference": CONTRACT,
        "product": "einspeisung",
        "section": "einspeisung",
        "service_period": { "from": "2027-01-01", "to": "2027-01-31", "zone": "Europe/Berlin" },
        "net_amount": { "currency": "EUR", "value": net, "scale": 2 },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Einspeisevergütung Januar",
        "rating_evidence_digest": format!("sha256:{}", "ab".repeat(32)),
    });
    if let Some(corrects) = corrects {
        charge["corrects"] = json!(corrects);
    }
    charge
}

async fn deliver(app: &Router, charges: &[Value]) -> (StatusCode, Value) {
    let (status, value, _) = call(
        app,
        "POST",
        "/v1/charges",
        Some(TOKEN_P),
        Some(&json!({ "charges": charges })),
    )
    .await;
    (status, value)
}

fn holder() -> Value {
    json!({
        "buyer": {
            "name": "Solar Schmidt GbR",
            "address": { "lines": ["Sonnenweg 7"], "post_code": "12345", "city": "Musterstadt", "country": "DE" },
            "vat_id": "DE987654321",
        },
        "self_billing": { "agreed_on": "2026-12-01", "vat_id": "DE987654321" },
    })
}

fn january() -> Value {
    json!({ "period": { "start": "2027-01-01", "end": "2027-02-01" }, "issue_date": "2027-02-03", "due_date": "2027-02-17", "series": "G-2027" })
}

async fn payout_account(app: &Router, iban: &str) -> Value {
    as_(
        app,
        TOKEN_A,
        "PUT",
        &format!("/v1/accounts/{GEN}/payout-account"),
        Some(&json!({ "iban": iban, "name": "Solar Schmidt GbR" })),
    )
    .await
}

async fn verify(app: &Router, token: &str, revision: &Value) -> (StatusCode, Value) {
    let (status, value, _) = call(
        app,
        "POST",
        &format!("/v1/accounts/{GEN}/payout-account/verification"),
        Some(token),
        Some(&json!({ "revision": revision })),
    )
    .await;
    (status, value)
}

async fn seal(app: &Router) -> Value {
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{GEN}/bills/review"),
        Some(&january()),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{GEN}/bills/confirm"),
        Some(&with(
            &january(),
            &json!({ "number": review["number"], "review": review["review"] }),
        )),
    )
    .await
}

fn run() -> Value {
    json!({ "on": "2027-02-20", "execution": "2027-02-22" })
}

#[expect(
    clippy::too_many_lines,
    reason = "one generator from binding to a returned transfer"
)]
async fn a_generator_is_credited_and_paid_once_on(url: &str) {
    let (app, _) = service(url).await;

    // The feed-in site, and no supply site beside it on the same account.
    as_(
        &app,
        TOKEN_ADAPTER,
        "POST",
        "/v1/sites",
        Some(&site(GEN, CONTRACT, "E-1/1", "feed-in")),
    )
    .await;
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/sites",
        Some(TOKEN_ADAPTER),
        Some(&site(GEN, "mako:vertrag/V-77", "V-77/1", "supply")),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "site_purpose_mixed".into())
    );

    // A charge without an account finds the generator through the binding; one for an unbound
    // contract, or one naming another account, does not.
    let (status, problem) = deliver(
        &app,
        &[json!(with(
            &feed_in("e-x", "-1.00", None),
            &json!({ "source_reference": "mako:einspeisung/E-9" })
        ))],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "account_unresolved".into()
        ),
        "{problem}"
    );
    let (status, problem) = deliver(
        &app,
        &[with(
            &feed_in("e-y", "-1.00", None),
            &json!({ "account": ACCOUNT }),
        )],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "account_unresolved".into()
        ),
        "{problem}"
    );

    // A supply site's contract never resolves a charge without an account.
    as_(
        &app,
        TOKEN_ADAPTER,
        "POST",
        "/v1/sites",
        Some(&site(ACCOUNT, "mako:vertrag/V-55", "V-55/1", "supply")),
    )
    .await;
    let (status, problem) = deliver(
        &app,
        &[with(
            &feed_in("e-z", "-1.00", None),
            &json!({ "source_reference": "mako:vertrag/V-55" }),
        )],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "account_unresolved".into()
        ),
        "{problem}"
    );

    // A first rating, its redelivery, and a correction: one remuneration of -84.20 net.
    let (status, value) = deliver(&app, &[feed_in("e-1", "-80.00", None)]).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let (_, again) = deliver(&app, &[feed_in("e-1", "-80.00", None)]).await;
    assert_eq!(again["replayed"], 1);
    deliver(&app, &[feed_in("e-2", "-4.20", Some("e-1"))]).await;
    let charges = ok(&app, "GET", &format!("/v1/accounts/{GEN}/charges"), None).await;
    assert_eq!(
        charges["charges"].as_array().map(Vec::len),
        Some(2),
        "{charges}"
    );
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": [{
            "profile": "bill-section@1", "key": "einspeisung", "producer": "mako", "contract": CONTRACT,
            "ordinal": 1, "title": "Einspeisung", "legal_basis": ["§ 19 EEG 2023"], "blocks": [],
        }] })),
    )
    .await;

    // Without the agreement, then without a verified payout account, no Gutschrift.
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{GEN}/bills/review"),
        Some(TOKEN_A),
        Some(&january()),
    )
    .await;
    assert!(status.is_client_error(), "{problem}");
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{GEN}/holder"),
        Some(&holder()),
    )
    .await;
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{GEN}/bills/review"),
        Some(TOKEN_A),
        Some(&january()),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "self_billing_missing".into()
        ),
        "{problem}"
    );

    // Four eyes: anna enters, anna may not verify, dora does.
    let entered = payout_account(&app, PAYEE).await;
    assert_eq!(entered["payout_account"]["verified"], false);
    let revision = entered["payout_account"]["revision"].clone();
    let (status, problem) = verify(&app, TOKEN_A, &revision).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "four_eyes".into())
    );
    let (status, verified) = verify(&app, TOKEN_D, &revision).await;
    assert_eq!(
        (status, verified["payout_account"]["verified"].clone()),
        (StatusCode::OK, json!(true))
    );
    let settings = ok(&app, "GET", &format!("/v1/accounts/{GEN}/settings"), None).await;
    let actors: Vec<&str> = settings["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "payout")
        .filter_map(|c| c["actor"].as_str())
        .collect();
    assert_eq!(actors, ["clerk:dora", "clerk:anna"]);

    // The Gutschrift: the generator's remuneration as a credit of 100.20 €.
    let bill = seal(&app).await;
    assert_eq!(bill["request"]["self_billing"]["payee_iban"], PAYEE);
    assert_eq!(bill["computed"]["gross_total"], "-100.20");
    let document = ok(&app, "GET", "/v1/bills/G-2027-000001/document", None).await;
    assert_eq!(document["kind"], "self-billed");
    assert!(document.get("extensions").is_none());
    let statement = ok(&app, "GET", &format!("/v1/accounts/{GEN}/statement"), None).await;
    assert_eq!(
        statement["statement"]["lines"][0]["text_de"],
        "Gutschrift G-2027-000001"
    );

    // A review, a change of the payout account, the review is stale.
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(
        (review["count"].clone(), review["total"].clone()),
        (json!(1), json!("100.20"))
    );
    payout_account(&app, "DE89370400440532013000").await;
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/payouts",
        Some(TOKEN_A),
        Some(&with(&run(), &json!({ "review": review["review"] }))),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "payout_account_unverified".into()),
        "{problem}"
    );
    let skipped = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(skipped["skipped"][0]["reason"], "unverified");
    let entered = payout_account(&app, PAYEE).await;
    verify(&app, TOKEN_D, &entered["payout_account"]["revision"]).await;

    // Confirmed once: one transfer, a stable file; the same clerk confirming again gets
    // the run back, another clerk is refused.
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    let confirm = with(&run(), &json!({ "review": review["review"] }));
    let paid = ok(&app, "POST", "/v1/payouts", Some(&confirm)).await;
    let id = paid["payouts"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(paid["payouts"][0]["remittance"], "Gutschrift G-2027-000001");
    let (status, replayed, _) =
        call(&app, "POST", "/v1/payouts", Some(TOKEN_A), Some(&confirm)).await;
    assert_eq!((status, &replayed["id"]), (StatusCode::OK, &paid["id"]));
    let (status, problem, _) =
        call(&app, "POST", "/v1/payouts", Some(TOKEN_D), Some(&confirm)).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "review_already_used".into())
    );
    let file = format!("/v1/payout-runs/{}/pain.001", paid["id"].as_str().unwrap());
    let first = raw(&app, &file).await;
    assert!(
        first.contains("pain.001.001.09")
            && first.contains(PAYEE)
            && first.contains("100.20")
            && first.contains(&id),
        "{first}"
    );
    assert_eq!(raw(&app, &file).await, first);
    let nothing = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(nothing["count"], 0);

    // Another creditor's clerk sees nothing of it and can record nothing on it.
    let run_path = format!("/v1/payout-runs/{}", paid["id"].as_str().unwrap());
    for path in [run_path.clone(), file.clone()] {
        let (status, _, _) = call(&app, "GET", &path, Some(TOKEN_B), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = call(
        &app,
        "POST",
        &format!("/v1/payouts/{id}/outcome"),
        Some(TOKEN_B),
        Some(&json!({ "state": "executed", "on": "2027-02-22" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Executed, then returned: the credit is open again and paid in the next run.
    let outcome = format!("/v1/payouts/{id}/outcome");
    ok(
        &app,
        "POST",
        &outcome,
        Some(&json!({ "state": "executed", "on": "2027-02-22" })),
    )
    .await;
    ok(
        &app,
        "POST",
        &outcome,
        Some(&json!({ "state": "executed", "on": "2027-02-22" })),
    )
    .await;
    let returned = ok(
        &app,
        "POST",
        &outcome,
        Some(&json!({ "state": "returned", "on": "2027-02-25", "reason": "Konto erloschen" })),
    )
    .await;
    assert_eq!(returned["state"], "returned");
    assert_eq!(returned["outcome_by"], "clerk:anna", "{returned}");

    // mako learns what became of its remuneration, per charge, and nothing twice.
    let told = outcomes(&app, TOKEN_P).await;
    let seen: Vec<&str> = told.iter().filter_map(|o| o["state"].as_str()).collect();
    assert_eq!(seen, ["paid_out", "returned"], "{told:?}");
    let paid_out = &told[0];
    assert_eq!(
        (
            paid_out["direction"].clone(),
            paid_out["amount"]["value"].clone()
        ),
        (json!("out"), json!("100.20"))
    );
    let settled: Vec<&str> = paid_out["settled"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["charge"].as_str())
        .collect();
    assert_eq!(settled, ["e-1", "e-2"], "{paid_out}");
    assert_eq!(
        (&told[1]["direction"], &told[1]["reason"]),
        (&json!("out"), &json!("NARR")),
        "the clerk's words stay in konto: {}",
        told[1]
    );
    assert!(!told[1].to_string().contains("erloschen"));
    for outcome in &told {
        umbrella_check("payment-outcome@1", outcome);
    }
    ok(
        &app,
        "POST",
        &outcome,
        Some(&json!({ "state": "returned", "on": "2027-02-25" })),
    )
    .await;
    let next = ok(
        &app,
        "POST",
        "/v1/payouts/review",
        Some(&json!({ "on": "2027-03-01", "execution": "2027-03-02" })),
    )
    .await;
    assert_eq!(next["total"], "100.20");
    let listed = ok(&app, "GET", &format!("/v1/payouts?account={GEN}"), None).await;
    assert_eq!(listed["payouts"].as_array().map(Vec::len), Some(1));
}

async fn raw(app: &Router, path: &str) -> String {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let request = axum::http::Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {TOKEN_A}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn a_generator_is_credited_and_paid_once() {
    let dir = tempfile::tempdir().unwrap();
    a_generator_is_credited_and_paid_once_on(&sqlite(&dir)).await;
}

/// The scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn a_generator_is_credited_and_paid_once_on_postgres() {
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
    a_generator_is_credited_and_paid_once_on(&url).await;
}

#[cfg_attr(
    debug_assertions,
    ignore = "a time budget holds for optimised code: just perf"
)]
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
async fn a_run_of_a_thousand_accounts_is_quick() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    // One account more than a run takes: it waits for the next run.
    for n in 0..=1_000 {
        let account = format!("VK-{n:06}");
        let mut body = holder();
        body.as_object_mut().unwrap().remove("self_billing");
        ok(
            &app,
            "PUT",
            &format!("/v1/accounts/{account}/holder"),
            Some(&body),
        )
        .await;
        let payment = json!({ "id": format!("g-{n}"), "account": account, "creditor": A, "date": "2027-02-01", "description": "Überzahlung", "amount": "12.34" });
        ok(&app, "POST", "/v1/payments", Some(&payment)).await;
        let entered = as_(
            &app,
            TOKEN_A,
            "PUT",
            &format!("/v1/accounts/{account}/payout-account"),
            Some(&json!({ "iban": PAYEE, "name": "Solar Schmidt GbR" })),
        )
        .await;
        as_(
            &app,
            TOKEN_D,
            "POST",
            &format!("/v1/accounts/{account}/payout-account/verification"),
            Some(&json!({ "revision": entered["payout_account"]["revision"] })),
        )
        .await;
    }
    let start = std::time::Instant::now();
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(review["more"], true);
    let paid = ok(
        &app,
        "POST",
        "/v1/payouts",
        Some(&with(&run(), &json!({ "review": review["review"] }))),
    )
    .await;
    let elapsed = start.elapsed();
    eprintln!("a run of 1,000 accounts reviewed and confirmed: {elapsed:?}");
    assert_eq!(
        (paid["count"].clone(), paid["total"].clone()),
        (json!(1_000), json!("12340.00"))
    );
    assert!(elapsed.as_millis() < 2_000, "{elapsed:?}");
}

/// What the generator paid stays open on the account: every reader of the Gutschrift sees the
/// remuneration alone.
#[tokio::test]
async fn a_gutschrift_leaves_the_accounts_payments_open() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    as_(
        &app,
        TOKEN_ADAPTER,
        "POST",
        "/v1/sites",
        Some(&site(GEN, CONTRACT, "E-1/1", "feed-in")),
    )
    .await;
    deliver(&app, &[feed_in("e-1", "-80.00", None)]).await;
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": [{
            "profile": "bill-section@1", "key": "einspeisung", "producer": "mako", "contract": CONTRACT,
            "ordinal": 1, "title": "Einspeisung", "legal_basis": ["§ 19 EEG 2023"], "blocks": [],
        }] })),
    )
    .await;
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{GEN}/holder"),
        Some(&holder()),
    )
    .await;
    let entered = payout_account(&app, PAYEE).await;
    verify(&app, TOKEN_D, &entered["payout_account"]["revision"]).await;
    let payment = json!({ "id": "g-1", "account": GEN, "creditor": A, "date": "2027-01-10", "description": "Überweisung", "amount": "50.00" });
    ok(&app, "POST", "/v1/payments", Some(&payment)).await;

    let bill = seal(&app).await;
    assert_eq!(
        bill["request"]["payments"].as_array().map_or(0, Vec::len),
        0
    );
    assert_eq!(bill["computed"]["payable"], "-95.20");
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(
        review["total"], "145.20",
        "the payment is paid back with it"
    );
}

/// Under `any`, mako's remuneration settles telco's invoice before the rest is paid out. mako
/// reads the set-off and the payout per charge. telco's invoice was sealed elsewhere and names
/// no charge, and payment-outcome@1 settles charges only: telco is told nothing.
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one credit from the Gutschrift to its set-off and payout"
)]
async fn a_credit_under_any_settles_the_other_engines_invoice() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    as_(
        &app,
        TOKEN_ADAPTER,
        "POST",
        "/v1/sites",
        Some(&site(GEN, CONTRACT, "E-1/1", "feed-in")),
    )
    .await;
    deliver(&app, &[feed_in("e-1", "-80.00", None)]).await;
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": [{
            "profile": "bill-section@1", "key": "einspeisung", "producer": "mako", "contract": CONTRACT,
            "ordinal": 1, "title": "Einspeisung", "legal_basis": ["§ 19 EEG 2023"], "blocks": [],
        }] })),
    )
    .await;
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{GEN}/holder"),
        Some(&holder()),
    )
    .await;
    let entered = payout_account(&app, PAYEE).await;
    verify(&app, TOKEN_D, &entered["payout_account"]["revision"]).await;
    seal(&app).await;
    let invoice = json!({
        "number": "TK-1",
        "digest": format!("sha256:{}", konto_core::Digest::of(b"TK-1")),
        "account": GEN,
        "issue_date": "2027-02-03",
        "due_date": "2027-02-17",
        "gross": "40.00",
        "items": [{ "contract": "telco:contract/C-7", "section": "glasfaser", "category": "S", "rate": "19", "net": "33.61", "tax": "6.39" }],
    });
    as_(&app, TOKEN_TELCO, "POST", "/v1/receivables", Some(&invoice)).await;

    // Without a rule a credit settles its own contract only: all of it is paid out.
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(review["total"], "95.20");

    // mako lets its remuneration settle every claim on the account.
    let mut terms = contracts()[0]["terms"].clone();
    terms["contract"] = json!(CONTRACT);
    terms["set_off"] = json!("any");
    let (status, answer) = send(
        &app,
        MAKO_KEY,
        &[cloud("t-1", MAKO_SOURCE, "collection-terms", &terms)],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/payouts",
        Some(TOKEN_A),
        Some(&with(&run(), &json!({ "review": review["review"] }))),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "stale_evidence".into()),
        "a changed rule makes the review stale: {problem}"
    );
    let review = ok(&app, "POST", "/v1/payouts/review", Some(&run())).await;
    assert_eq!(review["total"], "55.20");
    let paid = ok(
        &app,
        "POST",
        "/v1/payouts",
        Some(&with(&run(), &json!({ "review": review["review"] }))),
    )
    .await;
    let id = paid["payouts"][0]["id"].as_str().unwrap().to_owned();
    ok(
        &app,
        "POST",
        &format!("/v1/payouts/{id}/outcome"),
        Some(&json!({ "state": "executed", "on": "2027-02-22" })),
    )
    .await;

    let mako = outcomes(&app, TOKEN_P).await;
    let telco = outcomes(&app, TOKEN_TELCO).await;
    let seen = |told: &[Value]| -> Vec<String> {
        told.iter()
            .map(|o| o["state"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(seen(&mako), ["set_off", "paid_out"], "{mako:?}");
    assert_eq!(telco.len(), 0, "{telco:?}");
    let parts = |o: &Value| -> Vec<(String, String)> {
        o["settled"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["charge"].as_str().unwrap().to_owned(),
                    s["amount"]["value"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    assert_eq!(mako[0]["amount"]["value"], "40.00");
    assert_eq!(parts(&mako[0]), [("e-1".to_owned(), "40.00".to_owned())]);
    assert_eq!(parts(&mako[1]), [("e-1".to_owned(), "55.20".to_owned())]);
    assert!(mako[0].get("direction").is_none());
    for outcome in &mako {
        assert!(
            !outcome.to_string().contains("Solar Schmidt"),
            "no name in an outcome"
        );
        umbrella_check("payment-outcome@1", outcome);
    }
}
