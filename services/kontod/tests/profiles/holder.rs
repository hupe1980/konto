//! The umbrella's `account-holder@1` examples become a buyer; its invalid cases are refused.

use konto_core::RefusalKind;
use kontod::profiles::holder::receive;
use serde_json::Value;

const EXAMPLE: &str = include_str!("fixtures/account-holder@1.example.json");
const ORGANIZATION: &str = include_str!("fixtures/account-holder@1.organization.example.json");
const INVALID: &str = include_str!("fixtures/account-holder@1.invalid.json");

fn example() -> Value {
    serde_json::from_str(EXAMPLE).unwrap()
}

#[test]
fn the_examples_become_buyers() {
    let person = receive(&example(), "mako").unwrap();
    assert_eq!(person.buyer.name, "Erika Mustermann");
    assert_eq!(person.buyer.address.lines, ["Lindenstraße 12"]);
    assert_eq!(
        person.buyer.electronic_address.as_deref(),
        Some("erika.mustermann@example.org")
    );
    assert_eq!(person.contracts, ["mako:vertrag/V-77"]);

    // Paper goes to the billing address; PEPPOL's participant is the Leitweg-ID.
    let company = receive(&serde_json::from_str(ORGANIZATION).unwrap(), "telco").unwrap();
    assert_eq!(company.buyer.name, "Muster Bau GmbH");
    assert_eq!(
        company.buyer.address.lines,
        ["Postfach 1234", "z. Hd. Buchhaltung"]
    );
    assert_eq!(company.buyer.vat_id.as_deref(), Some("DE123456789"));
    assert_eq!(company.buyer.leitweg_id.as_deref(), Some("991-12345-67"));
    assert_eq!(company.buyer.electronic_address, None);
}

#[test]
fn the_invalid_cases_are_refused() {
    let cases: Vec<Value> = serde_json::from_str(INVALID).unwrap();
    assert!(cases.len() > 10);
    for case in cases {
        let mut doc = example();
        for member in case["drop"].as_array().into_iter().flatten() {
            doc.as_object_mut()
                .unwrap()
                .remove(member.as_str().unwrap());
        }
        for (member, value) in case["set"].as_object().into_iter().flatten() {
            doc[member] = value.clone();
        }
        assert!(receive(&doc, "mako").is_err(), "{}", case["why"]);
    }
}

#[test]
fn an_engine_states_its_own_holders_only() {
    let kind = |doc: &Value, engine: &str| receive(doc, engine).unwrap_err().kind;
    assert_eq!(kind(&example(), "telco"), RefusalKind::ForeignContract);
    let mut contract = example();
    contract["holder"] = "mako:vertrag/V-77".into();
    assert_eq!(kind(&contract, "mako"), RefusalKind::DocumentInvalid);
    let mut control = example();
    control["party"]["family_name"] = "Muster\nmann".into();
    assert_eq!(kind(&control, "mako"), RefusalKind::DocumentInvalid);
}

/// telco keeps one name field: the bill names it as given, after a title.
#[test]
fn a_whole_name_is_taken_as_given() {
    let mut doc = example();
    doc["party"] = serde_json::json!({ "kind": "individual", "full_name": "Erika Mustermann" });
    assert_eq!(
        receive(&doc, "mako").unwrap().buyer.name,
        "Erika Mustermann"
    );
    doc["party"]["title"] = "Dr.".into();
    assert_eq!(
        receive(&doc, "mako").unwrap().buyer.name,
        "Dr. Erika Mustermann"
    );

    let refused = |doc: &Value| {
        let r = receive(doc, "mako").unwrap_err();
        assert_eq!(r.kind, RefusalKind::DocumentInvalid, "{r}");
        r.message
    };
    let mut both = doc.clone();
    both["party"]["family_name"] = "Mustermann".into();
    assert!(refused(&both).starts_with("party: "));
    let mut neither = doc.clone();
    neither["party"]
        .as_object_mut()
        .unwrap()
        .remove("full_name");
    assert!(refused(&neither).starts_with("party: "));
    let mut unknown = example();
    unknown["party"]["nickname"] = "Eri".into();
    assert!(
        refused(&unknown).contains("party: unknown field `nickname`"),
        "{}",
        refused(&unknown)
    );
}

#[test]
fn the_portal_is_served_by_e_mail_where_there_is_one() {
    let mut doc = example();
    doc["delivery"]["channel"] = "portal".into();
    let by_mail = receive(&doc, "mako").unwrap();
    assert!(by_mail.buyer.electronic_address.is_some());
    doc.as_object_mut().unwrap().remove("contact");
    let by_post = receive(&doc, "mako").unwrap();
    assert_eq!(by_post.buyer.electronic_address, None);
}
