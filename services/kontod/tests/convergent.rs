//! The convergent bill: electricity, gas and fibre from three signed senders on one bill, each
//! line in the section of the engine that sent it, and no engine writing under another's
//! contract.

mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// mako's gas supply signs as a market role of its own.
const GAS_KEY: &[u8] = b"the webhook key of mako gas, 32";
const GAS_SOURCE: &str = "https://estate.example/tenants/stadtwerke-musterstadt-gas/mako";

fn whsec(key: &[u8]) -> String {
    use base64::Engine as _;
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

async fn three_senders(url: &str) -> axum::Router {
    let mut senders = senders();
    senders.as_array_mut().unwrap().push(json!({
        "name": "mako-gas", "creditor": A, "engine": "mako", "source": GAS_SOURCE, "keys": [whsec(GAS_KEY)]
    }));
    let (app, _, _) = service_with(url, &[("KONTO_SENDERS", &senders.to_string())]).await;
    holder(&app).await;
    app
}

fn kind(problem: &Value) -> String {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned()
}

/// January's electricity line and section of `mako:vertrag/V-77`, and a gas contract beside it.
fn gas() -> (Value, Value) {
    let mut line = january_charges()[1].clone();
    line["client_reference"] = json!("gas-2027-01-grund");
    line["source_reference"] = json!("mako:vertrag/G-12");
    line["section"] = json!("gas");
    line["product"] = json!("gas-grundpreis");
    line["description"] = json!("Grundpreis Erdgas Januar");
    line["account"] = json!(ACCOUNT);
    let mut section = sections()[0].clone();
    section["key"] = json!("gas");
    section["contract"] = json!("mako:vertrag/G-12");
    section["title"] = json!("Erdgas");
    section["ordinal"] = json!(2);
    (line, section)
}

fn of(section: &str) -> (Value, Value) {
    let line = january_charges()
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["section"] == section && c.get("corrects").is_none())
        .unwrap()
        .clone();
    let mut line = line;
    line["account"] = json!(ACCOUNT);
    let doc = sections()
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == section)
        .unwrap()
        .clone();
    (line, doc)
}

async fn seal_january_bill(app: &axum::Router) -> Value {
    let period = json!({ "period": { "start": "2027-01-01", "end": "2027-02-01" }, "issue_date": "2027-02-03", "due_date": "2027-02-17" });
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&period, &json!({ "series": "R-2027" }))),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(
            &period,
            &json!({ "series": "R-2027", "number": review["number"], "review": review["review"] }),
        )),
    )
    .await
}

/// Electricity and gas from mako's two market roles and fibre from telco, all as signed events:
/// one bill, three sections, each naming the engine that sent it and holding its own lines.
async fn electricity_gas_and_fibre_on_one_bill_on(url: &str) {
    let app = three_senders(url).await;
    let (strom, strom_section) = of("strom");
    let (gas, gas_section) = gas();
    let (fibre, fibre_section) = of("glasfaser");
    for (key, source, id, line, section) in [
        (MAKO_KEY, MAKO_SOURCE, "s", &strom, &strom_section),
        (GAS_KEY, GAS_SOURCE, "g", &gas, &gas_section),
        (TELCO_KEY, TELCO_SOURCE, "f", &fibre, &fibre_section),
    ] {
        let (status, answer) = send(
            &app,
            key,
            &[
                cloud(&format!("{id}-1"), source, "bill-section", section),
                cloud(&format!("{id}-2"), source, "rated-charge", line),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
    seal_january_bill(&app).await;

    let doc = ok(&app, "GET", "/v1/bills/R-2027-000001/document", None).await;
    let sections = doc["sections"].as_array().unwrap();
    let placed: Vec<(Value, Value, Vec<Value>)> = sections
        .iter()
        .map(|s| {
            let lines = s["lines"].as_array().unwrap();
            (
                s["key"].clone(),
                s["producer"].clone(),
                lines.iter().map(|l| l["charge"].clone()).collect(),
            )
        })
        .collect();
    assert_eq!(
        placed,
        [
            (
                json!("strom"),
                json!("mako"),
                vec![strom["client_reference"].clone()]
            ),
            (
                json!("gas"),
                json!("mako"),
                vec![json!("gas-2027-01-grund")]
            ),
            (
                json!("glasfaser"),
                json!("telco"),
                vec![fibre["client_reference"].clone()]
            ),
        ],
        "{doc}"
    );
    // Each section is placed as its engine sent it.
    for (section, sent) in sections
        .iter()
        .zip([&strom_section, &gas_section, &fibre_section])
    {
        assert_eq!(
            section["section_digest"],
            json!(kontod::profiles::digest(sent).unwrap()),
            "{section}"
        );
    }
}

/// No engine names another engine's contract, or another engine as producer, by REST or by
/// event; a producer token without an engine is the operator's and trusted as declared.
/// mako stores `strom`. A reference is the tenant's, not the engine's: telco's own line under
/// its reference is refused, and mako's line stays.
async fn a_reference_is_the_tenants(app: &axum::Router, strom: &Value) {
    as_(
        app,
        TOKEN_P,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": [strom] })),
    )
    .await;
    let (mut fibre, _) = of("glasfaser");
    fibre["client_reference"] = strom["client_reference"].clone();
    let body = json!({ "account": ACCOUNT, "charges": [fibre] });
    let (status, problem, _) =
        call(app, "POST", "/v1/charges", Some(TOKEN_TELCO), Some(&body)).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "duplicate_id".to_owned()),
        "{problem}"
    );
}

async fn no_engine_writes_under_another_engines_contract_on(url: &str) {
    let app = three_senders(url).await;
    let (strom, strom_section) = of("strom");
    let deliver_section = |token: &'static str, section: Value| {
        let app = app.clone();
        async move {
            let body = json!({ "sections": [section] });
            let (status, answer, _) =
                call(&app, "POST", "/v1/sections", Some(token), Some(&body)).await;
            (status, answer)
        }
    };
    // mako's own section is stored.
    assert_eq!(
        deliver_section(TOKEN_P, strom_section.clone()).await.0,
        StatusCode::OK
    );
    let foreign = |status: StatusCode, problem: &Value| {
        assert_eq!(
            (status, kind(problem)),
            (StatusCode::FORBIDDEN, "foreign_contract".to_owned()),
            "{problem}"
        );
    };
    // telco names mako as producer, or names mako's contract as its own.
    let (status, problem) = deliver_section(TOKEN_TELCO, strom_section.clone()).await;
    foreign(status, &problem);
    let mut claimed = strom_section.clone();
    claimed["producer"] = json!("telco");
    claimed["title"] = json!("Strom (von telco)");
    let (status, problem) = deliver_section(TOKEN_TELCO, claimed.clone()).await;
    foreign(status, &problem);
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .contains("gehört zu mako"),
        "{problem}"
    );
    // The same by signed event, for a section and for dunning terms.
    let (status, problem) = send(
        &app,
        TELCO_KEY,
        &[cloud("t-1", TELCO_SOURCE, "bill-section", &claimed)],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "foreign_contract".to_owned()),
        "{problem}"
    );
    let mut terms = contracts()[0]["terms"].clone();
    terms["producer"] = json!("telco");
    let (status, problem) = send(
        &app,
        TELCO_KEY,
        &[cloud("t-2", TELCO_SOURCE, "collection-terms", &terms)],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "foreign_contract".to_owned()),
        "{problem}"
    );
    // telco's line on mako's contract is refused, nothing stored.
    let mut line = strom.clone();
    line["client_reference"] = json!("telco-auf-strom");
    let body = json!({ "account": ACCOUNT, "charges": [line] });
    let (status, problem, _) =
        call(&app, "POST", "/v1/charges", Some(TOKEN_TELCO), Some(&body)).await;
    foreign(status, &problem);
    assert_eq!(problem["subject"], "telco-auf-strom");
    let inbox = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/charges"),
        None,
    )
    .await;
    assert_eq!(inbox["charges"], json!([]), "nothing stored");
    // mako's section is unchanged: the bill carries its title.
    a_reference_is_the_tenants(&app, &strom).await;
    let preview = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(&json!({ "period": { "start": "2027-01-01", "end": "2027-02-01" }, "issue_date": "2027-02-03", "due_date": "2027-02-17" })),
    )
    .await;
    assert_eq!(
        preview["bill"]["request"]["sections"][0]["title"],
        strom_section["title"]
    );
    // The operator's own feed speaks for no engine and is trusted as declared.
    let mut own = strom_section.clone();
    own["key"] = json!("hinweis");
    own["title"] = json!("Hinweise der Stadtwerke");
    assert_eq!(deliver_section(TOKEN_FEED, own).await.0, StatusCode::OK);
}

#[tokio::test]
async fn electricity_gas_and_fibre_on_one_bill() {
    let dir = tempfile::tempdir().unwrap();
    electricity_gas_and_fibre_on_one_bill_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn no_engine_writes_under_another_engines_contract() {
    let dir = tempfile::tempdir().unwrap();
    no_engine_writes_under_another_engines_contract_on(&sqlite(&dir)).await;
}

/// The scenarios above on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_convergent_scenarios_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    let empty = || async {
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
    };
    empty().await;
    electricity_gas_and_fibre_on_one_bill_on(&url).await;
    empty().await;
    no_engine_writes_under_another_engines_contract_on(&url).await;
}
