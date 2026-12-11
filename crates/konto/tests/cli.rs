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
