//! The household bill is the stack's `bill@1` example: konto's mapping must produce the
//! catalogue's document byte for byte, and so its digest.

use konto_bill::{BillRequest, InvoiceNumber, seal};
use konto_stack::{Context, digest, document};
use serde_json::Value;

/// The digest the stack's catalogue records for the example.
const CATALOGUE: &str = "sha256:29910f2fa36bb69a2f419edfead0be64622d9ae4b4153b5d261c1a0787555e23";

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap()
}

#[test]
fn the_household_bill_is_the_stacks_example_and_digests_to_the_catalogue() {
    let f = fixture();
    let request: BillRequest = serde_json::from_value(f["request"].clone()).unwrap();
    let number: InvoiceNumber = serde_json::from_value(f["number"].clone()).unwrap();
    let previous: InvoiceNumber = serde_json::from_value(f["previous"].clone()).unwrap();
    let bill = seal(&request, number, Some(&previous)).unwrap();
    let context = Context {
        zone: "Europe/Berlin".into(),
        ..Context::default()
    };
    let doc = document(&bill, &context).unwrap();
    let example: Value =
        serde_json::from_str(include_str!("fixtures/bill@1.household.json")).unwrap();
    assert_eq!(doc, example, "konto's bill@1 is the stack's example");
    assert_eq!(digest(&doc).unwrap(), CATALOGUE);
}
