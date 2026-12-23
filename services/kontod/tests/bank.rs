//! The bank side: another ledger is taken over, a direct debit run collects the household's
//! bill, and the bank's statement brings a matched transfer, an unmatched one and the
//! debit's return, which reopens the bill with the bank's reason and fee.

mod common;

use std::fmt::Write as _;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const IMPORTED: &str = "VK-2000001";
const CREDIT: &str = "VK-2000002";
const OWN_IBAN: &str = "DE89370400440532013000";
const IMPORTED_IBAN: &str = "DE75512108001245126199";

fn kind(problem: &Value) -> String {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned()
}

/// POST a raw body; the answer as JSON, or as text when it is none.
async fn post_raw(app: &Router, path: &str, body: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN_A}"))
        .header(header::CONTENT_TYPE, "application/xml")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
    )
}

async fn get_text(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, String) {
    let mut req = Request::builder().uri(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into())
}

fn import(balance: &str) -> Value {
    json!({
        "id": "altsystem-2027-02",
        "on": "2027-02-28",
        "total": "40.00",
        "accounts": [
            {
                "account": IMPORTED,
                "balance": balance,
                "items": [
                    { "key": "OP-1", "contract": "mako:vertrag/V-91", "due": "2027-01-15", "amount": "30.00", "text": "Abschlag Januar" },
                    { "key": "OP-2", "contract": "mako:vertrag/V-91", "due": "2027-02-15", "amount": "20.00", "text": "Abschlag Februar" },
                ],
                "mandate": { "reference": "ALT-4711", "iban": IMPORTED_IBAN, "account_holder": "Max Müller", "signed": "2024-05-02", "used": true },
            },
            {
                "account": CREDIT,
                "balance": "-10.00",
                "items": [
                    { "key": "OP-3", "due": "2027-02-01", "amount": "-10.00", "text": "Guthaben Schlussrechnung" },
                ],
            },
        ],
    })
}

struct Entry<'a> {
    reference: &'a str,
    amount: &'a str,
    credit: bool,
    e2e: Option<&'a str>,
    mandate: Option<&'a str>,
    iban: Option<&'a str>,
    remittance: Option<&'a str>,
    reason: Option<&'a str>,
    /// The booking day; 03.03.2027 when none is named.
    booked: Option<&'a str>,
}

const BLANK: Entry<'static> = Entry {
    reference: "",
    amount: "0.00",
    credit: true,
    e2e: None,
    mandate: None,
    iban: None,
    remittance: None,
    reason: None,
    booked: None,
};

fn ntries(entries: &[Entry<'_>]) -> String {
    let side = |credit: bool| if credit { "CRDT" } else { "DBIT" };
    let mut body = String::new();
    for e in entries {
        {
            let refs = format!(
                "<Refs>{}{}</Refs>",
                e.e2e
                    .map(|v| format!("<EndToEndId>{v}</EndToEndId>"))
                    .unwrap_or_default(),
                e.mandate
                    .map(|v| format!("<MndtId>{v}</MndtId>"))
                    .unwrap_or_default(),
            );
            let party = e
                .iban
                .map(|i| format!("<RltdPties><Dbtr><Pty><Nm>Zahler</Nm></Pty></Dbtr><DbtrAcct><Id><IBAN>{i}</IBAN></Id></DbtrAcct></RltdPties>"))
                .unwrap_or_default();
            let rmt = e
                .remittance
                .map(|r| format!("<RmtInf><Ustrd>{r}</Ustrd></RmtInf>"))
                .unwrap_or_default();
            let rtr = e
                .reason
                .map(|r| format!("<RtrInf><Rsn><Cd>{r}</Cd></Rsn></RtrInf>"))
                .unwrap_or_default();
            write!(
                body,
                r#"<Ntry><Amt Ccy="EUR">{a}</Amt><CdtDbtInd>{s}</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts><BookgDt><Dt>{d}</Dt></BookgDt><ValDt><Dt>{d}</Dt></ValDt><AcctSvcrRef>{r}</AcctSvcrRef><BkTxCd><Domn><Cd>PMNT</Cd><Fmly><Cd>RCDT</Cd><SubFmlyCd>ESCT</SubFmlyCd></Fmly></Domn></BkTxCd><NtryDtls><TxDtls>{refs}<Amt Ccy="EUR">{a}</Amt><CdtDbtInd>{s}</CdtDbtInd>{party}{rmt}{rtr}</TxDtls></NtryDtls></Ntry>"#,
                a = e.amount,
                s = side(e.credit),
                r = e.reference,
                d = e.booked.unwrap_or("2027-03-03"),
            ).unwrap();
        }
    }
    body
}

/// The night's statement, with its balances.
fn camt053(
    message: &str,
    account: &str,
    (opening, closing): (&str, &str),
    entries: &[Entry<'_>],
) -> String {
    let body = ntries(entries);
    let balance = |code: &str, amount: &str| {
        format!(
            r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2027-03-03</Dt></Dt></Bal>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><GrpHdr><MsgId>{message}</MsgId><CreDtTm>2027-03-04T06:00:00</CreDtTm></GrpHdr><Stmt><Id>{message}-1</Id><Acct><Id><IBAN>{account}</IBAN></Id></Acct>{}{}{body}</Stmt></BkToCstmrStmt></Document>"#,
        balance("OPBD", opening),
        balance("CLBD", closing),
    )
}

/// The intraday notification: the same bookings, no balances.
fn camt054(message: &str, entries: &[Entry<'_>]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.054.001.08"><BkToCstmrDbtCdtNtfctn><GrpHdr><MsgId>{message}</MsgId><CreDtTm>2027-03-03T12:00:00</CreDtTm></GrpHdr><Ntfctn><Id>{message}-1</Id><Acct><Id><IBAN>{OWN_IBAN}</IBAN></Id></Acct>{}</Ntfctn></BkToCstmrDbtCdtNtfctn></Document>"#,
        ntries(entries)
    )
}

fn run_body(collection: &str) -> Value {
    json!({ "collection": collection })
}

#[expect(
    clippy::too_many_lines,
    reason = "one story from import to a reopened bill"
)]
async fn the_bank_side_on(url: &str) {
    let (app, _) = service(url).await;

    // The import is proven to the cent: a wrong balance refuses it whole and names the account.
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/ledger/imports",
        Some(TOKEN_A),
        Some(&import("49.00")),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "import_unbalanced".into()),
        "{problem}"
    );
    assert_eq!(problem["subject"], IMPORTED);
    let imported = ok(&app, "POST", "/v1/ledger/imports", Some(&import("50.00"))).await;
    assert_eq!(
        (
            imported["accounts"].as_i64(),
            imported["items"].as_i64(),
            imported["mandates"].as_i64()
        ),
        (Some(2), Some(3), Some(1))
    );
    assert_eq!(imported["total_de"], "40,00 €");
    let again = ok(&app, "POST", "/v1/ledger/imports", Some(&import("50.00"))).await;
    assert_eq!(again["replayed"], true);
    let items = ok(&app, "GET", &format!("/v1/accounts/{IMPORTED}/items"), None).await;
    assert_eq!(items["items"].as_array().unwrap().len(), 2, "{items}");

    // The household's December bill names its mandate; it was issued 04.01.2027.
    seal_december(&app).await;

    // A Saturday is no collection day: the refusal names the next TARGET day.
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/debits/review",
        Some(TOKEN_A),
        Some(&run_body("2027-03-06")),
    )
    .await;
    assert_eq!(
        (status, kind(&problem), problem["subject"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "not_a_target_day".into(),
            Some("2027-03-08")
        ),
        "{problem}"
    );

    // The run collects the household's bill, FRST under its new mandate.
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-03")),
    )
    .await;
    assert_eq!(review["count"], 1, "{review}");
    let debit = &review["debits"][0];
    assert_eq!(debit["account"], ACCOUNT);
    assert_eq!(debit["sequence"], "FRST");
    let bill = debit["bills"][0].as_str().unwrap().to_owned();
    assert!(bill.starts_with("R-2026-"), "{bill}");
    let amount = debit["amount"].as_str().unwrap().to_owned();
    let confirmed = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-03"),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    let run = confirmed["id"].as_str().unwrap().to_owned();
    let debit_id = confirmed["debits"][0]["id"].as_str().unwrap().to_owned();
    assert!(debit_id.starts_with(&run));
    // The same clerk confirming again gets the run back; another clerk is refused.
    let again = with(
        &run_body("2027-03-03"),
        &json!({ "review": review["review"] }),
    );
    let (status, replayed, _) = call(&app, "POST", "/v1/debits", Some(TOKEN_A), Some(&again)).await;
    assert_eq!(
        (status, &replayed["id"]),
        (StatusCode::OK, &confirmed["id"])
    );
    let (status, problem, _) = call(&app, "POST", "/v1/debits", Some(TOKEN_D), Some(&again)).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "review_already_used".into())
    );

    // The file is pain.008.001.08 with one FRST block, the same bytes on every read.
    let (status, file) = get_text(
        &app,
        &format!("/v1/debit-runs/{run}/pain.008"),
        Some(TOKEN_A),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for part in [
        "urn:iso:std:iso:20022:tech:xsd:pain.008.001.08",
        &format!("<MsgId>{run}</MsgId>"),
        &format!("<PmtInfId>{run}-FRST</PmtInfId>"),
        "<SeqTp>FRST</SeqTp>",
        "<ReqdColltnDt>2027-03-03</ReqdColltnDt>",
        "<Id>DE98ZZZ09999999999</Id>",
        &format!("<EndToEndId>{debit_id}</EndToEndId>"),
        &format!("<Ustrd>Rechnung {bill}</Ustrd>"),
    ] {
        assert!(file.contains(part), "{part} missing from {file}");
    }
    assert!(!file.contains("RCUR"));
    let (_, again) = get_text(
        &app,
        &format!("/v1/debit-runs/{run}/pain.008"),
        Some(TOKEN_A),
    )
    .await;
    assert_eq!(file, again);

    // The statement: the collection, a transfer naming the imported account, one naming
    // nothing konto knows, and the collection's return with a 3,00 € fee.
    let returned: rust_decimal::Decimal =
        amount.parse::<rust_decimal::Decimal>().unwrap() + rust_decimal::Decimal::new(300, 2);
    let returned = returned.to_string();
    let entries = [
        Entry {
            reference: "BANK-1",
            amount: &amount,
            e2e: Some(&debit_id),
            ..BLANK
        },
        Entry {
            reference: "BANK-2",
            amount: "50.00",
            iban: Some(IMPORTED_IBAN),
            remittance: Some("Abschlag VK-2000001 Max Mueller"),
            ..BLANK
        },
        Entry {
            reference: "BANK-3",
            amount: "99.00",
            iban: Some("DE44500105175407324931"),
            remittance: Some("Danke"),
            ..BLANK
        },
        Entry {
            reference: "BANK-4",
            amount: &returned,
            credit: false,
            e2e: Some(&debit_id),
            reason: Some("AM04"),
            ..BLANK
        },
    ];
    let closing = |opening: &str| {
        let o: rust_decimal::Decimal = opening.parse().unwrap();
        (o + rust_decimal::Decimal::new(14_900, 2) - rust_decimal::Decimal::new(300, 2)).to_string()
    };
    let statement = camt053(
        "STMT-0303",
        OWN_IBAN,
        ("1000.00", &closing("1000.00")),
        &entries,
    );
    let (status, read) = post_raw(&app, "/v1/bank/files", &statement).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(
        (read["booked"].as_u64(), read["open"].as_u64()),
        (Some(3), Some(1)),
        "{read}"
    );
    let lines = read["lines"].as_array().unwrap();
    assert_eq!(lines[0]["target"], format!("debit:{debit_id}"));
    assert_eq!(lines[1]["account"], IMPORTED);
    assert_eq!(lines[1]["rule"], "remittance");
    assert_eq!(lines[2]["state"], "open");
    assert_eq!(lines[3]["target"], format!("debit-return:{debit_id}"));
    assert_eq!(lines[3]["fee_de"], "3,00 €");
    assert_eq!(lines[3]["reason_de"], "Deckung unzureichend (AM04)");

    // The return reopened the bill with its reason and booked the fee as an item of its own.
    let statement_view = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    let text = statement_view.to_string();
    assert!(
        text.contains(&format!(
            "Rücklastschrift {debit_id}: Deckung unzureichend (AM04)"
        )),
        "{text}"
    );
    let debits = ok(&app, "GET", &format!("/v1/debits?account={ACCOUNT}"), None).await;
    assert_eq!(debits["debits"][0]["state"], "returned");
    assert_eq!(debits["debits"][0]["fee"], "3.00");
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    assert_eq!(
        settings["payment"]["method"], "direct_debit",
        "AM04 keeps it: {settings}"
    );

    // The same statement again books nothing; another file under its id is refused.
    let (status, again) = post_raw(&app, "/v1/bank/files", &statement).await;
    assert_eq!(
        (status, again["replayed"].as_u64()),
        (StatusCode::OK, Some(4)),
        "{again}"
    );
    let changed = camt053("STMT-0303", OWN_IBAN, ("1000.00", "1000.00"), &[]);
    let (status, problem) = post_raw(&app, "/v1/bank/files", &changed).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "bank_file_changed".into()),
        "{problem}"
    );
    let foreign = camt053("STMT-X", "DE02120300000000202051", ("0.00", "0.00"), &[]);
    let (status, problem) = post_raw(&app, "/v1/bank/files", &foreign).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "statement_foreign".into()),
        "{problem}"
    );
    let unbalanced = camt053("STMT-U", OWN_IBAN, ("0.00", "1.00"), &[]);
    let (status, problem) = post_raw(&app, "/v1/bank/files", &unbalanced).await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "statement_unbalanced".into()
        ),
        "{problem}"
    );

    // The unmatched line waits for a clerk, who assigns it.
    let open = ok(&app, "GET", "/v1/bank/lines?state=open", None).await;
    let open_line = open["lines"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(open["lines"].as_array().unwrap().len(), 1);
    let assigned = ok(
        &app,
        "POST",
        &format!("/v1/bank/lines/{open_line}/assign"),
        Some(&json!({ "account": CREDIT })),
    )
    .await;
    assert_eq!(
        (assigned["state"].as_str(), assigned["rule"].as_str()),
        (Some("booked"), Some("clerk"))
    );
    let open = ok(&app, "GET", "/v1/bank/lines?state=open", None).await;
    assert_eq!(open["lines"], json!([]));

    // An account whose debit came back is not collected again until it is cleared.
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-05")),
    )
    .await;
    assert_eq!(review["count"], 0, "{review}");
    assert_eq!(review["skipped"][0]["reason"], "returned", "{review}");

    // Another creditor sees none of it: no lines, no run, no line to assign.
    let (_, theirs, _) = call(&app, "GET", "/v1/bank/lines", Some(TOKEN_B), None).await;
    assert_eq!(theirs["lines"], json!([]), "{theirs}");
    for path in [
        format!("/v1/debit-runs/{run}"),
        format!("/v1/debit-runs/{run}/pain.008"),
    ] {
        let (status, _, _) = call(&app, "GET", &path, Some(TOKEN_B), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = call(
        &app,
        "POST",
        &format!("/v1/bank/lines/{open_line}/dismiss"),
        Some(TOKEN_B),
        Some(&json!({ "reason": "fremd" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_bank_side() {
    let dir = tempfile::tempdir().unwrap();
    the_bank_side_on(&sqlite(&dir)).await;
}

/// The scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_bank_side_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    sqlx::any::install_default_drivers();
    fresh(&url).await;
    the_bank_side_on(&url).await;
    fresh(&url).await;
    the_bank_side_refuses_on(&url).await;
    fresh(&url).await;
    the_mandate_ends_on(&url).await;
    fresh(&url).await;
    two_collections_in_one_week_on(&url).await;
}

async fn fresh(url: &str) {
    let raw = sqlx::AnyPool::connect(url).await.unwrap();
    for table in kontod::store::TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;
}

/// Three accounts of one household paying from one bank account: every mandate names the
/// IBAN. `second` is the second account's item, which should equal its balance.
fn shared_iban_import(second: &str) -> Value {
    let account = |id: &str, key: &str, item: &str, reference: &str| {
        json!({
            "account": id,
            "balance": "20.00",
            "items": [{ "key": key, "due": "2027-02-15", "amount": item, "text": "Abschlag Februar" }],
            "mandate": { "reference": reference, "iban": IMPORTED_IBAN, "account_holder": "Max Müller", "signed": "2024-05-02", "used": true },
        })
    };
    json!({
        "id": "altsystem-2027-02",
        "on": "2027-02-28",
        "total": "60.00",
        "accounts": [
            account("VK-3000001", "OP-1", "20.00", "ALT-1"),
            account("VK-3000002", "OP-2", second, "ALT-2"),
            account("VK-3000003", "OP-3", "20.00", "ALT-3"),
        ],
    })
}

fn kinds(page: &Value) -> Vec<&str> {
    page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["type"].as_str())
        .collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "one probe: every way a bank file, a run or an import could book wrongly"
)]
async fn the_bank_side_refuses_on(url: &str) {
    let (app, _, clock) = service_with(url, &[]).await;
    let days = time::Duration::days;

    // One cent off in one of three accounts: nothing is opened, and the account is named.
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/ledger/imports",
        Some(TOKEN_A),
        Some(&shared_iban_import("20.01")),
    )
    .await;
    assert_eq!(
        (status, kind(&problem), problem["subject"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "import_unbalanced".into(),
            Some("VK-3000002")
        ),
        "{problem}"
    );
    for id in ["VK-3000001", "VK-3000002", "VK-3000003"] {
        let (_, items, _) = call(
            &app,
            "GET",
            &format!("/v1/accounts/{id}/items"),
            Some(TOKEN_A),
            None,
        )
        .await;
        assert!(
            items["items"].as_array().is_none_or(Vec::is_empty),
            "{id}: {items}"
        );
    }
    ok(
        &app,
        "POST",
        "/v1/ledger/imports",
        Some(&shared_iban_import("20.00")),
    )
    .await;

    // The December bill, issued 04.01.2027 and due 11.01.2027: eight days before a
    // collection on 12.01.2027 are no pre-notification. The run's day is kontod's today.
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &december_charges()).await;
    deliver_sections(&app, &sections()).await;
    let early = with(
        &december(),
        &json!({ "due_date": "2027-01-11", "series": "R-2026" }),
    );
    let bill_review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&early),
    )
    .await;
    ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(
            &early,
            &json!({ "number": bill_review["number"], "review": bill_review["review"] }),
        )),
    )
    .await;
    clock.advance(-days(49));
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-01-12")),
    )
    .await;
    clock.advance(days(49));
    let skipped = review["skipped"].as_array().unwrap();
    let household = skipped.iter().find(|s| s["account"] == ACCOUNT).unwrap();
    assert_eq!(household["reason"], "not_announced", "{review}");
    assert!(
        review["debits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["account"] != ACCOUNT)
    );

    // Easter Monday 2027 is a TARGET closing day; the refusal names the Tuesday.
    clock.advance(days(24));
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/debits/review",
        Some(TOKEN_A),
        Some(&run_body("2027-03-29")),
    )
    .await;
    clock.advance(-days(24));
    assert_eq!(
        (status, kind(&problem), problem["subject"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "not_a_target_day".into(),
            Some("2027-03-30")
        ),
        "{problem}"
    );

    // A payment between review and confirm makes the review stale; nothing is collected.
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-03")),
    )
    .await;
    ok(
        &app,
        "POST",
        "/v1/payments",
        Some(&json!({ "id": "bar-0302", "account": ACCOUNT, "creditor": A, "date": "2027-03-02", "description": "Bareinzahlung", "amount": "5.00" })),
    )
    .await;
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/debits",
        Some(TOKEN_A),
        Some(&with(
            &run_body("2027-03-03"),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "stale_evidence".into()),
        "{problem}"
    );
    let debits = ok(&app, "GET", "/v1/debits", None).await;
    assert_eq!(debits["debits"], json!([]), "{debits}");

    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-03")),
    )
    .await;
    let confirmed = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-03"),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    let debit = confirmed["debits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["account"] == ACCOUNT)
        .unwrap();
    let debit_id = debit["id"].as_str().unwrap().to_owned();
    let amount: rust_decimal::Decimal = debit["amount"].as_str().unwrap().parse().unwrap();
    let returned = (amount + rust_decimal::Decimal::new(300, 2)).to_string();

    // A foreign or unbalanced file books none of its lines, not even a clear match.
    let transfer = Entry {
        reference: "BANK-T",
        amount: "12.00",
        remittance: Some("Abschlag VK-1000123"),
        ..BLANK
    };
    let foreign = camt053(
        "STMT-F",
        "DE02120300000000202051",
        ("0.00", "12.00"),
        std::slice::from_ref(&transfer),
    );
    let (status, problem) = post_raw(&app, "/v1/bank/files", &foreign).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "statement_foreign".into())
    );
    let unbalanced = camt053(
        "STMT-U",
        OWN_IBAN,
        ("0.00", "12.01"),
        std::slice::from_ref(&transfer),
    );
    let (status, problem) = post_raw(&app, "/v1/bank/files", &unbalanced).await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "statement_unbalanced".into()
        )
    );
    let lines = ok(&app, "GET", "/v1/bank/lines", None).await;
    assert_eq!(lines["lines"], json!([]), "{lines}");

    // A file over the body limit is refused before it is read.
    let (status, _) = post_raw(&app, "/v1/bank/files", &" ".repeat(17 << 20)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // The day's notification brings a transfer, a credit from an IBAN two accounts know,
    // and the debit's return with a fee.
    let shared = Entry {
        reference: "BANK-S",
        amount: "40.00",
        iban: Some(IMPORTED_IBAN),
        remittance: Some("Danke"),
        ..BLANK
    };
    let back = Entry {
        reference: "BANK-R",
        amount: &returned,
        credit: false,
        e2e: Some(&debit_id),
        reason: Some("AM04"),
        ..BLANK
    };
    let notification = camt054(
        "NTF-0303",
        &[Entry { ..transfer }, Entry { ..shared }, Entry { ..back }],
    );
    let (status, read) = post_raw(&app, "/v1/bank/files", &notification).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    let lines = read["lines"].as_array().unwrap();
    assert_eq!(
        lines
            .iter()
            .map(|l| l["state"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["booked", "open", "booked"],
        "{read}"
    );
    let open_line = lines[1]["id"].as_str().unwrap().to_owned();
    assert!(lines[1]["note"].as_str().is_some_and(|n| !n.is_empty()));
    let items_after_return = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;

    // The night's statement repeats the same three bookings: nothing is booked twice.
    let statement = camt053(
        "STMT-0303",
        OWN_IBAN,
        (
            "1000.00",
            &(rust_decimal::Decimal::new(105_200, 2) - amount - rust_decimal::Decimal::new(300, 2))
                .to_string(),
        ),
        &[transfer, shared, back],
    );
    let (status, again) = post_raw(&app, "/v1/bank/files", &statement).await;
    assert_eq!(
        (status, again["replayed"].as_u64()),
        (StatusCode::OK, Some(3)),
        "{again}"
    );
    assert_eq!(
        ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await,
        items_after_return
    );
    let debits = ok(&app, "GET", &format!("/v1/debits?account={ACCOUNT}"), None).await;
    assert_eq!(
        (
            debits["debits"][0]["state"].as_str(),
            debits["debits"][0]["fee"].as_str()
        ),
        (Some("returned"), Some("3.00"))
    );
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/debits/{debit_id}/return"),
        Some(TOKEN_A),
        Some(&json!({ "on": "2027-03-04", "reason": "AM04", "fee": "3.00" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");

    // A dismissal needs a reason, and keeps who decided and why.
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/bank/lines/{open_line}/dismiss"),
        Some(TOKEN_A),
        Some(&json!({ "reason": "  " })),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "reason_missing".into()),
        "{problem}"
    );
    let open = ok(&app, "GET", "/v1/bank/lines?state=open", None).await;
    assert_eq!(open["lines"][0]["id"], open_line.as_str());
    let dismissed = ok(
        &app,
        "POST",
        &format!("/v1/bank/lines/{open_line}/dismiss"),
        Some(&json!({ "reason": "Rückfrage beim Kunden, Spende an den Verein" })),
    )
    .await;
    assert_eq!(
        (
            dismissed["state"].as_str(),
            dismissed["decided_by"].as_str(),
            dismissed["note"].as_str()
        ),
        (
            Some("dismissed"),
            Some("clerk:anna"),
            Some("Rückfrage beim Kunden, Spende an den Verein")
        ),
        "{dismissed}"
    );

    // The debit events carry no name, IBAN or remittance text.
    let (_, page, _) = call(
        &app,
        "GET",
        "/v1/feed?limit=500",
        Some(TOKEN_SUBSCRIBER),
        None,
    )
    .await;
    let types = kinds(&page);
    assert!(types.contains(&"de.konto.debit.confirmed"), "{types:?}");
    assert!(types.contains(&"de.konto.debit.returned"), "{types:?}");
    let debit_events = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            e["type"]
                .as_str()
                .is_some_and(|t| t.starts_with("de.konto.debit."))
        })
        .map(Value::to_string)
        .collect::<String>();
    let buyer = request()["buyer"].clone();
    for secret in [
        buyer["iban"].as_str().unwrap(),
        buyer["name"].as_str().unwrap(),
        IMPORTED_IBAN,
        "Max Müller",
        "Abschlag",
        "Rechnung",
    ] {
        assert!(!debit_events.contains(secret), "{secret} in {debit_events}");
    }
}

#[tokio::test]
async fn the_bank_side_refuses() {
    let dir = tempfile::tempdir().unwrap();
    the_bank_side_refuses_on(&sqlite(&dir)).await;
}

/// Confirm a run collecting the household on `collection`; the debit's id and amount.
async fn collect(app: &Router, collection: &str) -> (String, String) {
    let review = ok(
        app,
        "POST",
        "/v1/debits/review",
        Some(&run_body(collection)),
    )
    .await;
    let confirmed = ok(
        app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body(collection),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    let debit = &confirmed["debits"][0];
    assert_eq!(debit["account"], ACCOUNT, "{confirmed}");
    (
        debit["id"].as_str().unwrap().to_owned(),
        debit["amount"].as_str().unwrap().to_owned(),
    )
}

/// The bank's return of `debit` for `reason`, with a 3,00 € fee.
fn back<'a>(debit: &'a str, returned: &'a str, reason: &'a str) -> Entry<'a> {
    Entry {
        reference: "BANK-R",
        amount: returned,
        credit: false,
        e2e: Some(debit),
        reason: Some(reason),
        ..BLANK
    }
}

fn plus_fee(amount: &str) -> String {
    (amount.parse::<rust_decimal::Decimal>().unwrap() + rust_decimal::Decimal::new(300, 2))
        .to_string()
}

#[expect(
    clippy::too_many_lines,
    reason = "one story from the announced debit to the transfer that settles the return"
)]
async fn the_mandate_ends_on(url: &str) {
    let (app, _, clock) = service_with(url, &[]).await;
    seal_december(&app).await;
    let overview = format!("/v1/accounts/{ACCOUNT}/overview");

    // The run's day is kontod's today: a body naming one is refused.
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/debits/review",
        Some(TOKEN_A),
        Some(&json!({ "on": "2027-02-01", "collection": "2027-03-03" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    assert!(
        problem["detail"]
            .as_str()
            .is_some_and(|d| d.contains("unknown field `on`")),
        "{problem}"
    );

    // Once confirmed, the account says when and from which IBAN the debit is collected.
    let (debit, amount) = collect(&app, "2027-03-03").await;
    let open = &ok(&app, "GET", &overview, None).await["open"];
    assert_eq!(open["notice"]["status"], "info", "{open}");
    let text = open["notice"]["text_de"].as_str().unwrap();
    assert!(text.starts_with("Wird am 03.03.2027 von DE"), "{text}");
    assert!(
        text.contains("von DE02 … 2051 abgebucht"),
        "a masked IBAN: {text}"
    );
    assert_eq!(open["debit"]["collection"], "2027-03-03");

    // The account is closed: the return ends the mandate once, on the notification, and
    // the night's statement repeating it changes nothing.
    clock.advance(time::Duration::days(3));
    let returned = plus_fee(&amount);
    let notification = camt054("NTF-0303", &[back(&debit, &returned, "AC04")]);
    let (status, read) = post_raw(&app, "/v1/bank/files", &notification).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    let closing = (rust_decimal::Decimal::new(100_000, 2)
        - returned.parse::<rust_decimal::Decimal>().unwrap())
    .to_string();
    let statement = camt053(
        "STMT-0303",
        OWN_IBAN,
        ("1000.00", &closing),
        &[back(&debit, &returned, "AC04")],
    );
    let (status, again) = post_raw(&app, "/v1/bank/files", &statement).await;
    assert_eq!(
        (status, again["replayed"].as_u64()),
        (StatusCode::OK, Some(1)),
        "{again}"
    );
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    let payment = &settings["payment"];
    assert_eq!(payment["method"], "transfer", "{settings}");
    assert_eq!(payment["ended"]["reason"], "AC04");
    assert_eq!(payment["ended"]["on_de"], "04.03.2027");
    assert!(
        payment["ended"]["text_de"].as_str().unwrap().contains(
            "Ihr Lastschriftmandat endete am 04.03.2027, weil Ihre Bank „Konto erloschen“ meldete."
        ),
        "{payment}"
    );
    let (_, page, _) = call(
        &app,
        "GET",
        "/v1/feed?limit=500",
        Some(TOKEN_SUBSCRIBER),
        None,
    )
    .await;
    let ended: Vec<&Value> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "de.konto.mandate.changed" && e["data"]["state"] == "ended")
        .collect();
    assert_eq!(ended.len(), 1, "{page}");

    // The customer reads that it came back, why, the fee, and where to transfer.
    let open = ok(&app, "GET", &overview, None).await["open"].clone();
    assert_eq!(open["notice"]["status"], "critical", "{open}");
    let text = open["notice"]["text_de"].as_str().unwrap();
    for part in [
        "Die Lastschrift kam am 03.03.2027 zurück: Konto erloschen.",
        "Die Bank berechnet dafür 3,00 €.",
        &format!(
            "auf {}",
            open["returned"]["transfer"]["iban"].as_str().unwrap()
        ),
        &format!("Verwendungszweck {ACCOUNT}."),
    ] {
        assert!(text.contains(part), "{part} missing from {text}");
    }
    assert_eq!(open["debit"], Value::Null);

    // No run collects from the account now; it pays by transfer, and the notice goes.
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-08")),
    )
    .await;
    assert!(
        review["debits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["account"] != ACCOUNT),
        "{review}"
    );
    ok(
        &app,
        "POST",
        "/v1/payments",
        Some(&json!({ "id": "ueb-0305", "account": ACCOUNT, "creditor": A, "date": "2027-03-04", "description": "Überweisung", "amount": open["amount"] })),
    )
    .await;
    let open = ok(&app, "GET", &overview, None).await["open"].clone();
    assert_eq!(open["notice"], Value::Null, "{open}");
}

#[tokio::test]
async fn a_closed_account_ends_its_mandate() {
    let dir = tempfile::tempdir().unwrap();
    the_mandate_ends_on(&sqlite(&dir)).await;
}

/// A mandate granted after the run is not the one the bank refused: it stays.
#[tokio::test]
async fn a_return_leaves_a_newer_mandate() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    seal_december(&app).await;
    let (debit, amount) = collect(&app, "2027-03-03").await;
    let before = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    let new = json!({
        "method": "direct_debit",
        "iban": "DE02120300000000202051",
        "account_holder": "Erika Muster",
        "signed": "2027-03-01",
    });
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payment"),
        Some(&new),
    )
    .await;
    let returned = plus_fee(&amount);
    let (status, read) = post_raw(
        &app,
        "/v1/bank/files",
        &camt054("NTF-0303", &[back(&debit, &returned, "AC04")]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    let after = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    assert_eq!(after["payment"]["method"], "direct_debit", "{after}");
    assert_eq!(after["payment"]["iban"], "DE02120300000000202051");
    assert_ne!(after["payment"]["mandate"], before["payment"]["mandate"]);
}

/// After an outage a creditor collects two months in one week: November's bill on one day,
/// December's two days later. Here the household's December and January bills stand in for
/// them. Each run carries its own bill as the pre-notification and its own pain.008. A return
/// of the second reopens only the second bill.
#[expect(
    clippy::too_many_lines,
    reason = "one story from two runs to the return of the second"
)]
async fn two_collections_in_one_week_on(url: &str) {
    let (app, _, clock) = service_with(url, &[]).await;
    seal_december(&app).await;
    let december_number = "R-2026-000001";

    // Monday: the first run collects December's bill on Wednesday.
    let first = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-03")),
    )
    .await;
    let first = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-03"),
            &json!({ "review": first["review"] }),
        )),
    )
    .await;
    assert_eq!(
        first["debits"][0]["remittance"],
        format!("Rechnung {december_number}"),
        "{first}"
    );

    // The January bill is sealed afterwards; Wednesday's run collects it on Friday and only it.
    seal_january(&app).await;
    let january_number = "R-2027-000001";
    clock.advance(time::Duration::days(2));
    let second = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-05")),
    )
    .await;
    let second = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-05"),
            &json!({ "review": second["review"] }),
        )),
    )
    .await;
    let debit = &second["debits"][0];
    assert_eq!(debit["account"], ACCOUNT, "{second}");
    assert_eq!(
        debit["remittance"],
        format!("Rechnung {january_number}"),
        "{second}"
    );
    assert_ne!(first["id"], second["id"]);
    assert_ne!(first["debits"][0]["id"], debit["id"]);

    // Two files, each with its own collection day, mandate and bill.
    for (run, day, bill) in [
        (&first, "2027-03-03", december_number),
        (&second, "2027-03-05", january_number),
    ] {
        let (status, xml) = get_text(&app, run["file"].as_str().unwrap(), Some(TOKEN_A)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            xml.contains(&format!("<ReqdColltnDt>{day}</ReqdColltnDt>")),
            "{xml}"
        );
        assert!(xml.contains(&format!("Rechnung {bill}")), "{xml}");
        assert_eq!(xml.matches("<DrctDbtTxInf>").count(), 1, "{xml}");
    }

    // Before any statement both runs wait for the bank.
    let bank_of = async |run: &Value| {
        ok(
            &app,
            "GET",
            &format!("/v1/debit-runs/{}", run["id"].as_str().unwrap()),
            None,
        )
        .await["bank"]
            .clone()
    };
    assert_eq!(bank_of(&first).await["state"], "pending");

    // Monday: the bank booked the first on Wednesday and returns the second. January
    // reopens, December stays settled.
    clock.advance(time::Duration::days(5));
    assert_eq!(
        bank_of(&first).await["state"],
        "unconfirmed",
        "no statement since Friday"
    );
    let id = debit["id"].as_str().unwrap();
    let returned = plus_fee(debit["amount"].as_str().unwrap());
    let collected = Entry {
        reference: "BANK-1",
        amount: first["debits"][0]["amount"].as_str().unwrap(),
        e2e: first["debits"][0]["id"].as_str(),
        ..BLANK
    };
    let back = Entry {
        booked: Some("2027-03-08"),
        ..back(id, &returned, "AM04")
    };
    let (status, read) = post_raw(
        &app,
        "/v1/bank/files",
        &camt054("NTF-0308", &[collected, back]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    let booked = bank_of(&first).await;
    assert_eq!(
        (&booked["state"], &booked["bank_de"]),
        (
            &json!("booked"),
            &json!("vom Kreditinstitut gebucht am 03.03.2027")
        ),
        "{booked}"
    );
    assert_eq!(
        bank_of(&second).await["state"],
        "pending",
        "a return is no booking"
    );
    assert_eq!(status, StatusCode::OK, "{read}");
    let open = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await["open"]
        .clone();
    assert_eq!(open["returned"]["debit"], json!(id), "{open}");
    assert_eq!(open["returned"]["on"], "2027-03-08", "{open}");
    let items = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;
    // Every open item is the second debit's return: January's items and the bank's fee.
    let open_items = items["items"].as_array().unwrap();
    let prefix = format!("debit-return/{id}#");
    assert!(
        open_items
            .iter()
            .all(|i| i["key"].as_str().unwrap().starts_with(&prefix)),
        "{items}"
    );
    let bills: Vec<&Value> = open_items.iter().map(|i| &i["bill"]).collect();
    assert_eq!(
        bills.last(),
        Some(&&Value::Null),
        "the fee has no bill: {items}"
    );
    assert!(
        bills[..bills.len() - 1]
            .iter()
            .all(|b| **b == json!(january_number)),
        "{items}"
    );
}

#[tokio::test]
async fn two_collections_in_one_week() {
    let dir = tempfile::tempdir().unwrap();
    two_collections_in_one_week_on(&sqlite(&dir)).await;
}

/// A recurring mandate's older collection comes back after the newer one was
/// collected and booked: the return reopens the older bill only, the newer
/// debit stays booked under the same mandate, and the same notification
/// again changes nothing.
#[expect(
    clippy::too_many_lines,
    reason = "one story from two runs to the late return of the first"
)]
#[tokio::test]
async fn a_late_return_keeps_to_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = service_with(&sqlite(&dir), &[]).await;
    seal_december(&app).await;
    let december_number = "R-2026-000001";

    // The first run collects December's bill on Wednesday.
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-03")),
    )
    .await;
    let first = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-03"),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    let first_debit = first["debits"][0]["id"].as_str().unwrap().to_owned();
    let first_amount = first["debits"][0]["amount"].as_str().unwrap().to_owned();

    // January's bill is sealed afterwards; Friday's run collects it, and only it.
    seal_january(&app).await;
    clock.advance(time::Duration::days(2));
    let review = ok(
        &app,
        "POST",
        "/v1/debits/review",
        Some(&run_body("2027-03-05")),
    )
    .await;
    let second = ok(
        &app,
        "POST",
        "/v1/debits",
        Some(&with(
            &run_body("2027-03-05"),
            &json!({ "review": review["review"] }),
        )),
    )
    .await;
    let second_debit = second["debits"][0]["id"].as_str().unwrap().to_owned();
    let second_amount = second["debits"][0]["amount"].as_str().unwrap().to_owned();
    assert_ne!(first_debit, second_debit);
    let mandate_before = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await["payment"]["mandate"]
        .clone();

    // The bank books the newer collection, and the older one comes back late:
    // one notification, booked on 2027-03-10, naming the older debit.
    clock.advance(time::Duration::days(5));
    let notification = camt054(
        "NTF-0310",
        &[
            Entry {
                reference: "BANK-1",
                amount: &second_amount,
                e2e: Some(&second_debit),
                ..BLANK
            },
            Entry {
                booked: Some("2027-03-10"),
                ..back(&first_debit, &plus_fee(&first_amount), "AM04")
            },
        ],
    );
    let (status, read) = post_raw(&app, "/v1/bank/files", &notification).await;
    assert_eq!(status, StatusCode::OK, "{read}");

    // Only the older debit is returned, with its reason; the newer stays booked.
    assert_eq!(
        outcomes(&app, first["id"].as_str().unwrap()).await,
        vec![("returned".to_owned(), json!("AM04"))],
    );
    assert_eq!(
        outcomes(&app, second["id"].as_str().unwrap()).await,
        vec![booked()],
    );
    let open = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await["open"]
        .clone();
    assert_eq!(open["returned"]["debit"], json!(first_debit), "{open}");
    assert_eq!(open["returned"]["on"], "2027-03-10", "{open}");

    // Every open item is the older debit's return: December's items and the fee.
    let items = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;
    let open_items = items["items"].as_array().unwrap();
    let prefix = format!("debit-return/{first_debit}#");
    assert!(
        open_items
            .iter()
            .all(|i| i["key"].as_str().unwrap().starts_with(&prefix)),
        "{items}"
    );
    let bills: Vec<&Value> = open_items.iter().map(|i| &i["bill"]).collect();
    assert_eq!(bills.last(), Some(&&Value::Null), "the fee: {items}");
    assert!(
        bills[..bills.len() - 1]
            .iter()
            .all(|b| **b == json!(december_number)),
        "{items}"
    );

    // The mandate itself is untouched by the older collection's return.
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    assert_eq!(settings["payment"]["method"], "direct_debit", "{settings}");
    assert_eq!(settings["payment"]["mandate"], mandate_before, "{settings}");

    // The same notification again changes nothing.
    let (status, _) = post_raw(&app, "/v1/bank/files", &notification).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        outcomes(&app, first["id"].as_str().unwrap()).await,
        vec![("returned".to_owned(), json!("AM04"))],
    );
    assert_eq!(
        outcomes(&app, second["id"].as_str().unwrap()).await,
        vec![booked()],
    );
    let items_again = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;
    assert_eq!(items_again, items);
}

/// A pain.002 on `run`: `file` is its group status, `blocks` its payment information blocks.
fn pain002(message: &str, run: &str, file: &str, blocks: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:pain.002.001.10"><CstmrPmtStsRpt><GrpHdr><MsgId>{message}</MsgId><CreDtTm>2027-03-02T09:00:00</CreDtTm></GrpHdr><OrgnlGrpInfAndSts><OrgnlMsgId>{run}</OrgnlMsgId><OrgnlMsgNmId>pain.008.001.08</OrgnlMsgNmId>{file}</OrgnlGrpInfAndSts>{blocks}</CstmrPmtStsRpt></Document>"#
    )
}

fn block(id: &str, status: &str, transactions: &str) -> String {
    format!(
        "<OrgnlPmtInfAndSts><OrgnlPmtInfId>{id}</OrgnlPmtInfId>{status}{transactions}</OrgnlPmtInfAndSts>"
    )
}

fn reason(code: &str) -> String {
    format!("<StsRsnInf><Rsn><Cd>{code}</Cd></Rsn></StsRsnInf>")
}

fn rejected_tx(end_to_end: Option<&str>, code: &str) -> String {
    let id = end_to_end.map_or_else(
        || "<OrgnlInstrId>INSTR-9</OrgnlInstrId>".to_owned(),
        |e| format!("<OrgnlEndToEndId>{e}</OrgnlEndToEndId>"),
    );
    format!(
        "<TxInfAndSts>{id}<TxSts>RJCT</TxSts>{}</TxInfAndSts>",
        reason(code)
    )
}

/// Each debit of `run` with its state and reason, in order.
async fn outcomes(app: &Router, run: &str) -> Vec<(String, Value)> {
    let run = ok(app, "GET", &format!("/v1/debit-runs/{run}"), None).await;
    run["debits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["state"].as_str().unwrap().to_owned(), d["reason"].clone()))
        .collect()
}

fn booked() -> (String, Value) {
    ("booked".into(), Value::Null)
}

fn rejected(code: &str) -> (String, Value) {
    ("rejected".into(), json!(code))
}

/// Three mandated accounts, collected by one run; the run's id.
async fn three_debits(app: &Router) -> String {
    ok(
        app,
        "POST",
        "/v1/ledger/imports",
        Some(&shared_iban_import("20.00")),
    )
    .await;
    for n in 1..=3 {
        let number = format!("T-{n}");
        ok(
            app,
            "POST",
            "/v1/receivables",
            Some(&json!({
                "number": number,
                "digest": format!("sha256:{}", konto_core::Digest::of(number.as_bytes())),
                "account": format!("VK-300000{n}"),
                "issue_date": "2027-02-03",
                "due_date": "2027-02-17",
                "gross": "40.00",
                "mandate": format!("ALT-{n}"),
                "items": [{ "contract": "telco:contract/C-7", "section": "glasfaser", "category": "S", "rate": "19", "net": "33.61", "tax": "6.39" }],
            })),
        )
        .await;
    }
    let body = run_body("2027-03-03");
    let review = ok(app, "POST", "/v1/debits/review", Some(&body)).await;
    let run = ok(
        app,
        "POST",
        "/v1/debits",
        Some(&with(&body, &json!({ "review": review["review"] }))),
    )
    .await;
    assert_eq!(run["debits"].as_array().unwrap().len(), 3, "{run}");
    run["id"].as_str().unwrap().to_owned()
}

/// A recurring mandate's older run is rejected after the newer one went out: only the older
/// debit reopens, and the same report again changes nothing.
#[tokio::test]
async fn a_late_status_report_keeps_to_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, clock) = service_with(&sqlite(&dir), &[]).await;
    seal_december(&app).await;
    let (first, _) = collect(&app, "2027-03-03").await;
    seal_january(&app).await;
    clock.advance(time::Duration::days(2));
    let (second, _) = collect(&app, "2027-03-05").await;
    let run = |debit: &str| debit.rsplit_once('-').unwrap().0.to_owned();
    let (older, newer) = (run(&first), run(&second));

    let late = pain002(
        "PSR-1",
        &older,
        "",
        &block(
            &format!("{older}-FRST"),
            "",
            &rejected_tx(Some(&first), "AM04"),
        ),
    );
    for _ in 0..2 {
        let (status, read) = post_raw(&app, "/v1/bank/files", &late).await;
        assert_eq!(status, StatusCode::OK, "{read}");
        assert_eq!(outcomes(&app, &older).await, [rejected("AM04")]);
        assert_eq!(outcomes(&app, &newer).await, [booked()]);
    }

    // The older run's report naming the newer run's debit is inconsistent: a clerk looks.
    let crossed = pain002(
        "PSR-2",
        &older,
        "",
        &block(
            &format!("{older}-FRST"),
            "",
            &rejected_tx(Some(&second), "AM04"),
        ),
    );
    let (status, read) = post_raw(&app, "/v1/bank/files", &crossed).await;
    assert_eq!(
        (status, &read["open"]),
        (StatusCode::OK, &json!(1)),
        "{read}"
    );
    assert_eq!(outcomes(&app, &newer).await, [booked()]);
}

/// A rejection that does not say what it rejects books nothing, and waits at the Desk until a
/// clerk dismisses it; the report again does not bring it back.
#[tokio::test]
async fn a_rejection_without_a_name_is_never_the_whole_run() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = service_with(&sqlite(&dir), &[]).await;
    let run = three_debits(&app).await;
    let report = pain002(
        "PSR-1",
        &run,
        "",
        &(block(&format!("{run}-RCUR"), "", &rejected_tx(None, "AM04"))
            + &block(
                "ANDERER-BLOCK",
                &format!("<PmtInfSts>RJCT</PmtInfSts>{}", reason("AC04")),
                "",
            )),
    );
    let (status, read) = post_raw(&app, "/v1/bank/files", &report).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!((&read["booked"], &read["open"]), (&json!(0), &json!(2)));
    assert_eq!(outcomes(&app, &run).await, [booked(), booked(), booked()]);

    let work = ok(&app, "GET", "/v1/worklist", None).await;
    let items = work["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{work}");
    for item in items {
        assert_eq!(item["action"], "dismiss", "{item}");
        let sentence = item["sentence"].as_str().unwrap();
        assert!(sentence.starts_with("Die Bank lehnt "), "{sentence}");
        ok(
            &app,
            "POST",
            &format!("/v1/bank/lines/{}/dismiss", item["id"].as_str().unwrap()),
            Some(&json!({ "reason": "Mit der Bank geklärt" })),
        )
        .await;
    }
    let (status, again) = post_raw(&app, "/v1/bank/files", &report).await;
    assert_eq!(
        (status, &again["open"]),
        (StatusCode::OK, &json!(0)),
        "{again}"
    );
}

/// Every level of one report at once: each debit is booked once, by its most specific reason.
#[tokio::test]
async fn the_most_specific_rejection_wins() {
    let grouped = format!("<GrpSts>RJCT</GrpSts>{}", reason("FF01"));
    let refused = format!("<PmtInfSts>RJCT</PmtInfSts>{}", reason("AC04"));
    for (file, status, rest) in [
        (grouped.as_str(), "", "FF01"),
        ("", refused.as_str(), "AC04"),
        (grouped.as_str(), refused.as_str(), "AC04"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _, _) = service_with(&sqlite(&dir), &[]).await;
        let run = three_debits(&app).await;
        // The second transaction has no status of its own, the third is not listed.
        let listed = rejected_tx(Some(&format!("{run}-0001")), "AM04")
            + &format!("<TxInfAndSts><OrgnlEndToEndId>{run}-0002</OrgnlEndToEndId></TxInfAndSts>");
        let report = pain002(
            "PSR-1",
            &run,
            file,
            &block(&format!("{run}-RCUR"), status, &listed),
        );
        let (answer, read) = post_raw(&app, "/v1/bank/files", &report).await;
        assert_eq!(answer, StatusCode::OK, "{read}");
        assert_eq!((&read["booked"], &read["open"]), (&json!(3), &json!(0)));
        assert_eq!(
            outcomes(&app, &run).await,
            [rejected("AM04"), rejected(rest), rejected(rest)]
        );
    }
}
