//! Sites bound to accounts: the binding rules, the engine's lookup, a suspension of one of
//! two sites carried out, a payment lifting it, a revoked site lifted and URN sources.

mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const OTHER: &str = "VK-2000456";

fn kind(problem: &Value) -> String {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
        .to_owned()
}

fn site(account: &str, component: &str, malo: &str) -> Value {
    json!({
        "account": account, "engine": "mako", "contract": "mako:vertrag/V-77",
        "component": component, "product": "p-77",
        "extensions": { "energy": { "marktlokation": malo } }
    })
}

async fn bind(app: &axum::Router, body: &Value) -> (StatusCode, Value) {
    let (status, answer, _) = call(app, "POST", "/v1/sites", Some(TOKEN_ADAPTER), Some(body)).await;
    (status, answer)
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario: two accounts, two sites, a move, a revocation, every refusal"
)]
async fn a_site_belongs_to_one_account_at_a_time_on(url: &str) {
    let (app, _) = service(url).await;

    // Two sites of one contract on one account, a third site on another account.
    let (status, first) = bind(&app, &site(ACCOUNT, "V-77/1", "51238696781")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["replayed"], false);
    let one = first["site"]["id"].as_str().unwrap().to_owned();
    bind(&app, &site(ACCOUNT, "V-77/2", "51238696799")).await;
    bind(&app, &site(OTHER, "V-77/9", "51238696806")).await;

    // The same binding again is a replay, with the same id.
    let (status, again) = bind(&app, &site(ACCOUNT, "V-77/1", "51238696781")).await;
    assert_eq!(
        (status, again["replayed"].clone()),
        (StatusCode::OK, json!(true))
    );
    assert_eq!(again["site"]["id"], one.as_str());

    // A stale reassignment: the site is bound elsewhere until revoked.
    let (status, problem) = bind(&app, &site(OTHER, "V-77/1", "51238696781")).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "site_bound".to_owned())
    );
    let (status, problem) = bind(&app, &site(ACCOUNT, "V-77/1", "other-malo")).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::CONFLICT, "site_bound".to_owned()),
        "other content too"
    );

    // mako looks the site up before it acts; telco cannot.
    let found = as_(&app, TOKEN_P, "GET", "/v1/sites?component=V-77/1", None).await;
    assert_eq!(found["site"]["account"], ACCOUNT);
    assert_eq!(
        found["site"]["extensions"]["energy"]["marktlokation"],
        "51238696781"
    );
    let (status, problem, _) = call(
        &app,
        "GET",
        "/v1/sites?engine=mako&component=V-77/1",
        Some(TOKEN_TELCO),
        None,
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::FORBIDDEN, "role_forbidden".to_owned())
    );
    let listed = as_(
        &app,
        TOKEN_P,
        "GET",
        &format!("/v1/sites?account={ACCOUNT}"),
        None,
    )
    .await;
    assert_eq!(listed["sites"].as_array().unwrap().len(), 2);

    // Revoke, then the site moves; who and when stay on record.
    let revoked = as_(
        &app,
        TOKEN_ADAPTER,
        "DELETE",
        &format!("/v1/sites/{one}"),
        None,
    )
    .await;
    assert_eq!(revoked["site"]["active"], false);
    assert_eq!(revoked["site"]["revoked_by"], "adapter:crm");
    assert_eq!(revoked["site"]["bound_by"], "adapter:crm");
    let (status, moved) = bind(&app, &site(OTHER, "V-77/1", "51238696781")).await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_ne!(moved["site"]["id"], one.as_str(), "a new binding");
    let found = as_(&app, TOKEN_P, "GET", "/v1/sites?component=V-77/1", None).await;
    assert_eq!(found["site"]["account"], OTHER);
    let history = ok(&app, "GET", &format!("/v1/sites?account={ACCOUNT}"), None).await;
    assert!(
        history["sites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == one.as_str() && s["active"] == false),
        "the revoked binding stays readable to a clerk"
    );

    // Only the adapter and clerks bind.
    for token in [TOKEN_P, TOKEN_C, TOKEN_PORTAL] {
        let (status, problem, _) = call(
            &app,
            "POST",
            "/v1/sites",
            Some(token),
            Some(&site(ACCOUNT, "V-77/7", "x")),
        )
        .await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::FORBIDDEN, "role_forbidden".to_owned()),
            "{token}"
        );
        let (status, problem, _) = call(
            &app,
            "DELETE",
            &format!("/v1/sites/{one}"),
            Some(token),
            None,
        )
        .await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::FORBIDDEN, "role_forbidden".to_owned()),
            "{token}"
        );
    }
    let (status, _, _) = call(
        &app,
        "POST",
        &format!("/v1/sites?creditor={A}"),
        Some(TOKEN_B),
        Some(&site(ACCOUNT, "V-77/7", "x")),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another creditor's token reaches nothing"
    );

    // What a binding must not carry.
    let mut large = site(ACCOUNT, "V-77/5", "x");
    large["extensions"]["energy"]["notiz"] = json!("x".repeat(5 * 1024));
    let mut newline = site(ACCOUNT, "V-77/\n5", "x");
    newline["component"] = json!("V-77/\n5");
    let mut foreign = site(ACCOUNT, "V-77/5", "x");
    foreign["contract"] = json!("telco:vertrag/T-1");
    let mut unnamed = site(ACCOUNT, "V-77/5", "x");
    unnamed["extensions"] = json!({ "Energy": { "site": "x" } });
    for (body, status, expected) in [
        (large, StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
        (newline, StatusCode::UNPROCESSABLE_ENTITY, "invalid_id"),
        (foreign, StatusCode::UNPROCESSABLE_ENTITY, "invalid_id"),
        (unnamed, StatusCode::UNPROCESSABLE_ENTITY, "invalid_text"),
    ] {
        let (got, problem) = bind(&app, &body).await;
        assert_eq!((got, kind(&problem)), (status, expected.to_owned()));
    }

    // Erasing an account revokes its bindings.
    as_(
        &app,
        TOKEN_A,
        "PUT",
        &format!("/v1/accounts/{OTHER}/holder"),
        Some(&holder_body()),
    )
    .await;
    let (status, _, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{OTHER}/erasure"),
        Some(TOKEN_A),
        Some(&json!({ "basis": "request" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _, _) = call(
        &app,
        "GET",
        "/v1/sites?component=V-77/9",
        Some(TOKEN_P),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The household's power terms with a minimum the January bill reaches.
fn terms() -> Value {
    let mut terms = contracts()[0]["terms"].clone();
    terms["minimum"] = json!({ "at_least": { "currency": "EUR", "value": "1", "scale": 0 } });
    terms
}

/// The household billed for January, mako's terms and contract product, two bound sites, and
/// a suspension of both approved: answers the two binding ids and the order's reference.
async fn suspended(app: &axum::Router) -> (String, String, String) {
    holder(app).await;
    seal_january(app).await;
    decide_both_sites(app).await
}

/// mako's terms and contract product, two bound sites of `mako:vertrag/V-77`, and a
/// suspension of both approved on 01.04.2027.
async fn decide_both_sites(app: &axum::Router) -> (String, String, String) {
    let mut contract: Value = serde_json::from_str(include_str!(
        "profiles/fixtures/product-lifecycle@1.example.json"
    ))
    .unwrap();
    contract["product"] = json!({ "id": "p-77", "account": ACCOUNT });
    contract["state"] = json!("active");
    contract["previous_state"] = json!("pendingActive");
    contract["contract"] = json!("mako:vertrag/V-77");
    let (status, answer) = send(
        app,
        MAKO_KEY,
        &[
            cloud("t-1", MAKO_SOURCE, "collection-terms", &terms()),
            cloud("p-1", MAKO_SOURCE, "product-lifecycle", &contract),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let a = bind(app, &site(ACCOUNT, "V-77/1", "51238696781")).await.1["site"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let b = bind(app, &site(ACCOUNT, "V-77/2", "51238696799")).await.1["site"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let facts = json!({ "on": "2027-04-01", "letters": { "reminder": "2027-02-20", "threat": "2027-03-01" } });
    let proposal = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/proposal"),
        Some(&with(&facts, &json!({ "contract": "mako:vertrag/V-77" }))),
    )
    .await;
    let decided = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/decision"),
        Some(&with(&facts, &json!({ "proposal": proposal["proposal"], "decision": "approve", "reason": "Kein Härtefall bekannt.", "sites": [a, b] }))),
    )
    .await;
    let reference = decided["order"]["client_reference"]
        .as_str()
        .unwrap()
        .to_owned();
    (a, b, reference)
}

/// Book a payment and confirm its allocation.
async fn pay(app: &axum::Router, id: &str, amount: &str, on: &str) {
    let payment = json!({ "id": id, "account": ACCOUNT, "creditor": A, "date": on, "description": "Überweisung", "amount": amount });
    ok(app, "POST", "/v1/payments", Some(&payment)).await;
    let body = json!({ "payment": id, "on": on });
    let reviewed = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/review"),
        Some(&body),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/confirm"),
        Some(&with(&body, &json!({ "review": reviewed["review"] }))),
    )
    .await;
}

async fn orders_of(app: &axum::Router) -> Vec<Value> {
    let list = ok(
        app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/suspensions"),
        None,
    )
    .await;
    list["suspensions"][0]["orders"].as_array().unwrap().clone()
}

async fn one_of_two_sites_is_suspended_and_completed_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    seal_january(&app).await;
    let (status, _) = send(
        &app,
        MAKO_KEY,
        &[cloud("t-1", MAKO_SOURCE, "collection-terms", &terms())],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let a = bind(&app, &site(ACCOUNT, "V-77/1", "51238696781")).await.1["site"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    bind(&app, &site(ACCOUNT, "V-77/2", "51238696799")).await;
    let facts = json!({ "on": "2027-04-01", "letters": { "reminder": "2027-02-20", "threat": "2027-03-01" } });
    let proposal = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/suspensions/proposal"),
        Some(&with(&facts, &json!({ "contract": "mako:vertrag/V-77" }))),
    )
    .await;
    assert_eq!(
        proposal["sites"].as_array().unwrap().len(),
        2,
        "two active sites offered"
    );
    let decided = ok(&app, "POST", &format!("/v1/accounts/{ACCOUNT}/suspensions/decision"), Some(&with(&facts, &json!({ "proposal": proposal["proposal"], "decision": "approve", "reason": "Begründet.", "sites": [a] })))).await;
    let reference = decided["order"]["client_reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let pulled = as_(&app, TOKEN_P, "GET", "/v1/orders", None).await;
    let items = pulled["orders"][0]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "only the authorised site");
    assert_eq!(items[0]["site"]["component"], "V-77/1");
    assert_eq!(items[0]["site"]["contract"], "mako:vertrag/V-77");
    // mako reports in progress, then the physical interruption.
    let report = |state: &str, item: &str| json!({ "profile": "order@1", "client_reference": reference, "state": state, "items": [{ "id": "1", "action": "suspend", "state": item }] });
    send(
        &app,
        MAKO_KEY,
        &[cloud(
            "o-1",
            MAKO_SOURCE,
            "order",
            &report("inProgress", "inProgress"),
        )],
    )
    .await;
    send(
        &app,
        MAKO_KEY,
        &[cloud(
            "o-2",
            MAKO_SOURCE,
            "order",
            &report("completed", "completed"),
        )],
    )
    .await;
    let orders = orders_of(&app).await;
    assert_eq!(
        (
            orders[0]["state"].clone(),
            orders[0]["items"][0]["state_de"].clone()
        ),
        (json!("completed"), json!("ausgeführt"))
    );
}

async fn a_payment_that_clears_the_arrears_lifts_the_suspension_once_on(url: &str) {
    let (app, _) = service(url).await;
    let (_, _, _) = suspended(&app).await;
    assert_eq!(orders_of(&app).await.len(), 1);

    pay(&app, "p-small", "1.00", "2027-04-02").await;
    assert_eq!(
        orders_of(&app).await.len(),
        1,
        "a due claim is still open: nothing lifted"
    );

    pay(&app, "p-rest", "30.00", "2027-04-03").await;
    let orders = orders_of(&app).await;
    assert_eq!(orders.len(), 2, "lifted");
    assert_eq!(orders[1]["action"], "resume");
    assert_eq!(
        orders[1]["items"].as_array().unwrap().len(),
        2,
        "every site"
    );
    let pulled = as_(&app, TOKEN_P, "GET", "/v1/orders", None).await;
    assert!(
        pulled["orders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["items"][0]["action"] == "resume")
    );
    let list = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/suspensions"),
        None,
    )
    .await;
    assert!(
        list["suspensions"][0]["lifted"]
            .as_str()
            .unwrap()
            .starts_with("konto:resume/")
    );

    pay(&app, "p-more", "5.00", "2027-04-04").await;
    assert_eq!(orders_of(&app).await.len(), 2, "once");

    // The engine's feed tells the same story, without a payment or a bill.
    let feed = as_(&app, TOKEN_P, "GET", "/v1/feed", None).await;
    let types: Vec<&str> = feed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .filter(|t| !t.starts_with("de.konto.site."))
        .collect();
    assert_eq!(
        types,
        [
            "de.konto.suspension.decided",
            "de.konto.order.requested",
            "de.konto.suspension.lifted",
            "de.konto.order.requested",
        ]
    );
    let lifted = &feed["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["type"] == "de.konto.suspension.lifted")
        .unwrap()["data"];
    assert_eq!(
        (
            lifted["reason"].clone(),
            lifted["sites"].as_array().unwrap().len()
        ),
        (json!("paid"), 2)
    );
    let operator = as_(&app, TOKEN_SUBSCRIBER, "GET", "/v1/feed", None).await;
    let booked: Vec<&str> = operator["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "de.konto.payment.booked")
        .map(|e| e["subject"].as_str().unwrap())
        .collect();
    assert!(
        ["p-small", "p-rest", "p-more"]
            .iter()
            .all(|p| booked.contains(p)),
        "{booked:?}"
    );
    assert!(
        !operator.to_string().contains("order.requested"),
        "orders are the engine's"
    );
}

async fn revoking_a_site_of_an_open_suspension_lifts_it_on(url: &str) {
    let (app, _) = service(url).await;
    let (_, b, _) = suspended(&app).await;
    as_(
        &app,
        TOKEN_ADAPTER,
        "DELETE",
        &format!("/v1/sites/{b}"),
        None,
    )
    .await;
    let orders = orders_of(&app).await;
    assert_eq!(orders.len(), 2);
    assert_eq!(orders[1]["action"], "resume");
    assert_eq!(
        orders[1]["items"].as_array().unwrap().len(),
        1,
        "that site only"
    );
    as_(
        &app,
        TOKEN_ADAPTER,
        "DELETE",
        &format!("/v1/sites/{b}"),
        None,
    )
    .await;
    assert_eq!(
        orders_of(&app).await.len(),
        2,
        "revoking again lifts nothing more"
    );
}

async fn a_lift_names_what_it_ends_and_lifts_each_site_once_on(url: &str) {
    let (app, _) = service(url).await;
    let (_, b, reference) = suspended(&app).await;

    // Site 2 is revoked, which lifts it, and bound to another account.
    as_(
        &app,
        TOKEN_ADAPTER,
        "DELETE",
        &format!("/v1/sites/{b}"),
        None,
    )
    .await;
    let (status, moved) = bind(&app, &site(OTHER, "V-77/2", "51238696799")).await;
    assert_eq!(status, StatusCode::OK, "{moved}");

    // The first account pays: the lift names site 1 only.
    pay(&app, "p-all", "31.00", "2027-04-03").await;
    let pulled = as_(&app, TOKEN_P, "GET", "/v1/orders", None).await;
    let resumes: Vec<&Value> = pulled["orders"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["items"][0]["action"] == "resume")
        .collect();
    assert_eq!(resumes.len(), 2, "one per revocation, one per payment");
    let mut lifts: Vec<(Value, Value)> = resumes
        .iter()
        .flat_map(|o| o["items"].as_array().unwrap().iter())
        .map(|i| (i["site"]["component"].clone(), i["lifts"].clone()))
        .collect();
    lifts.sort_by_key(|(component, _)| component.to_string());
    assert_eq!(
        lifts,
        vec![
            (
                json!("V-77/1"),
                json!({ "client_reference": reference, "item": "1" })
            ),
            (
                json!("V-77/2"),
                json!({ "client_reference": reference, "item": "2" })
            ),
        ],
        "each suspended item lifted once, each naming the order and item it ends"
    );
    pay(&app, "p-again", "5.00", "2027-04-04").await;
    assert_eq!(orders_of(&app).await.len(), 3, "nothing more");
}

async fn the_engine_reads_the_claims_behind_its_order_on(url: &str) {
    let (app, _) = service(url).await;
    let (_, _, reference) = suspended(&app).await;
    let path = format!("/v1/orders/claims?client_reference={reference}");

    let claims = as_(&app, TOKEN_P, "GET", &path, None).await;
    assert_eq!(claims["account"], ACCOUNT);
    assert_eq!(claims["contract"], "mako:vertrag/V-77");
    assert!(claims["evidence"].as_str().unwrap().starts_with("sha256:"));
    let list = claims["claims"].as_array().unwrap();
    assert_ne!(list.len(), 0);
    assert_eq!(claims["total"], list.len(), "the whole set, not a page");
    assert_eq!(claims["trace"], "traced");
    for claim in list {
        assert_eq!(claim["trace"], "traced", "{claim}");
        assert_eq!(claim["bill"], "R-2027-000001");
        assert_eq!(claim["posting"], 0, "V-77 is the bill's first receivable");
        assert_eq!(claim["withheld"], 0);
        assert!(claim.get("sources").is_none() && claim.get("matched").is_none());
    }
    let text = claims.to_string();
    assert!(
        !text.contains("Härtefall") && !text.contains("clerk:") && !text.contains("Mustermann"),
        "neither the reason, the reviewer nor the holder reaches the engine"
    );

    // Another engine and another creditor see no such order.
    for token in [TOKEN_TELCO, TOKEN_B] {
        let (status, _, _) = call(&app, "GET", &path, Some(token), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{token}");
    }
    let (status, _, _) = call(
        &app,
        "GET",
        "/v1/orders/claims?client_reference=konto:suspend/none",
        Some(TOKEN_P),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A charge of December 2026 on `mako:vertrag/V-77`, as a producer delivers it.
fn december_line(reference: &str, net: &str, evidence: char) -> Value {
    json!({
        "profile": "rated-charge@1", "client_reference": reference,
        "source_reference": "mako:vertrag/V-77", "product": "strom-grundpreis", "section": "strom",
        "service_period": { "from": "2026-12-01", "to": "2026-12-31", "zone": "Europe/Berlin" },
        "net_amount": { "currency": "EUR", "value": net, "scale": 2 },
        "tax_category": "S", "tax_rate": "0.19", "description": "Messstellenbetrieb Dezember",
        "rating_evidence_digest": format!("sha256:{}", evidence.to_string().repeat(64)),
    })
}

async fn deliver(app: &axum::Router, token: &str, charges: &[Value]) -> (StatusCode, Value) {
    let body = json!({ "account": ACCOUNT, "charges": charges });
    let (status, answer, _) = call(app, "POST", "/v1/charges", Some(token), Some(&body)).await;
    (status, answer)
}

/// Seal the household's bill of `start`..`end`, due on `due`, from what the inbox holds.
async fn seal(app: &axum::Router, (start, end, due): (&str, &str, &str)) {
    let period =
        json!({ "period": { "start": start, "end": end }, "issue_date": end, "due_date": due });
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
    .await;
}

/// The engine ties each claim to its own lines: two supply points billed the same amount on
/// one bill, three bills on one contract, a correction, a reversal with its new rating, and a
/// line another engine delivered onto the contract, which mako is never shown. The answer is
/// the decision's and stays so after a payment.
/// December with two metering points of V-77 at the same amount and a line of the operator's
/// feed on mako's contract; January; February with site A's line reversed and rated anew; then
/// the suspension decided. Answers the order's reference.
async fn three_bills_decided(app: &axum::Router) -> String {
    // December: the household's lines, two metering points of V-77 at the same amount, and
    // one line the operator's own feed delivered onto mako's contract.
    let (status, answer) = deliver(
        app,
        TOKEN_P,
        &[
            december_line("msb-2026-12-site-a", "9.50", 'a'),
            december_line("msb-2026-12-site-b", "9.50", 'b'),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = deliver(
        app,
        TOKEN_FEED,
        &[december_line("fremd-2026-12", "1.00", 'f')],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    seal_december(app).await;
    seal_january(app).await;
    // February: site A's line reversed and rated anew.
    let mut reversal = december_line("msb-2026-12-site-a-storno", "-9.50", 'a');
    reversal["corrects"] = json!("msb-2026-12-site-a");
    let mut rerating = december_line("msb-2026-12-site-a-neu", "9.80", 'c');
    rerating["corrects"] = json!("msb-2026-12-site-a");
    let (status, answer) = deliver(app, TOKEN_P, &[reversal, rerating]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    seal(app, ("2027-02-01", "2027-03-01", "2027-03-16")).await;
    decide_both_sites(app).await.2
}

fn charge_in<'a>(claim: &'a Value, reference: &str) -> &'a Value {
    claim["charges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["charge"] == reference)
        .unwrap_or_else(|| panic!("{reference} not in {claim}"))
}

async fn the_engine_traces_each_claim_to_its_own_charges_on(url: &str) {
    let (app, _) = service(url).await;
    let reference = three_bills_decided(&app).await;
    let path = format!("/v1/orders/claims?client_reference={reference}");
    let read = as_(&app, TOKEN_P, "GET", &path, None).await;
    let claims = read["claims"].as_array().unwrap();
    let of = |bill: &str| {
        claims
            .iter()
            .find(|c| c["bill"] == bill)
            .unwrap_or_else(|| panic!("no claim of {bill} in {read}"))
    };
    let named = |claim: &Value| -> Vec<String> {
        claim["charges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["charge"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(claims.len(), 3, "one claim per bill of V-77: {read}");
    assert_eq!(read["trace"], "incomplete", "one line was withheld");
    for claim in claims {
        let (bill, posting) = claim["claim"].as_str().unwrap().rsplit_once('#').unwrap();
        assert_eq!(claim["bill"], bill);
        assert_eq!(
            claim["posting"].to_string(),
            posting,
            "the posting as a number"
        );
        assert!(
            claim["sentence"]
                .as_str()
                .unwrap()
                .starts_with(&format!("Rechnung {bill}"))
        );
    }

    let december = of("R-2026-000001");
    assert_eq!(
        named(december),
        [
            "msb-2026-12-site-a",
            "msb-2026-12-site-b",
            "strom-2026-12-arbeit",
            "strom-2026-12-grund"
        ],
        "both metering points by their own reference, despite identical amounts"
    );
    assert_eq!(
        december["charges"][0]["evidence"],
        format!("sha256:{}", "a".repeat(64))
    );
    assert_eq!(
        december["charges"][1]["evidence"],
        format!("sha256:{}", "b".repeat(64))
    );
    assert_eq!(
        (december["trace"].clone(), december["withheld"].clone()),
        (json!("incomplete"), json!(1))
    );

    let january = of("R-2027-000001");
    assert_eq!(january["trace"], "traced");
    let correction = charge_in(january, "strom-2026-12-korrektur");
    assert_eq!(
        (correction["corrects"].clone(), correction["kind"].clone()),
        (json!("strom-2026-12-arbeit"), json!("difference"))
    );
    let regular = charge_in(january, "strom-2027-01-arbeit");
    assert!(
        regular.get("kind").is_none() && regular.get("corrects").is_none(),
        "a regular line is plain"
    );

    let february = of("R-2027-000002");
    let kinds: Vec<(Value, Value)> = february["charges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["charge"].clone(), c["kind"].clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (json!("msb-2026-12-site-a-neu"), json!("rerating")),
            (json!("msb-2026-12-site-a-storno"), json!("reversal"))
        ]
    );

    let text = read.to_string();
    assert!(
        !text.contains("fremd") && !text.contains(&"f".repeat(64)),
        "another source's reference and digest never reach mako"
    );

    // A payment and a bill after the decision change nothing the engine reads.
    pay(&app, "p-after", "20.00", "2027-04-02").await;
    let mut march = december_line("msb-2027-03-site-a", "9.50", 'd');
    march["service_period"] =
        json!({ "from": "2027-03-01", "to": "2027-03-31", "zone": "Europe/Berlin" });
    assert_eq!(deliver(&app, TOKEN_P, &[march]).await.0, StatusCode::OK);
    seal(&app, ("2027-03-01", "2027-04-01", "2027-04-16")).await;
    assert_eq!(as_(&app, TOKEN_P, "GET", &path, None).await, read);
}

/// The engine of a charge is the one whose token or signed event delivered it; the same
/// reference from another engine is that engine's own line.
async fn a_charge_belongs_to_the_engine_that_delivered_it_on(url: &str) {
    let (app, _) = service(url).await;
    holder(&app).await;
    // Rated for a supply point, not a contract: any engine may send it, and it stays its own.
    let at_supply_point = |reference: &str, evidence: char| {
        let mut line = december_line(reference, "9.50", evidence);
        line["source_reference"] = json!("51238696781");
        line
    };
    let line = at_supply_point("msb-2026-12-site-a", 'a');
    assert_eq!(
        deliver(&app, TOKEN_P, std::slice::from_ref(&line)).await.0,
        StatusCode::OK
    );
    let (status, answer) = deliver(&app, TOKEN_P, std::slice::from_ref(&line)).await;
    assert_eq!(
        (status, answer["replayed"].clone()),
        (StatusCode::OK, json!(1))
    );
    let (status, answer) = deliver(&app, TOKEN_TELCO, std::slice::from_ref(&line)).await;
    assert_eq!((status, &answer["received"]), (StatusCode::OK, &json!(1)));
    // By signed event, the sender's engine.
    let mut event = at_supply_point("msb-2026-12-site-b", 'b');
    event["account"] = json!(ACCOUNT);
    let (status, answer) = send(
        &app,
        TELCO_KEY,
        &[cloud("e-1", TELCO_SOURCE, "rated-charge", &event)],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    event.as_object_mut().unwrap().remove("account");
    let (status, answer) = deliver(&app, TOKEN_P, std::slice::from_ref(&event)).await;
    assert_eq!((status, &answer["received"]), (StatusCode::OK, &json!(1)));
    let (_, answer) = deliver(&app, TOKEN_TELCO, &[event]).await;
    assert_eq!(
        answer["replayed"], 1,
        "by event or request, telco's line is one"
    );
}

#[tokio::test]
async fn the_engine_traces_each_claim_to_its_own_charges() {
    let dir = tempfile::tempdir().unwrap();
    the_engine_traces_each_claim_to_its_own_charges_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_charge_belongs_to_the_engine_that_delivered_it() {
    let dir = tempfile::tempdir().unwrap();
    a_charge_belongs_to_the_engine_that_delivered_it_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_lift_names_what_it_ends_and_lifts_each_site_once() {
    let dir = tempfile::tempdir().unwrap();
    a_lift_names_what_it_ends_and_lifts_each_site_once_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn the_engine_reads_the_claims_behind_its_order() {
    let dir = tempfile::tempdir().unwrap();
    the_engine_reads_the_claims_behind_its_order_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_sender_may_be_named_by_a_urn() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let senders = json!([{ "name": "mako", "creditor": A, "engine": "mako",
        "source": "urn:de:mako:tenant:stadtwerke-musterstadt",
        "keys": [format!("whsec_{}", base64::engine::general_purpose::STANDARD.encode(MAKO_KEY))] }]);
    let (app, _, _) = service_with(&sqlite(&dir), &[("KONTO_SENDERS", &senders.to_string())]).await;
    let event = |id: &str, source: &str| cloud(id, source, "collection-terms", &terms());
    let (status, answer) = send(
        &app,
        MAKO_KEY,
        &[event(
            "u-1",
            "urn:de:mako:tenant:stadtwerke-musterstadt:billingd",
        )],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, problem) = send(
        &app,
        MAKO_KEY,
        &[event("u-2", "urn:de:mako:tenant:stadtwerke-musterstadtx")],
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "event_invalid".to_owned())
    );
}

#[tokio::test]
async fn a_site_belongs_to_one_account_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    a_site_belongs_to_one_account_at_a_time_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn one_of_two_sites_is_suspended_and_completed() {
    let dir = tempfile::tempdir().unwrap();
    one_of_two_sites_is_suspended_and_completed_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn a_payment_that_clears_the_arrears_lifts_the_suspension_once() {
    let dir = tempfile::tempdir().unwrap();
    a_payment_that_clears_the_arrears_lifts_the_suspension_once_on(&sqlite(&dir)).await;
}

#[tokio::test]
async fn revoking_a_site_of_an_open_suspension_lifts_it() {
    let dir = tempfile::tempdir().unwrap();
    revoking_a_site_of_an_open_suspension_lifts_it_on(&sqlite(&dir)).await;
}

/// The scenarios above on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_site_scenarios_on_postgres() {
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
    a_site_belongs_to_one_account_at_a_time_on(&url).await;
    empty().await;
    one_of_two_sites_is_suspended_and_completed_on(&url).await;
    empty().await;
    a_payment_that_clears_the_arrears_lifts_the_suspension_once_on(&url).await;
    empty().await;
    revoking_a_site_of_an_open_suspension_lifts_it_on(&url).await;
    empty().await;
    a_lift_names_what_it_ends_and_lifts_each_site_once_on(&url).await;
    empty().await;
    the_engine_reads_the_claims_behind_its_order_on(&url).await;
    empty().await;
    the_engine_traces_each_claim_to_its_own_charges_on(&url).await;
    empty().await;
    a_charge_belongs_to_the_engine_that_delivered_it_on(&url).await;
}
