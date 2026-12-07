//! The umbrella's probes for the profiles konto reads from events: the example is read, every
//! invalid case is refused. And the suspension konto hands over has the request's shape.

use konto_collect::{
    AccountCase, ContractCase, Decision, Letters, Outcome as Decided, decide, propose,
};
use konto_core::{ContractRef, ReviewerId, SiteId, day};
use kontod::profiles::order::{Site, finished, outcome, request, resume};
use kontod::profiles::product::{State, receive};
use kontod::profiles::terms::TermsDocument;
use serde_json::Value;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// Every invalid case: the example with the case's fields set over it. A case that only adds a
/// field the profile does not have is left out: konto reads role contracts as a tolerant
/// reader, and ignores such a field.
fn cases(example: &Value, invalid: &str) -> Vec<(String, Value)> {
    json(invalid)
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| {
            !case["set"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(k, _)| example.get(k).is_none() && k != "reason" && k != "items")
                || case["why"]
                    .as_str()
                    .is_some_and(|w| w.contains("previous state"))
        })
        .map(|case| {
            let mut doc = example.clone();
            for (k, v) in case["set"].as_object().into_iter().flatten() {
                doc[k] = v.clone();
            }
            for k in case["drop"].as_array().into_iter().flatten() {
                doc.as_object_mut().unwrap().remove(k.as_str().unwrap());
            }
            (case["why"].as_str().unwrap().to_owned(), doc)
        })
        .collect()
}

#[test]
fn product_lifecycle_probe() {
    let example = json(include_str!("fixtures/product-lifecycle@1.example.json"));
    let product = receive(&example).unwrap();
    assert_eq!(product.state, State::PendingActive);
    assert_eq!(
        product.account.as_ref().map(konto_core::AccountId::as_str),
        Some("acc-77")
    );
    assert_eq!(
        product.energy.as_deref(),
        Some(r#"{"marktlokation":"51238696781"}"#),
        "the energy extension is kept as written"
    );
    let mut large = example.clone();
    large["extensions"]["energy"]["notiz"] = serde_json::json!("x".repeat(4_096));
    assert!(
        receive(&large).is_err(),
        "an extension above 4 KiB is refused"
    );
    for (why, doc) in cases(
        &example,
        include_str!("fixtures/product-lifecycle@1.invalid.json"),
    ) {
        assert!(receive(&doc).is_err(), "accepted: {why}");
    }
}

#[test]
fn order_probe() {
    let example = json(include_str!("fixtures/order@1.example.json"));
    let read = outcome(&example).unwrap();
    assert_eq!(read.client_reference, "ORD-2026-000417");
    assert!(!finished(&read.state), "inProgress is open");
    for (why, doc) in cases(&example, include_str!("fixtures/order@1.invalid.json")) {
        assert!(outcome(&doc).is_err(), "accepted: {why}");
    }
    let mut partial = example.clone();
    partial["state"] = "partial".into();
    partial["reason"] = serde_json::json!({ "code": "suspension.protected", "text": "Härtefall" });
    let read = outcome(&partial).unwrap();
    assert!(finished(&read.state));
    assert_eq!(read.reason_code.as_deref(), Some("suspension.protected"));
    partial["reason"] = serde_json::json!({ "code": "haertefall" });
    assert!(outcome(&partial).is_err(), "only the profile's codes");
}

#[test]
fn the_suspension_konto_hands_over_is_an_order_request() {
    let terms: TermsDocument =
        serde_json::from_str(include_str!("fixtures/collection-terms@1.example.json")).unwrap();
    let terms = terms.to_terms().unwrap();
    let contract = terms.contract.clone();
    let case =
        AccountCase {
            account: konto_core::AccountId::new("acc-77").unwrap(),
            creditor: konto_core::CreditorId::new("swm").unwrap(),
            contracts: vec![ContractCase {
                terms,
                letters: Letters {
                    reminder: day::parse("2027-01-15"),
                    threat: day::parse("2027-02-01"),
                },
                monthly_instalment: None,
                expected_annual: None,
            }],
            claims: vec![serde_json::from_value(serde_json::json!({
            "id": "c1", "account": "acc-77", "creditor": "swm", "contract": contract.as_str(),
            "amount": "250.00", "due": "2026-12-01", "state": "open"
        }))
        .unwrap()],
            holidays: vec![],
        };
    let on = day::parse("2027-03-29").unwrap();
    let assessment = konto_collect::assess(&case, on).unwrap();
    let proposal = propose(&assessment, &ContractRef::new(contract.as_str()).unwrap()).unwrap();
    let site = SiteId::new("4f6d0e2a-6c1b-4f0e-9d8a-2b7c1d9e3a10").unwrap();
    let Decided::Approved { order } = decide(
        &case,
        &proposal,
        Decision::Approve {
            reviewer: ReviewerId::new("staff-12").unwrap(),
            reason: "Kein Härtefall bekannt.".into(),
            sites: vec![site.clone()],
        },
        on,
        &[site],
    )
    .unwrap() else {
        panic!("approved")
    };
    let doc = request(
        &order,
        "konto:suspend/acc-77/2027-03-29/1",
        &[Site {
            product: "4f6d0e2a-6c1b-4f0e-9d8a-2b7c1d9e3a10".into(),
            component: "V-77/1".into(),
            contract: "mako:vertrag/V-77".into(),
            extensions: Some(r#"{"energy":{"marktlokation":"51238696781"}}"#.into()),
        }],
        "Europe/Berlin",
    )
    .unwrap();
    let shape = json(include_str!("fixtures/order@1.request.example.json"));
    let keys = |v: &Value| {
        let mut k: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&doc), keys(&shape));
    assert_eq!(
        keys(&doc["items"][0]["suspension"]),
        keys(&shape["items"][0]["suspension"])
    );
    assert_eq!(doc["items"][0]["action"], "suspend");
    assert_eq!(
        doc["items"][0]["extensions"]["energy"]["marktlokation"],
        "51238696781"
    );
    assert_eq!(
        doc["items"][0]["site"],
        serde_json::json!({ "component": "V-77/1", "contract": "mako:vertrag/V-77" }),
        "the site is named in the profile's own field"
    );
    assert!(
        doc["items"][0]["extensions"].get("de.konto").is_none(),
        "no konto extension on a suspend item"
    );
    assert!(
        !doc.to_string().contains("Härtefall"),
        "the reason stays in konto"
    );
    let lift = resume(&doc, "konto:resume/x", &["1".to_owned()]).unwrap();
    assert_eq!(lift["items"][0]["action"], "resume");
    assert_eq!(lift["items"][0]["product"], doc["items"][0]["product"]);
    assert_eq!(lift["items"][0]["site"], doc["items"][0]["site"]);
    assert_eq!(
        lift["items"][0]["extensions"]["de.konto"]["lifts"],
        serde_json::json!({ "client_reference": "konto:suspend/acc-77/2027-03-29/1", "item": "1" })
    );
    assert_eq!(
        lift["items"][0]["extensions"]["energy"],
        doc["items"][0]["extensions"]["energy"]
    );
    assert!(lift["items"][0].get("suspension").is_none());
    assert_eq!(
        resume(&doc, "konto:resume/y", &[]).unwrap()["items"],
        serde_json::json!([])
    );
}

#[test]
fn readers_ignore_fields_they_do_not_know() {
    let mut product = json(include_str!("fixtures/product-lifecycle@1.example.json"));
    product["added_in_a_minor_version"] = serde_json::json!({ "x": 1 });
    product["contract"] = serde_json::json!("mako:vertrag/V-77");
    let read = receive(&product).unwrap();
    assert_eq!(read.contract.unwrap().as_str(), "mako:vertrag/V-77");
    let mut order = json(include_str!("fixtures/order@1.example.json"));
    order["added_in_a_minor_version"] = serde_json::json!(true);
    assert!(outcome(&order).is_ok());
}
