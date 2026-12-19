//! Changes that cannot overwrite each other unseen: every changeable resource has a strong
//! entity tag [RFC 9110 § 8.8.3], and a change of an existing one must name the tag it was
//! read with [RFC 9110 § 13.1.1]: without `If-Match` it is refused 428 [RFC 6585 § 3], with a
//! tag the resource no longer has 412. Two tabs or two clerks never lose each other's change.

use axum::Json;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use konto_core::{Digest, Refusal, RefusalKind};
use serde_json::Value;

use crate::problem::Problem;

/// The strong tag of a representation: the first 32 hex digits of its SHA-256.
#[must_use]
pub fn etag(representation: &Value) -> String {
    let hex = Digest::of(representation.to_string().as_bytes()).to_string();
    format!("\"{}\"", &hex[..32])
}

/// Whether a change of a resource whose current tag is `current` (`None`: it does not exist
/// yet) may go ahead.
///
/// # Errors
///
/// `precondition_required` without `If-Match` on an existing resource,
/// `precondition_failed` when no listed tag is the current one.
pub fn check(headers: &HeaderMap, current: Option<&str>) -> Result<(), Problem> {
    let refused = |kind, message: &str| Err(Problem::Refused(Refusal::new(kind, message)));
    let Some(asked) = headers.get(header::IF_MATCH) else {
        return match current {
            None => Ok(()),
            Some(_) => refused(
                RefusalKind::PreconditionRequired,
                "Die Änderung braucht den ETag des gelesenen Stands als If-Match.",
            ),
        };
    };
    let asked = asked.to_str().unwrap_or_default();
    let matches = current.is_some_and(|current| {
        asked.trim() == "*"
            || asked
                .split(',')
                .map(str::trim)
                // A weak tag never matches under the strong comparison.
                .any(|tag| !tag.starts_with("W/") && tag == current)
    });
    if matches {
        Ok(())
    } else {
        refused(
            RefusalKind::PreconditionFailed,
            "Der Stand wurde seit dem Lesen geändert.",
        )
    }
}

/// `representation` as JSON with its tag.
#[must_use]
pub fn tagged(representation: Value) -> Response {
    let tag = etag(&representation);
    let mut response = Json(representation).into_response();
    if let Ok(value) = HeaderValue::from_str(&tag) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asking(tag: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(tag) = tag {
            headers.insert(header::IF_MATCH, HeaderValue::from_str(tag).unwrap());
        }
        headers
    }

    fn kind(result: Result<(), Problem>) -> Option<RefusalKind> {
        match result {
            Ok(()) => None,
            Err(Problem::Refused(r)) => Some(r.kind),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_change_names_the_state_it_was_read_in() {
        let tag = etag(&json!({ "channel": "post" }));
        assert!(tag.starts_with('"') && tag.len() == 34, "{tag}");
        assert_ne!(tag, etag(&json!({ "channel": "email" })));
        let current = Some(tag.as_str());
        assert_eq!(kind(check(&asking(Some(&tag)), current)), None);
        assert_eq!(kind(check(&asking(Some("*")), current)), None);
        assert_eq!(
            kind(check(&asking(Some(&format!("\"x\", {tag}"))), current)),
            None
        );
        assert_eq!(
            kind(check(&asking(None), current)),
            Some(RefusalKind::PreconditionRequired)
        );
        for stale in ["\"x\"", &format!("W/{tag}")] {
            assert_eq!(
                kind(check(&asking(Some(stale)), current)),
                Some(RefusalKind::PreconditionFailed),
                "{stale}"
            );
        }
        // A resource that does not exist yet is created without a tag; `*` needs one.
        assert_eq!(kind(check(&asking(None), None)), None);
        assert_eq!(
            kind(check(&asking(Some("*")), None)),
            Some(RefusalKind::PreconditionFailed)
        );
    }
}
