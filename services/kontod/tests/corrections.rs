//! A price corrected late: the engine reverses a billed line and rates it anew, konto bills
//! both on the next bill and refuses what would bill a quantity twice.

mod common;

use axum::http::StatusCode;
use common::{
    A, ACCOUNT, NORD, TOKEN_NORD_P, TOKEN_P, call, december, holder, january, ok, sections,
    service, sqlite, with,
};
use serde_json::{Value, json};

/// A December line of `quantity` kWh at `price`, or a fixed `net` when `price` is `None`.
fn line(reference: &str, quantity: &str, price: Option<&str>, net: &str) -> Value {
    let scale = |v: &str| v.split_once('.').map_or(0, |(_, f)| f.len());
    let mut doc = json!({
        "profile": "rated-charge@1",
        "client_reference": reference,
        "source_reference": "mako:vertrag/V-77",
        "product": if price.is_some() { "strom-arbeitspreis" } else { "strom-grundpreis" },
        "section": "strom",
        "service_period": { "from": "2026-12-01", "to": "2026-12-31", "zone": "Europe/Berlin" },
        "net_amount": { "currency": "EUR", "value": net, "scale": scale(net) },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Arbeitspreis Dezember",
        "rating_evidence_digest": format!("sha256:{}", "1".repeat(64)),
    });
    if let Some(price) = price {
        doc["quantity"] = json!({ "value": quantity, "unit": "KWH" });
        doc["unit_price"] = json!({ "currency": "EUR", "value": price, "scale": scale(price) });
    }
    doc
}

fn correcting(mut doc: Value, corrects: &str) -> Value {
    doc["corrects"] = json!(corrects);
    doc
}

/// The old line at 0,312 €/kWh and its two corrections.
fn arbeit() -> Value {
    line("arbeit-2026-12", "312.4", Some("0.312"), "97.4688")
}
fn storno() -> Value {
    correcting(
        line("arbeit-2026-12-storno", "-312.4", Some("0.312"), "-97.4688"),
        "arbeit-2026-12",
    )
}
fn neu() -> Value {
    correcting(
        line("arbeit-2026-12-neu", "312.4", Some("0.318"), "99.3432"),
        "arbeit-2026-12",
    )
}

async fn deliver(app: &axum::Router, token: &str, charges: &[Value]) -> (StatusCode, Value) {
    let body = json!({ "account": ACCOUNT, "charges": charges });
    let (status, value, _) = call(app, "POST", "/v1/charges", Some(token), Some(&body)).await;
    (status, value)
}

fn kind(problem: &Value) -> &str {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
}

async fn seal(app: &axum::Router, period: &Value, series: &str) -> Value {
    let bills = format!("/v1/accounts/{ACCOUNT}/bills");
    let review = ok(
        app,
        "POST",
        &format!("{bills}/review"),
        Some(&with(period, &json!({ "series": series }))),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("{bills}/confirm"),
        Some(&with(
            period,
            &json!({ "series": series, "number": review["number"], "review": review["review"] }),
        )),
    )
    .await
}

async fn a_price_corrected_late_is_billed_once_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    let delivered = json!({ "sections": sections() });
    let (status, _, _) = call(
        &app,
        "POST",
        "/v1/sections",
        Some(TOKEN_P),
        Some(&delivered),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let grund = line("grund-2026-12", "", None, "12.50");
    assert_eq!(
        deliver(&app, TOKEN_P, &[arbeit(), grund]).await.0,
        StatusCode::OK
    );
    seal(&app, &december(), "R-2026").await;

    // A new price without the old line's reversal would bill the quantity twice.
    let (status, problem) = deliver(&app, TOKEN_P, &[neu()]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "correction_unbalanced"),
        "{problem}"
    );
    assert_eq!(problem["subject"], "arbeit-2026-12-neu");

    // With it, both are taken; sent again, both are a replay.
    let (status, answer) = deliver(&app, TOKEN_P, &[storno(), neu()]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["received"], 2);
    let (status, answer) = deliver(&app, TOKEN_P, &[storno(), neu()]).await;
    assert_eq!(
        (status, answer["replayed"].clone()),
        (StatusCode::OK, json!(2))
    );

    // A line is reversed once.
    let again = correcting(
        line(
            "arbeit-2026-12-storno-2",
            "-312.4",
            Some("0.312"),
            "-97.4688",
        ),
        "arbeit-2026-12",
    );
    let (status, problem) = deliver(&app, TOKEN_P, &[again]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "correction_unbalanced"),
        "{problem}"
    );

    // What the producer says about a reversal counts for nothing: the amounts decide.
    let mut forged = correcting(
        line("grund-2026-12-fix", "", None, "-1.00"),
        "grund-2026-12",
    );
    forged["reversal"] = json!(true);
    assert_eq!(deliver(&app, TOKEN_P, &[forged]).await.0, StatusCode::OK);

    let bill = seal(&app, &january(), "R-2027").await;
    let number = format!(
        "R-2027-{:06}",
        bill["status"]["number"]["sequence"].as_u64().unwrap()
    );
    let read = ok(&app, "GET", &format!("/v1/bills/{number}"), None).await;
    let labels = &read["labels"];
    assert_eq!(labels["arbeit-2026-12-storno"]["tag"], "Storno");
    assert_eq!(labels["arbeit-2026-12-neu"]["tag"], "Neu berechnet");
    assert_eq!(
        labels["arbeit-2026-12-neu"]["note"],
        "0,318\u{a0}€/kWh statt bisher 0,312\u{a0}€/kWh; zu Rechnung R-2026-000001 vom 04.01.2027"
    );
    assert_eq!(labels["grund-2026-12-fix"]["tag"], "Korrektur");
    assert_eq!(
        read["bill"]["request"]["preceding"][0]["charges"],
        json!(["arbeit-2026-12", "grund-2026-12"])
    );
    let reversed: Vec<_> = read["bill"]["request"]["charges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["reversal"] == true)
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(reversed, [json!("arbeit-2026-12-storno")]);
    // −97,47 € and 99,34 €: the new rating's net minus the old one's, and the fix.
    assert_eq!(read["bill"]["computed"]["net_total"], "0.87");
    for syntax in ["cii", "ubl"] {
        let (status, _, _) = call(
            &app,
            "GET",
            &format!("/v1/bills/{number}/xrechnung?syntax={syntax}"),
            Some(common::TOKEN_A),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{syntax} passes its profile");
    }
}

async fn corrections_stay_with_their_creditor_on(url: &str) {
    let (app, _) = service(url).await;
    assert_eq!(deliver(&app, TOKEN_P, &[arbeit()]).await.0, StatusCode::OK);
    // Another company cannot correct, nor learn of, a line it never delivered.
    let (status, problem) = deliver(&app, TOKEN_NORD_P, &[storno()]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "correction_unknown"),
        "{problem}"
    );
    // Its own line of the same reference it reverses as it likes; so does the first company.
    assert_eq!(
        deliver(&app, TOKEN_NORD_P, &[arbeit()]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        deliver(&app, TOKEN_NORD_P, &[storno()]).await.0,
        StatusCode::OK
    );
    assert_eq!(deliver(&app, TOKEN_P, &[storno()]).await.0, StatusCode::OK);
    let _ = (A, NORD);
}

async fn two_reversals_racing_leave_one_on(url: &str) {
    let (app, _) = service(url).await;
    assert_eq!(deliver(&app, TOKEN_P, &[arbeit()]).await.0, StatusCode::OK);
    let racing = |n: u32| {
        correcting(
            line(
                &format!("arbeit-2026-12-storno-{n}"),
                "-312.4",
                Some("0.312"),
                "-97.4688",
            ),
            "arbeit-2026-12",
        )
    };
    let attempts = (0..8).map(|n| {
        let app = app.clone();
        let charge = racing(n);
        tokio::spawn(async move { deliver(&app, TOKEN_P, &[charge]).await })
    });
    let mut taken = 0;
    for attempt in attempts.collect::<Vec<_>>() {
        let (status, problem) = attempt.await.unwrap();
        match status {
            StatusCode::OK => taken += 1,
            _ => assert_eq!(kind(&problem), "correction_unbalanced", "{problem}"),
        }
    }
    assert_eq!(taken, 1, "exactly one reversal is stored");
}

#[tokio::test]
async fn a_price_corrected_late_is_billed_once() {
    let dir = tempfile::tempdir().unwrap();
    a_price_corrected_late_is_billed_once_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn corrections_stay_with_their_creditor() {
    let dir = tempfile::tempdir().unwrap();
    corrections_stay_with_their_creditor_on(&sqlite(&dir)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_reversals_racing_leave_one() {
    let dir = tempfile::tempdir().unwrap();
    two_reversals_racing_leave_one_on(&sqlite(&dir)).await;
}

/// The scenarios above on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database; each
/// starts from empty tables.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_correction_scenarios_on_postgres() {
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
    a_price_corrected_late_is_billed_once_on(&url).await;
    empty().await;
    corrections_stay_with_their_creditor_on(&url).await;
    empty().await;
    two_reversals_racing_leave_one_on(&url).await;
}
