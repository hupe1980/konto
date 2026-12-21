//! konto's events: written with their fact, read by cursor by the audience they are for,
//! pushed signed to subscribers, and the operations listener beside the API.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use common::*;
use konto_events::envelope::open_as;
use konto_service::ops;
use konto_service::webhook::Keys;
use kontod::operations::Ops;
use serde_json::{Value, json};
use tower::ServiceExt;

const PUBLIC_URL: &str = "https://konto.example";
const ERP_KEY: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";

fn site(component: &str) -> Value {
    json!({
        "account": ACCOUNT, "engine": "mako", "contract": "mako:vertrag/V-77",
        "component": component, "product": "p-77",
        "extensions": { "energy": { "marktlokation": "51238696781" } }
    })
}

async fn feed(app: &axum::Router, token: &str, query: &str) -> (StatusCode, Value) {
    let (status, body, _) = call(app, "GET", &format!("/v1/feed{query}"), Some(token), None).await;
    (status, body)
}

fn types(page: &Value) -> Vec<String> {
    page["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap().to_owned())
        .collect()
}

fn clock() -> Arc<kontod::state::TestClock> {
    Arc::new(kontod::state::TestClock::new(
        time::OffsetDateTime::from_unix_timestamp(1_803_891_600).unwrap(),
    ))
}

#[tokio::test]
async fn each_reader_sees_its_audience_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_on(&sqlite(&dir), &[("KONTO_PUBLIC_URL", PUBLIC_URL)], clock()).await;
    let app = kontod::app(state);
    let (status, bound, _) = call(
        &app,
        "POST",
        "/v1/sites",
        Some(TOKEN_ADAPTER),
        Some(&site("V-77/1")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bound}");
    // The same binding again changes nothing and writes nothing.
    call(
        &app,
        "POST",
        "/v1/sites",
        Some(TOKEN_ADAPTER),
        Some(&site("V-77/1")),
    )
    .await;
    let id = bound["site"]["id"].as_str().unwrap();
    call(
        &app,
        "DELETE",
        &format!("/v1/sites/{id}"),
        Some(TOKEN_ADAPTER),
        None,
    )
    .await;

    let (status, page) = feed(&app, TOKEN_SUBSCRIBER, "").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(
        types(&page),
        ["de.konto.site.bound", "de.konto.site.revoked"]
    );
    let first = &page["events"][0];
    assert_eq!(first["specversion"], "1.0");
    assert_eq!(first["source"], format!("{PUBLIC_URL}/tenants/{A}/kontod"));
    assert_eq!(first["subject"], id);
    assert_eq!(first["partitionkey"], ACCOUNT);
    assert_eq!(first["authid"], "adapter:crm");
    assert_eq!(first["dataclassification"], "confidential");
    assert_eq!(first["data"]["component"], "V-77/1");
    assert_eq!(page["next"], 2);

    // By cursor, one at a time, and filtered.
    let (_, one) = feed(&app, TOKEN_SUBSCRIBER, "?limit=1").await;
    assert_eq!((types(&one).len(), one["next"].clone()), (1, json!(1)));
    let (_, rest) = feed(&app, TOKEN_SUBSCRIBER, "?after=1").await;
    assert_eq!(types(&rest), ["de.konto.site.revoked"]);
    let filter = "?filter=%5B%7B%22exact%22%3A%7B%22type%22%3A%22de.konto.site.revoked%22%7D%7D%5D";
    let (_, filtered) = feed(&app, TOKEN_SUBSCRIBER, filter).await;
    assert_eq!(types(&filtered), ["de.konto.site.revoked"]);
    let (status, _) = feed(&app, TOKEN_SUBSCRIBER, "?filter=nonsense").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = feed(&app, TOKEN_SUBSCRIBER, "?limit=501").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // The engine reads its own; another engine and another creditor read nothing.
    let (_, mako) = feed(&app, TOKEN_P, "").await;
    assert_eq!(
        types(&mako),
        ["de.konto.site.bound", "de.konto.site.revoked"]
    );
    let (_, telco) = feed(&app, TOKEN_TELCO, "").await;
    assert_eq!(types(&telco), Vec::<String>::new());
    let (_, other) = feed(&app, TOKEN_B, "").await;
    assert_eq!(types(&other), Vec::<String>::new());

    // Neither a courier nor a customer site reads events.
    for token in [TOKEN_C, TOKEN_PORTAL] {
        let (status, _) = feed(&app, token, "").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn a_pruned_cursor_is_gone_not_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_on(&sqlite(&dir), &[], clock()).await;
    let app = kontod::app(state.clone());
    for n in 1..=3 {
        call(
            &app,
            "POST",
            "/v1/sites",
            Some(TOKEN_ADAPTER),
            Some(&site(&format!("V-77/{n}"))),
        )
        .await;
    }
    konto_service::outbox::prune(state.store.pool(), i64::MAX)
        .await
        .unwrap();
    let (status, problem) = feed(&app, TOKEN_SUBSCRIBER, "").await;
    assert_eq!(status, StatusCode::GONE, "{problem}");
    assert!(problem["detail"].as_str().unwrap().contains("after=2"));
    // The position is a member of its own, so a reader goes on without reading the prose.
    assert_eq!(problem["next"], 2);
    let next = problem["next"].as_i64().unwrap();
    let (status, page) = feed(&app, TOKEN_SUBSCRIBER, &format!("?after={next}")).await;
    assert_eq!((status, types(&page).len()), (StatusCode::OK, 1));
}

type Received = Arc<Mutex<Vec<(HeaderMap, Bytes)>>>;

async fn receiver() -> (String, Received) {
    let got: Received = Arc::default();
    let sink = got.clone();
    let router = axum::Router::new().route(
        "/hook",
        axum::routing::post(move |headers: HeaderMap, body: Bytes| {
            let sink = sink.clone();
            async move {
                sink.lock().unwrap().push((headers, body));
                StatusCode::NO_CONTENT
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, got)
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario: three subscribers, what each received, their status and the metrics"
)]
async fn a_subscriber_receives_its_events_signed_and_the_operator_sees_how_far() {
    let dir = tempfile::tempdir().unwrap();
    let (url, got) = receiver().await;
    let (elsewhere, other) = receiver().await;
    // Nothing listens on the discard port: every attempt fails.
    let subscribers = json!([
        { "name": "erp", "creditor": A, "url": url, "keys": [ERP_KEY],
          "filter": [{ "prefix": { "type": "de.konto.site." } }] },
        { "name": "dead", "creditor": A, "url": "http://127.0.0.1:9/hook", "keys": [ERP_KEY] },
        { "name": "other", "creditor": "andere-gmbh", "url": elsewhere, "keys": [ERP_KEY] },
    ])
    .to_string();
    let state = state_on(
        &sqlite(&dir),
        &[
            ("KONTO_PUBLIC_URL", PUBLIC_URL),
            ("KONTO_SUBSCRIBERS", &subscribers),
        ],
        clock(),
    )
    .await;
    let operations = Ops::start(&state).await.unwrap();
    let app = kontod::app(state.clone());
    call(
        &app,
        "POST",
        "/v1/sites",
        Some(TOKEN_ADAPTER),
        Some(&site("V-77/1")),
    )
    .await;
    call(
        &app,
        "POST",
        "/v1/sites",
        Some(TOKEN_ADAPTER),
        Some(&site("V-77/2")),
    )
    .await;

    for _ in 0..100 {
        if got.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let keys = Keys::parse(&[ERP_KEY]).unwrap();
    let received = got.lock().unwrap().clone();
    assert_eq!(received.len(), 2);
    for (headers, body) in &received {
        assert!(
            keys.verify(headers, body, 1_803_891_600),
            "signed with the subscriber's key"
        );
        let event = cloudevents_kit::json::from_slice(body).unwrap();
        let bound = open_as::<konto_events::site::Bound>(&event).unwrap();
        assert_eq!(bound.account, ACCOUNT);
    }
    assert_eq!(
        other.lock().unwrap().len(),
        0,
        "another creditor's subscriber gets nothing"
    );

    let (status, list, _) = call(&app, "GET", "/v1/subscriptions", Some(TOKEN_A), None).await;
    assert_eq!(status, StatusCode::OK);
    let erp = &list["subscriptions"][0];
    assert_eq!(
        (
            erp["name"].clone(),
            erp["position"].clone(),
            erp["head"].clone()
        ),
        (json!("erp"), json!(2), json!(2))
    );
    assert!(!list.to_string().contains("whsec_"), "never a key");
    let mut dead = list["subscriptions"][1].clone();
    for _ in 0..100 {
        if dead["last_error"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        let (_, list, _) = call(&app, "GET", "/v1/subscriptions", Some(TOKEN_A), None).await;
        dead = list["subscriptions"][1].clone();
    }
    assert_eq!(dead["name"], "dead");
    assert!(dead["last_error"].is_string(), "{dead}");
    assert_eq!(
        list["subscriptions"].as_array().unwrap().len(),
        2,
        "only its creditor's"
    );
    let (status, _, _) = call(
        &app,
        "GET",
        "/v1/subscriptions",
        Some(TOKEN_SUBSCRIBER),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let response = ops::router(operations)
        .oneshot(
            axum::http::Request::get("/metrics")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let text = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let text = String::from_utf8(text.to_vec()).unwrap();
    assert!(text.contains("konto_events_delivered_total 2"), "{text}");
    assert!(!text.contains("konto_delivery_failures_total 0"), "{text}");
    assert!(
        text.contains("konto_subscriber_lag{subscriber=\"dead\"} 2"),
        "{text}"
    );
    assert!(
        text.contains("konto_subscriber_lag{subscriber=\"erp\"} 0"),
        "{text}"
    );
    assert!(text.ends_with("# EOF\n"));
    assert!(!text.contains(ACCOUNT), "no label names an account");
}

#[tokio::test]
async fn a_long_feed_is_read_in_pages() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_on(&sqlite(&dir), &[], clock()).await;
    let event = |n: usize| konto_service::outbox::Outgoing {
        tenant: A.to_owned(),
        audience: vec!["operator".to_owned()],
        event: cloudevents_kit::Event::builder(format!("e-{n}"), "/k", "de.konto.payment.booked")
            .build()
            .unwrap(),
        written: 1,
    };
    let events: Vec<_> = (1..=1_200).map(event).collect();
    let writer = state.store.outbox().writer().await;
    let mut tx = state.store.pool().begin().await.unwrap();
    konto_service::outbox::append(&mut tx, &events)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    drop(writer);
    let app = kontod::app(state);
    let mut after = 0;
    let mut sizes = Vec::new();
    loop {
        let (_, page) = feed(&app, TOKEN_SUBSCRIBER, &format!("?after={after}&limit=500")).await;
        let n = page["events"].as_array().unwrap().len();
        if n == 0 {
            break;
        }
        sizes.push(n);
        after = page["next"].as_i64().unwrap();
    }
    assert_eq!((sizes, after), (vec![500, 500, 200], 1_200));
}

#[tokio::test]
async fn the_catalogue_names_every_type_without_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = service(&sqlite(&dir)).await;
    let (status, catalogue, _) = call(&app, "GET", "/v1/event-types", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let emitted: Vec<&str> = catalogue["emits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["type"].as_str().unwrap())
        .collect();
    for t in konto_events::ALL {
        assert!(emitted.contains(&t.name), "{}", t.name);
    }
    assert!(emitted.contains(&"de.konto.order.requested"));
    assert_eq!(catalogue["takes"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn the_probes_live_beside_the_api_and_say_nothing_more() {
    let dir = tempfile::tempdir().unwrap();
    let state = state_on(&sqlite(&dir), &[], clock()).await;
    let router = ops::router(Ops {
        state: state.clone(),
        delivery: Arc::default(),
    });
    let get = |path: &'static str| {
        let router = router.clone();
        async move {
            let response = router
                .oneshot(
                    axum::http::Request::get(path)
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            response.status()
        }
    };
    assert_eq!(get("/livez").await, StatusCode::OK);
    assert_eq!(get("/readyz").await, StatusCode::OK);
    let (status, _, _) = call(&kontod::app(state.clone()), "GET", "/livez", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not on the public port");
    state.store.pool().close().await;
    assert_eq!(get("/readyz").await, StatusCode::SERVICE_UNAVAILABLE);
}

/// A kontod whose business is two months ahead still signs at the real time, and an attempt
/// that failed is repeated after seconds, not months.
#[tokio::test]
async fn a_simulated_month_neither_ages_a_signature_nor_holds_a_retry() {
    let dir = tempfile::tempdir().unwrap();
    let got: Received = Arc::default();
    let sink = got.clone();
    let router = axum::Router::new().route(
        "/hook",
        axum::routing::post(move |headers: HeaderMap, body: Bytes| {
            let sink = sink.clone();
            async move {
                let mut got = sink.lock().unwrap();
                got.push((headers, body));
                if got.len() == 1 {
                    StatusCode::SERVICE_UNAVAILABLE
                } else {
                    StatusCode::NO_CONTENT
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let subscribers =
        json!([{ "name": "erp", "creditor": A, "url": url, "keys": [ERP_KEY] }]).to_string();
    let now = || time::OffsetDateTime::now_utc();
    let ahead = kontod::state::SimulatedClock::new(now() + time::Duration::days(61));
    let state = state_on(
        &sqlite(&dir),
        &[
            ("KONTO_PUBLIC_URL", PUBLIC_URL),
            ("KONTO_SUBSCRIBERS", &subscribers),
        ],
        Arc::new(ahead),
    )
    .await;
    let _operations = Ops::start(&state).await.unwrap();
    let app = kontod::app(state);
    let body = site("V-77/1");
    call(&app, "POST", "/v1/sites", Some(TOKEN_ADAPTER), Some(&body)).await;
    for _ in 0..500 {
        if got.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let received = got.lock().unwrap().clone();
    assert_eq!(received.len(), 2, "one attempt failed, one repeated it");
    let keys = Keys::parse(&[ERP_KEY]).unwrap();
    for (headers, body) in &received {
        assert!(keys.verify(headers, body, now().unix_timestamp()));
    }
    assert_eq!(received[0].0["webhook-id"], received[1].0["webhook-id"]);
}
