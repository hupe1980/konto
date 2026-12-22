//! A payment taken back: the bank returns a transfer, or a clerk undoes one booked to the
//! wrong account. What it settled is owed again, and the contract's engine hears of it.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const MOBILE: &str = "telco:contract/C-9";
const REFERENCE: &str = "RF18539007547034";
const PAYER: &str = "DE75512108001245126199";

/// One booking of the bank's statement: credit or debit, its end-to-end id and return reason.
struct Booking<'a> {
    id: &'a str,
    amount: &'a str,
    credit: bool,
    e2e: Option<&'a str>,
    reason: Option<&'a str>,
    remittance: &'a str,
}

fn statement(b: &Booking<'_>) -> String {
    let side = if b.credit { "CRDT" } else { "DBIT" };
    let balance = |code: &str, value: &str| {
        format!(
            r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">{value}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2027-01-20</Dt></Dt></Bal>"#
        )
    };
    let refs = b
        .e2e
        .map(|e| format!("<EndToEndId>{e}</EndToEndId>"))
        .unwrap_or_default();
    let rtr = b
        .reason
        .map(|r| format!("<RtrInf><Rsn><Cd>{r}</Cd></Rsn></RtrInf>"))
        .unwrap_or_default();
    // The counterparty is the debtor of money in, the creditor of money out.
    let party = if b.credit { "Dbtr" } else { "Cdtr" };
    let (opening, closing) = if b.credit {
        ("0.00", b.amount)
    } else {
        (b.amount, "0.00")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><GrpHdr><MsgId>{id}</MsgId><CreDtTm>2027-01-21T06:00:00</CreDtTm></GrpHdr><Stmt><Id>{id}-1</Id><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>{}{}<Ntry><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>{side}</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts><BookgDt><Dt>2027-01-20</Dt></BookgDt><ValDt><Dt>2027-01-20</Dt></ValDt><AcctSvcrRef>{id}</AcctSvcrRef><BkTxCd><Domn><Cd>PMNT</Cd><Fmly><Cd>RCDT</Cd><SubFmlyCd>ESCT</SubFmlyCd></Fmly></Domn></BkTxCd><NtryDtls><TxDtls><Refs>{refs}</Refs><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>{side}</CdtDbtInd><RltdPties><{party}><Pty><Nm>Oma Mustermann</Nm></Pty></{party}><{party}Acct><Id><IBAN>{PAYER}</IBAN></Id></{party}Acct></RltdPties><RmtInf>{remittance}</RmtInf>{rtr}</TxDtls></NtryDtls></Ntry></Stmt></BkToCstmrStmt></Document>"#,
        balance("OPBD", opening),
        balance("CLBD", closing),
        id = b.id,
        amount = b.amount,
        remittance = b.remittance,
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

async fn lines(app: &Router) -> Vec<Value> {
    let page = ok(app, "GET", "/v1/bank/lines", None).await;
    page["lines"].as_array().unwrap().clone()
}

/// The line of the bank's file `file`.
async fn line(app: &Router, file: &str) -> Value {
    lines(app)
        .await
        .into_iter()
        .find(|l| l["file"] == file)
        .unwrap()
}

async fn open(app: &Router) -> Value {
    let path = format!("/v1/accounts/{ACCOUNT}/overview");
    ok(app, "GET", &path, None).await
}

async fn refused(app: &Router, token: &str, path: &str, body: &Value) -> (u16, String) {
    let (status, problem, _) = call(app, "POST", path, Some(token), Some(body)).await;
    let kind = problem["type"].as_str().unwrap_or_default();
    (
        status.as_u16(),
        kind.trim_start_matches("urn:konto:refusal:").to_owned(),
    )
}

const TOP_UP: Booking<'static> = Booking {
    id: "TOPUP-1",
    amount: "25.00",
    credit: true,
    e2e: Some("E2E-OMA-1"),
    reason: None,
    remittance: "<Strd><CdtrRefInf><Tp><CdOrPrtry><Cd>SCOR</Cd></CdOrPrtry></Tp><Ref>RF18539007547034</Ref></CdtrRefInf></Strd>",
};

#[expect(
    clippy::too_many_lines,
    reason = "one top-up from the statement to its return and what each engine reads"
)]
async fn the_bank_takes_a_top_up_back_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    let body = json!({ "account": ACCOUNT, "contract": MOBILE });
    let path = format!("/v1/payment-references/{REFERENCE}");
    as_(&app, TOKEN_TELCO, "PUT", &path, Some(&body)).await;
    import(&app, &statement(&TOP_UP)).await;
    let paid = lines(&app).await[0]["target"]
        .as_str()
        .unwrap()
        .strip_prefix("payment:")
        .unwrap()
        .to_owned();
    let read = format!("/v1/payments/{paid}");
    assert_eq!(
        as_(&app, TOKEN_TELCO, "GET", &read, None).await["reserved"],
        true
    );

    // The transfer was a fraud: the bank takes it back under its own end-to-end id.
    let back = Booking {
        id: "RETURN-1",
        credit: false,
        reason: Some("FRAD"),
        remittance: "<Ustrd>Rueckueberweisung</Ustrd>",
        ..TOP_UP
    };
    import(&app, &statement(&back)).await;
    let taken = line(&app, "RETURN-1").await;
    assert_eq!(
        (&taken["state"], &taken["rule"], &taken["target"]),
        (
            &json!("booked"),
            &json!("end_to_end"),
            &json!(format!("payment-return:{paid}"))
        ),
        "{taken}"
    );
    let payment = as_(&app, TOKEN_TELCO, "GET", &read, None).await;
    assert_eq!(payment["reserved"], false, "{payment}");
    assert_eq!(
        (
            &payment["returned"]["reason"],
            &payment["returned"]["reason_de"]
        ),
        (&json!("FRAD"), &json!("Betrugsverdacht (FRAD)")),
        "{payment}"
    );

    // Nothing is kept any more; the Verlauf says why, and the payment is no longer offered.
    let overview = open(&app).await;
    assert_eq!(overview["open"]["reserved"], json!([]), "{overview}");
    let timeline = overview["timeline"].as_array().unwrap();
    assert!(
        timeline.iter().any(
            |e| e["text_de"] == format!("Zahlung {paid} zurückgebucht: Betrugsverdacht (FRAD)")
        ),
        "{overview}"
    );
    assert!(timeline.iter().all(|e| e.get("payment").is_none()));

    // The contract's engine reads both outcomes in the umbrella's words; another engine reads
    // nothing, and the operator's own events reach no engine.
    let outcomes = outcomes(&app, TOKEN_TELCO).await;
    assert_eq!(outcomes.len(), 2, "{outcomes:?}");
    let (booked, returned) = (&outcomes[0], &outcomes[1]);
    assert_eq!(
        (
            &booked["state"],
            &booked["contract"],
            &booked["rf_reference"],
            &booked["direction"]
        ),
        (
            &json!("booked"),
            &json!(MOBILE),
            &json!(REFERENCE),
            &json!("in")
        ),
        "{booked}"
    );
    assert_eq!(
        booked["amount"],
        json!({ "currency": "EUR", "value": "25.00", "scale": 2 })
    );
    assert_eq!(
        (
            &returned["state"],
            &returned["payment"],
            &returned["reason"],
            &returned["on"]
        ),
        (
            &json!("returned"),
            &json!(paid),
            &json!("FRAD"),
            &json!("2027-01-20")
        ),
        "{returned}"
    );
    assert_eq!(returned["amount"]["value"], "25.00");
    for doc in &outcomes {
        umbrella_check("payment-outcome@1", doc);
    }
    assert_eq!(
        common::outcomes(&app, TOKEN_P).await.len(),
        0,
        "mako reads nothing"
    );
    let own = as_(&app, TOKEN_TELCO, "GET", "/v1/feed", None)
        .await
        .to_string();
    assert!(!own.contains("de.konto.payment.returned"), "{own}");

    // The same file again changes nothing.
    import(&app, &statement(&back)).await;
    assert_eq!(lines(&app).await.len(), 2);
    assert_eq!(self::outcomes(&app, TOKEN_TELCO).await.len(), 2);
}

#[tokio::test]
async fn the_bank_takes_a_top_up_back() {
    let dir = tempfile::tempdir().unwrap();
    the_bank_takes_a_top_up_back_on(&sqlite(&dir)).await;
}

/// The scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_bank_takes_a_top_up_back_on_postgres() {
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
    the_bank_takes_a_top_up_back_on(&url).await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one story from a wrong account to a recall"
)]
async fn a_clerk_takes_back_a_payment_on_the_wrong_account() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, _) = service(&url).await;
    holder(&app).await;
    let second = "/v1/accounts/VK-2/holder";
    let (status, answer, _) = call(&app, "PUT", second, Some(TOKEN_A), Some(&holder_body())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let plain = Booking {
        id: "PLAIN-1",
        amount: "42.00",
        e2e: None,
        remittance: "<Ustrd>Abschlag</Ustrd>",
        ..TOP_UP
    };
    import(&app, &statement(&plain)).await;
    let id = line(&app, "PLAIN-1").await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let assign = format!("/v1/bank/lines/{id}/assign");
    let assign = assign.as_str();
    ok(&app, "POST", assign, Some(&json!({ "account": "VK-2" }))).await;
    let first = line(&app, "PLAIN-1").await["target"].clone();
    let paid = format!("bank-{id}");
    assert_eq!(first, format!("payment:{paid}"));

    // Only a clerk takes a payment back, and only for a reason.
    let back = format!("/v1/payments/{paid}/return");
    let back = back.as_str();
    let why = json!({ "reason": "Falschem Konto zugeordnet" });
    assert_eq!(refused(&app, TOKEN_TELCO, back, &why).await.0, 403);
    assert_eq!(
        refused(&app, TOKEN_A, back, &json!({ "reason": " " })).await,
        (422, "reason_missing".into())
    );
    let taken = ok(&app, "POST", back, Some(&why)).await;
    assert_eq!(
        (&taken["returned"]["reason"], &taken["line"]),
        (&json!("NARR"), &json!(id)),
        "{taken}"
    );
    let (status, replay, _) = call(&app, "POST", back, Some(TOKEN_A), Some(&why)).await;
    assert_eq!(
        (status, &replay["returned"]),
        (StatusCode::OK, &taken["returned"])
    );

    // The bank line waits again, saying why; assigned anew it is a new payment.
    let reopened = line(&app, "PLAIN-1").await;
    assert_eq!(
        (&reopened["state"], &reopened["note"]),
        (
            &json!("open"),
            &json!(format!(
                "Zahlung {paid} zurückgenommen: Falschem Konto zugeordnet"
            ))
        ),
        "{reopened}"
    );
    let vk2 = ok(&app, "GET", "/v1/accounts/VK-2/overview", None).await;
    assert_eq!(vk2["open"]["amount"], "0.00", "{vk2}");
    ok(&app, "POST", assign, Some(&json!({ "account": ACCOUNT }))).await;
    let again = format!("{paid}-2");
    assert_eq!(
        line(&app, "PLAIN-1").await["target"],
        format!("payment:{again}")
    );
    assert_eq!(open(&app).await["open"]["amount"], "-42.00");

    // The payer's bank recalls the transfer without a reference: the clerk picks the payment
    // still standing; the one taken back is none.
    let recall = Booking {
        id: "RECALL-1",
        credit: false,
        remittance: "<Ustrd>Rueckruf</Ustrd>",
        ..plain
    };
    import(&app, &statement(&recall)).await;
    let work = ok(&app, "GET", "/v1/worklist", None).await;
    let item = work["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "bank_line")
        .unwrap_or_else(|| panic!("{work}"))
        .clone();
    assert_eq!(item["action"], "return_or_dismiss", "{item}");
    assert_eq!(
        item["returns"],
        json!([{ "payment": again, "account": ACCOUNT, "date_de": "20.01.2027" }])
    );
    let assign = format!("/v1/bank/lines/{}/assign", item["id"].as_str().unwrap());
    let assign = assign.as_str();
    assert_eq!(
        refused(&app, TOKEN_A, assign, &json!({ "payment": paid }))
            .await
            .0,
        404
    );
    ok(&app, "POST", assign, Some(&json!({ "payment": again }))).await;
    assert_eq!(open(&app).await["open"]["amount"], "0.00");
    let read = ok(&app, "GET", &format!("/v1/payments/{again}"), None).await;
    assert_eq!(
        read["returned"]["reason_de"], "Von der Bank zurückgebucht",
        "{read}"
    );

    // The books replay from the journal alone.
    drop(app);
    let (app, _) = service(&url).await;
    assert_eq!(open(&app).await["open"]["amount"], "0.00");
    let read = ok(&app, "GET", &format!("/v1/payments/{paid}"), None).await;
    assert_eq!(read["returned"]["reason"], "NARR");
}
