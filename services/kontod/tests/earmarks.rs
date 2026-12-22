//! A customer tops up a prepaid contract by transfer. The payment is recognised by its
//! reference, reaches the engine, waits for that contract alone, and is let go only on
//! request. Consumer prices are billed to the cent on the way.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const MOBILE: &str = "telco:contract/C-9";
const REFERENCE: &str = "RF18539007547034";
const OTHER_IBAN: &str = "DE75512108001245126199";

/// The bank's statement with one credit transfer; `remittance` is the `RmtInf` content.
fn statement(id: &str, amount: &str, remittance: &str) -> String {
    let balance = |code: &str, value: &str| {
        format!(
            r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">{value}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2027-01-20</Dt></Dt></Bal>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><GrpHdr><MsgId>{id}</MsgId><CreDtTm>2027-01-21T06:00:00</CreDtTm></GrpHdr><Stmt><Id>{id}-1</Id><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>{}{}<Ntry><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts><BookgDt><Dt>2027-01-20</Dt></BookgDt><ValDt><Dt>2027-01-20</Dt></ValDt><AcctSvcrRef>{id}</AcctSvcrRef><BkTxCd><Domn><Cd>PMNT</Cd><Fmly><Cd>RCDT</Cd><SubFmlyCd>ESCT</SubFmlyCd></Fmly></Domn></BkTxCd><NtryDtls><TxDtls><Refs/><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><RltdPties><Dbtr><Pty><Nm>Oma Mustermann</Nm></Pty></Dbtr><DbtrAcct><Id><IBAN>{OTHER_IBAN}</IBAN></Id></DbtrAcct></RltdPties><RmtInf>{remittance}</RmtInf></TxDtls></NtryDtls></Ntry></Stmt></BkToCstmrStmt></Document>"#,
        balance("OPBD", "0.00"),
        balance("CLBD", amount),
    )
}

async fn import(app: &Router, xml: &str) -> Value {
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let request = axum::http::Request::post("/v1/bank/files")
        .header("authorization", format!("Bearer {TOKEN_A}"))
        .header("content-type", "application/xml")
        .body(Body::from(xml.to_owned()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let answer = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}

async fn line(app: &Router, status: &str) -> Value {
    let page = ok(app, "GET", &format!("/v1/bank/lines?state={status}"), None).await;
    page["lines"][0].clone()
}

/// The bill document states each end price beside its net, taken apart line by line.
async fn end_prices_in_the_document(app: &Router) {
    let doc = ok(app, "GET", "/v1/bills/R-2027-000001/document", None).await;
    let value = |money: &Value| money["value"].as_str().unwrap().to_owned();
    let lines: Vec<_> = doc["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["lines"].as_array().unwrap())
        .map(|l| (value(&l["net"]), value(&l["gross"])))
        .collect();
    assert_eq!(
        lines,
        [
            ("8.39".into(), "9.99".into()),
            ("33.61".into(), "39.99".into())
        ],
        "{doc}"
    );
    let group = &doc["vat_groups"][0];
    assert_eq!(
        (
            value(&group["base"]),
            value(&group["tax"]),
            value(&group["gross"])
        ),
        ("42.00".into(), "7.98".into(), "49.98".into())
    );
    assert!(doc.get("extensions").is_none(), "{doc}");
    umbrella_check("bill@1", &doc);
}

/// A monthly price as the customer signed it, VAT included.
fn end_price(id: &str, contract: &str, section: &str, amount: &str) -> Value {
    json!({
        "profile": "rated-charge@1",
        "client_reference": id,
        "source_reference": contract,
        "product": "tarif",
        "section": section,
        "service_period": { "from": "2027-01-01", "to": "2027-01-31", "zone": "Europe/Berlin" },
        "gross_amount": { "currency": "EUR", "value": amount, "scale": 2 },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Monatspreis",
        "rating_evidence_digest": format!("sha256:{}", "ab".repeat(32)),
    })
}

fn section(contract: &str, key: &str, title: &str) -> Value {
    json!({
        "profile": "bill-section@1", "key": key, "producer": contract.split(':').next().unwrap(),
        "contract": contract, "ordinal": 40, "title": title, "legal_basis": ["§ 65 TKG"],
        "blocks": [],
    })
}

async fn refused(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (u16, String) {
    let (status, problem, _) = call(app, method, path, Some(token), body).await;
    let kind = problem["type"].as_str().unwrap_or_default();
    (
        status.as_u16(),
        kind.trim_start_matches("urn:konto:refusal:").to_owned(),
    )
}

async fn register(app: &Router) -> Value {
    let body = json!({ "account": ACCOUNT, "contract": MOBILE });
    let path = format!("/v1/payment-references/{REFERENCE}");
    as_(app, TOKEN_TELCO, "PUT", &path, Some(&body)).await
}

/// The household is known, a reference registered, and a top-up of 25 € received under it.
async fn topped_up(app: &Router) -> String {
    holder(app).await;
    let first = register(app).await;
    assert_eq!(
        (&first["reference_de"], &first["replayed"]),
        (&json!("RF18 5390 0754 7034"), &json!(false))
    );
    assert_eq!(register(app).await["replayed"], true);
    // A structured creditor reference, from a stranger's account.
    let structured = format!(
        "<Strd><CdtrRefInf><Tp><CdOrPrtry><Cd>SCOR</Cd></CdOrPrtry></Tp><Ref>{REFERENCE}</Ref></CdtrRefInf></Strd>"
    );
    import(app, &statement("TOPUP-1", "25.00", &structured)).await;
    let line = line(app, "booked").await;
    assert_eq!(
        (&line["account"], &line["rule"]),
        (&json!(ACCOUNT), &json!("reference")),
        "{line}"
    );
    line["target"]
        .as_str()
        .unwrap()
        .strip_prefix("payment:")
        .unwrap()
        .to_owned()
}

async fn overview(app: &Router) -> Value {
    let path = format!("/v1/accounts/{ACCOUNT}/overview");
    ok(app, "GET", &path, None).await["open"].clone()
}

async fn seal(app: &Router) -> Value {
    let base = with(&january(), &json!({ "series": "R-2027" }));
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&base),
    )
    .await;
    let confirm = json!({ "number": review["number"], "review": review["review"] });
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(&base, &confirm)),
    )
    .await
}

async fn a_top_up_pays_its_contract_only_on(url: &str) {
    let (app, _) = service(url).await;
    let payment = topped_up(&app).await;
    let path = format!("/v1/payments/{payment}");

    // Its engine reads it; to another engine it does not exist.
    let read = as_(&app, TOKEN_TELCO, "GET", &path, None).await;
    assert_eq!(
        (&read["contract"], &read["open"], &read["reserved"]),
        (&json!(MOBILE), &json!("25.00"), &json!(true)),
        "{read}"
    );
    let release = format!("{path}/release");
    for (method, path) in [("GET", &path), ("POST", &release)] {
        assert_eq!(
            refused(&app, TOKEN_P, method, path, None).await,
            (404, "not_found".into())
        );
    }

    // One that was made for no contract is no engine's to read, and the other engine heard
    // nothing of this one.
    let plain = json!({ "id": "plain", "account": "VK-2", "creditor": A, "date": "2027-01-20", "description": "Überweisung", "amount": "5.00" });
    ok(&app, "POST", "/v1/payments", Some(&plain)).await;
    assert_eq!(
        refused(&app, TOKEN_TELCO, "GET", "/v1/payments/plain", None)
            .await
            .0,
        404
    );
    let feed = as_(&app, TOKEN_P, "GET", "/v1/feed", None)
        .await
        .to_string();
    assert!(!feed.contains("de.konto.payment"), "{feed}");

    // The customer sees nothing due and what is kept; the money lowers no other debt.
    let sections = json!([
        section(MOBILE, "mobil", "Mobilfunk"),
        section("mako:vertrag/V-77", "strom", "Strom"),
    ]);
    deliver_sections(&app, &sections).await;
    let open = overview(&app).await;
    assert_eq!(open["amount"], "0.00");
    let kept = &open["reserved"][0];
    assert_eq!(
        (&kept["title"], &kept["amount_de"], &kept["payment"]),
        (&json!("Mobilfunk"), &json!("25,00 €"), &json!(payment)),
        "{open}"
    );

    // January: 9,99 € for the mobile contract, 39,99 € for electricity.
    let charges = json!([
        end_price("mobil-2027-01", MOBILE, "mobil", "9.99"),
        end_price("strom-2027-01", "mako:vertrag/V-77", "strom", "39.99"),
    ]);
    deliver_rated(&app, ACCOUNT, &charges).await;
    let bill = seal(&app).await;
    let c = &bill["computed"];
    assert_eq!(
        (&c["gross_total"], &c["prepaid"], &c["payable"]),
        (&json!("49.98"), &json!("9.99"), &json!("39.99")),
        "the top-up pays the mobile share and nothing of the electricity"
    );
    let open = overview(&app).await;
    assert_eq!(open["amount"], "39.99");
    assert_eq!(open["reserved"][0]["amount"], "15.01");

    end_prices_in_the_document(&app).await;

    // The contract ends: its engine lets the rest go, once.
    let rest = as_(&app, TOKEN_TELCO, "POST", &release, None).await;
    assert_eq!(
        (&rest["reserved"], &rest["open"]),
        (&json!(false), &json!("15.01"))
    );
    let again = as_(&app, TOKEN_TELCO, "POST", &release, None).await;
    assert_eq!(again, rest);
    let open = overview(&app).await;
    assert_eq!(
        (&open["amount"], &open["reserved"]),
        (&json!("24.98"), &json!([]))
    );

    // The engine heard of both as outcomes, and of nothing else of the payment.
    let feed = as_(&app, TOKEN_TELCO, "GET", "/v1/feed", None).await;
    let kinds: Vec<&str> = feed["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["type"].as_str())
        .filter(|kind| kind.starts_with("de.konto.payment"))
        .collect();
    assert_eq!(kinds, ["de.konto.payment.outcome"; 2]);
    let told = outcomes(&app, TOKEN_TELCO).await;
    let seen: Vec<(&str, &str)> = told
        .iter()
        .map(|o| {
            (
                o["state"].as_str().unwrap(),
                o["contract"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(seen, [("booked", MOBILE), ("released", MOBILE)]);
    for outcome in &told {
        umbrella_check("payment-outcome@1", outcome);
    }
    let operator = ok(&app, "GET", "/v1/feed", None).await.to_string();
    assert!(operator.contains("de.konto.payment.released"));
}

#[tokio::test]
async fn a_top_up_pays_its_contract_only() {
    let dir = tempfile::tempdir().unwrap();
    a_top_up_pays_its_contract_only_on(&sqlite(&dir)).await;
}

/// The scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn a_top_up_pays_its_contract_only_on_postgres() {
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
    a_top_up_pays_its_contract_only_on(&url).await;
}

#[tokio::test]
async fn what_is_kept_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let payment = {
        let (app, _) = service(&url).await;
        topped_up(&app).await
    };
    let (app, _) = service(&url).await;
    let open = overview(&app).await;
    assert_eq!(open["reserved"][0]["payment"], json!(payment), "{open}");
    ok(
        &app,
        "POST",
        &format!("/v1/payments/{payment}/release"),
        None,
    )
    .await;
    let (app, _) = service(&url).await;
    let open = overview(&app).await;
    assert_eq!(
        (&open["amount"], &open["reserved"]),
        (&json!("-25.00"), &json!([]))
    );
    // Rebuilding the books after each restart tells the engine nothing twice.
    let told: Vec<Value> = outcomes(&app, TOKEN_TELCO)
        .await
        .into_iter()
        .map(|o| o["state"].clone())
        .collect();
    assert_eq!(told, [json!("booked"), json!("released")]);
}

#[tokio::test]
async fn a_reference_is_checked_owned_and_never_moved() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    let path = format!("/v1/payment-references/{REFERENCE}");
    let body = |account: &str, contract: &str| json!({ "account": account, "contract": contract });
    let put =
        async |token, path: &str, body: Value| refused(&app, token, "PUT", path, Some(&body)).await;

    let wrong = "/v1/payment-references/RF19539007547034";
    assert_eq!(
        put(TOKEN_TELCO, wrong, body(ACCOUNT, MOBILE)).await,
        (422, "invalid_id".into())
    );
    assert_eq!(
        put(TOKEN_P, &path, body(ACCOUNT, MOBILE)).await.0,
        403,
        "mako cannot claim a telco contract"
    );
    assert_eq!(
        put(TOKEN_TELCO, &path, body("VK-9999999", MOBILE)).await,
        (404, "not_found".into())
    );
    register(&app).await;
    assert_eq!(
        put(TOKEN_TELCO, &path, body(ACCOUNT, "telco:contract/C-10")).await,
        (422, "duplicate_id".into())
    );
    assert_eq!(
        put(TOKEN_P, &path, body(ACCOUNT, "mako:vertrag/V-77")).await,
        (422, "duplicate_id".into()),
        "nor can another engine take it for a contract of its own"
    );
    let paid = format!("<Ustrd>{REFERENCE}</Ustrd>");
    import(&app, &statement("STILL-1", "5.00", &paid)).await;
    let kept = overview(&app).await["reserved"].clone();
    assert_eq!(kept[0]["contract"], MOBILE, "{kept}");
    assert_eq!(
        refused(&app, TOKEN_P, "DELETE", &path, None).await,
        (404, "not_found".into()),
        "another engine learns nothing"
    );
    assert_eq!(
        refused(&app, TOKEN_TELCO, "DELETE", &path, None).await.0,
        204
    );
    assert_eq!(
        refused(&app, TOKEN_TELCO, "DELETE", &path, None).await.0,
        404
    );
}

/// A reference someone typed into the Verwendungszweck counts as well; one nobody registered,
/// or two at once, wait for the clerk, who may name the contract.
#[tokio::test]
async fn a_typed_reference_counts_and_the_rest_waits_for_a_clerk() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    register(&app).await;
    let typed = "<Ustrd>Aufladung rf18 5390-0754 7034 danke</Ustrd>";
    import(&app, &statement("TYPED-1", "10.00", typed)).await;
    assert_eq!(line(&app, "booked").await["rule"], "reference");

    import(
        &app,
        &statement("PLAIN-1", "12.00", "<Ustrd>Aufladung Handy</Ustrd>"),
    )
    .await;
    let open = line(&app, "open").await;
    let assign = format!("/v1/bank/lines/{}/assign", open["id"].as_str().unwrap());
    let body = json!({ "account": ACCOUNT, "contract": MOBILE });
    ok(&app, "POST", &assign, Some(&body)).await;
    let kept = overview(&app).await["reserved"].clone();
    let amounts: Vec<&str> = kept
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["amount"].as_str().unwrap())
        .collect();
    assert_eq!(amounts, ["10.00", "12.00"]);

    // Beside a bill's number the reference decides: it names the contract.
    let strom = "mako:vertrag/V-77";
    deliver_sections(&app, &json!([section(strom, "strom", "Strom")])).await;
    let charges = json!([end_price("strom-2027-01", strom, "strom", "39.99")]);
    deliver_rated(&app, ACCOUNT, &charges).await;
    seal(&app).await;
    let both = format!("<Ustrd>R-2027-000001 {REFERENCE}</Ustrd>");
    import(&app, &statement("BOTH-1", "3.00", &both)).await;
    let open = overview(&app).await;
    assert_eq!(open["amount"], "39.99");
    assert_eq!(open["reserved"][2]["amount"], "3.00", "{open}");
}

#[tokio::test]
async fn erasure_forgets_the_reference_and_names_its_contract() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = service_with(
        &sqlite(&dir),
        &[("KONTO_PUBLIC_URL", "https://konto.example/")],
    )
    .await;
    topped_up(&app).await;
    let body = json!({ "basis": "request", "client_reference": "dsar-1" });
    let path = format!("/v1/accounts/{ACCOUNT}/erasure");
    let (status, erased, _) = call(&app, "POST", &path, Some(TOKEN_A), Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{erased}");
    let named = erased["document"]["also_known_as"].as_array().unwrap();
    assert!(named.iter().any(|a| a["id"] == MOBILE), "{erased}");
    let path = format!("/v1/payment-references/{REFERENCE}");
    assert_eq!(refused(&app, TOKEN_A, "DELETE", &path, None).await.0, 404);
    // A standing order that goes on paying waits for a person.
    let late = format!("<Ustrd>{REFERENCE}</Ustrd>");
    import(&app, &statement("LATE-1", "25.00", &late)).await;
    assert_eq!(line(&app, "open").await["account"], Value::Null);
}
