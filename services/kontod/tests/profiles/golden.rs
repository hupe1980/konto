//! The golden bills: every case of `golden/corpus.json` is assembled from its inputs,
//! sealed, mapped to `bill@1` and digested, and every digest must be the recorded one. The
//! household bill is also the umbrella's `bill@1` example, byte for byte, and digests to the
//! umbrella's catalogue.

use konto_bill::{
    BillRequest, Buyer, Charge, InvoiceNumber, Line, PrecedingInvoice, Scope, Section, Seller,
    assemble, seal,
};
use konto_core::{AccountId, CreditorId, Period, SectionKey, day};
use kontod::profiles::rated::RatedCharge;
use kontod::profiles::{Context, digest, document};
use serde_json::Value;

const CORPUS: &str = include_str!("golden/corpus.json");

fn household() -> Value {
    serde_json::from_str(include_str!(
        "../../../../crates/konto-bill/tests/fixtures/household.json"
    ))
    .unwrap()
}

/// A vendored input by its file name.
fn input(name: &str) -> &'static str {
    match name {
        "rated-charge@1.example.json" => include_str!("fixtures/rated-charge@1.example.json"),
        "rated-charge@1.correction.example.json" => {
            include_str!("fixtures/rated-charge@1.correction.example.json")
        }
        "rated-charge@1.not-subject.example.json" => {
            include_str!("fixtures/rated-charge@1.not-subject.example.json")
        }
        "rated-charge@1.reverse-charge.example.json" => {
            include_str!("fixtures/rated-charge@1.reverse-charge.example.json")
        }
        other => panic!("the corpus names {other}, which is not vendored"),
    }
}

fn date(v: &Value) -> time::Date {
    day::parse(v.as_str().unwrap()).unwrap()
}

/// The household: the umbrella's example.
fn household_digest(context: &Context) -> String {
    let f = household();
    let request: BillRequest = serde_json::from_value(f["request"].clone()).unwrap();
    let number: InvoiceNumber = serde_json::from_value(f["number"].clone()).unwrap();
    let previous: InvoiceNumber = serde_json::from_value(f["previous"].clone()).unwrap();
    let doc = document(&seal(&request, number, Some(&previous)).unwrap(), context).unwrap();
    let example: Value =
        serde_json::from_str(include_str!("fixtures/bill@1.household.json")).unwrap();
    assert_eq!(doc, example, "konto's bill@1 is the umbrella's example");
    digest(&doc).unwrap()
}

/// The bills a document corrects: the corpus names lines as the engine does, konto with the
/// engine in front.
fn preceding(document: &Value) -> Vec<PrecedingInvoice> {
    let mut bills = document
        .get("preceding")
        .cloned()
        .unwrap_or(Value::Array(vec![]));
    for bill in bills.as_array_mut().unwrap() {
        for id in bill["charges"].as_array_mut().unwrap() {
            *id = Value::String(format!("mako:{}", id.as_str().unwrap()));
        }
    }
    serde_json::from_value(bills).unwrap()
}

/// The digest of every document of a case, in order.
fn digests(corpus: &Value, case: &Value) -> Vec<String> {
    let zone = corpus["zone"].as_str().unwrap();
    let context = Context {
        zone: zone.into(),
        ..Context::default()
    };
    let documents = case["documents"].as_array().unwrap();
    if case["name"] == "household" {
        return vec![household_digest(&context)];
    }
    let account = AccountId::new(corpus["account"].as_str().unwrap()).unwrap();
    let creditor = CreditorId::new(corpus["creditor"].as_str().unwrap()).unwrap();
    let f = household();
    let seller: Seller = serde_json::from_value(f["request"]["seller"].clone()).unwrap();
    let mut buyer: Buyer = serde_json::from_value(f["request"]["buyer"].clone()).unwrap();
    buyer.vat_id = case["buyer_vat_id"].as_str().map(str::to_owned);
    let mut charges: Vec<Charge> = case["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| {
            let rated: RatedCharge = serde_json::from_str(input(name.as_str().unwrap())).unwrap();
            rated
                .to_charge(Some(&account), creditor.clone(), Some("mako"))
                .unwrap()
                .charge
        })
        .collect();
    // Each correction takes its place in its line, as kontod gives it at delivery.
    let mut lines = std::collections::BTreeMap::new();
    for at in 0..charges.len() {
        let Some(original) = charges[at].corrects.clone() else {
            continue;
        };
        let line = lines
            .entry(original.clone())
            .or_insert_with(|| Line::of(charges.iter().find(|c| c.id == original).unwrap()));
        let step = line.apply(&charges[at]).unwrap();
        (charges[at].position, charges[at].reversal) = (Some(step.position), step.storno);
    }
    let sections: Vec<Section> = case["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| Section {
            key: SectionKey::new(s["key"].as_str().unwrap()).unwrap(),
            producer: "mako".into(),
            ordinal: u32::try_from(s["ordinal"].as_u64().unwrap()).unwrap(),
            title: s["title"].as_str().unwrap().into(),
            blocks: vec![],
            facts: vec![],
            legal_basis: vec![],
        })
        .collect();
    documents
        .iter()
        .map(|d| {
            let number: InvoiceNumber = serde_json::from_value(d["number"].clone()).unwrap();
            let previous = InvoiceNumber {
                series: number.series.clone(),
                sequence: number.sequence - 1,
            };
            let period = Period::new(date(&d["period"][0]), date(&d["period"][1])).unwrap();
            let scope: Scope = serde_json::from_value(d["scope"].clone()).unwrap();
            let preceding = preceding(d);
            let taken: Vec<Charge> = match d.get("charges") {
                Some(ids) => charges
                    .iter()
                    .filter(|c| {
                        ids.as_array()
                            .unwrap()
                            .iter()
                            .any(|i| c.id.as_str() == format!("mako:{}", i.as_str().unwrap()))
                    })
                    .cloned()
                    .collect(),
                None => charges.clone(),
            };
            let request = assemble(
                &account,
                &creditor,
                (period, None),
                date(&d["issue_date"]),
                date(&d["due_date"]),
                (&seller, &buyer),
                &taken,
                &sections,
                &[],
                (scope, &preceding),
            )
            .unwrap();
            let bill = seal(&request, number, Some(&previous)).unwrap();
            assert_eq!(
                bill.out_of_scope(),
                scope == Scope::OutOfScope,
                "{}: the document's kind",
                case["name"]
            );
            digest(&document(&bill, &context).unwrap()).unwrap()
        })
        .collect()
}

#[test]
fn every_golden_bill_reproduces_its_digest() {
    let corpus: Value = serde_json::from_str(CORPUS).unwrap();
    let mut wrong = Vec::new();
    for case in corpus["cases"].as_array().unwrap() {
        let recorded: Vec<&str> = case["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["digest"].as_str().unwrap())
            .collect();
        let made = digests(&corpus, case);
        if made != recorded {
            wrong.push(format!("{}: {made:?}", case["name"]));
        }
    }
    assert!(wrong.is_empty(), "digests differ:\n{}", wrong.join("\n"));
}
