//! The general ledger over HTTP: an Übergabe cut once, reported, compared and superseded;
//! the month it adds up to; and what kontod refuses on the way.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

async fn service_ledger(url: &str) -> (Router, kontod::Store) {
    let text = ledgers(&ledger_mapping());
    let (app, store, _) = service_with(url, &[("KONTO_LEDGER", &text)]).await;
    (app, store)
}

const HANDOVERS: &str = "/v1/ledger/handovers";

async fn cut(app: &Router) -> (StatusCode, Value) {
    let (status, body, _) = call(app, "POST", HANDOVERS, Some(TOKEN_ACCOUNTING), None).await;
    (status, body)
}

async fn report(app: &Router, number: u64, body: &Value) -> (StatusCode, Value) {
    let path = format!("{HANDOVERS}/{number}/outcome");
    let (status, answer, _) = call(app, "POST", &path, Some(TOKEN_ACCOUNTING), Some(body)).await;
    (status, answer)
}

async fn read(app: &Router, path: &str) -> (StatusCode, Value) {
    let (status, body, _) = call(app, "GET", path, Some(TOKEN_ACCOUNTING), None).await;
    (status, body)
}

fn refusal(body: &Value) -> &str {
    body["type"]
        .as_str()
        .and_then(|t| t.strip_prefix("urn:konto:refusal:"))
        .unwrap_or("")
}

/// The cycle on one database: cut, cut again, post, reconcile, a difference, a late
/// booking, a rejection superseded, and the month at each step.
#[expect(
    clippy::too_many_lines,
    reason = "one Übergabe's life in order; split, each act would repeat the ones before"
)]
async fn the_cycle_holds_on(url: &str) {
    let (app, _) = service_ledger(url).await;
    money_path(&app).await;

    // Cut: a new Übergabe, then the same one while it is open.
    let (status, first) = cut(&app).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(
        (first["number"].clone(), first["status"].clone()),
        (json!(1), json!("open"))
    );
    assert_eq!(first["status_de"], "übergeben");
    let handover = &first["handover"];
    assert_eq!(handover["creditor"], A);
    assert_eq!(handover["from"], 0);
    assert!(
        handover["postings"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
    );
    let (status, again) = cut(&app).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["handover"]["digest"], handover["digest"]);

    // Only konto's own accounts and the mapped ones, never a customer's name.
    let text = handover.to_string();
    let buyer = &request()["buyer"];
    for personal in [
        &buyer["name"],
        &buyer["iban"],
        &buyer["electronic_address"],
        &buyer["address"]["lines"][0],
    ] {
        let personal = personal.as_str().unwrap();
        assert!(!text.contains(personal), "{personal} in the Übergabe");
    }

    // The month before posting: open days block it.
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert_eq!(month["closable"], false, "{month}");
    assert!(
        month["sentence"]
            .as_str()
            .unwrap()
            .starts_with("Januar 2027 kann noch nicht abgeschlossen werden: "),
        "{month}"
    );

    // Posted: the reference is kept; the same report again changes nothing.
    let posted = json!({ "outcome": "posted", "reference": "FI-4711" });
    let (status, answer) = report(&app, 1, &posted).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["status"], "posted");
    assert_eq!(answer["outcome"]["reference"], "FI-4711");
    assert_eq!(answer["outcome"]["reported_by"], "accounting:fi");
    assert_eq!(report(&app, 1, &posted).await.0, StatusCode::OK);
    let (status, other) = report(
        &app,
        1,
        &json!({ "outcome": "posted", "reference": "FI-9999" }),
    )
    .await;
    assert_eq!(
        (status, refusal(&other)),
        (StatusCode::CONFLICT, "handover_settled")
    );
    let (status, late) = report(
        &app,
        1,
        &json!({ "outcome": "rejected", "message": "zu spät" }),
    )
    .await;
    assert_eq!(
        (status, refusal(&late)),
        (StatusCode::CONFLICT, "handover_settled")
    );
    let (_, kept) = read(&app, &format!("{HANDOVERS}/1")).await;
    assert_eq!(
        (
            kept["status"].clone(),
            kept["outcome"]["reference"].clone(),
            kept["outcome"]["reported_by"].clone()
        ),
        (json!("posted"), json!("FI-4711"), json!("accounting:fi"))
    );
    assert!(kept["outcome"]["reported_at"].is_string());

    // Nothing new: no Übergabe.
    assert_eq!(cut(&app).await.0, StatusCode::NO_CONTENT);

    // The general ledger's turnover: a cent off is a difference naming the account, the
    // right turnover after the correction reconciles.
    let totals = handover["totals"].as_array().unwrap().clone();
    let mut off = totals.clone();
    let first_account = off[0]["account"].clone();
    let debit: rust_decimal::Decimal = off[0]["debit"].as_str().unwrap().parse().unwrap();
    off[0]["debit"] = json!((debit + rust_decimal::Decimal::new(1, 2)).to_string());
    let (_, differs) = report(
        &app,
        1,
        &json!({ "outcome": "posted", "reference": "FI-4711", "turnover": off }),
    )
    .await;
    assert_eq!(differs["status"], "difference", "{differs}");
    let differences = differs["comparison"]["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0]["account"], first_account);
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert_eq!(month["closable"], false);
    assert!(
        month["sentence"]
            .as_str()
            .unwrap()
            .contains("weicht Übergabe 1 vom Hauptbuch ab")
    );
    let (_, reconciled) = report(
        &app,
        1,
        &json!({ "outcome": "posted", "reference": "FI-4711", "turnover": totals }),
    )
    .await;
    assert_eq!(reconciled["status"], "reconciled", "{reconciled}");
    assert_eq!(reconciled["status_de"], "abgestimmt");
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert_eq!(month["closable"], true, "{month}");

    // A booking dated in January after the cut: the month waits for it.
    let payment = json!({ "id": "p-late", "account": ACCOUNT, "creditor": A, "date": "2027-01-20", "description": "Überweisung", "amount": "10.00" });
    ok(&app, "POST", "/v1/payments", Some(&payment)).await;
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert_eq!(month["closable"], false);
    let day = month["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["date"] == "2027-01-20")
        .unwrap();
    assert_eq!(day["status_de"], "nicht übergeben", "{month}");

    // Rejected, then superseded by the next cut, which covers the same bookings again.
    let (status, second) = cut(&app).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(second["number"], 2);
    assert_eq!(second["from"], first["to"]);
    let (status, rejected) = report(
        &app,
        2,
        &json!({ "outcome": "rejected", "message": "Periode 01/2027 ist gesperrt." }),
    )
    .await;
    assert_eq!(
        (status, rejected["status"].clone()),
        (StatusCode::OK, json!("rejected"))
    );
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert!(
        month["sentence"].as_str().unwrap().contains("abgelehnt"),
        "{month}"
    );
    let (status, third) = cut(&app).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (third["number"].clone(), third["from"].clone()),
        (json!(3), second["from"].clone())
    );
    assert_eq!(third["handover"]["totals"], second["handover"]["totals"]);
    let (_, replaced) = read(&app, &format!("{HANDOVERS}/2")).await;
    assert_eq!(
        (
            replaced["status"].clone(),
            replaced["superseded_by"].clone()
        ),
        (json!("superseded"), json!(3))
    );
    let (status, refused) = report(&app, 2, &posted).await;
    assert_eq!(
        (status, refusal(&refused)),
        (StatusCode::CONFLICT, "handover_settled")
    );
    report(
        &app,
        3,
        &json!({ "outcome": "posted", "reference": "FI-4712" }),
    )
    .await;
    let (_, month) = read(&app, "/v1/ledger/months/2027-01").await;
    assert_eq!(month["closable"], true, "{month}");

    // The list, newest first, by page.
    let (_, page) = read(&app, &format!("{HANDOVERS}?limit=2")).await;
    let numbers: Vec<_> = page["handovers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["number"].clone())
        .collect();
    assert_eq!(numbers, [json!(3), json!(2)]);
    assert!(page["handovers"][0].get("handover").is_none());
    let (_, rest) = read(
        &app,
        &format!("{HANDOVERS}?limit=2&before={}", page["next"]),
    )
    .await;
    assert_eq!(rest["handovers"][0]["number"], 1);
    assert_eq!(rest["next"], Value::Null);
}

#[tokio::test]
async fn the_books_are_handed_over_once_and_reconciled() {
    let dir = tempfile::tempdir().unwrap();
    the_cycle_holds_on(&sqlite(&dir)).await;
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test reads where its database is"
)]
#[tokio::test]
async fn the_cycle_on_postgres() {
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
    the_cycle_holds_on(&url).await;
}

#[tokio::test]
async fn twenty_cuts_at_once_make_one_handover() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service_ledger(&sqlite(&dir)).await;
    money_path(&app).await;
    let mut cuts = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let app = app.clone();
        cuts.spawn(async move { cut(&app).await });
    }
    let answers = cuts.join_all().await;
    let created = answers
        .iter()
        .filter(|(s, _)| *s == StatusCode::CREATED)
        .count();
    assert_eq!(created, 1);
    assert!(
        answers.iter().all(|(s, b)| {
            matches!(*s, StatusCode::CREATED | StatusCode::OK) && b["number"] == 1
        })
    );
    let (_, list) = read(&app, HANDOVERS).await;
    assert_eq!(list["handovers"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn without_a_mapping_the_ledger_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let (status, body) = cut(&app).await;
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::CONFLICT, "ledger_off")
    );
    // A clerk may do everything for its creditor, so the ledger is off for it as well.
    let (status, body, _) = call(&app, "POST", HANDOVERS, Some(TOKEN_A), None).await;
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::CONFLICT, "ledger_off")
    );
    for token in [
        TOKEN_P,
        TOKEN_SUBSCRIBER,
        TOKEN_ADAPTER,
        TOKEN_C,
        TOKEN_PORTAL,
    ] {
        let (status, body, _) = call(&app, "POST", HANDOVERS, Some(token), None).await;
        assert_eq!(
            (status, refusal(&body)),
            (StatusCode::FORBIDDEN, "role_forbidden"),
            "{token}"
        );
    }
}

#[tokio::test]
async fn an_unmapped_section_blocks_the_cut_until_it_is_mapped() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let mut partial = ledger_mapping();
    partial["revenue"].as_object_mut().unwrap().remove("wasser");
    let text = ledgers(&partial);
    let (app, _, _) = service_with(&url, &[("KONTO_LEDGER", &text)]).await;
    money_path(&app).await;
    let (status, body) = cut(&app).await;
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::UNPROCESSABLE_ENTITY, "ledger_unmapped")
    );
    assert!(
        body["detail"].as_str().unwrap().contains("Income:wasser"),
        "{body}"
    );
    assert_eq!(read(&app, HANDOVERS).await.1["handovers"], json!([]));

    // Restarted with the section mapped, the same bookings are handed over.
    let (app, _) = service_ledger(&url).await;
    assert_eq!(cut(&app).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn another_creditors_handover_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service_ledger(&sqlite(&dir)).await;
    money_path(&app).await;
    assert_eq!(cut(&app).await.0, StatusCode::CREATED);
    for (method, path, body) in [
        ("GET", format!("{HANDOVERS}/1"), None),
        (
            "POST",
            format!("{HANDOVERS}/1/outcome"),
            Some(json!({ "outcome": "posted", "reference": "X" })),
        ),
    ] {
        let (status, _, _) =
            call(&app, method, &path, Some(TOKEN_ACCOUNTING_B), body.as_ref()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    assert_eq!(
        call(&app, "GET", HANDOVERS, Some(TOKEN_ACCOUNTING_B), None)
            .await
            .1["handovers"],
        json!([])
    );
    assert_eq!(
        read(&app, &format!("{HANDOVERS}/1")).await.1["status"],
        "open"
    );
    // B has booked nothing: its cut hands over nothing of A's.
    let (status, _, _) = call(&app, "POST", HANDOVERS, Some(TOKEN_ACCOUNTING_B), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_report_out_of_bounds_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service_ledger(&sqlite(&dir)).await;
    money_path(&app).await;
    cut(&app).await;
    let many: Vec<Value> = (0..10_001)
        .map(|i| json!({ "account": format!("{i}"), "debit": "0.00", "credit": "0.00" }))
        .collect();
    let line = |debit: Value| json!([{ "account": "1400", "debit": debit, "credit": "0.00" }]);
    let duplicate = json!([
        { "account": "1400", "debit": "1.00", "credit": "0.00" },
        { "account": "1400", "debit": "1.00", "credit": "0.00" },
    ]);
    for (why, body) in [
        (
            "10,001 accounts",
            json!({ "outcome": "posted", "reference": "FI-1", "turnover": many }),
        ),
        (
            "a duplicate account",
            json!({ "outcome": "posted", "reference": "FI-1", "turnover": duplicate }),
        ),
        (
            "a tenth of a cent",
            json!({ "outcome": "posted", "reference": "FI-1", "turnover": line(json!("1.001")) }),
        ),
        (
            "a negative turnover",
            json!({ "outcome": "posted", "reference": "FI-1", "turnover": line(json!("-1.00")) }),
        ),
        (
            "a JSON number",
            json!({ "outcome": "posted", "reference": "FI-1", "turnover": line(json!(1.0)) }),
        ),
        (
            "a hidden direction mark",
            json!({ "outcome": "posted", "reference": "FI-\u{202e}1" }),
        ),
        (
            "a hidden direction mark in a message",
            json!({ "outcome": "rejected", "message": "abgelehnt \u{202e}tbeglet" }),
        ),
        ("no reference", json!({ "outcome": "posted" })),
        (
            "a rejection without message",
            json!({ "outcome": "rejected" }),
        ),
        (
            "a rejection with reference",
            json!({ "outcome": "rejected", "message": "nein", "reference": "FI-1" }),
        ),
        (
            "an unknown outcome",
            json!({ "outcome": "booked", "reference": "FI-1" }),
        ),
    ] {
        let (status, body) = report(&app, 1, &body).await;
        assert!(status.is_client_error(), "{why}: {status} {body}");
    }
    let (_, stored) = read(&app, &format!("{HANDOVERS}/1")).await;
    assert_eq!(
        (stored["status"].clone(), stored["outcome"].clone()),
        (json!("open"), Value::Null)
    );
    assert_eq!(
        read(&app, &format!("{HANDOVERS}/9")).await.0,
        StatusCode::NOT_FOUND
    );
    for month in ["2027-13", "27-01", "2027-1", "januar"] {
        let (status, body) = read(&app, &format!("/v1/ledger/months/{month}")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{month}: {body}");
    }
}

#[tokio::test]
async fn a_changed_store_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, _) = service_ledger(&url).await;
    money_path(&app).await;
    cut(&app).await;
    report(
        &app,
        1,
        &json!({ "outcome": "posted", "reference": "FI-1" }),
    )
    .await;
    let payment = json!({ "id": "p-late", "account": ACCOUNT, "creditor": A, "date": "2027-02-21", "description": "Überweisung", "amount": "10.00" });
    ok(&app, "POST", "/v1/payments", Some(&payment)).await;

    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(&url).await.unwrap();
    // A stored root that no longer matches the books: the next cut refuses.
    sqlx::query("UPDATE handovers SET root = 'sha256:00' WHERE number = 1")
        .execute(&raw)
        .await
        .unwrap();
    let (status, body) = cut(&app).await;
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::SERVICE_UNAVAILABLE, "integrity_failure"),
        "{body}"
    );
    let (_, list) = read(&app, HANDOVERS).await;
    assert_eq!(list["handovers"].as_array().unwrap().len(), 1, "{list}");
    // A changed amount in the stored content: reading it refuses.
    sqlx::query("UPDATE handovers SET body = replace(body, '\"amount\":\"', '\"amount\":\"1') WHERE number = 1")
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
    let (status, body) = read(&app, &format!("{HANDOVERS}/1")).await;
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::SERVICE_UNAVAILABLE, "integrity_failure"),
        "{body}"
    );
}

/// The energy community's two months, as the sandbox hands them over: the plant's
/// Gutschrift lands on the creditor's expense and input VAT, never on revenue.
#[tokio::test]
async fn the_community_and_its_gutschrift_are_handed_over() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service_ledger(&sqlite(&dir)).await;
    common::community::months(&app).await;
    let (status, cut) = cut(&app).await;
    assert_eq!(status, StatusCode::CREATED, "{cut}");
    let gutschrift: Vec<&Value> = cut["handover"]["documents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["account"] == common::community::PLANT && d["kind"] == "gutschrift")
        .collect();
    assert!(!gutschrift.is_empty(), "{cut}");
    for line in gutschrift {
        assert!(
            ["3401", "1576"].contains(&line["debit"].as_str().unwrap()),
            "{line}"
        );
        assert_eq!(line["credit"], "1400", "{line}");
    }
}

fn datev_turnover(bytes: &[u8]) -> std::collections::BTreeMap<u32, (i64, i64)> {
    datev::Batch::read(bytes)
        .unwrap()
        .turnover()
        .unwrap()
        .into_iter()
        .map(|(account, t)| (account, (t.debit, t.credit)))
        .collect()
}

/// The Übergabe's postings of one month, in cents per account.
fn month_turnover(handover: &Value, month: &str) -> std::collections::BTreeMap<u32, (i64, i64)> {
    let mut expected = std::collections::BTreeMap::<u32, (i64, i64)>::new();
    for p in handover["postings"].as_array().unwrap() {
        if !p["date"].as_str().unwrap().starts_with(month) {
            continue;
        }
        let cents: rust_decimal::Decimal = p["amount"].as_str().unwrap().parse().unwrap();
        let cents = (cents * rust_decimal::Decimal::ONE_HUNDRED)
            .normalize()
            .to_string()
            .parse::<i64>()
            .unwrap();
        expected
            .entry(p["debit"].as_str().unwrap().parse().unwrap())
            .or_default()
            .0 += cents;
        expected
            .entry(p["credit"].as_str().unwrap().parse().unwrap())
            .or_default()
            .1 += cents;
    }
    expected
}

async fn download(app: &Router, token: &str, path: &str) -> (StatusCode, Vec<u8>, String) {
    use axum::body::Body;
    use tower::ServiceExt as _;
    let request = axum::http::Request::get(path)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let answer = app.clone().oneshot(request).await.unwrap();
    let status = answer.status();
    let disposition = answer
        .headers()
        .get("content-disposition")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes, disposition)
}

/// A month not touched, a malformed one, an unknown line mode, an unknown Übergabe,
/// another creditor's, and roles that may not read the books.
async fn refused_batches(app: &Router, month: &str) {
    for (token, path, status) in [
        (
            TOKEN_ACCOUNTING,
            format!("{HANDOVERS}/1/datev/2026-05"),
            StatusCode::NOT_FOUND,
        ),
        (
            TOKEN_ACCOUNTING,
            format!("{HANDOVERS}/1/datev/2027-13"),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            TOKEN_ACCOUNTING,
            format!("{HANDOVERS}/1/datev/{month}?lines=all"),
            StatusCode::BAD_REQUEST,
        ),
        (
            TOKEN_ACCOUNTING,
            format!("{HANDOVERS}/9/datev/{month}"),
            StatusCode::NOT_FOUND,
        ),
        (
            TOKEN_ACCOUNTING_B,
            format!("{HANDOVERS}/1/datev/{month}"),
            StatusCode::NOT_FOUND,
        ),
        (
            TOKEN_PORTAL,
            format!("{HANDOVERS}/1/datev/{month}"),
            StatusCode::FORBIDDEN,
        ),
        (
            TOKEN_SUBSCRIBER,
            format!("{HANDOVERS}/1/datev/{month}"),
            StatusCode::FORBIDDEN,
        ),
    ] {
        assert_eq!(
            download(app, token, &path).await.0,
            status,
            "{token} {path}"
        );
    }
}

/// The household's Übergabe as DATEV batches: one per month it touches, each equal to the
/// Übergabe's lines of that month, the same bytes on every request, and no personal data.
#[tokio::test]
async fn each_month_of_an_uebergabe_is_a_datev_batch() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service_ledger(&sqlite(&dir)).await;
    money_path(&app).await;
    let (_, first) = cut(&app).await;
    let months: Vec<String> = serde_json::from_value(first["datev"].clone()).unwrap();
    assert!(!months.is_empty(), "{first}");
    let (_, listed) = read(&app, HANDOVERS).await;
    assert_eq!(listed["handovers"][0]["datev"], first["datev"]);

    let buyer = &request()["buyer"];
    for month in &months {
        let path = format!("{HANDOVERS}/1/datev/{month}");
        let (status, summed, disposition) = download(&app, TOKEN_ACCOUNTING, &path).await;
        assert_eq!(status, StatusCode::OK, "{month}");
        assert_eq!(
            disposition,
            format!("attachment; filename=\"EXTF_{A}_Uebergabe-1_{month}.csv\"")
        );
        let expected = month_turnover(&first["handover"], month);
        assert_eq!(datev_turnover(&summed), expected, "{month}");
        assert_eq!(download(&app, TOKEN_ACCOUNTING, &path).await.1, summed);
        assert_eq!(download(&app, TOKEN_A, &path).await.0, StatusCode::OK);

        let (status, documents, _) =
            download(&app, TOKEN_ACCOUNTING, &format!("{path}?lines=documents")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(datev_turnover(&documents), expected);
        let text: String = documents.iter().map(|&b| char::from(b)).collect();
        for personal in [
            &buyer["name"],
            &buyer["iban"],
            &buyer["electronic_address"],
            &buyer["address"]["lines"][0],
        ] {
            assert!(!text.contains(personal.as_str().unwrap()), "{personal}");
        }
    }
    let bills = download(
        &app,
        TOKEN_ACCOUNTING,
        &format!("{HANDOVERS}/1/datev/2027-02?lines=documents"),
    )
    .await
    .1;
    let bills = datev::Batch::read(&bills).unwrap();
    assert!(
        bills
            .bookings()
            .iter()
            .any(|b| b.document() == Some("R-2027-000001"))
    );

    refused_batches(&app, &months[0]).await;

    // A changed stored Übergabe is not rendered.
    let url = sqlite(&dir);
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(&url).await.unwrap();
    sqlx::query("UPDATE handovers SET body = replace(body, '\"amount\":\"', '\"amount\":\"1') WHERE number = 1")
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
    let (status, body, _) = download(
        &app,
        TOKEN_ACCOUNTING,
        &format!("{HANDOVERS}/1/datev/{}", months[0]),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        String::from_utf8_lossy(&body)
    );
}

#[tokio::test]
async fn without_datev_settings_the_batch_is_off_and_no_months_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let mut plain = ledger_mapping();
    plain.as_object_mut().unwrap().remove("datev");
    let text = ledgers(&plain);
    let (app, _, _) = service_with(&sqlite(&dir), &[("KONTO_LEDGER", &text)]).await;
    money_path(&app).await;
    let (_, first) = cut(&app).await;
    assert!(first.get("datev").is_none(), "{first}");
    let (status, body, _) = download(
        &app,
        TOKEN_ACCOUNTING,
        &format!("{HANDOVERS}/1/datev/2027-02"),
    )
    .await;
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (status, refusal(&body)),
        (StatusCode::CONFLICT, "ledger_off")
    );
}
