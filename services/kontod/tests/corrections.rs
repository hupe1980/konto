//! A line and its corrections: readings revised again and again, a price corrected late,
//! and everything that would bill a quantity twice or turn a charge into a credit.

mod common;

use axum::http::StatusCode;
use common::{
    A, ACCOUNT, MAKO_KEY, MAKO_SOURCE, NORD, TOKEN_NORD_P, TOKEN_P, call, cloud, december,
    deliver_sections, holder, january, ok, sections, send, senders, service, service_with, sqlite,
    with,
};
use konto_bill::{Bill, Evidence, explain_line};
use konto_core::ChargeId;
use serde_json::{Value, json};

/// mako's revised readings: the consumer fixture engines run against konto.
fn revisions() -> Value {
    serde_json::from_str(include_str!("fixtures/revisions.json")).unwrap()
}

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
    deliver_sections(&app, &sections()).await;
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

    // Standing at the new price, the line takes no Storno at the old one.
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
    assert_eq!(labels["mako:arbeit-2026-12-storno"]["tag"], "Storno");
    assert_eq!(labels["mako:arbeit-2026-12-neu"]["tag"], "Neu berechnet");
    assert_eq!(
        labels["mako:arbeit-2026-12-neu"]["note"],
        "0,318\u{a0}€/kWh statt bisher 0,312\u{a0}€/kWh; zu Rechnung R-2026-000001 vom 04.01.2027"
    );
    assert_eq!(labels["mako:grund-2026-12-fix"]["tag"], "Korrektur");
    assert_eq!(
        read["bill"]["request"]["preceding"][0]["charges"],
        json!(["mako:arbeit-2026-12", "mako:grund-2026-12"])
    );
    let reversed: Vec<_> = read["bill"]["request"]["charges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["reversal"] == true)
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(reversed, [json!("mako:arbeit-2026-12-storno")]);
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

async fn put_evidence(app: &axum::Router, step: &Value) {
    let id = step["charge"]["client_reference"]
        .as_str()
        .unwrap()
        .replace('/', "%2F");
    let (status, answer, _) = call(
        app,
        "PUT",
        &format!("/v1/charges/{id}/evidence"),
        Some(TOKEN_P),
        Some(&step["evidence"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

async fn inbox(app: &axum::Router) -> Vec<Value> {
    ok(app, "GET", &format!("/v1/accounts/{ACCOUNT}/charges"), None).await["charges"]
        .as_array()
        .unwrap()
        .clone()
}

fn number(bill: &Value) -> String {
    let n = &bill["status"]["number"];
    format!(
        "{}-{:06}",
        n["series"].as_str().unwrap(),
        n["sequence"].as_u64().unwrap()
    )
}

/// mako's sequence by REST: every correction and its evidence sent twice, then one bill.
async fn readings_revised_again_and_again_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    deliver_sections(&app, &sections()).await;
    let f = revisions();
    assert_eq!(
        deliver(&app, TOKEN_P, &[f["original"]["charge"].clone()])
            .await
            .0,
        StatusCode::OK
    );
    put_evidence(&app, &f["original"]).await;
    let december_bill = seal(&app, &december(), "R-2026").await;

    let corrections = f["corrections"].as_array().unwrap();
    for step in corrections {
        let (status, first) = deliver(&app, TOKEN_P, &[step["charge"].clone()]).await;
        assert_eq!(
            (status, &first["received"]),
            (StatusCode::OK, &json!(1)),
            "{first}"
        );
        let (status, again) = deliver(&app, TOKEN_P, &[step["charge"].clone()]).await;
        assert_eq!(
            (status, &again["replayed"]),
            (StatusCode::OK, &json!(1)),
            "{again}"
        );
        put_evidence(&app, step).await;
        put_evidence(&app, step).await;
    }
    // The original is billed; its corrections wait in the order of the line's history.
    let waiting: Vec<Value> = inbox(&app)
        .await
        .iter()
        .map(|c| c["position"].clone())
        .collect();
    assert_eq!(waiting, [json!(1), json!(2), json!(3)]);

    let bill = seal(&app, &january(), "R-2027").await;
    let read = ok(&app, "GET", &format!("/v1/bills/{}", number(&bill)), None).await;
    let sealed: Bill = serde_json::from_value(read["bill"].clone()).unwrap();
    for step in corrections {
        let id = &format!(
            "mako:{}",
            step["charge"]["client_reference"].as_str().unwrap()
        );
        let charge = sealed
            .request
            .charges
            .iter()
            .find(|c| c.id.as_str() == id)
            .unwrap();
        assert_eq!(
            charge.position,
            Some(u32::try_from(step["position"].as_u64().unwrap()).unwrap())
        );
        assert_eq!(charge.reversal, step["storno"] == true, "{id}");
        let tag = if step["storno"] == true {
            "Storno"
        } else {
            "Korrektur"
        };
        assert_eq!(read["labels"][id.as_str()]["tag"], tag, "{id}");
        // Each correction follows the position before it, from whichever bill carried it.
        let encoded = id.replace('/', "%2F");
        let evidence: Evidence = serde_json::from_value(
            ok(
                &app,
                "GET",
                &format!("/v1/bills/{}/evidence/{encoded}", number(&bill)),
                None,
            )
            .await,
        )
        .unwrap();
        let e = explain_line(&sealed, &ChargeId::new(id).unwrap(), &evidence).unwrap();
        assert_eq!(
            e.quantity.to_string(),
            step["charge"]["quantity"]["value"].as_str().unwrap()
        );
    }
    // The line and its corrections net to zero.
    assert_eq!(december_bill["computed"]["net_total"], "3.12");
    assert_eq!(read["bill"]["computed"]["net_total"], "-3.12");
}

/// mako's reference for a charge: the SHA-256 of its own key, so the inbox's order by
/// reference says nothing about the order the corrections came in.
fn hashed(reference: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    Sha256::digest(reference.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// The same sequence as signed events under mako's hashed references, each event sent twice.
async fn readings_revised_by_event_on(url: &str) {
    let (app, _, _) = service_with(url, &[("KONTO_SENDERS", &senders().to_string())]).await;
    let f = revisions();
    let mut steps = vec![f["original"].clone()];
    steps.extend(f["corrections"].as_array().unwrap().iter().cloned());
    for (n, step) in steps.iter().enumerate() {
        let mut charge = step["charge"].clone();
        charge["account"] = json!(ACCOUNT);
        charge["client_reference"] = json!(hashed(charge["client_reference"].as_str().unwrap()));
        if let Some(original) = charge["corrects"].as_str() {
            charge["corrects"] = json!(hashed(original));
        }
        let event = cloud(
            &format!("ablesung-{n}"),
            MAKO_SOURCE,
            "rated-charge",
            &charge,
        );
        let mut outcomes = Vec::new();
        for _ in 0..2 {
            let (status, answer) = send(&app, MAKO_KEY, std::slice::from_ref(&event)).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            outcomes.push(answer["events"][0]["outcome"].clone());
        }
        assert_eq!(outcomes, [json!("applied"), json!("replayed")], "event {n}");
    }
    let held = inbox(&app).await;
    let history: Vec<Value> = held.iter().map(|c| c["position"].clone()).collect();
    assert_eq!(
        history,
        [Value::Null, json!(1), json!(2), json!(3)],
        "the line, then its corrections in order, whatever their references"
    );
    for step in &steps[1..] {
        let id = format!(
            "mako:{}",
            hashed(step["charge"]["client_reference"].as_str().unwrap())
        );
        let charge = held.iter().find(|c| c["id"] == id.as_str()).unwrap();
        assert_eq!(charge["position"], step["position"], "{id}");
        assert_eq!(
            charge.get("reversal").cloned().unwrap_or(json!(false)),
            step["storno"],
            "{id}"
        );
    }
}

/// The line at 312,4 kWh plus 2 kWh, then a new price: Storno of the line as it stands and
/// its new rating; never the new price beside the old.
async fn a_new_price_after_a_difference_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    deliver_sections(&app, &sections()).await;
    let plus = correcting(
        line("arbeit-2026-12-plus", "2", Some("0.312"), "0.624"),
        "arbeit-2026-12",
    );
    assert_eq!(
        deliver(&app, TOKEN_P, &[arbeit(), plus]).await.0,
        StatusCode::OK
    );

    let neu = correcting(
        line("arbeit-2026-12-neu", "314.4", Some("0.318"), "99.9792"),
        "arbeit-2026-12",
    );
    let net_only = correcting(
        line("arbeit-2026-12-preis", "", None, "1.89"),
        "arbeit-2026-12",
    );
    for alone in [neu.clone(), net_only] {
        let (status, problem) = deliver(&app, TOKEN_P, &[alone]).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNPROCESSABLE_ENTITY, "correction_unbalanced"),
            "{problem}"
        );
    }
    let storno = correcting(
        line("arbeit-2026-12-storno", "-314.4", Some("0.312"), "-98.0928"),
        "arbeit-2026-12",
    );
    let (status, answer) = deliver(&app, TOKEN_P, &[storno, neu]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let bill = seal(&app, &december(), "R-2026").await;
    let read = ok(&app, "GET", &format!("/v1/bills/{}", number(&bill)), None).await;
    let labels = &read["labels"];
    assert_eq!(labels["mako:arbeit-2026-12-plus"]["tag"], "Korrektur");
    assert_eq!(labels["mako:arbeit-2026-12-storno"]["tag"], "Storno");
    assert_eq!(labels["mako:arbeit-2026-12-neu"]["tag"], "Neu berechnet");
    assert_eq!(
        labels["mako:arbeit-2026-12-neu"]["note"],
        "0,318\u{a0}€/kWh statt bisher 0,312\u{a0}€/kWh"
    );
    // 314,4 kWh at the new price, nothing at the old one.
    assert_eq!(read["bill"]["computed"]["net_total"], "99.98");
}

/// What a line never does: cancelled twice, past zero, corrected through a correction, or
/// beyond its history's bound.
async fn a_line_never_crosses_zero_on(url: &str) {
    let (app, _) = service(url).await;
    assert_eq!(deliver(&app, TOKEN_P, &[arbeit()]).await.0, StatusCode::OK);
    let minus = |id: &str, quantity: &str, net: &str| {
        correcting(line(id, quantity, Some("0.312"), net), "arbeit-2026-12")
    };
    let refused = async |charges: &[Value], expected: &str| {
        let (status, problem) = deliver(&app, TOKEN_P, charges).await;
        assert_eq!(kind(&problem), expected, "{status} {problem}");
    };
    refused(
        &[
            minus("a", "-312.4", "-97.4688"),
            minus("b", "-312.4", "-97.4688"),
        ],
        "correction_unbalanced",
    )
    .await;
    refused(&[minus("c", "-400", "-124.8")], "correction_unbalanced").await;
    assert_eq!(
        inbox(&app).await.len(),
        1,
        "nothing of a refused delivery is stored"
    );

    for (id, q, net) in [
        ("d", "-312.4", "-97.4688"),
        ("e", "5", "1.56"),
        ("f", "-5", "-1.56"),
    ] {
        assert_eq!(
            deliver(&app, TOKEN_P, &[minus(id, q, net)]).await.0,
            StatusCode::OK
        );
    }
    let stornos: Vec<Value> = inbox(&app)
        .await
        .iter()
        .filter(|c| c["reversal"] == true)
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(
        stornos,
        [json!("mako:d"), json!("mako:f")],
        "brought to zero twice, billed between"
    );

    let mut of_correction = minus("g", "1", "0.312");
    of_correction["corrects"] = json!("e");
    refused(&[of_correction], "correction_unknown").await;

    // A line takes at most 100 corrections.
    let grund = line("grund-2026-12", "", None, "12.50");
    let fix = |n: usize| {
        let net = if n.is_multiple_of(2) { "1.00" } else { "-1.00" };
        correcting(
            line(&format!("grund-fix-{n}"), "", None, net),
            "grund-2026-12",
        )
    };
    let mut hundred = vec![grund];
    hundred.extend((0..100).map(fix));
    assert_eq!(deliver(&app, TOKEN_P, &hundred).await.0, StatusCode::OK);
    let (status, problem) = deliver(&app, TOKEN_P, &[fix(100)]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
        "{problem}"
    );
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

/// An engine's timeout falls between its delivery and konto's answer, and it sends the same
/// line again, before or after konto stored the first: every answer is 200, the line is
/// stored once.
async fn a_retry_after_a_timeout_is_stored_once_on(url: &str) {
    let (app, _) = service(url).await;
    let sends = (0..8).map(|_| {
        let app = app.clone();
        tokio::spawn(async move { deliver(&app, TOKEN_P, &[arbeit()]).await })
    });
    let (mut received, mut replayed) = (0, 0);
    for send in sends.collect::<Vec<_>>() {
        let (status, answer) = send.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{answer}");
        received += answer["received"].as_u64().unwrap();
        replayed += answer["replayed"].as_u64().unwrap();
    }
    assert_eq!((received, replayed), (1, 7));
    // The answer lost after konto stored it: the retry is a replay.
    let (status, again) = deliver(&app, TOKEN_P, &[arbeit()]).await;
    assert_eq!((status, &again["replayed"]), (StatusCode::OK, &json!(1)));
    assert_eq!(inbox(&app).await.len(), 1);
    // Two bodies under one new reference at once: one is stored, the other is a duplicate.
    let sends = ["100", "200"].map(|quantity| {
        let app = app.clone();
        let net = if quantity == "100" { "31.2" } else { "62.4" };
        let charge = line("arbeit-2027-01", quantity, Some("0.312"), net);
        tokio::spawn(async move { deliver(&app, TOKEN_P, &[charge]).await })
    });
    let mut statuses = Vec::new();
    for send in sends {
        let (status, answer) = send.await.unwrap();
        if status != StatusCode::OK {
            assert_eq!(kind(&answer), "duplicate_id", "{answer}");
        }
        statuses.push(status);
    }
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::UNPROCESSABLE_ENTITY]);
}

/// The same correcting delivery sent again and again at once, as an engine's retries after
/// timeouts: every answer is 200 and each correction keeps the one position its first
/// arrival took. Another body under a stored correction's reference is still refused.
async fn a_correction_retried_at_once_is_stored_once_on(url: &str) {
    let (app, _) = service(url).await;
    for round in 0..25 {
        let original = format!("arbeit-{round}");
        let old = line(&original, "312.4", Some("0.312"), "97.4688");
        assert_eq!(deliver(&app, TOKEN_P, &[old]).await.0, StatusCode::OK);
        let revision = [
            correcting(
                line(
                    &format!("{original}-storno"),
                    "-312.4",
                    Some("0.312"),
                    "-97.4688",
                ),
                &original,
            ),
            correcting(
                line(
                    &format!("{original}-neu"),
                    "312.4",
                    Some("0.318"),
                    "99.3432",
                ),
                &original,
            ),
        ];
        let sends = (0..8).map(|_| {
            let (app, revision) = (app.clone(), revision.clone());
            tokio::spawn(async move { deliver(&app, TOKEN_P, &revision).await })
        });
        let (mut received, mut replayed) = (0, 0);
        for send in sends.collect::<Vec<_>>() {
            let (status, answer) = send.await.unwrap();
            assert_eq!(status, StatusCode::OK, "round {round}: {answer}");
            received += answer["received"].as_u64().unwrap();
            replayed += answer["replayed"].as_u64().unwrap();
        }
        assert_eq!((received, replayed), (2, 14), "round {round}");
    }
    let changed = correcting(
        line("arbeit-0-neu", "312.4", Some("0.319"), "99.6556"),
        "arbeit-0",
    );
    let (status, problem) = deliver(&app, TOKEN_P, &[changed]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "duplicate_id")
    );
}

/// mako signs a batch of corrections and sends it twice at once, byte for byte: both
/// answers are 200, and each correction is stored once at its position.
async fn a_signed_revision_sent_twice_at_once_on(url: &str) {
    let (app, _, _) = service_with(url, &[("KONTO_SENDERS", &senders().to_string())]).await;
    for round in 0..100 {
        let original = format!("arbeit-{round}");
        let mut old = line(&original, "312.4", Some("0.312"), "97.4688");
        old["account"] = json!(ACCOUNT);
        let (status, answer) = send(
            &app,
            MAKO_KEY,
            &[cloud(
                &format!("{original}-e"),
                MAKO_SOURCE,
                "rated-charge",
                &old,
            )],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let batch: Vec<Value> = [
            ("storno", "-312.4", "0.312", "-97.4688"),
            ("neu", "312.4", "0.318", "99.3432"),
        ]
        .iter()
        .map(|(step, quantity, price, net)| {
            let reference = format!("{original}-{step}");
            let mut charge = correcting(line(&reference, quantity, Some(price), net), &original);
            charge["account"] = json!(ACCOUNT);
            cloud(
                &format!("{reference}-e"),
                MAKO_SOURCE,
                "rated-charge",
                &charge,
            )
        })
        .collect();
        let sends = (0..2).map(|_| {
            let (app, batch) = (app.clone(), batch.clone());
            tokio::spawn(async move { send(&app, MAKO_KEY, &batch).await })
        });
        for send in sends.collect::<Vec<_>>() {
            let (status, answer) = send.await.unwrap();
            assert_eq!(status, StatusCode::OK, "round {round}: {answer}");
        }
    }
    let held = inbox(&app).await;
    assert_eq!(held.len(), 300, "each line and its two corrections, once");
    for c in held.iter().filter(|c| c["corrects"].is_string()) {
        let storno = c["id"].as_str().unwrap().ends_with("-storno");
        assert_eq!(c["position"], json!(if storno { 1 } else { 2 }), "{c}");
    }
}

/// Eight readings of one line at the same moment: a refused one is a conflict that passes when
/// the same request is sent again, and all of them are stored in the end.
async fn a_conflict_passes_when_sent_again_on(url: &str) {
    let (app, _) = service(url).await;
    assert_eq!(deliver(&app, TOKEN_P, &[arbeit()]).await.0, StatusCode::OK);
    let mut sends = tokio::task::JoinSet::new();
    for n in 0..8 {
        let app = app.clone();
        let more = line(
            &format!("arbeit-2026-12-mehr-{n}"),
            "1",
            Some("0.312"),
            "0.312",
        );
        let charge = correcting(more, "arbeit-2026-12");
        sends.spawn(async move {
            for _ in 0..50 {
                let (status, problem) = deliver(&app, TOKEN_P, std::slice::from_ref(&charge)).await;
                if status == StatusCode::OK {
                    return;
                }
                assert_eq!(
                    (status, kind(&problem)),
                    (StatusCode::CONFLICT, "correction_conflict"),
                    "{problem}"
                );
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            panic!("the conflict of {n} never passed");
        });
    }
    sends.join_all().await;
    let held = inbox(&app).await;
    let mut places: Vec<u64> = held.iter().filter_map(|c| c["position"].as_u64()).collect();
    places.sort_unstable();
    assert_eq!(places, [1, 2, 3, 4, 5, 6, 7, 8]);
}

async fn two_stornos_racing_leave_one_on(url: &str) {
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
            // Lost the race outright, or came after the winner had brought the line to zero.
            StatusCode::CONFLICT => assert_eq!(kind(&problem), "correction_conflict", "{problem}"),
            _ => assert_eq!(kind(&problem), "correction_unbalanced", "{problem}"),
        }
    }
    assert_eq!(taken, 1, "exactly one Storno is stored");
    // Sent again, a loser finds the line at zero.
    let (status, problem) = deliver(&app, TOKEN_P, &[racing(7), racing(6)]).await;
    assert!(status.is_client_error(), "{problem}");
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
async fn two_stornos_racing_leave_one() {
    let dir = tempfile::tempdir().unwrap();
    two_stornos_racing_leave_one_on(&sqlite(&dir)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retry_after_a_timeout_is_stored_once() {
    let dir = tempfile::tempdir().unwrap();
    a_retry_after_a_timeout_is_stored_once_on(&sqlite(&dir)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_correction_retried_at_once_is_stored_once() {
    let dir = tempfile::tempdir().unwrap();
    a_correction_retried_at_once_is_stored_once_on(&sqlite(&dir)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_revision_sent_twice_at_once() {
    let dir = tempfile::tempdir().unwrap();
    a_signed_revision_sent_twice_at_once_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn readings_revised_again_and_again() {
    let dir = tempfile::tempdir().unwrap();
    readings_revised_again_and_again_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn readings_revised_by_event() {
    let dir = tempfile::tempdir().unwrap();
    readings_revised_by_event_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_new_price_after_a_difference() {
    let dir = tempfile::tempdir().unwrap();
    a_new_price_after_a_difference_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_line_never_crosses_zero() {
    let dir = tempfile::tempdir().unwrap();
    a_line_never_crosses_zero_on(&sqlite(&dir)).await;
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
    two_stornos_racing_leave_one_on(&url).await;
    empty().await;
    a_conflict_passes_when_sent_again_on(&url).await;
    empty().await;
    a_retry_after_a_timeout_is_stored_once_on(&url).await;
    empty().await;
    a_correction_retried_at_once_is_stored_once_on(&url).await;
    empty().await;
    a_signed_revision_sent_twice_at_once_on(&url).await;
    empty().await;
    readings_revised_again_and_again_on(&url).await;
    empty().await;
    readings_revised_by_event_on(&url).await;
    empty().await;
    a_new_price_after_a_difference_on(&url).await;
    empty().await;
    a_line_never_crosses_zero_on(&url).await;
}
