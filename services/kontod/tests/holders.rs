//! The contract engine says who the bill goes to: from its day, once, for its own contracts;
//! what the customer chose in konto stays, another engine redirects nothing, and an erased
//! account stays erased.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::*;
use kontod::store::TABLES;
use serde_json::{Value, json};
use time::Duration;

const HOLDER: &str = "mako:holder/H-4711";
const CONTRACT: &str = "mako:vertrag/V-77";

fn path() -> String {
    format!("/v1/accounts/{ACCOUNT}/holder")
}

/// Erika at `street`, by post, from `day`.
fn at(street: &str, day: &str) -> Value {
    let mut buyer = request()["buyer"].clone();
    buyer.as_object_mut().unwrap().remove("electronic_address");
    buyer["address"]["lines"] = json!([street]);
    stated(HOLDER, &[CONTRACT], &buyer, day)
}

async fn say(app: &Router, token: &str, doc: &Value) -> (StatusCode, Value) {
    let (status, answer, _) = call(app, "POST", &path(), Some(token), Some(doc)).await;
    (status, answer)
}

fn kind(problem: &Value) -> &str {
    problem["type"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("urn:konto:refusal:")
}

async fn view(app: &Router) -> Value {
    ok(app, "GET", &path(), None).await
}

fn street(holder: &Value) -> &str {
    holder["buyer"]["address"]["lines"][0].as_str().unwrap()
}

/// January's preview: whom the bill names.
async fn billed_to(app: &Router) -> Value {
    let preview = ok(
        app,
        "POST",
        &format!("/v1/accounts/{ACCOUNT}/bills/preview"),
        Some(&january()),
    )
    .await;
    preview["bill"]["request"]["buyer"].clone()
}

/// The first bill needs nobody to type the customer in, and a move takes effect on its day.
async fn a_statement_applies_from_its_day_on(url: &str) {
    let (app, _, clock) = service_with(url, &[]).await; // 01.03.2027
    let first = stated(HOLDER, &[CONTRACT], &request()["buyer"], "2027-01-01");
    let (status, answer) = say(&app, TOKEN_P, &first).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer,
        json!({ "account": ACCOUNT, "holder": HOLDER, "use": "now", "valid_from": "2027-01-01", "delivery": "email" })
    );
    money_path_without_holder(&app).await;
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(bill["bill"]["request"]["buyer"]["name"], "Erika Mustermann");
    let sent = as_(&app, TOKEN_C, "GET", "/v1/deliveries", None).await;
    assert_eq!(sent["deliveries"][0]["channel"], "email", "{sent}");

    // She moves on 15.03.; the second notice of the same day counts, whatever came first.
    let move_ = at("Neue Gasse 9", "2027-03-15");
    let mut corrected = at("Neue Gasse 9a", "2027-03-15");
    corrected["client_reference"] = json!("a-2");
    for doc in [&move_, &corrected] {
        let (_, answer) = say(&app, TOKEN_P, doc).await;
        assert_eq!(answer["use"], "later", "{answer}");
    }
    let before = view(&app).await;
    assert_eq!(street(&before), "Musterstraße 4");
    assert_eq!(before["stated_by"]["holder"], HOLDER);
    assert_eq!(before["next"]["valid_from_de"], "15.03.2027");
    assert_eq!(street(&before["next"]), "Neue Gasse 9a");
    clock.advance(Duration::days(13));
    assert_eq!(street(&view(&app).await), "Musterstraße 4", "14.03.");
    clock.advance(Duration::days(1));
    let read = view(&app).await;
    assert_eq!(
        (street(&read), &read["next"]),
        ("Neue Gasse 9a", &Value::Null)
    );

    // An older statement that arrives late changes nothing.
    let mut late = at("Alte Gasse 1", "2027-02-01");
    late["client_reference"] = json!("late");
    assert_eq!(say(&app, TOKEN_P, &late).await.1["use"], "outdated");
    assert_eq!(street(&view(&app).await), "Neue Gasse 9a");
    // The sealed bill keeps the address it was sealed with.
    let bill = ok(&app, "GET", "/v1/bills/R-2027-000001", None).await;
    assert_eq!(
        bill["bill"]["request"]["buyer"]["address"]["lines"][0],
        "Musterstraße 4"
    );
}

/// Eight at once are one; other content under the reference is refused, here and for
/// another account.
async fn a_statement_is_kept_once_on(url: &str) {
    let (app, store) = service(url).await;
    let (second, _) = service(url).await;
    let doc = at("Musterstraße 4", "2027-01-01");
    let sent = (0..8).map(|i| {
        let (app, doc) = (if i % 2 == 0 { &app } else { &second }.clone(), doc.clone());
        tokio::spawn(async move { say(&app, TOKEN_P, &doc).await })
    });
    for sent in sent.collect::<Vec<_>>() {
        let (status, answer) = sent.await.unwrap();
        assert_eq!(
            (status, &answer["use"]),
            (StatusCode::OK, &json!("now")),
            "{answer}"
        );
    }
    assert_eq!(store.stated_contracts(A, ACCOUNT).await.unwrap().len(), 1);

    // Different ones at once are all kept, and the last received of the day is in use.
    let sent = (0..8).map(|i| {
        let app = if i % 2 == 0 { &app } else { &second }.clone();
        let mut doc = at(&format!("Neue Gasse {i}"), "2027-02-01");
        doc["client_reference"] = json!(format!("move-{i}"));
        tokio::spawn(async move { say(&app, TOKEN_P, &doc).await })
    });
    for sent in sent.collect::<Vec<_>>() {
        let (status, answer) = sent.await.unwrap();
        assert_eq!(
            (status, &answer["use"]),
            (StatusCode::OK, &json!("now")),
            "{answer}"
        );
    }
    assert_eq!(store.stated_contracts(A, ACCOUNT).await.unwrap().len(), 9);
    let held = view(&app).await;
    assert!(street(&held).starts_with("Neue Gasse"), "{held}");
    assert_eq!(held, view(&second).await);

    let mut other = doc.clone();
    other["postal_address"]["street"] = json!("Andere Straße 1");
    let (status, problem) = say(&app, TOKEN_P, &other).await;
    assert_eq!(
        (status, kind(&problem), &problem["subject"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "duplicate_id",
            &doc["client_reference"]
        )
    );
    let elsewhere = "/v1/accounts/VK-2/holder";
    let (status, _, _) = call(&app, "POST", elsewhere, Some(TOKEN_P), Some(&doc)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(view(&app).await, held);
}

/// Two engines on one account: the holder stated first leads, and no engine speaks for
/// another's contracts.
async fn no_engine_redirects_anothers_bills_on(url: &str) {
    let (app, store) = service(url).await;
    let mut foreign = at("Musterstraße 4", "2027-01-01");
    foreign["contracts"] = json!([CONTRACT, "telco:contract/C-1"]);
    let mut holder = at("Musterstraße 4", "2027-01-01");
    holder["holder"] = json!("telco:holder/K-1");
    let telcos = |street: &str, day: &str| {
        let mut buyer = request()["buyer"].clone();
        buyer["address"]["lines"] = json!([street]);
        stated("telco:holder/K-1", &["telco:contract/C-1"], &buyer, day)
    };
    for (token, doc) in [
        (TOKEN_P, &foreign),
        (TOKEN_P, &holder),
        (TOKEN_P, &telcos("Falsche Gasse 1", "2027-01-01")),
    ] {
        let (status, problem) = say(&app, token, doc).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::FORBIDDEN, "foreign_contract"),
            "{problem}"
        );
    }
    // A feed that speaks for no engine states no holder, and nobody else does.
    for token in [TOKEN_FEED, TOKEN_C, TOKEN_PORTAL, TOKEN_ACCOUNTING] {
        let (status, problem) = say(&app, token, &at("Musterstraße 4", "2027-01-01")).await;
        assert_eq!(
            (status, kind(&problem)),
            (StatusCode::FORBIDDEN, "role_forbidden"),
            "{token}"
        );
    }
    assert_eq!(
        store.stated_contracts(A, ACCOUNT).await.unwrap(),
        Vec::<String>::new()
    );

    say(&app, TOKEN_P, &at("Musterstraße 4", "2027-01-01")).await;
    let (_, answer) = say(&app, TOKEN_TELCO, &telcos("Falsche Gasse 1", "2027-02-01")).await;
    assert_eq!(answer["use"], "other_holder", "{answer}");
    let read = view(&app).await;
    assert_eq!(
        (street(&read), &read["next"]),
        ("Musterstraße 4", &Value::Null)
    );

    // Only the creditor's clerk reads it.
    for (token, status) in [
        (TOKEN_B, StatusCode::NOT_FOUND),
        (TOKEN_P, StatusCode::FORBIDDEN),
        (TOKEN_C, StatusCode::FORBIDDEN),
        (TOKEN_PORTAL, StatusCode::FORBIDDEN),
    ] {
        let read = call(&app, "GET", &path(), Some(token), None).await;
        assert_eq!(read.0, status, "{token}");
    }
}

/// A clerk's entry is taken over with its self-billing agreement and Leitweg-ID; the delivery
/// chosen in konto stays with its address.
async fn what_konto_knows_better_stays_on(url: &str) {
    let (app, _) = service(url).await;
    let mut entered = holder_body();
    entered["buyer"]["leitweg_id"] = json!("991-12345-67");
    entered["self_billing"] = json!({ "agreed_on": "2026-09-15", "vat_id": "DE987654321" });
    ok(&app, "PUT", &path(), Some(&entered)).await;
    // Nobody chose a delivery yet, so the engine's counts.
    let mut buyer = request()["buyer"].clone();
    buyer["electronic_address"] = json!("vom-vertrag@example.de");
    let mut doc = stated(HOLDER, &[CONTRACT], &buyer, "2027-01-01");
    assert_eq!(say(&app, TOKEN_P, &doc).await.1["delivery"], "email");
    let read = view(&app).await;
    assert_eq!(
        read["buyer"]["electronic_address"],
        "vom-vertrag@example.de"
    );
    assert_eq!(read["buyer"]["leitweg_id"], "991-12345-67");
    assert_eq!(read["self_billing"]["agreed_on"], "2026-09-15");

    // A clerk's correction is the clerk's: a repeat of the statement leaves it, the next one
    // replaces it.
    assert_eq!(read["stated_by"]["holder"], HOLDER);
    let mut corrected = json!({ "buyer": read["buyer"], "self_billing": read["self_billing"] });
    corrected["buyer"]["electronic_address"].take();
    corrected["buyer"]["name"] = json!("Erika Muster-Mann");
    ok(&app, "PUT", &path(), Some(&corrected)).await;
    say(&app, TOKEN_P, &doc).await;
    let read = view(&app).await;
    assert_eq!(
        (&read["buyer"]["name"], &read["stated_by"]),
        (&json!("Erika Muster-Mann"), &Value::Null)
    );

    email_delivery(&app).await;
    doc = at("Neue Gasse 9", "2027-02-01");
    let (_, answer) = say(&app, TOKEN_P, &doc).await;
    assert_eq!(
        (&answer["use"], &answer["delivery"]),
        (&json!("now"), &json!("email"))
    );
    let read = view(&app).await;
    assert_eq!(street(&read), "Neue Gasse 9");
    assert_eq!(read["stated_by"]["holder"], HOLDER);
    assert_eq!(
        read["buyer"]["electronic_address"],
        request()["buyer"]["electronic_address"]
    );
    // The change log says who.
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    assert_eq!(settings["changes"][0]["actor"], "engine:mako", "{settings}");
}

/// The erasure takes the statements and names their contracts; a late repeat is refused.
async fn an_erased_holder_does_not_return_on(url: &str) {
    let (app, store) = service(url).await;
    let doc = at("Musterstraße 4", "2027-01-01");
    say(&app, TOKEN_P, &doc).await;
    say(&app, TOKEN_P, &at("Neue Gasse 9", "2027-09-01")).await;
    let erasure = format!("/v1/accounts/{ACCOUNT}/erasure");
    let (status, erased, _) = call(
        &app,
        "POST",
        &erasure,
        Some(TOKEN_A),
        Some(&json!({ "basis": "request" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{erased}");
    assert!(erased.to_string().contains(CONTRACT), "{erased}");
    assert_eq!(
        store.stated_contracts(A, ACCOUNT).await.unwrap(),
        Vec::<String>::new()
    );
    for doc in [doc, at("Neue Gasse 9", "2027-10-01")] {
        assert_eq!(say(&app, TOKEN_P, &doc).await.0, StatusCode::NOT_FOUND);
    }
    let read = call(&app, "GET", &path(), Some(TOKEN_A), None).await;
    assert_eq!(read.0, StatusCode::NOT_FOUND);
}

/// The bill of the day names the holder of the day.
async fn a_bill_names_the_holder_of_its_day_on(url: &str) {
    let (app, _, clock) = service_with(url, &[]).await;
    say(&app, TOKEN_P, &at("Musterstraße 4", "2027-01-01")).await;
    say(&app, TOKEN_P, &at("Neue Gasse 9", "2027-03-02")).await;
    deliver_rated(&app, ACCOUNT, &january_charges_alone()).await;
    deliver_sections(&app, &sections()).await;
    assert_eq!(
        billed_to(&app).await["address"]["lines"][0],
        "Musterstraße 4"
    );
    clock.advance(Duration::days(1));
    assert_eq!(billed_to(&app).await["address"]["lines"][0], "Neue Gasse 9");
}

/// A business in Germany gets an e-invoice on every route: over PEPPOL as XRechnung in UBL,
/// asked for post by e-mail, and without either it is refused; a person keeps paper.
async fn a_business_never_gets_paper_alone_on(url: &str) {
    let (app, _, _) = service_with(url, &[]).await;
    let mut buyer = request()["buyer"].clone();
    buyer["name"] = json!("Bäckerei Korn GmbH");
    buyer["vat_id"] = json!("DE987654321");
    buyer.as_object_mut().unwrap().remove("electronic_address");
    let paper = stated(HOLDER, &[CONTRACT], &buyer, "2027-01-01");
    let (status, problem) = say(&app, TOKEN_P, &paper).await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "einvoice_route_missing"),
        "{problem}"
    );
    let mut wrong = paper.clone();
    wrong["delivery"] = json!({ "channel": "peppol", "peppol_id": "9958:991-01234-56" });
    let (status, problem) = say(&app, TOKEN_P, &wrong).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    assert!(
        problem["detail"].as_str().unwrap().contains("0204"),
        "{problem}"
    );

    let mut by_post = paper.clone();
    by_post["client_reference"] = json!("holder-post-with-mail");
    by_post["contact"] = json!({ "email": "rechnung@korn.example" });
    let (status, answer) = say(&app, TOKEN_P, &by_post).await;
    assert_eq!(
        (status, &answer["delivery"]),
        (StatusCode::OK, &json!("email")),
        "{answer}"
    );

    let mut peppol = paper.clone();
    peppol["client_reference"] = json!("holder-peppol");
    peppol["delivery"] = json!({ "channel": "peppol", "peppol_id": "0088:4012345000009" });
    let (status, answer) = say(&app, TOKEN_P, &peppol).await;
    assert_eq!(
        (status, &answer["delivery"]),
        (StatusCode::OK, &json!("peppol")),
        "{answer}"
    );
    let read = view(&app).await;
    assert_eq!(read["buyer"]["peppol_id"], "0088:4012345000009", "{read}");
    assert_eq!(read["buyer"]["business"], true, "{read}");

    // The clerk cannot put it back on paper.
    let (status, problem, _) = call(
        &app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/delivery"),
        Some(TOKEN_A),
        Some(&json!({ "channel": "post" })),
    )
    .await;
    assert_eq!(
        (status, kind(&problem)),
        (StatusCode::UNPROCESSABLE_ENTITY, "einvoice_route_missing"),
        "{problem}"
    );

    money_path_without_holder(&app).await;
    let sent = as_(&app, TOKEN_C, "GET", "/v1/deliveries", None).await;
    let first = &sent["deliveries"][0];
    assert_eq!(
        (&first["channel"], &first["address"], &first["document"]),
        (
            &json!("peppol"),
            &json!("0088:4012345000009"),
            &json!("xrechnung-ubl")
        ),
        "{sent}"
    );
}

/// A delivery changed in konto goes back to the engine whose statement leads the account, as
/// its own statement with konto as producer; another engine hears nothing.
async fn a_change_in_konto_goes_back_to_the_engine_on(url: &str) {
    let (app, _, _) = service_with(url, &[]).await;
    let delivery = format!("/v1/accounts/{ACCOUNT}/delivery");
    let by_mail = json!({ "channel": "email", "address": "erika@example.de", "consent": true });
    let changed = |feed: &Value| -> Vec<Value> {
        feed["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["type"] == "de.konto.holder.changed")
            .map(|e| e["data"].clone())
            .collect()
    };

    // A holder a clerk typed in has no engine to tell.
    ok(&app, "PUT", &path(), Some(&holder_body())).await;
    ok(&app, "PUT", &delivery, Some(&by_mail)).await;
    let feed = as_(&app, TOKEN_P, "GET", "/v1/feed", None).await;
    assert_eq!(changed(&feed).len(), 0, "{feed}");

    say(&app, TOKEN_P, &at("Musterstraße 4", "2027-01-01")).await;
    ok(&app, "PUT", &delivery, Some(&by_mail)).await;
    let feed = as_(&app, TOKEN_P, "GET", "/v1/feed", None).await;
    let told = changed(&feed);
    assert_eq!(told.len(), 1, "{feed}");
    let doc = &told[0];
    assert_eq!(
        (&doc["producer"], &doc["holder"], &doc["contracts"]),
        (&json!("konto"), &json!(HOLDER), &json!([CONTRACT]))
    );
    assert_eq!(
        (&doc["delivery"]["channel"], &doc["contact"]["email"]),
        (&json!("email"), &json!("erika@example.de"))
    );
    // The day of the change is the day the holder agreed [UStG § 14 Abs. 1 Satz 5].
    assert!(doc["delivery"]["consented_on"].is_string(), "{doc}");
    assert_eq!(doc["postal_address"]["street"], "Musterstraße 4");
    umbrella_check("account-holder@1", doc);
    let telco = as_(&app, TOKEN_TELCO, "GET", "/v1/feed", None).await;
    assert_eq!(changed(&telco).len(), 0, "{telco}");

    // Back to post.
    ok(&app, "PUT", &delivery, Some(&json!({ "channel": "post" }))).await;
    let feed = as_(&app, TOKEN_P, "GET", "/v1/feed", None).await;
    let told = changed(&feed);
    assert_eq!(told[1]["delivery"], json!({ "channel": "post" }));
    umbrella_check("account-holder@1", &told[1]);
}

/// A sender with one name field states it whole; the bill names it as given, and the day the
/// holder agreed to e-mail is kept. A refusal names the member that is wrong.
async fn a_whole_name_and_its_consent_on(url: &str) {
    let (app, _, _) = service_with(url, &[]).await;
    let mut buyer = request()["buyer"].clone();
    buyer["electronic_address"] = json!("erika@example.de");
    let mut doc = stated(HOLDER, &[CONTRACT], &buyer, "2027-01-01");
    doc["party"] = json!({ "kind": "individual", "full_name": " Erika  Mustermann " });
    doc["delivery"]["consented_on"] = json!("2026-11-28");
    let (status, answer) = say(&app, TOKEN_P, &doc).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    deliver_rated(&app, ACCOUNT, &january_charges_alone()).await;
    deliver_sections(&app, &sections()).await;
    assert_eq!(billed_to(&app).await["name"], "Erika  Mustermann");
    let settings = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/settings"),
        None,
    )
    .await;
    assert_eq!(settings["delivery"]["consent"], "2026-11-28", "{settings}");

    let refused = |doc: Value| {
        let app = app.clone();
        async move {
            let (status, problem) = say(&app, TOKEN_P, &doc).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
            assert_eq!(kind(&problem), "document_invalid", "{problem}");
            problem["detail"].as_str().unwrap().to_owned()
        }
    };
    let mut unknown = doc.clone();
    unknown["party"]["nickname"] = json!("Eri");
    assert!(
        refused(unknown)
            .await
            .contains("party: unknown field `nickname`")
    );
    let mut both = doc.clone();
    both["party"]["given_name"] = json!("Erika");
    assert!(refused(both).await.contains("party: "));
    let mut later = doc.clone();
    later["delivery"]["consented_on"] = json!("2099-01-01");
    assert!(refused(later).await.contains("delivery.consented_on"));
    let mut by_post = doc;
    by_post["delivery"] = json!({ "channel": "post", "consented_on": "2026-11-28" });
    assert!(refused(by_post).await.contains("delivery.consented_on"));
}

fn january_charges_alone() -> Value {
    let mut charges = january_charges();
    charges
        .as_array_mut()
        .unwrap()
        .retain(|c| c.get("corrects").is_none());
    charges
}

macro_rules! scenarios {
    ($($name:ident => $on:ident),+ $(,)?) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let dir = tempfile::tempdir().unwrap();
            $on(&sqlite(&dir)).await;
        }
    )+

    /// Every scenario on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database; each
    /// starts from empty tables.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[expect(
        clippy::disallowed_methods,
        reason = "the database for this test comes from the environment"
    )]
    async fn the_holder_on_postgres() {
        let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
            eprintln!("KONTO_TEST_POSTGRES not set: skipped");
            return;
        };
        $(
            empty(&url).await;
            $on(&url).await;
        )+
    }};
}

async fn empty(url: &str) {
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(url).await.unwrap();
    for table in TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;
}

scenarios! {
    a_statement_applies_from_its_day => a_statement_applies_from_its_day_on,
    a_statement_is_kept_once => a_statement_is_kept_once_on,
    no_engine_redirects_anothers_bills => no_engine_redirects_anothers_bills_on,
    what_konto_knows_better_stays => what_konto_knows_better_stays_on,
    an_erased_holder_does_not_return => an_erased_holder_does_not_return_on,
    a_bill_names_the_holder_of_its_day => a_bill_names_the_holder_of_its_day_on,
    a_business_never_gets_paper_alone => a_business_never_gets_paper_alone_on,
    a_change_in_konto_goes_back_to_the_engine => a_change_in_konto_goes_back_to_the_engine_on,
    a_whole_name_and_its_consent => a_whole_name_and_its_consent_on,
}
