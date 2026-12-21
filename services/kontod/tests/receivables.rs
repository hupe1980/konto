//! An invoice another system sealed is collected like one of konto's own: found by its
//! number, debited under the mandate it named, dunned, cancelled exactly, and handed over;
//! and one number names one invoice, whoever sealed it.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use konto_core::Digest;
use kontod::store::TABLES;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tower::ServiceExt;

const PATH: &str = "/v1/receivables";
const CONTRACT: &str = "telco:contract/C-7";

fn kind(problem: &Value) -> &str {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
}

/// 40,00 € for telco's contract, issued 03.02.2027 and due 17.02.2027.
fn invoice(number: &str) -> Value {
    json!({
        "number": number,
        "digest": format!("sha256:{}", Digest::of(number.as_bytes())),
        "account": ACCOUNT,
        "issue_date": "2027-02-03",
        "due_date": "2027-02-17",
        "gross": "40.00",
        "items": [{ "contract": CONTRACT, "section": "glasfaser", "category": "S", "rate": "19", "net": "33.61", "tax": "6.39" }],
    })
}

/// The cancellation of `of` under `number`.
fn storno(number: &str, of: &Value) -> Value {
    let mut storno = of.clone();
    let turn = |v: &Value| json!((-v.as_str().unwrap().parse::<Decimal>().unwrap()).to_string());
    storno["number"] = json!(number);
    storno["digest"] = json!(Digest::of(number.as_bytes()).to_string());
    storno["issue_date"] = json!("2027-02-20");
    storno["due_date"] = json!("2027-02-20");
    storno["cancels"] = of["number"].clone();
    storno["gross"] = turn(&of["gross"]);
    for item in storno["items"].as_array_mut().unwrap() {
        item["net"] = turn(&item["net"]);
        item["tax"] = turn(&item["tax"]);
    }
    storno
}

async fn hand(app: &Router, token: &str, body: &Value) -> (StatusCode, Value) {
    let (status, answer, _) = call(app, "POST", PATH, Some(token), Some(body)).await;
    (status, answer)
}

async fn refused(app: &Router, token: &str, body: &Value, status: StatusCode, code: &str) {
    let (got, problem) = hand(app, token, body).await;
    assert_eq!((got, kind(&problem)), (status, code), "{problem}");
}

async fn closing(app: &Router) -> String {
    let path = format!("/v1/accounts/{ACCOUNT}/statement");
    ok(app, "GET", &path, None).await["statement"]["closing_de"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A year of monthly invoices, one cancelled: the statement and the general ledger's totals
/// as computed by hand.
async fn a_year_adds_up_on(url: &str) {
    let text = ledgers(&ledger_mapping());
    let (app, _, _) = service_with(url, &[("KONTO_LEDGER", &text)]).await;
    let mut may = Value::Null;
    for month in 1..=12 {
        let mut body = invoice(&format!("TK-2027-{month:06}"));
        body["issue_date"] = json!(format!("2027-{month:02}-03"));
        body["due_date"] = json!(format!("2027-{month:02}-17"));
        let (status, answer) = hand(&app, TOKEN_TELCO, &body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["open_de"], "offen 40,00 €");
        if month == 5 {
            may = body;
        }
    }
    let mut cancel = storno("TK-2027-000013", &may);
    cancel["issue_date"] = json!("2027-05-20");
    cancel["due_date"] = json!("2027-05-20");
    let (status, answer) = hand(&app, TOKEN_TELCO, &cancel).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["open_de"], "ausgeglichen");
    // The right one in its place, over 30,00 €, and January's paid by transfer.
    let mut right = invoice("TK-2027-000014");
    right["issue_date"] = json!("2027-05-20");
    right["due_date"] = json!("2027-06-03");
    right["items"][0]["net"] = json!("25.21");
    right["items"][0]["tax"] = json!("4.79");
    right["gross"] = json!("30.00");
    let (status, answer) = hand(&app, TOKEN_TELCO, &right).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let payment = json!({ "id": "p-jan", "account": ACCOUNT, "creditor": A, "date": "2027-01-17", "description": "TK-2027-000001", "amount": "40.00" });
    ok(&app, "POST", "/v1/payments", Some(&payment)).await;
    // 11 × 40,00 € + 30,00 € − 40,00 €.
    assert_eq!(closing(&app).await, "Offen 430,00 €");
    let items = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;
    assert_eq!(
        items["items"].as_array().unwrap().len(),
        13,
        "12 invoices and the payment"
    );
    let statement = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    let texts: Vec<&str> = statement["statement"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["date"].as_str().unwrap().starts_with("2027-05"))
        .map(|l| {
            assert_eq!(l["kind"], "receivable");
            l["text_de"].as_str().unwrap()
        })
        .collect();
    assert_eq!(
        texts,
        [
            "Rechnung TK-2027-000005, gesondert zugestellt",
            "Storno TK-2027-000013 zur Rechnung TK-2027-000005, gesondert zugestellt",
            "Rechnung TK-2027-000014, gesondert zugestellt"
        ]
    );

    // The general ledger: 13 invoices debit 1400, one cancellation and the payment credit it.
    let (status, cut, _) = call(
        &app,
        "POST",
        "/v1/ledger/handovers",
        Some(TOKEN_ACCOUNTING),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{cut}");
    let totals = cut["handover"]["totals"].as_array().unwrap();
    let side = |account: &str| {
        let t = totals.iter().find(|t| t["account"] == account).unwrap();
        (
            t["debit"].as_str().unwrap().to_owned(),
            t["credit"].as_str().unwrap().to_owned(),
        )
    };
    assert_eq!(side("1400"), ("510.00".into(), "80.00".into()));
    assert_eq!(side("8401"), ("33.61".into(), "428.53".into()));
    assert_eq!(side("1776"), ("6.39".into(), "81.47".into()));
}

async fn one_number_is_one_invoice_on(url: &str) {
    let (app, _) = service(url).await;
    let body = invoice("TK-2027-000001");
    let (_, first) = hand(&app, TOKEN_TELCO, &body).await;
    assert_eq!(first["replayed"], false);

    // Again: the answer and the header say it is a repeat.
    let request = Request::post(PATH)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN_TELCO}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let answer = app.clone().oneshot(request).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["idempotent-replayed"], "true");
    let (_, again) = hand(&app, TOKEN_TELCO, &body).await;
    assert_eq!(again["entry"], first["entry"]);
    assert_eq!(closing(&app).await, "Offen 40,00 €");

    // After a restart too.
    let (restarted, _) = service(url).await;
    let (_, again) = hand(&restarted, TOKEN_TELCO, &body).await;
    assert_eq!(
        (again["replayed"].clone(), again["entry"].clone()),
        (json!(true), first["entry"].clone())
    );

    // Any other content under the number is refused, and a sender does not try it again.
    for change in [
        json!({ "due_date": "2027-02-18" }),
        json!({ "digest": Digest::of(b"other").to_string() }),
        json!({ "mandate": "M-1" }),
        json!({ "account": "VK-9" }),
    ] {
        refused(
            &app,
            TOKEN_TELCO,
            &with(&body, &change),
            StatusCode::UNPROCESSABLE_ENTITY,
            "duplicate_id",
        )
        .await;
    }

    // konto's own numbers: one it sealed, and one its series has not reached yet.
    holder(&app).await;
    seal_january(&app).await;
    for number in ["R-2027-000001", "R-2027-000042"] {
        refused(
            &app,
            TOKEN_TELCO,
            &invoice(number),
            StatusCode::UNPROCESSABLE_ENTITY,
            "duplicate_id",
        )
        .await;
    }
}

/// A series of konto's own that starts where an invoice from elsewhere already is.
async fn konto_never_seals_a_taken_number_on(url: &str) {
    let (app, store) = service(url).await;
    let (status, answer) = hand(&app, TOKEN_TELCO, &invoice("R-2027-000001")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let review = prepared_review(&app).await;
    let confirm = with(
        &january(),
        &json!({ "series": "R-2027", "number": { "series": "R-2027", "sequence": 1 }, "review": review["review"] }),
    );
    let path = format!("/v1/accounts/{ACCOUNT}/bills/confirm");
    let (status, problem, _) = call(&app, "POST", &path, Some(TOKEN_A), Some(&confirm)).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "duplicate_id"),
        "{problem}"
    );
    assert_eq!(store.bill(A, "R-2027-000001").await.unwrap(), None);
    assert_eq!(store.last_number(A, "R-2027").await.unwrap(), 0);
}

async fn who_may_hand_over_what_on(url: &str) {
    let (app, _) = service(url).await;
    let body = invoice("TK-1");
    // mako names telco's contract.
    refused(
        &app,
        TOKEN_P,
        &body,
        StatusCode::FORBIDDEN,
        "foreign_contract",
    )
    .await;
    for token in [TOKEN_C, TOKEN_PORTAL, TOKEN_ACCOUNTING, TOKEN_SUBSCRIBER] {
        refused(&app, token, &body, StatusCode::FORBIDDEN, "role_forbidden").await;
    }
    // The creditor comes from the credential: the other one's clerk books in their books.
    let (status, _) = hand(&app, TOKEN_B, &body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(closing(&app).await, "Ausgeglichen");
    let (_, found, _) = call(&app, "GET", "/v1/search?q=TK-1", Some(TOKEN_A), None).await;
    assert_eq!(found["results"], json!([]), "{found}");
    refused(
        &app,
        TOKEN_TELCO,
        &storno("TK-2", &body),
        StatusCode::NOT_FOUND,
        "not_booked",
    )
    .await;

    // What does not add up books nothing.
    for (change, code) in [
        (json!({ "gross": "40.01" }), "invalid_amount"),
        (json!({ "gross": "0", "items": [] }), "invalid_amount"),
        (json!({ "due_date": "2027-02-01" }), "due_before_issue"),
        (json!({ "issue_date": "2025-02-01" }), "outside_books"),
        (
            json!({ "items": vec![body["items"][0].clone(); 201] }),
            "too_large",
        ),
    ] {
        let (status, problem) = hand(&app, TOKEN_TELCO, &with(&body, &change)).await;
        assert!(status.is_client_error());
        assert_eq!(kind(&problem), code, "{problem}");
    }
    let (status, problem) = hand(&app, TOKEN_TELCO, &with(&body, &json!({ "vat": 1 }))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        problem["detail"].as_str().unwrap().contains("vat"),
        "{problem}"
    );
    assert_eq!(closing(&app).await, "Ausgeglichen");
}

async fn a_cancellation_is_the_exact_opposite_once_on(url: &str) {
    let (app, _) = service(url).await;
    let body = invoice("TK-1");
    hand(&app, TOKEN_TELCO, &body).await;
    let mut partial = storno("TK-2", &body);
    partial["items"][0]["net"] = json!("-8.40");
    partial["items"][0]["tax"] = json!("-1.60");
    partial["gross"] = json!("-10.00");
    refused(
        &app,
        TOKEN_TELCO,
        &partial,
        StatusCode::UNPROCESSABLE_ENTITY,
        "cancellation_mismatch",
    )
    .await;
    // Paid first: the money stays as a credit the clerk can pay out.
    let payment = json!({ "id": "p-1", "account": ACCOUNT, "creditor": A, "date": "2027-02-10", "description": "TK-1", "amount": "40.00" });
    ok(&app, "POST", "/v1/payments", Some(&payment)).await;
    let allocation = json!({ "payment": "p-1", "on": "2027-02-10", "purpose": { "kind": "bill", "value": "TK-1" } });
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/review"),
        Some(&allocation),
    )
    .await;
    assert_eq!(review["allocation"]["applied"][0][0], "TK-1#0", "{review}");
    ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/confirm"),
        Some(&with(&allocation, &json!({ "review": review["review"] }))),
    )
    .await;
    let cancel = storno("TK-2", &body);
    let (status, answer) = hand(&app, TOKEN_TELCO, &cancel).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["open_de"], "Guthaben 40,00 €");
    let (_, again) = hand(&app, TOKEN_TELCO, &cancel).await;
    assert_eq!(again["replayed"], true);
    refused(
        &app,
        TOKEN_TELCO,
        &storno("TK-3", &body),
        StatusCode::UNPROCESSABLE_ENTITY,
        "cancellation_mismatch",
    )
    .await;
}

/// A run takes an invoice only under the mandate it named, announced long enough before.
async fn a_debit_run_takes_what_was_announced_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    let mandate = settings["payment"]["mandate"]
        .as_str()
        .unwrap_or_else(|| panic!("{settings}"))
        .to_owned();
    let announced = with(&invoice("TK-1"), &json!({ "mandate": mandate }));
    let silent = invoice("TK-2");
    let foreign = with(&invoice("TK-3"), &json!({ "mandate": "OTHER-1" }));
    let late = with(
        &invoice("TK-4"),
        &json!({ "mandate": mandate, "issue_date": "2027-03-01", "due_date": "2027-03-01" }),
    );
    for body in [&announced, &silent, &foreign, &late] {
        let (status, answer) = hand(&app, TOKEN_TELCO, body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
    let run = json!({ "collection": "2027-03-03" });
    let review = ok(&app, "POST", "/v1/debits/review", Some(&run)).await;
    assert_eq!(review["count"], 1, "{review}");
    assert_eq!(review["debits"][0]["bills"], json!(["TK-1"]), "{review}");
    assert_eq!(review["debits"][0]["amount"], "40.00");
    let done = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(&run, &json!({ "review": review["review"] }))),
    )
    .await;
    // Cancelled while the debit runs, then returned: nothing is owed for it but the fee.
    let mut cancel = storno("TK-5", &announced);
    cancel["issue_date"] = json!("2027-03-04");
    cancel["due_date"] = json!("2027-03-04");
    let (status, answer) = hand(&app, TOKEN_TELCO, &cancel).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let debit = done["debits"][0]["id"].as_str().unwrap();
    ok(
        &app,
        "POST",
        &format!("/v1/debits/{debit}/return"),
        Some(&json!({ "on": "2027-03-08", "reason": "AM04" })),
    )
    .await;
    // TK-2, TK-3 and TK-4 are still owed.
    assert_eq!(closing(&app).await, "Offen 120,00 €");
}

/// The Desk and the bank find it by its number.
async fn it_is_found_by_its_number_on(url: &str) {
    let (app, store) = service(url).await;
    hand(&app, TOKEN_TELCO, &invoice("TK-2027-000001")).await;
    let found = ok(&app, "GET", "/v1/search?q=tk-2027-000001", None).await;
    assert_eq!(
        (
            found["results"][0]["account"].as_str(),
            found["results"][0]["matched"].as_str(),
            found["results"][0]["open_de"].as_str()
        ),
        (Some(ACCOUNT), Some("bill"), Some("offen 40,00 €")),
        "{found}"
    );
    // What a bank line's Verwendungszweck is matched with.
    assert_eq!(
        store.bill_account(A, "TK-2027-000001").await.unwrap(),
        Some(ACCOUNT.to_owned())
    );
    // konto holds no document of it and gives no verdict on it.
    for rest in ["", "/html", "/pdf", "/document", "/xrechnung"] {
        let path = format!("/v1/bills/TK-2027-000001{rest}");
        let (status, _, _) = call(&app, "GET", &path, Some(TOKEN_A), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

/// Dunned like any claim: the engine sees which claim came from elsewhere, and the
/// cancellation lifts the suspension.
async fn arrears_are_dunned_and_lifted_on(url: &str) {
    let (app, _) = service(url).await;
    let mut body = invoice("ST-1");
    body["items"][0]["contract"] = json!("mako:vertrag/V-77");
    body["items"][0]["section"] = json!("strom");
    body["issue_date"] = json!("2027-01-15");
    body["due_date"] = json!("2027-02-01");
    let (status, answer) = hand(&app, TOKEN_P, &body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let mut terms = contracts()[0]["terms"].clone();
    terms["minimum"] = json!({ "at_least": { "currency": "EUR", "value": "1", "scale": 0 } });
    let (status, _) = send(
        &app,
        MAKO_KEY,
        &[cloud("t-1", MAKO_SOURCE, "collection-terms", &terms)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let site = json!({ "account": ACCOUNT, "engine": "mako", "contract": "mako:vertrag/V-77", "component": "V-77/1", "product": "p-77" });
    let (status, bound, _) =
        call(&app, "POST", "/v1/sites", Some(TOKEN_ADAPTER), Some(&site)).await;
    assert!(status.is_success(), "{bound}");
    let facts = json!({ "on": "2027-04-01", "letters": { "reminder": "2027-02-20", "threat": "2027-03-01" } });
    let proposal = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/proposal"),
        Some(&with(&facts, &json!({ "contract": "mako:vertrag/V-77" }))),
    )
    .await;
    let decision = json!({ "proposal": proposal["proposal"], "decision": "approve", "reason": "Kein Härtefall bekannt.", "sites": [bound["site"]["id"]] });
    let decided = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/decision"),
        Some(&with(&facts, &decision)),
    )
    .await;
    let reference = decided["order"]["client_reference"].as_str().unwrap();
    let claims = as_(
        &app,
        TOKEN_P,
        "GET",
        &format!(
            "/v1/orders/claims?client_reference={}",
            reference.replace(':', "%3A").replace('/', "%2F")
        ),
        None,
    )
    .await;
    assert_eq!(claims["trace"], "elsewhere", "{claims}");
    let claim = &claims["claims"][0];
    assert_eq!(
        (claim["bill"].as_str(), claim["trace"].as_str()),
        (Some("ST-1"), Some("elsewhere"))
    );
    assert_eq!(claim["charges"], json!([]));

    let mut cancel = storno("ST-2", &body);
    cancel["issue_date"] = json!("2027-04-02");
    cancel["due_date"] = json!("2027-04-02");
    let (status, answer) = hand(&app, TOKEN_P, &cancel).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let list = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/suspensions"),
        None,
    )
    .await;
    let orders = list["suspensions"][0]["orders"].as_array().unwrap();
    assert_eq!(orders[1]["action"], "resume", "{list}");
}

/// Two kontods on one database: hand-overs racing on both are each booked once, and none is
/// sent back to its sender.
async fn hand_overs_race_on(url: &str) {
    let (one, _) = service(url).await;
    let (two, _) = service(url).await;
    // Both have the books in memory before the race.
    closing(&one).await;
    closing(&two).await;
    for n in 1..=8 {
        let same = invoice(&format!("TK-{n}"));
        let other = invoice(&format!("TX-{n}"));
        let (a, b) = tokio::join!(
            hand(&one, TOKEN_TELCO, &same),
            hand(&two, TOKEN_TELCO, if n % 2 == 0 { &same } else { &other }),
        );
        for (status, answer) in [&a, &b] {
            assert_eq!(*status, StatusCode::OK, "{n}: {answer}");
        }
        if n % 2 == 0 {
            assert_eq!(a.1["entry"], b.1["entry"], "one invoice, one entry");
        }
    }
    // The same invoice eight times at once: booked once, seven repeats.
    let mut calls = tokio::task::JoinSet::new();
    for n in 0..8 {
        let app = if n % 2 == 0 { one.clone() } else { two.clone() };
        calls.spawn(async move { hand(&app, TOKEN_TELCO, &invoice("TK-9")).await });
    }
    let answers = calls.join_all().await;
    let first = &answers[0].1["entry"];
    for (status, answer) in &answers {
        assert_eq!((*status, &answer["entry"]), (StatusCode::OK, first));
    }
    let repeats = answers.iter().filter(|(_, a)| a["replayed"] == true);
    assert_eq!(repeats.count(), 7);
    // 9 TK and the 4 odd TX invoices.
    let (fresh, _) = service(url).await;
    assert_eq!(closing(&fresh).await, "Offen 520,00 €");
}

macro_rules! on_sqlite {
    ($($name:ident => $on:ident),+ $(,)?) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let dir = tempfile::tempdir().unwrap();
            $on(&sqlite(&dir)).await;
        }
    )+

    /// Every scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database; each
    /// starts from empty tables.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[expect(
        clippy::disallowed_methods,
        reason = "the database for this test comes from the environment"
    )]
    async fn the_scenarios_on_postgres() {
        let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
            eprintln!("KONTO_TEST_POSTGRES not set: skipped");
            return;
        };
        $(
            empty(&url).await;
            $on(&url).await;
        )+
    }};
}

async fn empty(url: &str) {
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(url).await.unwrap();
    for table in TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;
}

on_sqlite! {
    a_year_adds_up => a_year_adds_up_on,
    one_number_is_one_invoice => one_number_is_one_invoice_on,
    konto_never_seals_a_taken_number => konto_never_seals_a_taken_number_on,
    who_may_hand_over_what => who_may_hand_over_what_on,
    a_cancellation_is_the_exact_opposite_once => a_cancellation_is_the_exact_opposite_once_on,
    a_debit_run_takes_what_was_announced => a_debit_run_takes_what_was_announced_on,
    it_is_found_by_its_number => it_is_found_by_its_number_on,
    arrears_are_dunned_and_lifted => arrears_are_dunned_and_lifted_on,
    hand_overs_race => hand_overs_race_on,
}
