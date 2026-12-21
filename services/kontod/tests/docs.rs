//! The published reference, in both languages, stays equal to the code: every route with its
//! method, every refusal code with its status and hint, and the version to install.

#![allow(clippy::disallowed_methods, reason = "the test reads the guides")]

use konto_core::RefusalKind;
use kontod::problem::status;
use kontod::routes::ROUTES;

const API: [&str; 2] = [
    include_str!("../../../site/content/docs/api.md"),
    include_str!("../../../site/content/docs/api.de.md"),
];
const REFUSALS: [&str; 2] = [
    include_str!("../../../site/content/docs/refusals.md"),
    include_str!("../../../site/content/docs/refusals.de.md"),
];

/// A reader who copies an install line gets this release, in every guide and README.
#[test]
fn the_guides_name_this_version() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (minor, _) = env!("CARGO_PKG_VERSION").rsplit_once('.').unwrap();
    let guides = std::fs::read_dir(root.join("site/content/docs")).unwrap();
    let crates = std::fs::read_dir(root.join("crates")).unwrap();
    let pages = guides
        .map(|e| e.unwrap().path())
        .chain(crates.map(|e| e.unwrap().path().join("README.md")));
    let mut named = 0;
    for page in pages {
        let text = std::fs::read_to_string(&page).unwrap();
        for line in text.lines() {
            let version = if line.starts_with("konto-") && line.contains(" = ") {
                line.split('"').nth(1)
            } else {
                line.split("konto-kontod:v").nth(1)
            };
            if let Some(version) = version {
                named += 1;
                assert!(version.starts_with(minor), "{}: {line}", page.display());
            }
        }
    }
    assert!(named > 0);
}

#[test]
fn the_api_page_lists_every_route() {
    for page in API {
        api_page_lists_every_route(page);
    }
}

fn api_page_lists_every_route(page: &str) {
    for (method, path) in ROUTES {
        assert!(
            page.contains(&format!("| `{method} {path}` |")),
            "{method} {path} is missing from the API page"
        );
    }
    let listed = page
        .lines()
        .filter(|l| {
            ["GET", "POST", "PUT", "DELETE"]
                .iter()
                .any(|m| l.starts_with(&format!("| `{m} ")))
        })
        .count();
    assert_eq!(
        listed,
        ROUTES.len(),
        "the API page lists a route the service does not have"
    );
}

#[test]
fn the_refusal_page_lists_every_code_with_its_status_and_hint() {
    for (page, kind) in REFUSALS
        .iter()
        .flat_map(|page| RefusalKind::ALL.iter().map(move |kind| (page, *kind)))
    {
        let row = format!("| `{}` | {} |", kind.code(), status(kind).as_u16());
        let line = page
            .lines()
            .find(|l| l.starts_with(&row))
            .unwrap_or_else(|| panic!("{row} is missing"));
        assert!(
            line.ends_with(&format!("| {} |", kind.hint_de())),
            "the hint of {} differs",
            kind.code()
        );
    }
}
