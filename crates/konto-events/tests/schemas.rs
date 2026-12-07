//! The schemas the site publishes at each type's `dataschema` are the payloads' own.
//! `KONTO_WRITE_SCHEMAS=1 cargo test -p konto-events --all-features --test schemas` writes them.

#![cfg(feature = "schema")]

use std::path::PathBuf;

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test compares and writes the committed schema files"
)]
fn the_published_schemas_are_the_payloads() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../site/static/schemas/events/v1");
    for kind in konto_events::ALL {
        let schema = konto_events::schema::schema(kind.name).unwrap();
        let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        let path = dir.join(format!("{}.json", kind.name));
        if std::env::var_os("KONTO_WRITE_SCHEMAS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            committed,
            text,
            "{} is stale: run with KONTO_WRITE_SCHEMAS=1",
            path.display()
        );
    }
    let files = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(
        files,
        konto_events::ALL.len(),
        "a schema without a type in {}",
        dir.display()
    );
}
