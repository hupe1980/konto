//! ebicsd end to end: a kontod on a loopback port, ebics-kit's in-process test bank, and
//! every way an upload or a download can go wrong. Nothing is sent twice, nothing the bank
//! delivered is lost.

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use axum::Router;
use common::*;
use ebics_kit::hac::Status;
use ebics_kit::testbank::{Fault, TestBank};
use ebics_kit::{Btf, Client, Keys, KeysPkcs8, ReturnCode, SystemRng, Timestamp, btf};
use ebicsd::{Konto, Report};
use serde_json::{Value, json};

const OWN_IBAN: &str = "DE89370400440532013000";
const FOREIGN_IBAN: &str = "DE02120300000000202051";

/// An onboarded subscriber at a new test bank. Key generation is slow: one key set serves
/// every test.
fn bank() -> (TestBank, Client<TestBank>) {
    static PKCS8: OnceLock<KeysPkcs8> = OnceLock::new();
    let bank = TestBank::new();
    let subscriber = bank.subscriber("KONTO", "EBICSD").unwrap();
    let pkcs8 = PKCS8.get_or_init(|| Keys::generate(&subscriber).unwrap().to_pkcs8().unwrap());
    let keys = Keys::import(&subscriber, pkcs8, Timestamp::now(), &mut SystemRng).unwrap();
    let keyring = bank.onboard_with("KONTO", "EBICSD", keys).unwrap();
    let client = Client::with_transport(keyring.session().unwrap(), bank.clone());
    (bank, client)
}

/// kontod with a bank channel, served on a loopback port; its router and address.
async fn kontod(url: &str) -> (Router, String) {
    let tokens = tokens_with_bank();
    let (app, _, _) = service_with(url, &[("KONTO_TOKENS", &tokens)]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    (app, address)
}

/// The household's December bill collected on 03.03.2027: the run, its debit and amount.
async fn collected(app: &Router) -> (String, String, String) {
    seal_december(app).await;
    let body = json!({ "collection": "2027-03-03" });
    let review = ok(app, "POST", "/v1/debits/review", Some(&body)).await;
    let run = ok(
        app,
        "POST",
        "/v1/debits",
        Some(&with(&body, &json!({ "review": review["review"] }))),
    )
    .await;
    let debit = &run["debits"][0];
    (
        run["id"].as_str().unwrap().to_owned(),
        debit["id"].as_str().unwrap().to_owned(),
        debit["amount"].as_str().unwrap().to_owned(),
    )
}

/// One pass of ebicsd against `bank` and kontod at `address`, off the async runtime.
async fn pass(client: &mut Option<Client<TestBank>>, address: &str, dir: &Path) -> Report {
    let mut c = client.take().unwrap();
    let (address, dir) = (address.to_owned(), dir.to_owned());
    let (c, report) = tokio::task::spawn_blocking(move || {
        let konto = Konto::new(&address, TOKEN_BANK);
        let downloads: Vec<(String, Btf)> = vec![
            ("camt.053".into(), btf::de::CAMT_053),
            ("camt.054".into(), btf::de::CAMT_054),
        ];
        let report = ebicsd::once(&mut c, &konto, (&downloads, &dir, "20270301T090000Z"));
        (c, report)
    })
    .await
    .unwrap();
    *client = Some(c);
    report
}

async fn recover(address: &str) -> Vec<String> {
    let address = address.to_owned();
    tokio::task::spawn_blocking(move || ebicsd::recover(&Konto::new(&address, TOKEN_BANK)).unwrap())
        .await
        .unwrap()
}

async fn transmission(app: &Router, run: &str) -> Value {
    ok(app, "GET", &format!("/v1/debit-runs/{run}"), None).await["transmission"].clone()
}

/// The night's statement of `iban`, booking `entries` of `(end-to-end id, amount)`.
fn camt053(message: &str, iban: &str, entries: &[(&str, &str)]) -> Vec<u8> {
    let mut total = rust_decimal::Decimal::ZERO;
    let mut body = String::new();
    for (n, (e2e, amount)) in entries.iter().enumerate() {
        total += amount.parse::<rust_decimal::Decimal>().unwrap();
        let _ = write!(
            body,
            r#"<Ntry><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts><BookgDt><Dt>2027-03-03</Dt></BookgDt><ValDt><Dt>2027-03-03</Dt></ValDt><AcctSvcrRef>{message}-{n}</AcctSvcrRef><BkTxCd><Domn><Cd>PMNT</Cd><Fmly><Cd>RDDT</Cd><SubFmlyCd>ESDD</SubFmlyCd></Fmly></Domn></BkTxCd><NtryDtls><TxDtls><Refs><EndToEndId>{e2e}</EndToEndId></Refs><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd></TxDtls></NtryDtls></Ntry>"#
        );
    }
    let balance = |code: &str, amount: &str| {
        format!(
            r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2027-03-03</Dt></Dt></Bal>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><GrpHdr><MsgId>{message}</MsgId><CreDtTm>2027-03-04T06:00:00</CreDtTm></GrpHdr><Stmt><Id>{message}-1</Id><Acct><Id><IBAN>{iban}</IBAN></Id></Acct>{}{}{body}</Stmt></BkToCstmrStmt></Document>"#,
        balance("OPBD", "0.00"),
        balance("CLBD", &total.to_string()),
    )
    .into_bytes()
}

fn zip_of(files: &[&[u8]]) -> Vec<u8> {
    let names: Vec<String> = (0..files.len()).map(|n| format!("{n}.xml")).collect();
    let entries: Vec<(&str, &[u8])> = names
        .iter()
        .map(String::as_str)
        .zip(files.iter().copied())
        .collect();
    ebics_kit::testbank::zip(&entries)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads the quarantine ebicsd wrote"
)]
async fn a_run_reaches_the_bank_once_and_its_statement_books() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (run, debit, amount) = collected(&app).await;
    let (bank, client) = bank();
    let mut client = Some(client);

    assert_eq!(recover(&address).await, Vec::<String>::new());
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert!(report.problems.is_empty(), "{report:?}");
    let uploads = bank.uploads();
    assert_eq!(uploads.len(), 1);
    // Exactly the file kontod stored, as a SEPA core direct debit, under the bank's order id.
    let file = ok(&app, "GET", &format!("/v1/bank/outbox/{run}"), None).await;
    assert_eq!(file, Value::Null, "the file is XML, not JSON");
    assert_eq!(uploads[0].btf, btf::de::SDD_CORE);
    assert!(String::from_utf8_lossy(&uploads[0].data).contains(&debit));
    assert_eq!(
        report.sent,
        vec![(run.clone(), uploads[0].order_id.clone())]
    );
    let t = transmission(&app, &run).await;
    assert_eq!(
        (t["state"].as_str(), t["order_id"].as_str()),
        (Some("sent"), Some(uploads[0].order_id.as_str())),
        "{t}"
    );

    // Sent is final: the next pass sends nothing.
    let again = pass(&mut client, &address, quarantine.path()).await;
    assert!(
        again.sent.is_empty() && again.problems.is_empty(),
        "{again:?}"
    );
    assert_eq!(bank.uploads().len(), 1);

    // The night's statements in one ZIP: the collection books; another account's statement
    // is refused, kept in the quarantine, and the download is acknowledged.
    let ours = camt053("STMT-0303", OWN_IBAN, &[(&debit, &amount)]);
    let theirs = camt053("STMT-OTHER", FOREIGN_IBAN, &[("X-1", "1.00")]);
    bank.add_download(&btf::de::CAMT_053, zip_of(&[&ours, &theirs]));
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(
        (report.delivered, report.quarantined, report.acknowledged),
        (1, 1, 1),
        "{report:?}"
    );
    assert!(report.problems.is_empty(), "{report:?}");
    assert_eq!(bank.pending_downloads(), 0);
    let shown = ok(&app, "GET", &format!("/v1/debit-runs/{run}"), None).await;
    assert_eq!(shown["bank"]["state"], "booked", "{shown}");
    let kept: Vec<String> = std::fs::read_dir(quarantine.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    let why = std::fs::read_to_string(quarantine.path().join("20270301T090000Z-camt.053-0.json"))
        .unwrap();
    assert!(why.contains("statement_foreign"), "{why}");

    // A notification arrives as a plain file; the statement repeating it books nothing new.
    bank.add_download(&btf::de::CAMT_054, ours.clone());
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(
        (report.delivered, report.acknowledged),
        (1, 1),
        "{report:?}"
    );
}

/// A pass whose upload answer is lost and whose customer protocol is out of reach: the run
/// is left uncertain with the bank's order id.
async fn lost(
    app: &Router,
    address: &str,
    bank: &TestBank,
    client: &mut Option<Client<TestBank>>,
    dir: &Path,
) -> (String, String) {
    let (run, _, _) = collected(app).await;
    bank.inject_after(1, Fault::AnswerLost);
    bank.inject_after(2, Fault::ConnectionLost);
    let report = pass(client, address, dir).await;
    assert_eq!(
        (report.uncertain.clone(), report.sent.len()),
        (vec![run.clone()], 0),
        "{report:?}"
    );
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.starts_with("customer protocol")),
        "{report:?}"
    );
    let order = bank.uploads()[0].order_id.clone();
    let t = transmission(app, &run).await;
    assert_eq!(
        (t["state"].as_str(), t["order_id"].as_str()),
        (Some("uncertain"), Some(order.as_str())),
        "{t}"
    );
    assert!(
        t["reason"]
            .as_str()
            .unwrap()
            .starts_with("Die Antwort der Bank blieb aus"),
        "{t}"
    );
    (run, order)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_answer_is_settled_by_the_customer_protocol() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (bank, client) = bank();
    let mut client = Some(client);
    let (run, order) = lost(&app, &address, &bank, &mut client, quarantine.path()).await;

    // The next pass finds the file in the protocol: sent, never uploaded again.
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(
        report.sent,
        vec![(run.clone(), order.clone())],
        "{report:?}"
    );
    assert_eq!(bank.uploads().len(), 1);
    let t = transmission(&app, &run).await;
    assert_eq!(t["state"], "sent", "{t}");
    assert!(
        t["text_de"]
            .as_str()
            .unwrap()
            .contains(&format!("Auftrag {order}: laut Kundenprotokoll der Bank")),
        "{t}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_in_the_customer_protocol_settles_an_uncertain_run() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (bank, client) = bank();
    let mut client = Some(client);
    let (run, order) = lost(&app, &address, &bank, &mut client, quarantine.path()).await;

    assert!(bank.set_status(&order, Status::Rejected));
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(report.refused, vec![run.clone()], "{report:?}");
    let t = transmission(&app, &run).await;
    assert_eq!(t["state"], "refused", "{t}");
    assert!(
        t["reason"].as_str().unwrap().starts_with(&format!(
            "Laut Kundenprotokoll hat die Bank den Auftrag {order} abgelehnt"
        )),
        "{t}"
    );
    pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(bank.uploads().len(), 1, "a refused run waits for a clerk");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claim_left_by_a_stopped_ebicsd_waits_for_a_clerk() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (run, _, _) = collected(&app).await;
    let (bank, client) = bank();
    let mut client = Some(client);
    let digest =
        as_(&app, TOKEN_BANK, "GET", "/v1/bank/outbox", None).await["transmissions"][0]["digest"]
            .clone();
    as_(
        &app,
        TOKEN_BANK,
        "POST",
        &format!("/v1/bank/outbox/{run}/claim"),
        Some(&json!({ "digest": digest })),
    )
    .await;

    // Uncertain at the next start; the protocol does not list it, so it stays for a clerk.
    assert_eq!(recover(&address).await, vec![run.clone()]);
    pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(bank.uploads().len(), 0);
    assert_eq!(transmission(&app, &run).await["state"], "uncertain");
    let work = ok(&app, "GET", "/v1/worklist", None).await;
    assert!(
        work["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "transmission" && i["id"] == run.as_str()),
        "{work}"
    );

    // The clerk checked with the bank: not there. The next pass sends it, once.
    ok(
        &app,
        "POST",
        &format!("/v1/bank/outbox/{run}/requeue"),
        Some(&json!({ "reason": "Bei der Bank geprüft: nicht erhalten" })),
    )
    .await;
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(report.sent.len(), 1, "{report:?}");
    pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(bank.uploads().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bank_out_of_reach_or_refusing_sends_nothing_twice() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (run, _, _) = collected(&app).await;
    let (bank, client) = bank();
    let mut client = Some(client);

    // Nothing reached the bank: the run is open again and goes with the next pass.
    bank.inject(Fault::ConnectionLost);
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(report.unsent, vec![run.clone()], "{report:?}");
    assert_eq!(transmission(&app, &run).await["state"], "open");

    // The bank refuses it: it holds nothing, and a clerk decides.
    bank.inject_after(1, Fault::Business(ReturnCode::AMOUNT_CHECK_FAILED));
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(report.refused, vec![run.clone()], "{report:?}");
    let t = transmission(&app, &run).await;
    assert_eq!(t["state"], "refused", "{t}");
    assert!(
        t["reason"]
            .as_str()
            .unwrap()
            .starts_with("Die Bank hat den Auftrag abgelehnt"),
        "{t}"
    );
    pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(bank.uploads().len(), 0);

    ok(
        &app,
        "POST",
        &format!("/v1/bank/outbox/{run}/requeue"),
        Some(&json!({})),
    )
    .await;
    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(report.sent.len(), 1, "{report:?}");
    assert_eq!(bank.uploads().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_statement_waits_at_the_bank_while_kontod_is_down() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (app, address) = kontod(&sqlite(&db)).await;
    let (run, debit, amount) = collected(&app).await;
    let (bank, client) = bank();
    let mut client = Some(client);
    as_(
        &app,
        TOKEN_A,
        "POST",
        &format!("/v1/bank/outbox/{run}/sent"),
        Some(&json!({ "reason": "Von Hand" })),
    )
    .await;
    bank.add_download(
        &btf::de::CAMT_053,
        camt053("STMT-0303", OWN_IBAN, &[(&debit, &amount)]),
    );

    // A port nobody listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let report = pass(&mut client, &nowhere, quarantine.path()).await;
    assert_eq!(
        (report.delivered, report.acknowledged),
        (0, 0),
        "{report:?}"
    );
    assert_ne!(report.problems.len(), 0, "{report:?}");
    assert_eq!(bank.pending_downloads(), 1, "the bank delivers it again");

    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(
        (report.delivered, report.acknowledged),
        (1, 1),
        "{report:?}"
    );
    assert_eq!(bank.pending_downloads(), 0);
    assert_eq!(
        ok(&app, "GET", &format!("/v1/debit-runs/{run}"), None).await["bank"]["state"],
        "booked"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_names_what_works_and_what_does_not() {
    let db = tempfile::tempdir().unwrap();
    let (_, address) = kontod(&sqlite(&db)).await;
    let (bank, client) = bank();
    bank.add_download(&btf::de::CAMT_053, b"<Document/>".to_vec());
    let lines = tokio::task::spawn_blocking(move || {
        let mut client = client;
        let downloads = vec![
            ("camt.053".to_owned(), btf::de::CAMT_053),
            ("camt.054".to_owned(), btf::de::CAMT_054),
        ];
        let good = ebicsd::check(&mut client, &Konto::new(&address, TOKEN_BANK), &downloads);
        let bad = ebicsd::check(
            &mut client,
            &Konto::new(&address, "not-a-token"),
            &downloads[..1],
        );
        (good, bad)
    })
    .await
    .unwrap();
    let (good, bad) = lines;
    let failing: Vec<&String> = good.iter().filter(|(ok, _)| !ok).map(|(_, l)| l).collect();
    // The test bank offers camt.053 only: camt.054 is named as not permitted.
    assert_eq!(failing.len(), 1, "{good:?}");
    assert!(failing[0].contains("camt.054"), "{good:?}");
    assert!(
        good.iter()
            .any(|(ok, l)| *ok && l.starts_with("kontod: the outbox answers")),
        "{good:?}"
    );
    assert!(
        bad.iter().any(|(ok, l)| !ok && l.contains("401")),
        "{bad:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_zip_is_kept_whole_and_holds_nothing_back() {
    let db = tempfile::tempdir().unwrap();
    let quarantine = tempfile::tempdir().unwrap();
    let (_app, address) = kontod(&sqlite(&db)).await;
    let (bank, client) = bank();
    let mut client = Some(client);
    let mut damaged = zip_of(&[b"<Document/>"]);
    let crc = damaged.len() - 40;
    damaged[crc] ^= 0xFF;
    bank.add_download(&btf::de::CAMT_053, damaged);

    let report = pass(&mut client, &address, quarantine.path()).await;
    assert_eq!(
        (report.delivered, report.quarantined, report.acknowledged),
        (0, 1, 1),
        "{report:?}"
    );
    assert_eq!(bank.pending_downloads(), 0);
}
