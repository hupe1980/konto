//! The `konto` binary as a user runs it.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests run the binary and hand it files, as a user does"
)]

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

fn konto(args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_konto"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(bytes) = stdin {
        child.stdin.take().unwrap().write_all(bytes).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn example(dir: &tempfile::TempDir, name: &str, args: &[&str]) -> std::path::PathBuf {
    let out = konto(&[&["example"], args].concat(), None);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let path = dir.path().join(name);
    std::fs::write(&path, &out.stdout).unwrap();
    path
}

#[test]
fn the_example_checks_on_the_cent() {
    let dir = tempfile::tempdir().unwrap();
    let bill = example(&dir, "bill.json", &[]);
    let out = konto(&["check", bill.to_str().unwrap()], None);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "Stimmt auf den Cent.\n");
}

#[test]
fn a_changed_line_is_named_and_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    let bill = example(&dir, "bill.json", &[]);
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&bill).unwrap()).unwrap();
    value["computed"]["sections"][0]["lines"][0]["net"] = serde_json::json!("1.00");
    let forged = serde_json::to_vec(&value).unwrap();
    let out = konto(&["check", "-", "--json"], Some(&forged));
    assert_eq!(out.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["matches"], false);
    assert!(
        answer["message"]
            .as_str()
            .unwrap()
            .starts_with("Abweichung bei"),
        "{answer}"
    );
}

#[test]
fn kontods_answer_is_read_like_the_bill() {
    let dir = tempfile::tempdir().unwrap();
    let bill = example(&dir, "bill.json", &[]);
    let inner: serde_json::Value = serde_json::from_slice(&std::fs::read(&bill).unwrap()).unwrap();
    let answer =
        serde_json::json!({ "bill": inner, "matches": true, "message": "Stimmt auf den Cent." });
    let out = konto(&["check", "-"], Some(answer.to_string().as_bytes()));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

#[test]
fn what_is_not_a_bill_exits_2_with_a_reason() {
    for input in [&b"kaputt"[..], b"{\"bill\": 1}"] {
        let out = konto(&["check", "-"], Some(input));
        assert_eq!(out.status.code(), Some(2));
        assert!(
            text(&out.stderr).starts_with("konto: -: not"),
            "{}",
            text(&out.stderr)
        );
    }
    let out = konto(&["check", "/nonexistent/bill.json"], None);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn render_writes_every_document() {
    let dir = tempfile::tempdir().unwrap();
    let bill = example(&dir, "bill.json", &["--transfer"]);
    let pdf = dir.path().join("rechnung.pdf");
    let out = konto(
        &[
            "render",
            bill.to_str().unwrap(),
            "--output",
            pdf.to_str().unwrap(),
        ],
        None,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let bytes = std::fs::read(&pdf).unwrap();
    let invoice = en16931_formats::read(&bytes).unwrap().invoice;
    assert_eq!(invoice.totals.due.to_string(), "27.71");
    for (format, needle) in [
        ("cii", "CrossIndustryInvoice"),
        ("ubl", "<Invoice"),
        ("html", "<h1>Rechnung R-2027-000042</h1>"),
    ] {
        let out = konto(&["render", bill.to_str().unwrap(), "-f", format], None);
        assert!(out.status.success(), "{format}: {}", text(&out.stderr));
        assert!(text(&out.stdout).contains(needle), "{format}");
    }
}

#[test]
fn diff_explains_the_change() {
    let dir = tempfile::tempdir().unwrap();
    let older = example(&dir, "older.json", &[]);
    let newer = example(&dir, "newer.json", &["--transfer"]);
    let out = konto(
        &["diff", older.to_str().unwrap(), newer.to_str().unwrap()],
        None,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).starts_with("Der Rechnungsbetrag ist gleich hoch"),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn the_example_is_the_household_test_vector() {
    assert_eq!(
        include_str!("../data/household.json"),
        include_str!("../../konto-bill/tests/fixtures/household.json"),
        "crates/konto/data/household.json must stay a copy of konto-bill's fixture"
    );
}

#[test]
fn a_line_is_followed_through_its_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/evidence.json"
    ))
    .unwrap();
    let file = |name: &str, value: &serde_json::Value| {
        let path = dir.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let case = &cases["correction"];
    let bill = file("bill.json", &case["bill"]);
    let good = file("good.json", &case["evidence"]);
    let out = konto(&["check", &bill, "--evidence", &good], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains(
        "solar-10-korrektur: −0,06 kWh Änderung in 1 Viertelstunde: Nachweise unverändert"
    ));

    // The first bill's line is not on this bill, whatever the file is called.
    let other = file("other.json", &cases["first"]["evidence"]);
    let out = konto(
        &[
            "check",
            &bill,
            "--evidence",
            &good,
            "--evidence",
            &other,
            "--json",
        ],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["evidence"][0]["matches"], true);
    assert_eq!(answer["evidence"][1]["refusal"]["kind"], "evidence_foreign");
}

const HANDOVER: &str = include_str!("fixtures/handover.json");

#[test]
fn an_uebergabe_is_checked_offline() {
    let out = konto(&["check", "-"], Some(HANDOVER.as_bytes()));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    assert!(said.starts_with("Stimmt: Übergabe 1, "), "{said}");
    assert!(
        said.contains("Geprüft ist der Inhalt, nicht die Herkunft"),
        "{said}"
    );

    // kontod's answer carries the Übergabe under `handover`.
    let inner: serde_json::Value = serde_json::from_str(HANDOVER).unwrap();
    let answer =
        serde_json::json!({ "number": 1, "status": "posted", "postings": 4, "handover": inner });
    let out = konto(
        &["check", "-", "--json"],
        Some(answer.to_string().as_bytes()),
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let checked: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(checked["checked"]["digest"], inner["digest"]);
}

/// A file changed consistently, digest recomputed, still checks: the check proves
/// consistency, and the digest it prints differs from the one kontod holds.
#[test]
fn a_consistent_forgery_checks_but_shows_another_digest() {
    let mut forged: konto_ledger::handover::Handover = serde_json::from_str(HANDOVER).unwrap();
    let original = forged.digest.to_string();
    forged.cut_at = "2027-02-06T18:00:00Z".into();
    forged.digest = forged.content_digest();
    let out = konto(
        &["check", "-"],
        Some(serde_json::to_string(&forged).unwrap().as_bytes()),
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    assert!(said.contains("nicht die Herkunft"), "{said}");
    assert!(
        said.contains(&format!("Prüfsumme: {}", forged.digest)),
        "{said}"
    );
    assert!(!said.contains(&original), "{said}");
    assert!(said.contains(&forged.root), "{said}");
}

#[test]
fn a_changed_uebergabe_exits_1_naming_the_difference() {
    let mut value: serde_json::Value = serde_json::from_str(HANDOVER).unwrap();
    value["documents"][0]["amount"] = serde_json::json!("50.01");
    let out = konto(&["check", "-"], Some(value.to_string().as_bytes()));
    assert_eq!(out.status.code(), Some(1));
    assert!(
        !text(&out.stdout).starts_with("Stimmt"),
        "{}",
        text(&out.stdout)
    );

    // Only the digest changed: the content no longer says what was signed off.
    let mut value: serde_json::Value = serde_json::from_str(HANDOVER).unwrap();
    value["digest"] = serde_json::json!("0".repeat(64));
    let out = konto(
        &["check", "-", "--json"],
        Some(value.to_string().as_bytes()),
    );
    assert_eq!(out.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["matches"], false);

    let out = konto(
        &["check", "-", "--evidence", "x.json"],
        Some(HANDOVER.as_bytes()),
    );
    assert_eq!(out.status.code(), Some(2));
}

/// January of the fixture as DATEV renders it, written to `dir`.
fn january_batch(dir: &tempfile::TempDir) -> (std::path::PathBuf, Vec<u8>) {
    use konto_ledger::extf::{Lines, Lock, Settings, render};
    let handover: konto_ledger::handover::Handover = serde_json::from_str(HANDOVER).unwrap();
    let settings = Settings {
        adviser: 29_098,
        client: 55_003,
        fiscal_year_start: 1,
        account_length: 4,
        lock: Lock::Open,
        chart: None,
    };
    let bytes = render(
        &handover,
        &settings,
        2027,
        time::Month::January,
        Lines::Postings,
    )
    .unwrap()
    .unwrap();
    let path = dir.path().join("EXTF_sw_Uebergabe-1_2027-01.csv");
    std::fs::write(&path, &bytes).unwrap();
    (path, bytes)
}

#[test]
fn a_datev_batch_is_compared_with_its_uebergabe() {
    let dir = tempfile::tempdir().unwrap();
    let (batch, bytes) = january_batch(&dir);
    let out = konto(
        &["check", "-", "--datev", batch.to_str().unwrap()],
        Some(HANDOVER.as_bytes()),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let said = text(&out.stdout);
    assert!(
        said.contains("EXTF_sw_Uebergabe-1_2027-01.csv: Stimmt mit Übergabe 1 überein"),
        "{said}"
    );
    assert!(said.contains("01.01.2027 bis 31.01.2027"), "{said}");

    // One amount changed by a cent, still a valid batch: both of its accounts are named.
    let changed = String::from_utf8_lossy(&bytes).replacen("50,00", "50,01", 1);
    assert_ne!(changed.as_bytes(), &bytes[..]);
    let forged = dir.path().join("EXTF_forged.csv");
    std::fs::write(&forged, changed.as_bytes()).unwrap();
    let out = konto(
        &["check", "-", "--datev", forged.to_str().unwrap(), "--json"],
        Some(HANDOVER.as_bytes()),
    );
    assert_eq!(out.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer["matches"], false);
    let accounts: Vec<_> = answer["datev"][0]["comparison"]["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["account"].clone())
        .collect();
    assert_eq!(accounts, [serde_json::json!(1360), serde_json::json!(1400)]);

    // Not a batch at all, and a batch beside a bill.
    let fixture = dir.path().join("handover.json");
    std::fs::write(&fixture, HANDOVER).unwrap();
    let out = konto(
        &["check", "-", "--datev", fixture.to_str().unwrap()],
        Some(HANDOVER.as_bytes()),
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("not a DATEV booking batch"),
        "{}",
        text(&out.stderr)
    );
    let bill = example(&dir, "bill.json", &[]);
    let out = konto(
        &[
            "check",
            bill.to_str().unwrap(),
            "--datev",
            batch.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(out.status.code(), Some(2));
}
