//! The community's two months: every line is explained down to the quarter hour, the traces
//! agree with the readings, the members and the plant share exactly the pool, and whatever
//! does not fit its sealed digest is refused and not stored.

mod common;
mod passkey;

use std::collections::BTreeMap;

use axum::Router;
use axum::http::StatusCode;
use common::community::{self, CORRECTED, CORRECTED_RESIDUAL, Company, FAULT, MEMBERS, PLANT};
use common::*;
use konto_bill::{Bill, CorrectionKind, Evidence, Explanation, Verdict, explain_line, recompute};
use konto_core::{ChargeId, jcs};
use rust_decimal::Decimal;
use serde_json::{Value, json};

fn kind(problem: &Value) -> &str {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
}

fn path(charge: &str) -> String {
    format!("/v1/charges/{}/evidence", charge.replace('/', "%2F"))
}

async fn put(app: &Router, token: &str, charge: &str, document: &Value) -> (StatusCode, Value) {
    let (status, value, _) = call(app, "PUT", &path(charge), Some(token), Some(document)).await;
    (status, value)
}

struct Read {
    bill: Bill,
    answer: Value,
    lines: BTreeMap<String, Explanation>,
}

/// A bill as its reader sees it at the company that issued it: recomputed, and every line
/// with evidence explained.
async fn read(app: &Router, account: &str, number: &str) -> Read {
    let portal = Company::of(account).portal();
    let answer = as_(app, portal, "GET", &format!("/v1/bills/{number}"), None).await;
    let bill: Bill = serde_json::from_value(answer["bill"].clone()).unwrap();
    assert_eq!(recompute(&bill), Verdict::Matches, "{number}");
    let mut lines = BTreeMap::new();
    for charge in answer["evidence"].as_array().unwrap() {
        let id = charge.as_str().unwrap();
        let at = format!("/v1/bills/{number}/evidence/{}", id.replace('/', "%2F"));
        let evidence: Evidence =
            serde_json::from_value(as_(app, portal, "GET", &at, None).await).unwrap();
        let explanation = explain_line(&bill, &ChargeId::new(id).unwrap(), &evidence).unwrap();
        lines.insert(id.to_owned(), explanation);
    }
    Read {
        bill,
        answer,
        lines,
    }
}

fn decimals(v: &Value) -> Vec<Decimal> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap().parse().unwrap())
        .collect()
}

/// The values of a first billing, in order.
fn values(e: &Explanation) -> Vec<Decimal> {
    e.days
        .iter()
        .flat_map(|d| d.intervals.iter().map(|i| i.value))
        .collect()
}

/// The sharing rule once more, in decimals and from the published inputs alone: another way
/// to the same numbers than the generator's integers.
fn taken(month: &Value, member: usize, consumption: &str) -> Vec<Decimal> {
    let m = &month["members"][member];
    let share: Decimal = m["share"].as_str().unwrap().parse().unwrap();
    decimals(&month["generation"])
        .iter()
        .zip(decimals(&m[consumption]))
        .map(|(pool, used)| (pool * share).trunc_with_scale(6).min(used))
        .collect()
}

async fn the_month_holds_on(url: &str) {
    let (app, _) = service(url).await;
    let numbers = community::months(&app).await;
    let mut bills = BTreeMap::new();
    for (i, (account, number)) in numbers.iter().enumerate() {
        let month = if i < numbers.len() / 2 {
            "2026-10"
        } else {
            "2026-11"
        };
        bills.insert((*account, month), read(&app, account, number).await);
    }
    let inputs = community::inputs();

    for (m, month) in inputs["months"].as_array().unwrap().iter().enumerate() {
        let key = ["2026-10", "2026-11"][m];
        let pool = decimals(&month["generation"]);
        let mut sold = vec![Decimal::ZERO; pool.len()];
        for (n, member) in MEMBERS.iter().enumerate() {
            let read = &bills[&(member.account, key)];
            let line =
                |product: &str| &read.lines[&format!("mako:{product}/{}/{key}", member.account)];
            let expected = taken(month, n, "consumption_first");
            assert_eq!(
                values(line("gemeinschaft")),
                expected,
                "{} {key}",
                member.name
            );
            for (s, v) in sold.iter_mut().zip(&expected) {
                *s += v;
            }
            // What the community gave and what the supplier gave is what was used.
            let used = decimals(&month["members"][n]["consumption_first"]);
            let residual = &bills[&(member.residual, key)];
            let grid = &residual.lines[&format!("mako:reststrom/{}/{key}", member.residual)];
            let both: Vec<Decimal> = expected
                .iter()
                .zip(values(grid))
                .map(|(a, b)| a + b)
                .collect();
            assert_eq!(both, used, "{} {key}", member.name);
        }
        let plant = &bills[&(PLANT, key)];
        let line = |product: &str| values(&plant.lines[&format!("mako:{product}/{PLANT}/{key}")]);
        let (shared, surplus) = (line("anteil"), line("ueberschuss"));
        for q in 0..pool.len() {
            assert_eq!(shared[q], sold[q], "{key} quarter {q}");
            assert_eq!(
                shared[q] + surplus[q],
                pool[q],
                "{key} quarter {q}: nothing is lost"
            );
        }
        assert!(surplus.iter().any(|v| !v.is_zero()) && plant.bill.self_billed());
    }

    // October has its 25-hour Sunday, and the cut at six decimals left something behind.
    let october =
        &bills[&(CORRECTED, "2026-10")].lines[&format!("mako:gemeinschaft/{CORRECTED}/2026-10")];
    let sunday = october
        .days
        .iter()
        .find(|d| d.label == "So, 25.10.2026")
        .unwrap();
    assert_eq!(sunday.intervals.len(), 100);
    let offers: Decimal = october
        .days
        .iter()
        .flat_map(|d| &d.intervals)
        .map(|i| i.factors[2])
        .sum();
    let exact: Decimal = decimals(&inputs["months"][0]["generation"])
        .iter()
        .sum::<Decimal>()
        * Decimal::new(4_375, 4);
    assert!(offers < exact, "{offers} {exact}");

    // The correction: three quarter hours, on the member's bill and on both of the plant's
    // lines, and nothing gained or lost between them.
    let november = &bills[&(CORRECTED, "2026-11")];
    let corrected = &november.lines[&format!("mako:gemeinschaft/{CORRECTED}/2026-10/korrektur")];
    assert_eq!((corrected.correction, corrected.changed), (true, FAULT.2));
    assert_eq!(corrected.days[0].label, "Mo, 12.10.2026");
    let times: Vec<&str> = corrected.days[0]
        .intervals
        .iter()
        .map(|i| i.time.as_str())
        .collect();
    assert_eq!(times, ["12:00", "12:15", "12:30"]);
    assert_eq!(corrected.quantity, Decimal::new(-75, 2));
    let plant = &bills[&(PLANT, "2026-11")];
    let change = |p: &str| plant.lines[&format!("mako:{p}/{PLANT}/2026-10/korrektur")].quantity;
    assert_eq!(
        (change("anteil"), change("ueberschuss")),
        (Decimal::new(-75, 2), Decimal::new(75, 2))
    );
    assert_eq!(november.bill.request.preceding.len(), 1);

    the_new_price_is_billed_once(&bills, &inputs);
    // The supplier's November bill deducts its instalment with the tax in it.
    let november = &bills[&(CORRECTED_RESIDUAL, "2026-11")];
    assert_eq!(
        november.bill.request.payments[0].tax,
        Some(Decimal::new(718, 2))
    );
}

/// The supplier's raised October price: each member's October line brought to zero by its
/// Storno and rated anew in full, on one bill.
fn the_new_price_is_billed_once(bills: &BTreeMap<(&str, &str), Read>, inputs: &Value) {
    let prices: serde_json::Map<String, Value> = inputs["prices"].as_object().unwrap().clone();
    let (first, now): (Decimal, Decimal) = (
        inputs["prices_first"]["reststrom"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
        prices["reststrom"].as_str().unwrap().parse().unwrap(),
    );
    for (n, member) in MEMBERS.iter().enumerate() {
        let read = &bills[&(member.residual, "2026-11")];
        let at = |suffix: &str| format!("mako:reststrom/{}/2026-10{suffix}", member.residual);
        let october = &bills[&(member.residual, "2026-10")].lines[&at("")];
        let reversal = &read.lines[&at("/storno")];
        let rerating = &read.lines[&at("/neu")];
        assert_eq!(
            reversal.kind,
            Some(CorrectionKind::Reversal),
            "{}",
            member.name
        );
        assert_eq!(reversal.quantity, -october.quantity);
        assert_eq!(rerating.kind, Some(CorrectionKind::Rerating));
        let used = decimals(&inputs["months"][0]["members"][n]["consumption"]);
        let taken = taken(&inputs["months"][0], n, "consumption");
        let residual: Decimal = used.iter().zip(&taken).map(|(u, t)| u - t).sum();
        assert_eq!(rerating.quantity, residual, "{}", member.name);
        // The faulty quarter hours fell in the sun: the community covered them whole, so the
        // residual quantities stand and only the price is new.
        assert_eq!(rerating.quantity, october.quantity, "{}", member.name);
        assert!(
            rerating.message.contains("neu berechnet zu"),
            "{}",
            rerating.message
        );
        let p = rerating.prices.unwrap();
        assert_eq!((p.before, p.now), (first, now));

        // The pair nets the new rating less the old one, to the cent of each line.
        let net = |id: &str| {
            read.bill
                .computed
                .sections
                .iter()
                .flat_map(|s| &s.lines)
                .find(|l| l.charge.as_str() == id)
                .unwrap()
                .net
        };
        assert_eq!(net(&at("/storno")), -(october.quantity * first).round_dp(2));
        assert_eq!(net(&at("/neu")), (residual * now).round_dp(2));
        let labels = &read.answer["labels"];
        assert_eq!(labels[at("/storno")]["tag"], "Storno");
        assert_eq!(labels[at("/neu")]["tag"], "Neu berechnet");
        assert_eq!(read.bill.request.preceding[0].charges.len(), 1);
    }
}

/// `community print` is the input musterstadt checks konto's community bills with: any
/// change to it is a change for them, made on purpose.
#[test]
fn the_community_month_is_a_fixture() {
    let printed = format!("{}\n", community::inputs());
    assert!(
        printed == include_str!("fixtures/community.json"),
        "`just community` changed; if on purpose, run \
         `just community > services/kontod/tests/fixtures/community.json` and tell musterstadt"
    );
}

#[tokio::test]
async fn every_bill_of_the_community_holds_to_the_quarter_hour() {
    let dir = tempfile::tempdir().unwrap();
    the_month_holds_on(&sqlite(&dir)).await;
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test reads where its database is"
)]
#[tokio::test]
async fn the_month_on_postgres() {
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
    the_month_holds_on(&url).await;
}

/// What was stored for a charge.
async fn stored(store: &kontod::Store, charge: &str) -> Option<String> {
    store.evidence(A, &format!("mako:{charge}")).await.unwrap()
}

#[tokio::test]
async fn only_the_document_the_charge_names_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store) = service(&sqlite(&dir)).await;
    let lines = community::october();
    let (first, other) = (&lines[0], &lines[1]);
    let (id, document) = (first.reference(), first.evidence.as_ref().unwrap());
    assert_eq!(
        put(&app, TOKEN_P, id, document).await.0,
        StatusCode::NOT_FOUND,
        "no charge yet"
    );
    let body = json!({ "account": first.account, "charges": [first.charge, other.charge] });
    as_(&app, TOKEN_P, "POST", "/v1/charges", Some(&body)).await;

    let mut value = document.clone();
    value["trace"]["values"][40] = json!("9.5");
    let mut factor = document.clone();
    factor["trace"]["factors"][0]["values"][0] = json!("0");
    let mut content = document.clone();
    content["contract"] = json!("mako:gemeinschaft/ANDERE");
    for (what, wrong) in [
        ("a value", &value),
        ("a factor", &factor),
        ("the producer's own content", &content),
        (
            "another charge's document",
            other.evidence.as_ref().unwrap(),
        ),
        ("nothing", &json!({})),
        ("no object", &json!("x")),
    ] {
        let (status, problem) = put(&app, TOKEN_P, id, wrong).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNPROCESSABLE_ENTITY, "evidence_foreign"),
            "{what}"
        );
        assert!(stored(&store, id).await.is_none(), "{what}");
    }

    let (status, answer) = put(&app, TOKEN_P, id, document).await;
    assert_eq!(
        (status, &answer["replayed"]),
        (StatusCode::OK, &json!(false)),
        "{answer}"
    );
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .contains("2.980 Viertelstunden"),
        "{answer}"
    );
    let (_, again) = put(&app, TOKEN_P, id, document).await;
    assert_eq!(again["replayed"], true);
    assert_eq!(
        stored(&store, id).await.unwrap(),
        jcs::canonical(document).unwrap()
    );

    // Another creditor's clerk reaches no charge, a courier no evidence at all.
    assert_eq!(
        put(&app, TOKEN_B, id, document).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put(&app, TOKEN_C, id, document).await.0,
        StatusCode::FORBIDDEN
    );

    // More than four MiB is refused before it is read.
    let huge = json!({ "trace": "x".repeat(4 * 1024 * 1024) });
    let (status, problem) = put(&app, TOKEN_P, id, &huge).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large")
    );
}

/// A digest that fits does not help a trace that does not add up, or whose days are not
/// Germany's.
#[tokio::test]
async fn a_trace_that_does_not_fit_its_line_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store) = service(&sqlite(&dir)).await;
    let line = &community::october()[0];
    let deliver = async |name: &str, document: &Value, zone: &str| {
        let mut charge = line.charge.clone();
        charge["client_reference"] = json!(name);
        charge["service_period"]["zone"] = json!(zone);
        charge["rating_evidence_digest"] =
            json!(format!("sha256:{}", jcs::digest(document).unwrap()));
        let body = json!({ "account": line.account, "charges": [charge] });
        as_(&app, TOKEN_P, "POST", "/v1/charges", Some(&body)).await;
        let (status, problem) = put(&app, TOKEN_P, name, document).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNPROCESSABLE_ENTITY, "evidence_invalid"),
            "{name}"
        );
        assert!(stored(&store, name).await.is_none());
        problem["detail"].as_str().unwrap().to_owned()
    };
    let good = line.evidence.clone().unwrap();
    let mut more = good.clone();
    more["trace"]["values"][0] = json!("0.000001");
    assert!(
        deliver("more", &more, "Europe/Berlin")
            .await
            .contains("abgerechnet sind")
    );
    let mut gap = good.clone();
    gap["trace"]["values"].as_array_mut().unwrap().pop();
    assert!(deliver("gap", &gap, "Europe/Berlin").await.contains("2980"));
    let mut late = good.clone();
    late["trace"]["from"] = json!("2026-09-30T23:00:00Z");
    assert!(
        deliver("late", &late, "Europe/Berlin")
            .await
            .contains("2026-09-30T22:00:00Z")
    );
    assert!(
        deliver("zone", &good, "Europe/Lisbon")
            .await
            .contains("Europe/Lisbon")
    );
}

#[tokio::test]
async fn evidence_is_read_by_who_reads_the_bill_and_goes_with_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store, _) = signin_service(&sqlite(&dir)).await;
    let numbers = community::months(&app).await;
    let number = |account: &str| &numbers.iter().find(|(a, _)| *a == account).unwrap().1;
    let own = format!("gemeinschaft/{CORRECTED}/2026-10");
    let mine = format!("mako:{own}");
    let at = format!(
        "/v1/bills/{}/evidence/{}",
        number(CORRECTED),
        mine.replace('/', "%2F")
    );

    for (token, status) in [
        (TOKEN_A, StatusCode::OK),
        (TOKEN_PORTAL, StatusCode::OK),
        (TOKEN_B, StatusCode::NOT_FOUND),
        (TOKEN_C, StatusCode::FORBIDDEN),
        (TOKEN_P, StatusCode::FORBIDDEN),
        (TOKEN_ADAPTER, StatusCode::FORBIDDEN),
        (TOKEN_SUBSCRIBER, StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            call(&app, "GET", &at, Some(token), None).await.0,
            status,
            "{token}"
        );
    }
    // Its holder, and the holder of another account.
    for (account, status) in [
        (CORRECTED, StatusCode::OK),
        (MEMBERS[1].account, StatusCode::NOT_FOUND),
    ] {
        let mut phone = passkey::Device::new();
        let (cookie, _, _) =
            passkey::register(&app, &mut phone, &passkey::invite(&app, account).await).await;
        assert_eq!(
            passkey::read(&app, &cookie, &at).await.0,
            status,
            "{account}"
        );
    }
    // Another bill's line and a line without evidence are not there.
    for charge in [
        format!("mako:gemeinschaft/{}/2026-10", MEMBERS[1].account),
        format!("mako:grundpreis/{CORRECTED}/2026-10"),
    ] {
        let at = format!(
            "/v1/bills/{}/evidence/{}",
            number(CORRECTED),
            charge.replace('/', "%2F")
        );
        assert_eq!(
            call(&app, "GET", &at, Some(TOKEN_A), None).await.0,
            StatusCode::NOT_FOUND
        );
    }

    let erase = format!("/v1/accounts/{CORRECTED}/erasure");
    let basis = json!({ "basis": "request" });
    let (status, _, _) = call(&app, "POST", &erase, Some(TOKEN_A), Some(&basis)).await;
    assert_eq!(status, StatusCode::CREATED);
    let bill = ok(
        &app,
        "GET",
        &format!("/v1/bills/{}", number(CORRECTED)),
        None,
    )
    .await;
    assert_eq!(
        (&bill["matches"], &bill["evidence"]),
        (&json!(true), &json!([]))
    );
    let document = community::october()[0].evidence.clone().unwrap();
    let (status, _) = put(&app, TOKEN_P, &own, &document).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "an erased account takes none again"
    );
    assert!(stored(&store, &own).await.is_none());
    // The neighbours keep theirs.
    let others = ok(&app, "GET", &format!("/v1/bills/{}", number(PLANT)), None).await;
    assert_eq!(others["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(others["title"], "Gutschrift");
}

#[tokio::test]
async fn a_correction_waits_for_what_it_corrects() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let first = community::october().remove(0);
    let correction = community::november().remove(0);
    let body = json!({ "account": first.account, "charges": [first.charge, correction.charge] });
    as_(&app, TOKEN_P, "POST", "/v1/charges", Some(&body)).await;
    let (id, document) = (
        correction.reference(),
        correction.evidence.as_ref().unwrap(),
    );
    let (status, problem) = put(&app, TOKEN_P, id, document).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "evidence_missing"),
        "{problem}"
    );
    put(
        &app,
        TOKEN_P,
        first.reference(),
        first.evidence.as_ref().unwrap(),
    )
    .await;
    let (status, answer) = put(&app, TOKEN_P, id, document).await;
    assert_eq!(
        (status, &answer["changed"]),
        (StatusCode::OK, &json!(3)),
        "{answer}"
    );
}
