//! kontod over HTTP: the inbox money path, roles, tenancy, restart, tampering, limits, contract.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use kontod::routes::{PUBLIC, ROUTES};
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one story from the inbox to a confirmation sent twice"
)]
async fn the_household_money_path_over_the_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let (app, store) = service(&sqlite(&dir)).await;
    let confirm = money_path(&app).await;

    let read = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(
        (read["matches"].clone(), read["message"].clone()),
        (json!(true), json!("Stimmt auf den Cent."))
    );
    let statement = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    assert_eq!(statement["statement"]["closing_de"], "Guthaben 2,29 €");

    // every January charge is billed, none twice; December's line waits for December
    assert_eq!(
        ok(
            &app,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/charges"),
            None
        )
        .await["charges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].clone())
            .collect::<Vec<_>>(),
        [json!("mako:strom-2026-12-arbeit")]
    );
    assert_eq!(store.billed(A, "R-2027-000001").await.unwrap().len(), 5);
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(TOKEN_A),
        Some(&with(&january(), &json!({ "series": "R-2027" }))),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:nothing_to_bill")
        )
    );

    // The same confirmation again, as after a crash past its commit: the bill it sealed, once.
    let (status, again, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(TOKEN_A),
        Some(&confirm),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["status"]["number"]["sequence"], 1, "{again}");
    let review_id = confirm["review"]["id"].as_str().unwrap();
    let used = store.used_review(review_id).await.unwrap().unwrap();
    assert_eq!(
        (used.actor.as_str(), used.action.as_str()),
        ("clerk:anna", "seal")
    );
    assert_eq!(serde_json::from_str::<Value>(&used.outcome).unwrap(), again);
    // Another clerk cannot reuse the review.
    let (status, problem, kind) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(TOKEN_D),
        Some(&confirm),
    )
    .await;
    assert_eq!(
        (status, kind.as_str()),
        (StatusCode::CONFLICT, "application/problem+json")
    );
    assert_eq!(problem["type"], "urn:konto:refusal:review_already_used");

    // a replayed payment changes nothing
    assert_eq!(
        ok(
            &app,
            "POST",
            "/v1/payments",
            Some(&request()["payments"][0])
        )
        .await["replayed"],
        true
    );
    assert_eq!(
        ok(
            &app,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/statement"),
            None
        )
        .await,
        statement
    );

    // collections on booked claims: everything is settled
    let assess = json!({ "contracts": contracts(), "on": "2027-03-01" });
    let assessment = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/collections/assess"),
        Some(&assess),
    )
    .await;
    assert_eq!(
        (
            assessment["contracts"].as_array().unwrap().len(),
            assessment["total_arrears"].clone()
        ),
        (3, json!("0"))
    );
}

#[tokio::test]
async fn delivery_is_immutable_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    assert_eq!(deliver_rated(&app, ACCOUNT, &rated()).await, (6, 0));
    assert_eq!(
        deliver_rated(&app, ACCOUNT, &rated()).await,
        (0, 6),
        "a replay"
    );

    let mut changed = january_charges();
    changed[1]["net_amount"]["value"] = json!("13.50");
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/charges",
        Some(TOKEN_P),
        Some(&json!({ "account": ACCOUNT, "charges": [changed[1]] })),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone(), problem["subject"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:duplicate_id"),
            json!("strom-2027-01-grund")
        )
    );

    let mut exempt = january_charges()[0].clone();
    exempt["client_reference"] = json!("exempt-1");
    exempt["tax_category"] = json!("E");
    exempt["tax_rate"] = json!("0");
    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/charges",
        Some(TOKEN_P),
        Some(&json!({ "account": ACCOUNT, "charges": [exempt] })),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:invalid_amount")
        )
    );
    let inbox = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/charges"),
        None,
    )
    .await;
    assert_eq!(
        inbox["charges"].as_array().unwrap().len(),
        6,
        "nothing changed, nothing unbillable stored"
    );

    let too_many = json!({ "account": ACCOUNT, "charges": (0..1_001).map(|_| january_charges()[0].clone()).collect::<Vec<_>>() });
    let (status, _, _) = call(&app, "POST", "/v1/charges", Some(TOKEN_P), Some(&too_many)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn a_producer_only_delivers() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    for path in [
        format!("/v1/accounts/{ACCOUNT}/charges"),
        format!("/v1/accounts/{ACCOUNT}/items"),
        format!("/v1/accounts/{ACCOUNT}/statement"),
        "/v1/bills/R-1".to_owned(),
        "/v1/bills/R-1/xrechnung".to_owned(),
        "/v1/bills/R-1/html".to_owned(),
    ] {
        let (status, problem, _) = call(&app, "GET", &path, Some(TOKEN_P), None).await;
        assert_eq!(
            (status, problem["type"].clone()),
            (
                StatusCode::FORBIDDEN,
                json!("urn:konto:refusal:role_forbidden")
            ),
            "{path}"
        );
    }
    let review = json!({ "id": "r", "actor": "engine:mako", "action": "seal", "request": "00".repeat(32), "reads": [], "result": "00".repeat(32), "tag": "00".repeat(32) });
    let bodies = [
        ("/v1/payments".to_owned(), request()["payments"][0].clone()),
        (format!("/v1/accounts/{ACCOUNT}/bills/preview"), january()),
        (
            format!("/v1/accounts/{ACCOUNT}/bills/review"),
            with(&january(), &json!({ "series": "R" })),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
            with(
                &january(),
                &json!({ "series": "R", "number": { "series": "R", "sequence": 1 }, "review": review }),
            ),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/allocations/review"),
            json!({ "payment": "x", "on": "2027-02-01" }),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/allocations/confirm"),
            json!({ "payment": "x", "on": "2027-02-01", "review": review }),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/collections/assess"),
            json!({ "contracts": [], "on": "2027-02-01" }),
        ),
    ];
    for (path, body) in &bodies {
        let (status, problem, _) = call(&app, "POST", path, Some(TOKEN_P), Some(body)).await;
        assert_eq!(
            (status, problem["type"].clone()),
            (
                StatusCode::FORBIDDEN,
                json!("urn:konto:refusal:role_forbidden")
            ),
            "{path}"
        );
    }
    let (status, problem, _) = call(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(TOKEN_P),
        Some(&holder_body()),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::FORBIDDEN,
            json!("urn:konto:refusal:role_forbidden")
        )
    );
}

#[tokio::test]
async fn every_role_reaches_only_its_routes() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = tokens_with_bank();
    let (app, _, _) = service_with(&sqlite(&dir), &[("KONTO_TOKENS", &tokens)]).await;
    let roles = [
        (
            TOKEN_P,
            &[
                "/v1/charges",
                "/v1/charges/{charge}/evidence",
                "/v1/sections",
                "/v1/receivables",
                "POST /v1/accounts/{account}/holder",
                "/v1/bills/preview",
                "/v1/erasures/{id}/confirmations",
                "/v1/orders",
                "/v1/orders/claims",
                "/v1/payment-references/{reference}",
                "/v1/payments/{id}",
                "/v1/payments/{id}/release",
                "GET /v1/sites",
                "/v1/feed",
            ][..],
        ),
        (
            TOKEN_PORTAL,
            &[
                "/v1/accounts/{account}/overview",
                "/v1/accounts/{account}/statement",
                "/v1/accounts/{account}/items",
                "/v1/bills/{number}",
                "/v1/bills/{number}/document",
                "/v1/bills/{number}/evidence/{charge}",
                "/v1/bills/{number}/html",
                "/v1/bills/{number}/pdf",
                "/v1/bills/{number}/xrechnung",
            ][..],
        ),
        (
            TOKEN_C,
            &[
                "/v1/deliveries",
                "/v1/deliveries/{number}/sent",
                "/v1/deliveries/{number}/failed",
                "/v1/bills/{number}/pdf",
                "/v1/bills/{number}/xrechnung",
            ][..],
        ),
        (TOKEN_ADAPTER, &["/v1/sites", "/v1/sites/{id}"][..]),
        (TOKEN_SUBSCRIBER, &["/v1/feed"][..]),
        (
            TOKEN_ACCOUNTING,
            &[
                "/v1/ledger/handovers",
                "/v1/ledger/handovers/{number}",
                "/v1/ledger/handovers/{number}/outcome",
                "/v1/ledger/handovers/{number}/datev/{month}",
                "/v1/ledger/months/{month}",
            ][..],
        ),
        // Putting a run back is a clerk's call, refused inside the route.
        (
            TOKEN_BANK,
            &[
                "/v1/bank/files",
                "/v1/bank/outbox",
                "/v1/bank/outbox/{run}",
                "/v1/bank/outbox/{run}/claim",
                "/v1/bank/outbox/{run}/sent",
                "/v1/bank/outbox/{run}/failed",
            ][..],
        ),
    ];
    for (token, allowed) in roles {
        for (method, route) in ROUTES
            .iter()
            .filter(|(_, p)| p.starts_with("/v1") && !PUBLIC.contains(p))
        {
            let path = route
                .replace("{account}", ACCOUNT)
                .replace("{number}", "R-1");
            let body = (*method != "GET").then(|| json!({}));
            let (status, problem, _) = call(&app, method, &path, Some(token), body.as_ref()).await;
            let forbidden = status == StatusCode::FORBIDDEN
                && problem["type"] == "urn:konto:refusal:role_forbidden";
            // An entry is a path (every method) or "METHOD path".
            let reaches =
                allowed.contains(route) || allowed.contains(&format!("{method} {route}").as_str());
            assert_eq!(
                forbidden, !reaches,
                "{token} {method} {route}: {status} {problem}"
            );
        }
    }
}

#[tokio::test]
async fn a_charge_or_section_changed_after_the_review_makes_the_confirm_stale() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &rated()).await;
    deliver_sections(&app, &sections()).await;
    let review_body = with(&january(), &json!({ "series": "G" }));
    let confirm_of = |review: &Value| {
        with(
            &january(),
            &json!({ "series": "G", "number": review["number"], "review": review["review"] }),
        )
    };
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&review_body),
    )
    .await;

    let mut late = january_charges()[3].clone();
    late["client_reference"] = json!("glasfaser-2027-01-extra");
    as_(
        &app,
        TOKEN_TELCO,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": [late] })),
    )
    .await;
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(TOKEN_A),
        Some(&confirm_of(&review)),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::CONFLICT,
            json!("urn:konto:refusal:stale_evidence")
        )
    );

    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&review_body),
    )
    .await;
    let mut sections = sections().clone();
    sections[1]["title"] = json!("Glasfaser 1000");
    deliver_sections(&app, &json!(sections)).await;
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(TOKEN_A),
        Some(&confirm_of(&review)),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::CONFLICT,
            json!("urn:konto:refusal:stale_evidence")
        )
    );

    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&review_body),
    )
    .await;
    let bill = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&confirm_of(&review)),
    )
    .await;
    assert_eq!(bill["request"]["charges"].as_array().unwrap().len(), 6);
    assert_eq!(
        bill["status"]["number"]["sequence"], 1,
        "no number was used by the stale confirms"
    );
}

#[tokio::test]
async fn a_missing_section_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    deliver_rated(&app, ACCOUNT, &rated()).await;
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": [sections()[0]] })),
    )
    .await;
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(TOKEN_A),
        Some(&january()),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone(), problem["subject"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:unknown_section"),
            json!("wasser")
        )
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one probe: every way a caller could reach another creditor"
)]
async fn no_caller_crosses_creditors() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    money_path(&app).await;

    // B delivers for the same account id: it lands in B's inbox, not A's
    as_(
        &app,
        TOKEN_B,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": [january_charges()[0]] })),
    )
    .await;
    let a_inbox = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/charges"),
        None,
    )
    .await;
    // Only A's own December line waits there; B's delivery is not in it.
    assert_eq!(
        a_inbox["charges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["mako:strom-2026-12-arbeit"]
    );
    let payment = json!({ "id": "x", "account": ACCOUNT, "creditor": A, "date": "2027-03-01", "description": "x", "amount": "5.00" });
    let (status, problem, _) =
        call(&app, "POST", "/v1/payments", Some(TOKEN_B), Some(&payment)).await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::FORBIDDEN,
            json!("urn:konto:refusal:foreign_input")
        )
    );

    for path in ["items", "statement"] {
        let (s1, theirs, _) = call(
            &app,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/{path}"),
            Some(TOKEN_B),
            None,
        )
        .await;
        let (s2, nobody, _) = call(
            &app,
            "GET",
            &format!("/v1/accounts/VK-nobody/{path}"),
            Some(TOKEN_B),
            None,
        )
        .await;
        assert_eq!((s1, &theirs), (s2, &nobody), "{path}");
    }
    assert_eq!(
        call(&app, "GET", "/v1/bills/R-2027-000001", Some(TOKEN_B), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let review = json!({ "id": "r", "actor": "clerk:anna", "action": "seal", "request": "00".repeat(32), "reads": [], "result": "00".repeat(32), "tag": "00".repeat(32) });
    let probes = [
        (format!("/v1/accounts/{ACCOUNT}/bills/preview"), january()),
        (
            format!("/v1/accounts/{ACCOUNT}/bills/review"),
            with(&january(), &json!({ "series": "R-2027" })),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
            with(
                &january(),
                &json!({ "series": "R-2027", "number": { "series": "R-2027", "sequence": 2 }, "review": review }),
            ),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/allocations/review"),
            json!({ "payment": "p-3", "on": "2027-02-20" }),
        ),
        (
            format!("/v1/accounts/{ACCOUNT}/allocations/confirm"),
            json!({ "payment": "p-3", "on": "2027-02-20", "review": review }),
        ),
    ];
    for (path, body) in &probes {
        let (status, _, _) = call(&app, "POST", path, Some(TOKEN_B), Some(body)).await;
        assert!(
            matches!(status.as_u16(), 403 | 404 | 409 | 422),
            "{path}: {status}"
        );
    }
    let statement = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    assert_eq!(
        statement["statement"]["lines"].as_array().unwrap().len(),
        4,
        "A's books untouched"
    );
}

#[tokio::test]
async fn no_token_no_detail() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    for token in [None, Some("guess"), Some("")] {
        let (status, body, _) = call(
            &app,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/items"),
            token,
            None,
        )
        .await;
        assert_eq!((status, body), (StatusCode::UNAUTHORIZED, Value::Null));
    }
    assert_eq!(
        call(&app, "GET", "/health", None, None).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_restart_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, _) = service(&url).await;
    let confirm = money_path(&app).await;
    let february = with(
        &january_charges()[0],
        &json!({ "client_reference": "strom-2027-02", "service_period": { "from": "2027-02-01", "to": "2027-02-28", "zone": "Europe/Berlin" } }),
    );
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": [february] })),
    )
    .await;
    let read = |app: axum::Router| async move {
        (
            ok(
                &app,
                "GET",
                &format!("/v1/accounts/{ACCOUNT}/statement"),
                None,
            )
            .await,
            ok(&app, "GET", &format!("/v1/accounts/{ACCOUNT}/items"), None).await,
            ok(
                &app,
                "GET",
                &format!("/v1/accounts/{ACCOUNT}/charges"),
                None,
            )
            .await,
        )
    };
    let before = read(app.clone()).await;
    assert_eq!(
        before.2["charges"].as_array().unwrap().len(),
        2,
        "February, and the December line the correction names, wait for their bills"
    );
    drop(app);
    let (restarted, _) = service(&url).await;
    assert_eq!(read(restarted.clone()).await, before);
    // The confirmation retried after the restart answers the bill it sealed, and books nothing.
    let (status, bill, _) = call(
        &restarted,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(TOKEN_A),
        Some(&confirm),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bill}");
    assert_eq!(read(restarted.clone()).await, before);
}

#[tokio::test]
async fn an_altered_command_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, store) = service(&url).await;
    money_path(&app).await;
    drop(store);
    let altered = json!({ "kind": "receive", "payment": { "id": "abschlag-2027-01-02", "account": ACCOUNT, "creditor": A, "date": "2027-01-02", "description": "Abschlag Januar Strom", "amount": "800.00" } });
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(&url).await.unwrap();
    sqlx::query("UPDATE commands SET body = $1 WHERE creditor = $2 AND seq = 1")
        .bind(altered.to_string())
        .bind(A)
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
    let (restarted, _) = service(&url).await;
    let (status, problem, _) = call(
        &restarted,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        Some(TOKEN_A),
        None,
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!("urn:konto:refusal:integrity_failure")
        )
    );
    assert!(
        problem["detail"].as_str().unwrap().contains("Buchung 1"),
        "{problem}"
    );
}

#[tokio::test]
async fn a_failed_commit_rebuilds_the_books_from_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (first, _) = service(&url).await;
    let (second, _) = service(&url).await;
    ok(
        &second,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/items"),
        None,
    )
    .await;
    let pay = |id: &str| json!({ "id": id, "account": ACCOUNT, "creditor": A, "date": "2027-03-01", "description": id, "amount": "10.00" });
    ok(&first, "POST", "/v1/payments", Some(&pay("one"))).await;
    let (status, problem, _) = call(
        &second,
        "POST",
        "/v1/payments",
        Some(TOKEN_A),
        Some(&pay("two")),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::CONFLICT,
            json!("urn:konto:refusal:stale_evidence")
        )
    );
    ok(&second, "POST", "/v1/payments", Some(&pay("two"))).await;
    assert_eq!(
        ok(
            &second,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/statement"),
            None
        )
        .await["statement"]["closing"],
        "-20.00"
    );
}

#[tokio::test]
async fn limits_and_problem_shape() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let mut wrong = request();
    wrong["currency"] = json!("CHF");
    let (status, problem, kind) = call(
        &app,
        "POST",
        "/v1/bills/preview",
        Some(TOKEN_P),
        Some(&wrong),
    )
    .await;
    assert_eq!(
        (status, kind.as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, "application/problem+json")
    );
    assert_eq!(
        (problem["type"].clone(), problem["status"].clone()),
        (
            json!("urn:konto:refusal:currency_not_supported"),
            json!(422)
        )
    );
    assert!(problem["detail"].as_str().unwrap().contains("Währung CHF"));

    let huge = json!({ "padding": "x".repeat(kontod::MAX_BODY + 1) });
    assert_eq!(
        call(
            &app,
            "POST",
            "/v1/bills/preview",
            Some(TOKEN_A),
            Some(&huge)
        )
        .await
        .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let (status, problem, _) = call(
        &app,
        "POST",
        "/v1/bills/preview",
        Some(TOKEN_A),
        Some(&json!({ "surprise": 1 })),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:unprocessable_body")
        )
    );
    assert!(
        problem["detail"].as_str().unwrap().contains("surprise"),
        "{problem}"
    );
    let req = Request::builder()
        .method("POST")
        .uri("/v1/bills/preview")
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN_A}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn the_contract_lists_exactly_the_routes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let (_, contract, _) = call(&app, "GET", "/openapi.json", None, None).await;
    let mut published: Vec<(String, String)> = contract["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, ops)| {
            ops.as_object()
                .unwrap()
                .keys()
                .map(move |m| (m.to_uppercase(), path.clone()))
        })
        .collect();
    let mut mounted: Vec<(String, String)> = ROUTES
        .iter()
        .map(|(m, p)| ((*m).to_owned(), (*p).to_owned()))
        .collect();
    published.sort();
    mounted.sort();
    assert_eq!(published, mounted);
    for (method, path) in ROUTES {
        let concrete = path.replace("{number}", "R-1").replace("{account}", "VK-1");
        let (status, _, _) = call(&app, method, &concrete, None, None).await;
        // Without a configured file security.txt is rightly 404.
        if path == "/.well-known/security.txt" {
            assert_eq!(status, StatusCode::NOT_FOUND);
            continue;
        }
        assert!(
            status != StatusCode::NOT_FOUND && status != StatusCode::METHOD_NOT_ALLOWED,
            "{method} {path}: {status}"
        );
    }
}

#[cfg_attr(
    debug_assertions,
    ignore = "a time budget holds for optimised code: just perf"
)]
#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
async fn a_thousand_charges_are_delivered_and_sealed_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    let template = january_charges()[1].clone();
    let charges: Vec<Value> = (0..1_000)
        .map(|i| with(&template, &json!({ "client_reference": format!("c{i}") })))
        .collect();
    let start = std::time::Instant::now();
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": ACCOUNT, "charges": charges })),
    )
    .await;
    as_(
        &app,
        TOKEN_P,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": [sections()[0]] })),
    )
    .await;
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&january(), &json!({ "series": "P" }))),
    )
    .await;
    let confirm = with(
        &january(),
        &json!({ "series": "P", "number": review["number"], "review": review["review"] }),
    );
    ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&confirm),
    )
    .await;
    let elapsed = start.elapsed();
    eprintln!("1,000 charges delivered and sealed: {elapsed:?}");
    assert!(elapsed.as_millis() < 2_000, "{elapsed:?}");
}

#[tokio::test]
async fn a_producer_is_refused_before_the_body_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    for (method, path) in ROUTES.iter().filter(|(m, p)| {
        p.starts_with("/v1")
            && !PUBLIC.contains(p)
            && ![
                "/v1/charges",
                "/v1/charges/{charge}/evidence",
                "/v1/sections",
                "/v1/receivables",
                "/v1/bills/preview",
                "/v1/erasures/{id}/confirmations",
                "/v1/orders",
                "/v1/orders/claims",
                "/v1/payment-references/{reference}",
                "/v1/payments/{id}",
                "/v1/payments/{id}/release",
                "/v1/feed",
            ]
            .contains(p)
            && (*p != "/v1/sites" || *m != "GET")
            && (*p != "/v1/accounts/{account}/holder" || *m != "POST")
    }) {
        let concrete = path
            .replace("{number}", "R-1")
            .replace("{account}", ACCOUNT);
        let (status, problem, _) = call(
            &app,
            method,
            &concrete,
            Some(TOKEN_P),
            Some(&json!({ "nonsense": true })),
        )
        .await;
        assert_eq!(
            (status, problem["type"].clone()),
            (
                StatusCode::FORBIDDEN,
                json!("urn:konto:refusal:role_forbidden")
            ),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn a_sealed_bill_keeps_its_section() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    money_path(&app).await;
    let mut sections = sections().clone();
    sections[0]["title"] = json!("Strom (neu)");
    deliver_sections(&app, &json!(sections)).await;
    let kept = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    let strom = kept["bill"]["request"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "strom")
        .unwrap()
        .clone();
    assert_eq!(
        (strom["title"].clone(), kept["matches"].clone()),
        (json!("Strom"), json!(true))
    );
}

#[tokio::test]
async fn a_bill_needs_its_holder_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    deliver_rated(&app, ACCOUNT, &rated()).await;
    deliver_sections(&app, &sections()).await;
    let (status, problem, _) = call(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(TOKEN_A),
        Some(&january()),
    )
    .await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("urn:konto:refusal:holder_missing")
        )
    );
    let mut invalid = request()["buyer"].clone();
    invalid["address"]["country"] = json!("Deutschland");
    let (status, problem, _) = call(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(TOKEN_A),
        Some(&json!({ "buyer": invalid })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");

    holder(&app).await;
    let review = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&january(), &json!({ "series": "R" }))),
    )
    .await;
    let confirm = with(
        &january(),
        &json!({ "series": "R", "number": review["number"], "review": review["review"] }),
    );
    let bill = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&confirm),
    )
    .await;
    assert_eq!(
        bill["request"]["seller"]["name"],
        "Stadtwerke Musterstadt GmbH"
    );
    let mut moved = holder_body()["buyer"].clone();
    moved["address"]["lines"] = json!(["Neue Straße 1"]);
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(&json!({ "buyer": moved })),
    )
    .await;
    let kept = ok(&app, "GET", "/v1/bills/R-000001", None).await;
    assert_eq!(
        (
            kept["bill"]["request"]["buyer"]["address"]["lines"][0].clone(),
            kept["matches"].clone()
        ),
        (json!("Musterstraße 4"), json!(true))
    );
}

async fn raw(
    app: &axum::Router,
    path: &str,
    token: &str,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let (status, headers, bytes) = raw_bytes(app, path, token).await;
    (status, headers, String::from_utf8(bytes).unwrap())
}

async fn raw_bytes(
    app: &axum::Router,
    path: &str,
    token: &str,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    (status, headers, bytes.to_vec())
}

#[tokio::test]
async fn the_bill_as_xrechnung_and_as_html() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    money_path(&app).await;
    for (syntax, root) in [("cii", "CrossIndustryInvoice"), ("ubl", "<Invoice")] {
        let (status, headers, xml) = raw(
            &app,
            &format!("/v1/bills/R-2027-000001/xrechnung?syntax={syntax}"),
            TOKEN_A,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{xml}");
        assert!(
            headers[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("application/xml")
        );
        assert!(
            headers[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .contains("R-2027-000001-xrechnung.xml")
        );
        assert!(
            xml.contains(root)
                && xml.contains("xrechnung_3.0")
                && xml.contains("27.71")
                && xml.contains("VK-1000123-01")
                && xml.contains("DE02120300000000202051"),
            "{syntax}"
        );
    }
    let (status, _, _) = raw(
        &app,
        "/v1/bills/R-2027-000001/xrechnung?syntax=pdf",
        TOKEN_A,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, headers, page) = raw(&app, "/v1/bills/R-2027-000001/html", TOKEN_A).await;
    assert_eq!(status, StatusCode::OK);
    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("default-src 'none'") && !csp.contains("script-src"));
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(
        page.contains("Zu zahlen: <strong>27,71\u{a0}€</strong>")
            && page.contains("<h1>Rechnung R-2027-000001</h1>")
    );

    // another creditor's clerk sees neither
    for path in [
        "/v1/bills/R-2027-000001/xrechnung",
        "/v1/bills/R-2027-000001/html",
    ] {
        assert_eq!(raw(&app, path, TOKEN_B).await.0, StatusCode::NOT_FOUND);
    }
}

async fn pending(app: &axum::Router) -> Vec<Value> {
    as_(app, TOKEN_C, "GET", "/v1/deliveries", None).await["deliveries"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn sealing_queues_the_bill_and_the_courier_reports_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    money_path(&app).await;
    let queued = pending(&app).await;
    assert_eq!(queued.len(), 1);
    let d = &queued[0];
    assert_eq!(
        (
            &d["number"],
            &d["channel"],
            &d["address"],
            &d["document"],
            &d["status"]
        ),
        (
            &json!("R-2027-000001"),
            &json!("email"),
            &json!("erika@example.de"),
            &json!("pdf"),
            &json!("pending")
        )
    );
    assert_eq!(d["subject"], "Ihre Rechnung R-2027-000001");
    let text = d["text"].as_str().unwrap();
    assert!(
        text.contains("Zu zahlen: 27,71\u{a0}€") && text.contains("fällig am 17.02.2027"),
        "{text}"
    );

    let (status, headers, pdf) = raw_bytes(&app, "/v1/bills/R-2027-000001/pdf", TOKEN_C).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert!(pdf.starts_with(b"%PDF-"));
    let embedded = en16931_formats::read(&pdf).unwrap().invoice;
    assert_eq!(embedded.totals.due.to_string(), "27.71");

    let path = "/v1/deliveries/R-2027-000001/sent";
    let sent = as_(
        &app,
        TOKEN_C,
        "POST",
        path,
        Some(&json!({ "reference": "msg-4711" })),
    )
    .await;
    assert_eq!(
        (&sent["status"], &sent["reference"]),
        (&json!("sent"), &json!("msg-4711"))
    );
    // the same report again is a replay; another is refused, and nothing changes
    assert_eq!(
        as_(
            &app,
            TOKEN_C,
            "POST",
            path,
            Some(&json!({ "reference": "msg-4711" }))
        )
        .await,
        sent
    );
    for (path, body) in [
        (path, json!({ "reference": "msg-4712" })),
        (
            "/v1/deliveries/R-2027-000001/failed",
            json!({ "reason": "Postfach voll" }),
        ),
    ] {
        let (status, problem, _) = call(&app, "POST", path, Some(TOKEN_C), Some(&body)).await;
        assert_eq!(
            (status, problem["type"].clone()),
            (
                StatusCode::CONFLICT,
                json!("urn:konto:refusal:delivery_settled")
            ),
            "{path}"
        );
    }
    assert_eq!(pending(&app).await, Vec::<Value>::new());
    let done = as_(&app, TOKEN_C, "GET", "/v1/deliveries?status=sent", None).await;
    assert_eq!(done["deliveries"][0]["reference"], "msg-4711");
    // another creditor's clerk knows no such delivery
    let (status, _, _) = call(
        &app,
        "POST",
        path,
        Some(TOKEN_B),
        Some(&json!({ "reference": "x" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_failed_delivery_goes_again_by_post() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    money_path(&app).await;
    let failed = "/v1/deliveries/R-2027-000001/failed";
    for reason in ["", "Zeile\nzwei", &"x".repeat(501)] {
        let (status, problem, _) = call(
            &app,
            "POST",
            failed,
            Some(TOKEN_C),
            Some(&json!({ "reason": reason })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }
    let requeue = "/v1/deliveries/R-2027-000001/requeue";
    let (status, problem, _) = call(&app, "POST", requeue, Some(TOKEN_A), Some(&json!({}))).await;
    assert_eq!(
        (status, problem["type"].clone()),
        (
            StatusCode::CONFLICT,
            json!("urn:konto:refusal:delivery_settled")
        )
    );
    as_(
        &app,
        TOKEN_C,
        "POST",
        failed,
        Some(&json!({ "reason": "Postfach existiert nicht" })),
    )
    .await;
    let listed = as_(&app, TOKEN_A, "GET", "/v1/deliveries?status=failed", None).await;
    assert_eq!(
        listed["deliveries"][0]["reason"],
        "Postfach existiert nicht"
    );
    let again = ok(&app, "POST", requeue, Some(&json!({ "channel": "post" }))).await;
    assert_eq!(
        (
            &again["status"],
            &again["channel"],
            &again["address"],
            &again["document"]
        ),
        (
            &json!("pending"),
            &json!("post"),
            &json!("Erika Mustermann\nMusterstraße 4\n12345 Musterstadt"),
            &json!("pdf")
        )
    );
    assert!(again.get("reason").is_none());
    assert_eq!(pending(&app).await.len(), 1);
}

#[tokio::test]
async fn the_channel_follows_the_holder() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let holder = format!("/v1/accounts/{ACCOUNT}/holder");
    let mut buyer = request()["buyer"].clone();
    buyer.as_object_mut().unwrap().remove("electronic_address");
    for body in [
        json!({ "buyer": buyer, "delivery": { "channel": "email", "consent": "2026-11-02" } }),
        json!({ "buyer": request()["buyer"], "delivery": { "channel": "email" } }),
        json!({ "buyer": request()["buyer"], "delivery": { "channel": "fax" } }),
    ] {
        let (status, problem, _) = call(&app, "PUT", &holder, Some(TOKEN_A), Some(&body)).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {problem}"
        );
    }
    // no channel recorded: post
    // A mandate comes through `…/payment`, not with the holder.
    let (status, problem, _) = call(
        &app,
        "PUT",
        &holder,
        Some(TOKEN_A),
        Some(&json!({ "buyer": request()["buyer"] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        problem["detail"].as_str().unwrap().contains("/payment"),
        "{problem}"
    );
    ok(&app, "PUT", &holder, Some(&holder_body())).await;
    money_path_without_holder(&app).await;
    let d = &pending(&app).await[0];
    assert_eq!(
        (&d["channel"], &d["document"]),
        (&json!("post"), &json!("pdf"))
    );
}

#[tokio::test]
async fn a_public_buyer_gets_the_xrechnung() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let mut body = holder_body();
    body["buyer"]["leitweg_id"] = json!("04011000-1234512345-06");
    ok(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/holder"),
        Some(&body),
    )
    .await;
    email_delivery(&app).await;
    money_path_without_holder(&app).await;
    assert_eq!(pending(&app).await[0]["document"], "xrechnung");
}

#[tokio::test]
async fn a_bill_and_its_delivery_commit_together() {
    let dir = tempfile::tempdir().unwrap();
    let url = sqlite(&dir);
    let (app, _) = service(&url).await;
    // A stray delivery under the next number makes the sealing transaction fail at its end.
    sqlx::any::install_default_drivers();
    let pool = sqlx::AnyPool::connect(&url).await.unwrap();
    sqlx::query("INSERT INTO deliveries (creditor, number, seq, account, channel, address, document, subject, text, status, updated) VALUES ($1, 'R-2027-000001', 0, 'x', 'post', 'x', 'pdf', 'x', 'x', 'sent', 0)")
        .bind(A)
        .execute(&pool)
        .await
        .unwrap();
    let (status, _, _) = call(&app, "GET", "/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let review = prepared_review(&app).await;
    let confirm = with(
        &january(),
        &json!({ "series": "R-2027", "number": review["number"], "review": review["review"] }),
    );
    let path = format!("/v1/accounts/{ACCOUNT}/bills/confirm");
    let (status, _, _) = call(&app, "POST", &path, Some(TOKEN_A), Some(&confirm)).await;
    assert_ne!(status, StatusCode::OK);
    let (status, _, _) = call(&app, "GET", "/v1/bills/R-2027-000001", Some(TOKEN_A), None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "no bill without its delivery"
    );
    sqlx::query("DELETE FROM deliveries")
        .execute(&pool)
        .await
        .unwrap();
    ok(&app, "POST", &path, Some(&confirm)).await;
    let all: i64 = sqlx::Row::get(
        &sqlx::query("SELECT COUNT(*) FROM deliveries")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
    );
    assert_eq!(all, 1);
}

#[tokio::test]
async fn the_overview_answers_the_account_screen() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let path = format!("/v1/accounts/{ACCOUNT}/overview");
    let empty = as_(&app, TOKEN_PORTAL, "GET", &path, None).await;
    assert_eq!(empty["open"]["text_de"], "Ausgeglichen");
    assert_eq!(empty["open"]["hint_de"], "Sie müssen nichts zahlen.");
    assert!(empty["last_bill"].is_null() && empty["timeline"] == json!([]));
    // another creditor sees what it would see for an unknown account
    let (_, foreign, _) = call(&app, "GET", &path, Some(TOKEN_B), None).await;
    assert_eq!(foreign, empty);

    seal_december(&app).await;
    seal_january(&app).await;
    let o = as_(&app, TOKEN_PORTAL, "GET", &path, None).await;
    // December is still open, so the earliest due date is December's
    assert_eq!(o["open"]["due"], "2027-01-18");
    assert_eq!(o["open"]["hint_de"], "fällig am 18.01.2027");
    let bill = &o["last_bill"];
    assert_eq!(
        (&bill["number"], &bill["gross"], &bill["payable"]),
        (&json!("R-2027-000001"), &json!("187.71"), &json!("27.71"))
    );
    let change = bill["change_de"].as_str().unwrap();
    assert!(change.starts_with("Der Rechnungsbetrag ist um"), "{change}");
    let first = &o["timeline"][0];
    assert_eq!(
        (&first["kind"], &first["reference"]),
        (&json!("bill"), &json!("R-2027-000001"))
    );
    let kinds: Vec<&str> = o["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    // newest first by booking date: January 03.02., payment 15.01., December 04.01., payment 02.01.
    assert_eq!(kinds, ["bill", "payment", "bill", "payment"]);
    let statement = as_(
        &app,
        TOKEN_PORTAL,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    assert_eq!(o["open"]["amount"], statement["statement"]["closing"]);
}

#[tokio::test]
async fn a_guthaben_needs_nothing_paid() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let pay = json!({ "id": "vorkasse", "account": ACCOUNT, "creditor": A, "date": "2027-01-02", "description": "Vorauszahlung", "amount": "12.40" });
    ok(&app, "POST", "/v1/payments", Some(&pay)).await;
    let o = as_(
        &app,
        TOKEN_PORTAL,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/overview"),
        None,
    )
    .await;
    assert_eq!(o["open"]["text_de"], "Guthaben 12,40 €");
    assert_eq!(o["open"]["hint_de"], "Sie müssen nichts zahlen.");
    assert!(o["open"]["due"].is_null());
}

#[tokio::test]
async fn a_sealed_bill_is_the_profiles_bill_document_with_its_digest() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    holder(&app).await;
    seal_january(&app).await;
    let mut doc = ok(&app, "GET", "/v1/bills/R-2027-000001/document", None).await;
    let answer = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(
        answer["digest"],
        kontod::profiles::digest(&doc).unwrap(),
        "the answer names the document's digest"
    );
    // Each section names the digest of the bill-section@1 the producer delivered.
    for (placed, delivered) in doc["sections"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(sections().as_array().unwrap())
    {
        let digest = placed
            .as_object_mut()
            .unwrap()
            .remove("section_digest")
            .unwrap();
        assert_eq!(
            digest,
            kontod::profiles::digest(delivered).unwrap(),
            "{}",
            placed["key"]
        );
    }
    // Apart from its number, it is the umbrella's example of this household's January.
    doc["number"] = json!({ "series": "R-2027", "sequence": 42 });
    doc["previous"] = json!({ "series": "R-2027", "sequence": 41 });
    let mut example: Value =
        serde_json::from_str(include_str!("profiles/fixtures/bill@1.household.json")).unwrap();
    // konto names the kind on every bill; the umbrella's example predates the field.
    example["kind"] = json!("invoice");
    assert_eq!(doc, example);
}

/// The first bill deducts an instalment and its whole tax; what it leaves open comes back on
/// the next bill without tax, so no tax is stated twice.
#[tokio::test]
async fn the_tax_in_an_instalment_is_stated_on_one_bill() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let paid = json!({ "id": "abschlag", "account": ACCOUNT, "creditor": A, "date": "2026-12-15", "description": "Abschlag Dezember", "amount": "1000.00", "tax": "159.66" });
    ok(&app, "POST", "/v1/payments", Some(&paid)).await;
    seal_december(&app).await;
    let first = ok(&app, "GET", "/v1/bills/R-2026-000001", None).await;
    let deducted = &first["bill"]["request"]["payments"][0];
    assert_eq!(
        (&deducted["amount"], &deducted["tax"]),
        (&json!("1000.00"), &json!("159.66")),
        "{first}"
    );
    deliver_rated(&app, ACCOUNT, &january_charges()).await;
    let next = ok(
        &app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(&january()),
    )
    .await;
    let carried = next["bill"]["request"]["payments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "abschlag")
        .unwrap();
    assert!(carried["tax"].is_null(), "{carried}");
    let left: rust_decimal::Decimal = carried["amount"].as_str().unwrap().parse().unwrap();
    assert!(left > 0.into() && left < 1000.into(), "{left}");
}
