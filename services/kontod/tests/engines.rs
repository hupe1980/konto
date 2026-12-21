//! konto as the umbrella's account system: charges not subject to VAT on their own document,
//! corrections naming the bill they correct, the signed event inbox, the suspension with its
//! sites, `Idempotency-Key`, and the policy's tenant rule.

mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// Why, the webhook headers, and the body of a request the inbox must refuse.
type Attempt<'a> = (&'a str, Vec<(&'a str, String)>, Vec<u8>);

const UMBRELLA_NOT_SUBJECT: &str =
    include_str!("profiles/fixtures/rated-charge@1.not-subject.example.json");
const UMBRELLA_PRODUCT: &str = include_str!("profiles/fixtures/product-lifecycle@1.example.json");

fn kind(problem: &Value) -> String {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned()
}

/// The umbrella's not-subject example, a dunning fee, for the household's January.
fn fee() -> Value {
    let mut fee: Value = serde_json::from_str(UMBRELLA_NOT_SUBJECT).unwrap();
    fee["source_reference"] = json!("mako:vertrag/V-77");
    fee["section"] = json!("gebuehren");
    fee["service_period"] =
        json!({ "from": "2027-01-10", "to": "2027-01-10", "zone": "Europe/Berlin" });
    fee
}

fn fee_section() -> Value {
    json!({
        "profile": "bill-section@1", "key": "gebuehren", "producer": "mako",
        "contract": "mako:vertrag/V-77", "ordinal": 9, "title": "Gebühren",
        "legal_basis": ["§ 288 BGB"], "blocks": []
    })
}

/// Review and confirm the next document of the period; answers the review and the bill.
async fn seal(
    app: &axum::Router,
    period: &Value,
    series: &str,
    scope: Option<&str>,
) -> (Value, Value) {
    let mut body = with(period, &json!({ "series": series }));
    if let Some(scope) = scope {
        body["scope"] = json!(scope);
    }
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&body),
    )
    .await;
    let confirm = with(
        &body,
        &json!({ "number": review["number"], "review": review["review"] }),
    );
    let bill = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&confirm),
    )
    .await;
    (review, bill)
}

async fn a_fee_not_subject_to_vat_gets_its_own_document_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    let mut charges = rated();
    charges.as_array_mut().unwrap().push(fee());
    deliver_rated(&app, ACCOUNT, &charges).await;
    let mut sections = sections();
    sections.as_array_mut().unwrap().push(fee_section());
    deliver_sections(&app, &json!(sections)).await;

    let (review, bill) = seal(&app, &january(), "R-2027", None).await;
    assert_eq!(
        review["waiting"],
        json!({ "scope": "out_of_scope", "count": 1 }),
        "the review says the fee waits for its own document"
    );
    assert_eq!(
        bill["computed"]["gross_total"], "187.71",
        "no fee on the bill"
    );

    let (review, statement) = seal(&app, &january(), "R-2027", None).await;
    assert_eq!(review["number"]["sequence"], 2);
    assert_eq!(review["waiting"], Value::Null);
    let groups = statement["computed"]["vat_groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["category"], "O");
    assert_eq!(statement["computed"]["payable"], "2.50");

    for syntax in ["cii", "ubl"] {
        let (status, _, _) = call(
            &app,
            "GET",
            &format!("/v1/bills/R-2027-000002/xrechnung?syntax={syntax}"),
            Some(TOKEN_A),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{syntax} passes its profile");
    }
    let document = ok(&app, "GET", "/v1/bills/R-2027-000002/document", None).await;
    assert_eq!(document["vat_groups"][0]["category"], "O");
    let overview = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await;
    assert_eq!(
        overview["last_bill"]["title_de"],
        "Aufstellung nicht steuerbarer Beträge"
    );
    assert!(
        overview["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text_de"] == "Aufstellung R-2027-000002")
    );

    let mixed = with(
        &request(),
        &json!({ "charges": [request()["charges"][0], {
            "id": "m", "account": ACCOUNT, "creditor": A, "contract": "mako:vertrag/V-77",
            "currency": "EUR", "section": "strom", "period": { "start": "2027-01-01", "end": "2027-02-01" },
            "product": "MAHNGEBUEHR", "description": "Mahngebühr", "amount": { "kind": "fixed", "amount": "2.50" },
            "vat": { "category": "out_of_scope", "exemption": { "text": "Nicht steuerbar" } },
            "source": "mako", "evidence": "1111111111111111111111111111111111111111111111111111111111111111"
        }], "payments": [], "sections": [request()["sections"][0]] }),
    );
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/bills/preview",
        Some(TOKEN_P),
        Some(&mixed),
    )
    .await;
    assert_eq!(
        (status, kind(&problem), problem["subject"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "out_of_scope_mixed".to_owned(),
            json!("m")
        )
    );
}

async fn a_correction_names_the_bill_it_corrects_on(url: &str) {
    let (app, _) = service(url).await;
    seal_december(&app).await;
    seal_january(&app).await;
    let read = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(
        read["bill"]["request"]["preceding"],
        json!([{
            "number": { "series": "R-2026", "sequence": 1 }, "issue_date": "2027-01-04",
            "charges": ["mako:strom-2026-12-arbeit"],
        }])
    );
    let label = json!({ "tag": "Korrektur", "note": "zu Rechnung R-2026-000001 vom 04.01.2027" });
    assert_eq!(read["labels"]["mako:strom-2026-12-korrektur"], label);
    assert_eq!(read["einvoice"]["profile"], "XRechnung 3.0");
    let (status, html) = raw(&app, "/v1/bills/R-2027-000001/html").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Korrigiert Rechnung R-2026-000001 vom 04.01.2027."));
    let (_, ubl) = raw(&app, "/v1/bills/R-2027-000001/xrechnung?syntax=ubl").await;
    assert!(
        ubl.contains("R-2026-000001") && ubl.contains("2027-01-04"),
        "BG-3 in UBL"
    );
    let (_, cii) = raw(&app, "/v1/bills/R-2027-000001/xrechnung?syntax=cii").await;
    assert!(
        cii.contains("InvoiceReferencedDocument") && cii.contains("R-2026-000001"),
        "BG-3 in CII"
    );
    for xml in [&ubl, &cii] {
        assert!(
            xml.contains("Strom: Korrektur zu Rechnung R-2026-000001 vom 04.01.2027"),
            "BT-127 names the corrected bill"
        );
    }

    // What a correction may not do.
    let base = january_charges()
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c.get("corrects").is_some())
        .unwrap()
        .clone();
    let cases = [
        (
            "unknown",
            json!("never-delivered"),
            None,
            "correction_unknown",
        ),
        (
            "other-vat",
            json!("strom-2026-12-arbeit"),
            Some("0.07"),
            "correction_vat_changed",
        ),
    ];
    for (id, corrects, rate, expected) in cases {
        let mut c = base.clone();
        c["client_reference"] = json!(format!("fix-{id}"));
        c["corrects"] = corrects;
        if let Some(rate) = rate {
            c["tax_rate"] = json!(rate);
        }
        let (status, problem, _) = call(
            &app,
            "POST",
            "/v1/charges",
            Some(TOKEN_P),
            Some(&json!({ "account": ACCOUNT, "charges": [c] })),
        )
        .await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNPROCESSABLE_ENTITY, expected.to_owned()),
            "{id}"
        );
    }
    // Another account's charge is unknown to this account.
    let mut c = base.clone();
    c["client_reference"] = json!("fix-foreign");
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/charges",
        Some(TOKEN_P),
        Some(&json!({ "account": "VK-9", "charges": [c] })),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "correction_unknown".to_owned()
        )
    );
}

async fn raw(app: &axum::Router, path: &str) -> (StatusCode, String) {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let req = axum::http::Request::builder()
        .uri(path)
        .header(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {TOKEN_A}"),
        )
        .body(axum::body::Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The household's power terms, with a minimum the January bill's arrears reach.
fn terms() -> Value {
    let mut terms = contracts()[0]["terms"].clone();
    terms["minimum"] = json!({ "at_least": { "currency": "EUR", "value": "1", "scale": 0 } });
    terms
}

/// Bind a site of `contract` to the household's account as the adapter; answers its id.
async fn bind(app: &axum::Router, component: &str, contract: &str, malo: &str) -> String {
    let body = json!({
        "account": ACCOUNT, "engine": "mako", "contract": contract, "component": component,
        "product": "p-77", "extensions": { "energy": { "marktlokation": malo } }
    });
    as_(app, TOKEN_ADAPTER, "POST", "/v1/sites", Some(&body)).await["site"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn product(id: &str, state: &str, malo: &str) -> Value {
    let mut p: Value = serde_json::from_str(UMBRELLA_PRODUCT).unwrap();
    p["product"] = json!({ "id": id, "number": "V-77", "account": ACCOUNT });
    p["state"] = json!(state);
    p["previous_state"] = json!("pendingActive");
    p["extensions"] = json!({ "energy": { "marktlokation": malo } });
    p
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario: every profile, replay and conflict, then every way to be refused"
)]
async fn every_profile_arrives_once_through_the_signed_inbox_on(url: &str) {
    let (app, store) = service(url).await;
    let charge = &rated()[0];
    let section = &sections()[0];
    let order =
        serde_json::from_str::<Value>(include_str!("profiles/fixtures/order@1.example.json"))
            .unwrap();
    let mut charge = charge.clone();
    charge["account"] = json!(ACCOUNT);
    let batch = [
        cloud("e-1", MAKO_SOURCE, "rated-charge", &charge),
        cloud("e-2", MAKO_SOURCE, "bill-section", section),
        cloud("e-3", MAKO_SOURCE, "collection-terms", &terms()),
        cloud(
            "e-4",
            MAKO_SOURCE,
            "product-lifecycle",
            &product("p-1", "active", "51238696781"),
        ),
        cloud("e-5", MAKO_SOURCE, "order", &order),
    ];
    let (status, answer) = send(&app, MAKO_KEY, &batch).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let outcomes: Vec<&str> = answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(
        outcomes,
        ["applied", "applied", "applied", "applied", "ignored"]
    );
    let inbox = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/charges"),
        None,
    )
    .await;
    assert_eq!(inbox["charges"].as_array().unwrap().len(), 1);

    // Again: every event a replay, nothing twice.
    let (_, again) = send(&app, MAKO_KEY, &batch).await;
    assert!(
        again["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["outcome"] == "replayed")
    );
    // The same id with other content is a conflict.
    let mut changed = batch[2].clone();
    changed["data"]["title"] = json!("Strom (neu)");
    let (status, problem) = send(&app, MAKO_KEY, &[changed]).await;
    assert_eq!(
        (status, kind(&problem)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "event_conflict".to_owned()
        )
    );

    // What is not a signed event of a configured sender changes nothing.
    let events_before = sqlx::query("SELECT COUNT(*) FROM events")
        .fetch_one(store.pool())
        .await
        .map(|r| sqlx::Row::get::<i64, _>(&r, 0))
        .unwrap();
    let body =
        serde_json::to_vec(&[cloud("e-9", MAKO_SOURCE, "collection-terms", &terms())]).unwrap();
    let good = signature(MAKO_KEY, "m-9", NOW, &body);
    let mut inserted = body.clone();
    inserted.insert(1, b' ');
    let attempts: Vec<Attempt> = vec![
        (
            "no signature",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", NOW.to_string()),
            ],
            body.clone(),
        ),
        (
            "a byte inserted",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", NOW.to_string()),
                ("webhook-signature", good.clone()),
            ],
            inserted,
        ),
        (
            "signature cut short",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", NOW.to_string()),
                ("webhook-signature", good[..20].to_owned()),
            ],
            body.clone(),
        ),
        (
            "another key",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", NOW.to_string()),
                (
                    "webhook-signature",
                    signature(b"someone else's key of 32 bytes", "m-9", NOW, &body),
                ),
            ],
            body.clone(),
        ),
        (
            "six minutes old",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", (NOW - 360).to_string()),
                (
                    "webhook-signature",
                    signature(MAKO_KEY, "m-9", NOW - 360, &body),
                ),
            ],
            body.clone(),
        ),
        (
            "16 MiB unsigned",
            vec![
                ("webhook-id", "m-9".into()),
                ("webhook-timestamp", NOW.to_string()),
            ],
            vec![b'['; 16 * 1024 * 1024 - 1],
        ),
    ];
    for (why, headers, body) in attempts {
        let (status, problem) =
            post_events(&app, "application/cloudevents-batch+json", &headers, body).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNAUTHORIZED, "event_signature".to_owned()),
            "{why}"
        );
    }
    let events_after = sqlx::query("SELECT COUNT(*) FROM events")
        .fetch_one(store.pool())
        .await
        .map(|r| sqlx::Row::get::<i64, _>(&r, 0))
        .unwrap();
    assert_eq!(events_before, events_after, "nothing stored");

    // A source outside the sender's tenant, an id with a newline, too many events.
    let foreign = cloud(
        "e-10",
        "https://estate.example/tenants/andere-gmbh/mako",
        "collection-terms",
        &terms(),
    );
    let (status, problem) = send(&app, MAKO_KEY, &[foreign]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "event_invalid".to_owned())
    );
    let newline = cloud("e-\n11", MAKO_SOURCE, "collection-terms", &terms());
    let (status, problem) = send(&app, MAKO_KEY, &[newline]).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "event_invalid".to_owned())
    );
    let many: Vec<Value> = (0..1_001)
        .map(|i| cloud(&format!("x-{i}"), MAKO_SOURCE, "collection-terms", &terms()))
        .collect();
    let (status, problem) = send(&app, MAKO_KEY, &many).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large".to_owned())
    );
    // Terms naming another engine than the sender's.
    let (status, problem) = send(
        &app,
        TELCO_KEY,
        &[cloud("t-1", TELCO_SOURCE, "collection-terms", &terms())],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "event_invalid".to_owned())
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario from the engine's terms to its last outcome"
)]
async fn a_suspension_names_its_sites_and_follows_the_engine_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    seal_january(&app).await;
    // mako's contract V-77 is one product with two supply points; a field konto does not know
    // rides along and must leave no trace.
    let mut contract = product("p-77", "active", "unused");
    contract["contract"] = json!("mako:vertrag/V-77");
    contract["added_in_a_minor_version"] = json!("smuggled");
    let (status, answer) = send(
        &app,
        MAKO_KEY,
        &[
            cloud("t-1", MAKO_SOURCE, "collection-terms", &terms()),
            cloud("p-1", MAKO_SOURCE, "product-lifecycle", &contract),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let site_a = bind(&app, "V-77/1", "mako:vertrag/V-77", "51238696781").await;
    let site_b = bind(
        &app,
        "V-77/2",
        "mako:vertrag/V-77",
        "<script>51238696799</script>",
    )
    .await;
    let other = bind(&app, "V-99/1", "mako:vertrag/V-99", "51238696806").await;
    let revoked = bind(&app, "V-77/3", "mako:vertrag/V-77", "51238696814").await;
    as_(
        &app,
        TOKEN_ADAPTER,
        "DELETE",
        &format!("/v1/sites/{revoked}"),
        None,
    )
    .await;

    let facts = json!({ "on": "2027-04-01", "letters": { "reminder": "2027-02-20", "threat": "2027-03-01" } });
    let proposal = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/proposal"),
        Some(&with(&facts, &json!({ "contract": "mako:vertrag/V-77" }))),
    )
    .await;
    let mut offered: Vec<&str> = proposal["sites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["component"].as_str().unwrap())
        .collect();
    offered.sort_unstable();
    assert_eq!(
        offered,
        ["V-77/1", "V-77/2"],
        "the active sites bound for this contract only"
    );

    let decide = |decision: &str, reason: Option<&str>, sites: Value| {
        with(
            &facts,
            &json!({ "proposal": proposal["proposal"], "decision": decision, "reason": reason, "sites": sites }),
        )
    };
    for (body, expected) in [
        (decide("approve", None, json!([site_a])), "reason_missing"),
        (
            decide("approve", Some("Kein Härtefall."), json!([])),
            "sites_required",
        ),
        (
            decide("approve", Some("Kein Härtefall."), json!([other])),
            "site_not_eligible",
        ),
        (
            decide("approve", Some("Kein Härtefall."), json!([revoked])),
            "site_not_eligible",
        ),
        (
            decide("approve", Some("Kein Härtefall."), json!(["unbound"])),
            "site_not_eligible",
        ),
    ] {
        let (status, problem, _) = call(
            &app,
            "POST",
            &format!("/v1/accounts/{ACCOUNT}/suspensions/decision"),
            Some(TOKEN_A),
            Some(&body),
        )
        .await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::UNPROCESSABLE_ENTITY, expected.to_owned())
        );
    }
    let decided = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/decision"),
        Some(&decide(
            "approve",
            Some("Kein Härtefall bekannt, Ratenplan abgelehnt."),
            json!([site_a, site_b]),
        )),
    )
    .await;
    let reference = decided["order"]["client_reference"]
        .as_str()
        .unwrap()
        .to_owned();

    // The engine pulls its order: one item per site, the site's extension echoed, no reason.
    let pulled = as_(&app, TOKEN_P, "GET", "/v1/orders", None).await;
    let orders = pulled["orders"].as_array().unwrap();
    assert_eq!(orders.len(), 1);
    let items = orders[0]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["product"]["id"], "p-77");
    assert_eq!(items[1]["site"]["component"], "V-77/2");
    assert_eq!(
        items[1]["extensions"]["energy"]["marktlokation"], "<script>51238696799</script>",
        "the site's detail comes back as the same JSON text, never interpreted"
    );
    assert_eq!(items[0]["suspension"]["reviewer"], "clerk:anna");
    assert!(
        !pulled.to_string().contains("smuggled"),
        "an unknown field of a profile leaves no trace"
    );
    // mako checks the binding before it acts on the order.
    let site = as_(&app, TOKEN_P, "GET", "/v1/sites?component=V-77/2", None).await;
    assert_eq!(site["site"]["account"], ACCOUNT);
    assert!(
        !pulled.to_string().contains("Härtefall"),
        "the reason stays in konto"
    );
    let telco = as_(&app, TOKEN_TELCO, "GET", "/v1/orders", None).await;
    assert_eq!(telco["orders"], json!([]), "telco sees no mako order");
    let (status, problem, _) = call(&app, "GET", "/v1/orders", Some(TOKEN_C), None).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "role_forbidden".to_owned())
    );

    // The outcome, from mako: in progress, then partial; telco cannot report it.
    let outcome = |state: &str, items: Value, reason: Option<Value>| {
        let mut o = json!({ "profile": "order@1", "client_reference": reference, "state": state, "items": items, "at": "2027-04-15T08:00:00Z" });
        if let Some(r) = reason {
            o["reason"] = r;
        }
        o
    };
    let telco_says = outcome(
        "completed",
        json!([{ "id": "1", "action": "suspend", "state": "completed" }]),
        None,
    );
    let (_, answer) = send(
        &app,
        TELCO_KEY,
        &[cloud("o-0", TELCO_SOURCE, "order", &telco_says)],
    )
    .await;
    assert_eq!(answer["events"][0]["outcome"], "ignored");
    let progress = outcome(
        "inProgress",
        json!([{ "id": "1", "action": "suspend", "state": "completed" }]),
        None,
    );
    let partial = outcome(
        "partial",
        json!([{ "id": "2", "action": "suspend", "state": "failed", "reason": { "code": "suspension.protected", "text": "Arztattest liegt vor" } }]),
        Some(json!({ "code": "suspension.protected" })),
    );
    send(
        &app,
        MAKO_KEY,
        &[cloud("o-1", MAKO_SOURCE, "order", &progress)],
    )
    .await;
    assert_eq!(
        as_(&app, TOKEN_P, "GET", "/v1/orders", None).await["orders"],
        json!([]),
        "off the list after the first outcome"
    );
    send(
        &app,
        MAKO_KEY,
        &[cloud("o-2", MAKO_SOURCE, "order", &partial)],
    )
    .await;

    let list = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/suspensions"),
        None,
    )
    .await;
    let order = &list["suspensions"][0]["order"];
    assert_eq!(
        (
            order["state"].clone(),
            order["state_de"].clone(),
            order["finished"].clone()
        ),
        (json!("partial"), json!("teilweise ausgeführt"), json!(true))
    );
    assert_eq!(order["items"][0]["state_de"], "ausgeführt");
    assert_eq!(order["items"][1]["reason_code"], "suspension.protected");
    assert!(
        !list.to_string().contains("Arztattest"),
        "only the code's German text is shown"
    );
    assert_eq!(list["suspensions"][0]["reviewer"], "clerk:anna");
    assert_eq!(list["suspensions"][0]["decided_on"], "2027-04-01");
    assert_eq!(
        order["last_event"],
        format!("{MAKO_SOURCE}#o-2"),
        "each state names the event that set it"
    );
    // A late event after the order finished changes nothing.
    let late = outcome(
        "completed",
        json!([{ "id": "2", "action": "suspend", "state": "completed" }]),
        None,
    );
    let (_, answer) = send(&app, MAKO_KEY, &[cloud("o-3", MAKO_SOURCE, "order", &late)]).await;
    assert_eq!(answer["events"][0]["outcome"], "ignored");
}

async fn a_retried_write_takes_effect_once_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    seal_january(&app).await;
    let payment = json!({ "id": "pay-7", "account": ACCOUNT, "creditor": A, "date": "2027-02-20", "description": "Überweisung", "amount": "27.71" });
    let send_payment = |key: &str, token: &str, body: &Value| {
        let app = app.clone();
        let (key, token, body) = (key.to_owned(), token.to_owned(), body.clone());
        async move {
            use http_body_util::BodyExt;
            use tower::ServiceExt;
            let req = axum::http::Request::builder()
                .method("POST")
                .uri("/v1/payments")
                .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                // From bytes: a client may send a key that is not ASCII, which kontod refuses.
                .header(
                    "idempotency-key",
                    axum::http::HeaderValue::from_bytes(key.as_bytes()).unwrap(),
                )
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            let response = app.oneshot(req).await.unwrap();
            let status = response.status();
            let replayed = response.headers().get("idempotent-replayed").is_some();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                replayed,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let first = send_payment("pay-7", TOKEN_A, &payment).await;
    assert_eq!((first.0, first.1), (StatusCode::OK, false));
    let again = send_payment("pay-7", TOKEN_A, &payment).await;
    assert_eq!(
        (again.0, again.1, again.2.clone()),
        (StatusCode::OK, true, first.2.clone())
    );
    let mismatch = send_payment("other", TOKEN_A, &payment).await;
    assert_eq!(
        (mismatch.0, kind(&mismatch.2)),
        (
            StatusCode::BAD_REQUEST,
            "idempotency_key_mismatch".to_owned()
        )
    );
    let mut changed = payment.clone();
    changed["amount"] = json!("30.00");
    let reused = send_payment("pay-7", TOKEN_A, &changed).await;
    assert_eq!(
        (reused.0, kind(&reused.2)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused".to_owned()
        )
    );
    let invalid = send_payment("schlüssel", TOKEN_A, &payment).await;
    assert_eq!(
        (invalid.0, kind(&invalid.2)),
        (
            StatusCode::BAD_REQUEST,
            "idempotency_key_invalid".to_owned()
        )
    );
    // Another credential with the same key runs its own request.
    let other = send_payment(
        "pay-7",
        TOKEN_B,
        &with(&payment, &json!({ "creditor": "andere-gmbh" })),
    )
    .await;
    assert!(!other.1, "not another caller's answer");

    // 100 concurrent sends of one payment under one key: one booking.
    let next = json!({ "id": "pay-8", "account": ACCOUNT, "creditor": A, "date": "2027-02-21", "description": "Überweisung", "amount": "1.00" });
    let all = futures_join(
        (0..100)
            .map(|_| send_payment("pay-8", TOKEN_A, &next))
            .collect(),
    )
    .await;
    assert!(
        all.iter()
            .all(|(s, _, _)| *s == StatusCode::OK || *s == StatusCode::CONFLICT)
    );
    let items = ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await;
    let booked = items["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["payment"] == "pay-8")
        .count();
    assert_eq!(booked, 1);
}

async fn futures_join<F, T>(futures: Vec<F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let handles: Vec<_> = futures.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

#[tokio::test]
async fn the_policys_tenant_rule_is_what_keeps_creditors_apart() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, _) = service(&url).await;
    money_path(&app).await;
    let overview = format!("/v1/accounts/{ACCOUNT}/overview?creditor={A}");
    let (status, _, _) = call(&app, "GET", &overview, Some(TOKEN_B), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the shipped policy refuses");

    // Without its tenant rule, the same request reads another creditor's account.
    let start = kontod::policy::POLICIES.find("@id(\"tenant\")").unwrap();
    let end = start + kontod::policy::POLICIES[start..].find(';').unwrap() + 1;
    let mutated = format!(
        "{}{}",
        &kontod::policy::POLICIES[..start],
        &kontod::policy::POLICIES[end..]
    );
    let leaky = service_with_policy(&url, kontod::policy::Policy::new(&mutated).unwrap()).await;
    let (status, leaked, _) = call(&leaky, "GET", &overview, Some(TOKEN_B), None).await;
    assert_eq!(status, StatusCode::OK, "the probe fails without the rule");
    assert_eq!(leaked["account"], ACCOUNT);
}

#[tokio::test]
async fn a_sender_rotating_its_key_is_accepted_with_either() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let whsec = |k: &[u8]| {
        format!(
            "whsec_{}",
            base64::engine::general_purpose::STANDARD.encode(k)
        )
    };
    let next: &[u8] = b"mako's next key, also 32 bytes";
    let senders = json!([{ "name": "mako", "creditor": A, "engine": "mako", "source": MAKO_SOURCE,
        "keys": [whsec(MAKO_KEY), whsec(next)] }]);
    let (app, _, _) = service_with(&sqlite(&dir), &[("KONTO_SENDERS", &senders.to_string())]).await;
    for (id, key) in [("r-1", MAKO_KEY), ("r-2", next)] {
        let (status, answer) = send(
            &app,
            key,
            &[cloud(id, MAKO_SOURCE, "collection-terms", &terms())],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{id}: {answer}");
    }
}

#[tokio::test]
async fn a_fee_not_subject_to_vat_gets_its_own_document() {
    let dir = tempfile::tempdir().unwrap();
    a_fee_not_subject_to_vat_gets_its_own_document_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_correction_names_the_bill_it_corrects() {
    let dir = tempfile::tempdir().unwrap();
    a_correction_names_the_bill_it_corrects_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn every_profile_arrives_once_through_the_signed_inbox() {
    let dir = tempfile::tempdir().unwrap();
    every_profile_arrives_once_through_the_signed_inbox_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_suspension_names_its_sites_and_follows_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    a_suspension_names_its_sites_and_follows_the_engine_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_retried_write_takes_effect_once() {
    let dir = tempfile::tempdir().unwrap();
    a_retried_write_takes_effect_once_on(&sqlite(&dir)).await;
}

/// The scenarios above on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database; each
/// starts from empty tables.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_engine_scenarios_on_postgres() {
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
    a_fee_not_subject_to_vat_gets_its_own_document_on(&url).await;
    empty().await;
    a_correction_names_the_bill_it_corrects_on(&url).await;
    empty().await;
    every_profile_arrives_once_through_the_signed_inbox_on(&url).await;
    empty().await;
    a_suspension_names_its_sites_and_follows_the_engine_on(&url).await;
    empty().await;
    a_retried_write_takes_effect_once_on(&url).await;
}
