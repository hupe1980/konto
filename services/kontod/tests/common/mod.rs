//! Shared harness: a kontod over a database, calls, and the household inbox money path.

#![allow(dead_code, reason = "each test binary uses a different part")]

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use konto_core::Digest;
use kontod::{AppState, Config, Store, app};
use serde_json::{Value, json};
use tower::ServiceExt;

pub mod community;
pub mod desk;
pub mod idp;

pub const A: &str = "stadtwerke-musterstadt";
pub const TOKEN_A: &str = "token-of-anna";
pub const TOKEN_B: &str = "token-of-bob";
/// A second clerk of [`A`], for four-eyes steps.
pub const TOKEN_D: &str = "token-of-dora";
pub const TOKEN_P: &str = "token-of-mako";
pub const TOKEN_C: &str = "token-of-courier";
pub const TOKEN_PORTAL: &str = "token-of-portal";
pub const TOKEN_TELCO: &str = "token-of-telco";
/// A producer token of [`A`] that speaks for no engine, as an operator's own billing feed.
pub const TOKEN_FEED: &str = "token-of-feed";
pub const TOKEN_ADAPTER: &str = "token-of-adapter";
/// The operator's event subscriber at creditor A.
pub const TOKEN_SUBSCRIBER: &str = "token-of-subscriber";
/// The operator's general-ledger integration at creditor A, and at the other creditor.
pub const TOKEN_ACCOUNTING: &str = "token-of-accounting";
pub const TOKEN_ACCOUNTING_B: &str = "token-of-accounting-b";
pub const ACCOUNT: &str = "VK-1000123";
/// A second company: the residual supplier beside an energy community.
pub const NORD: &str = "musterwerke-nord";
/// Its clerks, its engine and its portal.
pub const TOKEN_NORD: &str = "token-of-nora";
pub const TOKEN_NORD_SECOND: &str = "token-of-nils";
pub const TOKEN_NORD_P: &str = "token-of-mako-nord";
pub const TOKEN_NORD_PORTAL: &str = "token-of-portal-nord";

/// The residual supplier as seller.
pub fn nord_seller() -> Value {
    json!({
        "name": "Musterwerke Nord GmbH",
        "address": { "lines": ["Hafenstraße 7"], "post_code": "12347", "city": "Musterstadt", "country": "DE" },
        "tax_number": "123/456/24680",
        "vat_id": "DE246801352",
        "contact": { "name": "Kundenservice", "phone": "+49 30 7654321", "email": "service@musterwerke-nord.example" },
        "electronic_address": "rechnung@musterwerke-nord.example",
        "iban": "DE87200500001234567890",
        "creditor_id": "DE18ZZZ00000246801",
        "register": "HRB 24680, Amtsgericht Musterstadt"
    })
}

/// mako's and telco's webhook keys, and where their events come from.
pub const MAKO_KEY: &[u8] = b"the webhook key of mako, 32 b";
pub const TELCO_KEY: &[u8] = b"the webhook key of telco, 32 b";
pub const MAKO_SOURCE: &str = "https://estate.example/tenants/stadtwerke-musterstadt/mako";
pub const TELCO_SOURCE: &str = "https://estate.example/tenants/stadtwerke-musterstadt/telco";
/// The test clock's instant: 01.03.2027, 09:00 UTC.
pub const NOW: i64 = 1_803_891_600;

fn whsec(key: &[u8]) -> String {
    use base64::Engine as _;
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

/// The configured senders: mako and telco of creditor A.
pub fn senders() -> Value {
    json!([
        { "name": "mako", "creditor": A, "engine": "mako", "source": MAKO_SOURCE, "keys": [whsec(MAKO_KEY)] },
        { "name": "telco", "creditor": A, "engine": "telco", "source": TELCO_SOURCE, "keys": [whsec(TELCO_KEY)] },
    ])
}

/// A `CloudEvent` of an umbrella profile, in structured mode.
pub fn cloud(id: &str, source: &str, profile: &str, data: &Value) -> Value {
    json!({
        "specversion": "1.0", "id": id, "source": source, "type": format!("de.test.{profile}.sent"),
        "dataschema": format!("urn:open-utility-stack:{profile}:1"),
        "dataclassification": "confidential", "dataregulation": "GDPR", "datacategory": "standard",
        "time": "2027-03-01T08:00:00Z", "partitionkey": "VK-1000123", "data": data,
    })
}

/// The Standard Webhooks `v1` signature of `body` under `key`.
pub fn signature(key: &[u8], id: &str, at: i64, body: &[u8]) -> String {
    use base64::Engine as _;
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(key).unwrap();
    mac.update(format!("{id}.{at}.").as_bytes());
    mac.update(body);
    format!(
        "v1,{}",
        base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
    )
}

/// Post raw bytes to the event inbox with the given headers.
pub async fn post_events(
    app: &Router,
    content_type: &str,
    headers: &[(&str, String)],
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method("POST")
        .uri("/v1/events")
        .header(header::CONTENT_TYPE, content_type);
    for (name, value) in headers {
        req = req.header(*name, value);
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Send `events` as a signed batch, from the sender holding `key`, at the clock's time.
pub async fn send(app: &Router, key: &[u8], events: &[Value]) -> (StatusCode, Value) {
    let body = serde_json::to_vec(events).unwrap();
    let id = format!("msg-{}", Digest::of(&body));
    let signed = signature(key, &id, NOW, &body);
    post_events(
        app,
        "application/cloudevents-batch+json",
        &[
            ("webhook-id", id),
            ("webhook-timestamp", NOW.to_string()),
            ("webhook-signature", signed),
        ],
        body,
    )
    .await
}

pub fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../crates/konto-bill/tests/fixtures/household.json"
    ))
    .unwrap()
}

pub fn request() -> Value {
    fixture()["request"].clone()
}

fn day_before(date: &str) -> String {
    let d = konto_core::day::parse(date)
        .unwrap()
        .previous_day()
        .unwrap();
    konto_core::day::format(d)
}

/// The household charges as their producers would deliver them: `rated-charge@1`. The
/// January correction corrects an energy line begun in December, so that line comes along;
/// its service runs all year, so it waits while January is billed.
pub fn rated() -> Value {
    let mut corrected = december_energy();
    corrected["service_period"]["to"] = json!(day_before("2028-01-01"));
    household_with(corrected)
}

/// December's energy line, as December's delivery carries it.
fn december_energy() -> Value {
    december_charges()
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client_reference"] == "strom-2026-12-arbeit")
        .unwrap()
        .clone()
}

fn household_with(corrected: Value) -> Value {
    let mut all = vec![corrected];
    all.extend(january_charges().as_array().unwrap().iter().cloned());
    json!(all)
}

/// The January charges alone.
pub fn january_charges() -> Value {
    let charges = request()["charges"].as_array().unwrap().clone();
    json!(
        charges
            .iter()
            .map(|c| {
                let amount = &c["amount"];
                let metered = amount["kind"] == "metered";
                let net = if metered {
                    let q: rust_decimal::Decimal =
                        amount["quantity"].as_str().unwrap().parse().unwrap();
                    let p: rust_decimal::Decimal =
                        amount["unit_price"].as_str().unwrap().parse().unwrap();
                    (q * p).normalize().to_string()
                } else {
                    amount["amount"].as_str().unwrap().to_owned()
                };
                let scale = |v: &str| v.split_once('.').map_or(0, |(_, f)| f.len());
                let rate: rust_decimal::Decimal =
                    c["vat"]["rate"].as_str().unwrap().parse().unwrap();
                let mut doc = json!({
                    "profile": "rated-charge@1",
                    "client_reference": c["id"],
                    "source_reference": c["contract"],
                    "product": c["product"],
                    "section": c["section"],
                    "service_period": { "from": "2027-01-01", "to": day_before("2027-02-01"), "zone": "Europe/Berlin" },
                    "net_amount": { "currency": "EUR", "value": net, "scale": scale(&net) },
                    "tax_category": "S",
                    "tax_rate": (rate / rust_decimal::Decimal::ONE_HUNDRED).normalize().to_string(),
                    "description": c["description"],
                    "rating_evidence_digest": format!("sha256:{}", c["evidence"].as_str().unwrap()),
                });
                if metered {
                    let price = amount["unit_price"].as_str().unwrap();
                    doc["quantity"] = json!({ "value": amount["quantity"], "unit": amount["unit"] });
                    doc["unit_price"] = json!({ "currency": "EUR", "value": price, "scale": scale(price) });
                }
                if let Some(corrects) = c.get("corrects") {
                    doc["corrects"] = corrects.clone();
                }
                doc
            })
            .collect::<Vec<_>>()
    )
}

/// The household's sections as their producers would deliver them: `bill-section@1`, one
/// per contract.
pub fn sections() -> Value {
    let charges = request()["charges"].as_array().unwrap().clone();
    json!(
        request()["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let contract = charges
                    .iter()
                    .find(|c| c["section"] == s["key"])
                    .map(|c| c["contract"].clone())
                    .unwrap();
                // Every text names its norm, as an engine may.
                let mut blocks = s["blocks"].clone();
                for block in blocks.as_array_mut().into_iter().flatten() {
                    block["basis"] = json!("§ 40 EnWG");
                }
                json!({
                    "profile": "bill-section@1",
                    "key": s["key"],
                    "producer": s["producer"],
                    "contract": contract,
                    "ordinal": s["ordinal"],
                    "title": s["title"],
                    "legal_basis": ["§ 40 EnWG"],
                    "blocks": blocks,
                })
            })
            .collect::<Vec<_>>()
    )
}

/// The household's December: January's charges without the correction, at nine tenths,
/// under December's references (`strom-2027-01-arbeit` becomes `strom-2026-12-arbeit`).
pub fn december_charges() -> Value {
    let mut charges = january_charges();
    charges
        .as_array_mut()
        .unwrap()
        .retain(|c| c.get("corrects").is_none());
    for c in charges.as_array_mut().unwrap() {
        let reference = c["client_reference"]
            .as_str()
            .unwrap()
            .replace("2027-01", "2026-12");
        c["client_reference"] = json!(reference);
        c["service_period"] =
            json!({ "from": "2026-12-01", "to": "2026-12-31", "zone": "Europe/Berlin" });
        // At nine tenths the net is no longer quantity times price.
        let doc = c.as_object_mut().unwrap();
        doc.remove("quantity");
        doc.remove("unit_price");
        let text = c["description"]
            .as_str()
            .unwrap()
            .replace("Januar", "Dezember");
        c["description"] = json!(text);
        let net: rust_decimal::Decimal =
            c["net_amount"]["value"].as_str().unwrap().parse().unwrap();
        let less = (net * rust_decimal::Decimal::new(9, 1)).round_dp(2);
        c["net_amount"] = json!({ "currency": "EUR", "value": less.to_string(), "scale": 2 });
    }
    charges
}

pub fn december() -> Value {
    json!({ "period": { "start": "2026-12-01", "end": "2027-01-01" }, "issue_date": "2027-01-04", "due_date": "2027-01-18" })
}

/// The producer token of the engine that owns `contract` (`mako:…`, `telco:…`).
pub fn token_of(contract: &str) -> &'static str {
    if contract.starts_with("telco:") {
        TOKEN_TELCO
    } else {
        TOKEN_P
    }
}

/// Deliver `rated-charge@1` documents for `account`, each with its own engine's token, as
/// the engines would. Answers the summed `received` and `replayed`.
pub async fn deliver_rated(app: &Router, account: &str, charges: &Value) -> (u64, u64) {
    let (mut received, mut replayed) = (0, 0);
    for token in [TOKEN_P, TOKEN_TELCO] {
        let own: Vec<&Value> = charges
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| token_of(c["source_reference"].as_str().unwrap()) == token)
            .collect();
        if own.is_empty() {
            continue;
        }
        let answer = as_(
            app,
            token,
            "POST",
            "/v1/charges",
            Some(&json!({ "account": account, "charges": own })),
        )
        .await;
        received += answer["received"].as_u64().unwrap();
        replayed += answer["replayed"].as_u64().unwrap();
    }
    (received, replayed)
}

/// Deliver `bill-section@1` documents, each with its own engine's token.
pub async fn deliver_sections(app: &Router, sections: &Value) {
    for token in [TOKEN_P, TOKEN_TELCO] {
        let own: Vec<&Value> = sections
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| token_of(s["contract"].as_str().unwrap()) == token)
            .collect();
        if !own.is_empty() {
            as_(
                app,
                token,
                "POST",
                "/v1/sections",
                Some(&json!({ "sections": own })),
            )
            .await;
        }
    }
}

/// Seal the household's December bill (series R-2026), holder recorded.
pub async fn seal_december(app: &Router) -> Value {
    holder(app).await;
    deliver_rated(app, ACCOUNT, &december_charges()).await;
    deliver_sections(app, &sections()).await;
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&december(), &json!({ "series": "R-2026" }))),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&with(
            &december(),
            &json!({ "series": "R-2026", "number": review["number"], "review": review["review"] }),
        )),
    )
    .await
}

pub fn january() -> Value {
    json!({ "period": { "start": "2027-01-01", "end": "2027-02-01" }, "issue_date": "2027-02-03", "due_date": "2027-02-17" })
}

/// The household's contracts for an assessment, the terms as `collection-terms@1`.
pub fn contracts() -> Value {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../crates/konto-collect/tests/fixtures/account.json"
    ))
    .unwrap();
    let euro = |v: &Value| json!({ "currency": "EUR", "value": v, "scale": v.as_str().unwrap().split_once('.').map_or(0, |(_, f)| f.len()) });
    let mut contracts = fixture["contracts"].clone();
    for c in contracts.as_array_mut().unwrap() {
        let c = c.as_object_mut().unwrap();
        c.remove("letters");
        let t = c["terms"].as_object_mut().unwrap();
        t.insert("profile".into(), json!("collection-terms@1"));
        t.entry("legal_basis")
            .or_insert(json!(["§ 19 Abs. 2 StromGVV"]));
        t.entry("announcement_lead")
            .or_insert(json!({ "days": 8, "unit": "working_days" }));
        let at_least = t["minimum"]["at_least"].clone();
        t["minimum"]["at_least"] = euro(&at_least);
        if let Some(ranges) = t
            .get_mut("plan")
            .and_then(|p| p.get_mut("ranges"))
            .and_then(Value::as_array_mut)
        {
            for r in ranges {
                if let Some(above) = r.get("above").cloned() {
                    r["above"] = euro(&above);
                }
            }
        }
    }
    contracts
}

/// Where creditor A's bookings land in its general ledger (SKR 03 numbers, as an example).
pub fn ledger_mapping() -> Value {
    json!({
        "receivables": "1400",
        "transit": "1360",
        "revenue": { "strom": "8400", "glasfaser": "8401", "wasser": "8402", "gemeinschaft": "8403" },
        "expense": { "strom": "3400", "einspeisung": "3401" },
        "vat": { "S-19": { "output": "1776", "input": "1576" }, "S-7": { "output": "1771" } },
        "accounts_compute_no_tax": true,
        "datev": { "adviser": 29098, "client": 55003, "fiscal_year_start": 1, "account_length": 4, "lock": "open", "chart": "03" },
    })
}

/// `KONTO_LEDGER` with `mapping` for both creditors.
pub fn ledgers(mapping: &Value) -> String {
    json!({ A: mapping, "andere-gmbh": mapping }).to_string()
}

pub async fn service(url: &str) -> (Router, Store) {
    let (app, store, _) = service_with(url, &[]).await;
    (app, store)
}

/// Where the test customers sign in.
pub const ORIGIN: &str = "https://kunden.example";

/// A kontod with customer sign-in at [`ORIGIN`] on a test clock at 01.03.2027, 09:00 UTC.
pub async fn signin_service(
    url: &str,
) -> (Router, Store, std::sync::Arc<kontod::state::TestClock>) {
    service_with(
        url,
        &[
            ("KONTO_SIGNIN_ORIGIN", ORIGIN),
            ("KONTO_SIGNIN_CREDITORS", A),
        ],
    )
    .await
}

pub async fn service_with(
    url: &str,
    extra: &[(&str, &str)],
) -> (Router, Store, std::sync::Arc<kontod::state::TestClock>) {
    let clock = std::sync::Arc::new(kontod::state::TestClock::new(
        time::OffsetDateTime::from_unix_timestamp(1_803_891_600).unwrap(), // 01.03.2027, 09:00 UTC
    ));
    let (app, store) = service_on(url, extra, clock.clone()).await;
    (app, store, clock)
}

/// A kontod with `extra` configuration on `clock`.
pub async fn service_on(
    url: &str,
    extra: &[(&str, &str)],
    clock: std::sync::Arc<dyn kontod::state::Clock>,
) -> (Router, Store) {
    let state = state_on(url, extra, clock).await;
    (app(state.clone()), state.store.clone())
}

/// The tokens every test kontod knows.
pub fn tokens() -> Value {
    json!([
        { "sha256": Digest::of(TOKEN_A.as_bytes()).to_string(), "creditor": A, "actor": "clerk:anna" },
        { "sha256": Digest::of(TOKEN_D.as_bytes()).to_string(), "creditor": A, "actor": "clerk:dora" },
        { "sha256": Digest::of(TOKEN_B.as_bytes()).to_string(), "creditor": "andere-gmbh", "actor": "clerk:bob" },
        { "sha256": Digest::of(TOKEN_P.as_bytes()).to_string(), "creditor": A, "actor": "engine:mako", "role": "producer", "engine": "mako" },
        { "sha256": Digest::of(TOKEN_TELCO.as_bytes()).to_string(), "creditor": A, "actor": "engine:telco", "role": "producer", "engine": "telco" },
        { "sha256": Digest::of(TOKEN_FEED.as_bytes()).to_string(), "creditor": A, "actor": "feed:operator", "role": "producer" },
        { "sha256": Digest::of(TOKEN_ADAPTER.as_bytes()).to_string(), "creditor": A, "actor": "adapter:crm", "role": "adapter" },
        { "sha256": Digest::of(TOKEN_SUBSCRIBER.as_bytes()).to_string(), "creditor": A, "actor": "subscriber:erp", "role": "subscriber" },
        { "sha256": Digest::of(TOKEN_ACCOUNTING.as_bytes()).to_string(), "creditor": A, "actor": "accounting:fi", "role": "accounting" },
        { "sha256": Digest::of(TOKEN_ACCOUNTING_B.as_bytes()).to_string(), "creditor": "andere-gmbh", "actor": "accounting:fi", "role": "accounting" },
        { "sha256": Digest::of(TOKEN_C.as_bytes()).to_string(), "creditor": A, "actor": "courier:mail", "role": "courier" },
        { "sha256": Digest::of(TOKEN_PORTAL.as_bytes()).to_string(), "creditor": A, "actor": "portal:web", "role": "portal" },
        { "sha256": Digest::of(TOKEN_NORD.as_bytes()).to_string(), "creditor": NORD, "actor": "clerk:nora" },
        { "sha256": Digest::of(TOKEN_NORD_SECOND.as_bytes()).to_string(), "creditor": NORD, "actor": "clerk:nils" },
        { "sha256": Digest::of(TOKEN_NORD_P.as_bytes()).to_string(), "creditor": NORD, "actor": "engine:mako", "role": "producer", "engine": "mako" },
        { "sha256": Digest::of(TOKEN_NORD_PORTAL.as_bytes()).to_string(), "creditor": NORD, "actor": "portal:web", "role": "portal" },
    ])
}

/// The bank channel's token, of the household's creditor.
pub const TOKEN_BANK: &str = "token-of-ebicsd";
/// Another creditor's bank channel.
pub const TOKEN_BANK_B: &str = "token-of-ebicsd-b";

/// `KONTO_TOKENS` with a bank channel for [`A`] and one for `andere-gmbh`.
pub fn tokens_with_bank() -> String {
    let mut all = tokens();
    let list = all.as_array_mut().unwrap();
    list.push(json!({ "sha256": Digest::of(TOKEN_BANK.as_bytes()).to_string(), "creditor": A, "actor": "bank:ebicsd", "role": "bank" }));
    list.push(json!({ "sha256": Digest::of(TOKEN_BANK_B.as_bytes()).to_string(), "creditor": "andere-gmbh", "actor": "bank:ebicsd", "role": "bank" }));
    all.to_string()
}

/// kontod's state with `extra` configuration on `clock`, for what runs beside the router.
pub async fn state_on(
    url: &str,
    extra: &[(&str, &str)],
    clock: std::sync::Arc<dyn kontod::state::Clock>,
) -> AppState {
    let tokens = tokens();
    let vars = BTreeMap::from([
        ("KONTO_DATABASE_URL".to_owned(), url.to_owned()),
        ("KONTO_REVIEW_KEY".to_owned(), "ab".repeat(32)),
        ("KONTO_TOKENS".to_owned(), tokens.to_string()),
        ("KONTO_YEARS".to_owned(), "2026-2028".to_owned()),
        (
            "KONTO_CREDITORS".to_owned(),
            json!({ A: request()["seller"], "andere-gmbh": request()["seller"], NORD: nord_seller() })
                .to_string(),
        ),
        ("KONTO_SENDERS".to_owned(), senders().to_string()),
    ]);
    let mut vars = vars;
    for (k, v) in extra {
        vars.insert((*k).to_owned(), (*v).to_owned());
    }
    let store = Store::open(url).await.unwrap();
    AppState::with_clock(store, Config::from_vars(&vars).unwrap(), clock)
}

/// A kontod deciding by `policy` instead of the shipped one.
pub async fn service_with_policy(url: &str, policy: kontod::policy::Policy) -> Router {
    let (_, store) = service(url).await;
    let tokens = json!([
        { "sha256": Digest::of(TOKEN_A.as_bytes()).to_string(), "creditor": A, "actor": "clerk:anna" },
        { "sha256": Digest::of(TOKEN_B.as_bytes()).to_string(), "creditor": "andere-gmbh", "actor": "clerk:bob" },
    ]);
    let vars = BTreeMap::from([
        ("KONTO_DATABASE_URL".to_owned(), url.to_owned()),
        ("KONTO_REVIEW_KEY".to_owned(), "ab".repeat(32)),
        ("KONTO_TOKENS".to_owned(), tokens.to_string()),
        ("KONTO_YEARS".to_owned(), "2026-2028".to_owned()),
        (
            "KONTO_CREDITORS".to_owned(),
            json!({ A: request()["seller"], "andere-gmbh": request()["seller"] }).to_string(),
        ),
    ]);
    app(AppState::with_policy(
        store,
        Config::from_vars(&vars).unwrap(),
        std::sync::Arc::new(kontod::state::TestClock::new(
            time::OffsetDateTime::from_unix_timestamp(NOW).unwrap(),
        )),
        policy,
    ))
}

pub fn sqlite(dir: &tempfile::TempDir) -> String {
    format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("konto.db").display()
    )
}

/// Where the entity tag a change of `path` must name is read: an account's settings for its
/// payment, delivery and payout account, the holder for itself.
pub fn tag_source(method: &str, path: &str) -> Option<String> {
    if !matches!(method, "PUT" | "DELETE") {
        return None;
    }
    let (account, rest) = path.strip_prefix("/v1/accounts/")?.split_once('/')?;
    let rest = rest.split('?').next()?;
    let query = path
        .split_once('?')
        .map(|(_, q)| format!("?{q}"))
        .unwrap_or_default();
    match rest {
        "payment" | "delivery" | "payout-account" => {
            Some(format!("/v1/accounts/{account}/settings{query}"))
        }
        "holder" => Some(format!("/v1/accounts/{account}/holder{query}")),
        _ => None,
    }
}

/// The current `ETag` of `path`, read with `token`, if it has one.
pub async fn current_tag(app: &Router, path: &str, token: Option<&str>) -> Option<String> {
    let mut req = Request::get(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    response
        .headers()
        .get(header::ETAG)
        .map(|v| v.to_str().unwrap().to_owned())
}

/// A call as a well-behaved client makes it: a change of a conditional resource names the
/// tag it reads first (`tests/conditional.rs` sends the ill-behaved ones by hand).
pub async fn call(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> (StatusCode, Value, String) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(source) = tag_source(method, path)
        && let Some(tag) = current_tag(app, &source, token).await
    {
        req = req.header(header::IF_MATCH, tag);
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value, kind)
}

pub async fn as_(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Value {
    let (status, value, _) = call(app, method, path, Some(token), body).await;
    assert_eq!(status, StatusCode::OK, "{method} {path}: {value}");
    value
}

pub async fn ok(app: &Router, method: &str, path: &str, body: Option<&Value>) -> Value {
    as_(app, TOKEN_A, method, path, body).await
}

pub fn with(base: &Value, extra: &Value) -> Value {
    let mut out = base.clone();
    for (k, v) in extra.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

/// The producer delivers charges and sections, the clerk receives the Abschläge, reviews and
/// confirms January, receives 30 € and allocates it. Returns the confirmation body.
/// The household's holder body: the buyer, who agreed to bills by e-mail.
pub fn holder_body() -> Value {
    let mut buyer = request()["buyer"].clone();
    let fields = buyer.as_object_mut().unwrap();
    fields.remove("mandate");
    fields.remove("iban");
    fields.remove("electronic_address");
    json!({ "buyer": buyer })
}

/// The holder's choice of bills by e-mail, recorded by the clerk.
pub async fn email_delivery(app: &Router) {
    let body = json!({ "channel": "email", "address": request()["buyer"]["electronic_address"], "consent": true });
    let (status, value, _) = call(
        app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/delivery"),
        Some(TOKEN_A),
        Some(&body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
}

/// The holder's paper mandate, signed 02.11.2026, recorded by the clerk.
pub async fn paper_mandate(app: &Router) {
    let body = json!({
        "method": "direct_debit",
        "iban": request()["buyer"]["iban"],
        "account_holder": request()["buyer"]["name"],
        "signed": "2026-11-02",
    });
    let (status, value, _) = call(
        app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payment"),
        Some(TOKEN_A),
        Some(&body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
}

/// `holder` of `contracts` as the engine that signed them states it: `account-holder@1`, bills
/// by e-mail when the buyer has an address for them. The street is the first address line.
/// A buyer with a VAT ID as an organization, anyone else as a person.
fn party(buyer: &Value) -> Value {
    let name = buyer["name"].as_str().unwrap();
    if let Some(vat_id) = buyer.get("vat_id") {
        json!({ "kind": "organization", "name": name, "vat_id": vat_id })
    } else {
        let (given, family) = name.rsplit_once(' ').unwrap_or(("", name));
        json!({ "kind": "individual", "given_name": given, "family_name": family })
    }
}

pub fn stated(holder: &str, contracts: &[&str], buyer: &Value, valid_from: &str) -> Value {
    let (producer, id) = holder.split_once(":holder/").unwrap();
    let address = &buyer["address"];
    let mut doc = json!({
        "profile": "account-holder@1",
        "client_reference": format!("holder-{id}-{valid_from}"),
        "producer": producer,
        "holder": holder,
        "party": party(buyer),
        "contracts": contracts,
        "postal_address": {
            "street": address["lines"][0],
            "postal_code": address["post_code"],
            "city": address["city"],
            "country": address["country"],
        },
        "delivery": { "channel": "post" },
        "language": "de",
        "valid_from": valid_from,
    });
    if let Some(email) = buyer.get("electronic_address") {
        doc["contact"] = json!({ "email": email });
        doc["delivery"] = json!({ "channel": "email" });
    }
    doc
}

/// The household's holder as mako states it, and the paper mandate the clerk records.
pub async fn holder(app: &Router) {
    let doc = stated(
        "mako:holder/H-4711",
        &["mako:vertrag/V-77"],
        &request()["buyer"],
        "2026-12-01",
    );
    let path = format!("/v1/accounts/{ACCOUNT}/holder");
    as_(app, TOKEN_P, "POST", &path, Some(&doc)).await;
    paper_mandate(app).await;
}

pub async fn money_path(app: &Router) -> Value {
    holder(app).await;
    money_path_without_holder(app).await
}

/// Charges, sections and payments delivered; the January review, not yet confirmed.
pub async fn prepared_review(app: &Router) -> Value {
    holder(app).await;
    deliver_household(app).await;
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&january(), &json!({ "series": "R-2027" }))),
    )
    .await
}

async fn deliver_household(app: &Router) {
    // December's energy line comes again with January when December was billed first.
    let december = "/v1/bills/R-2026-000001";
    let charges = match call(app, "GET", december, Some(TOKEN_A), None).await.0 {
        StatusCode::OK => household_with(december_energy()),
        _ => rated(),
    };
    let (received, replayed) = deliver_rated(app, ACCOUNT, &charges).await;
    assert_eq!(received + replayed, 6);
    deliver_sections(app, &sections()).await;
    for payment in request()["payments"].as_array().unwrap() {
        ok(app, "POST", "/v1/payments", Some(payment)).await;
    }
}

/// The household money path with the holder already recorded.
pub async fn money_path_without_holder(app: &Router) -> Value {
    let confirm = seal_january(app).await;
    allocate_transfer(app).await;
    confirm
}

/// Deliver the household's January and seal it as R-2027-000001; returns the confirm body.
pub async fn seal_january(app: &Router) -> Value {
    deliver_household(app).await;
    let next = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(&january()),
    )
    .await;
    assert_eq!(
        (
            next["bill"]["computed"]["gross_total"].clone(),
            next["bill"]["computed"]["payable"].clone()
        ),
        (json!("187.71"), json!("27.71"))
    );
    let review = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/review"),
        Some(&with(&january(), &json!({ "series": "R-2027" }))),
    )
    .await;
    assert_eq!(
        review["number"],
        json!({ "series": "R-2027", "sequence": 1 })
    );
    let confirm = with(
        &january(),
        &json!({ "series": "R-2027", "number": review["number"], "review": review["review"] }),
    );
    let bill = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/confirm"),
        Some(&confirm),
    )
    .await;
    let c = &bill["computed"];
    assert_eq!(
        (
            c["net_total"].clone(),
            c["vat_total"].clone(),
            c["payable"].clone()
        ),
        (json!("159.09"), json!("28.62"), json!("27.71"))
    );
    confirm
}

/// A transfer of 30 € on 20.02.2027, allocated to January's open items.
async fn allocate_transfer(app: &Router) {
    let payment = json!({ "id": "p-3", "account": ACCOUNT, "creditor": A, "date": "2027-02-20", "description": "Überweisung", "amount": "30.00" });
    ok(app, "POST", "/v1/payments", Some(&payment)).await;
    let body = json!({ "payment": "p-3", "on": "2027-02-20" });
    let reviewed = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/review"),
        Some(&body),
    )
    .await;
    assert_eq!(
        reviewed["summary"],
        "27,71 € auf 3 offene Posten verteilt, 2,29 € bleiben als Guthaben."
    );
    let body = json!({ "payment": "p-3", "on": "2027-02-20", "review": reviewed["review"] });
    ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/allocations/confirm"),
        Some(&body),
    )
    .await;
}

/// Run the umbrella's `check.py` on `doc` as `profile`, when its checkout and `uv` exist;
/// silent otherwise.
#[expect(
    clippy::disallowed_methods,
    reason = "the umbrella's checker is a program"
)]
pub fn umbrella_check(profile: &str, doc: &Value) {
    use std::process::Command;
    let umbrella =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../open-utility-stack");
    let has_uv = Command::new("uv")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !umbrella.join("contracts/check.py").is_file() || !has_uv {
        return;
    }
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), doc.to_string()).unwrap();
    let out = Command::new("uv")
        .args(["run", "--quiet", "contracts/check.py", profile])
        .arg(file.path())
        .current_dir(&umbrella)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The payment outcomes in the feed the token reads.
pub async fn outcomes(app: &Router, token: &str) -> Vec<Value> {
    let filter = r#"[{"exact":{"dataschema":"urn:open-utility-stack:payment-outcome:1"}}]"#;
    let path = format!("/v1/feed?filter={}", urlencode(filter));
    let feed = as_(app, token, "GET", &path, None).await;
    feed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["data"].clone())
        .collect()
}

pub fn urlencode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
