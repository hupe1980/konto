//! The published reference, in both languages, stays equal to the code: every route with its method, every
//! refusal code with its status and hint.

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
