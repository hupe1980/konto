//! The published reference stays equal to the code: every route with its method, every
//! refusal code with its status and hint.

use konto_core::RefusalKind;
use kontod::problem::status;
use kontod::routes::ROUTES;

const API: &str = include_str!("../../../site/content/docs/api.md");
const REFUSALS: &str = include_str!("../../../site/content/docs/refusals.md");

#[test]
fn the_api_page_lists_every_route() {
    for (method, path) in ROUTES {
        assert!(
            API.contains(&format!("| `{method} {path}` |")),
            "{method} {path} is missing from the API page"
        );
    }
    let listed = API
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
    for kind in RefusalKind::ALL {
        let row = format!("| `{}` | {} |", kind.code(), status(kind).as_u16());
        let line = REFUSALS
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
