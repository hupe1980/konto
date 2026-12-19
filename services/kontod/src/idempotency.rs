//! `Idempotency-Key` on every authenticated write, as the IETF draft
//! (draft-ietf-httpapi-idempotency-key-header-09) and the umbrella's REF-3 and REF-4 describe.
//!
//! A key belongs to the credential that sent it (the bearer token or the session), so another
//! caller's key reaches nothing. The first request claims the key before it runs; the same
//! request again gets the stored answer with `Idempotent-Replayed: true`, a repeat while it
//! runs gets `409`, another request under the same key `422`. A key that differs from the
//! body's own reference (`client_reference`, else `id`) is `400`. Keys are kept 30 days; a
//! server error releases the key, so the request may be sent again.

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use konto_core::{Digest, Refusal, RefusalKind};
use serde_json::Value;

use crate::MAX_BODY;
use crate::problem::Problem;
use crate::state::AppState;

/// The request header.
pub const HEADER: &str = "idempotency-key";
/// The answer header on a replay.
pub const REPLAYED: &str = "idempotent-replayed";
/// How long a key is remembered, in seconds.
pub const KEEP: i64 = 30 * 24 * 60 * 60;
/// How long a claim may run before it counts as abandoned, in seconds.
const ABANDONED: i64 = 5 * 60;

fn refused(kind: RefusalKind, message: &str) -> Response {
    Problem::Refused(Refusal::new(kind, message)).into_response()
}

/// Where a key applies: writes under `/v1`, but not the event inbox (events have their own
/// ids) and not the sign-in ceremonies (one-time by construction).
fn applies(method: &Method, path: &str) -> bool {
    matches!(*method, Method::POST | Method::PUT | Method::DELETE)
        && path.starts_with("/v1/")
        && path != "/v1/events"
        && !path.starts_with("/v1/signin")
}

/// 1 to 255 printable ASCII characters.
fn valid(key: &str) -> bool {
    !key.is_empty() && key.len() <= 255 && key.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// The presented credential, hashed: the bearer token or the session cookie.
fn scope(request: &Request) -> Option<String> {
    let headers = request.headers();
    let credential = headers
        .get(AUTHORIZATION)
        .or_else(|| headers.get(COOKIE))?
        .as_bytes();
    Some(Digest::of(credential).to_string())
}

/// The body's own reference: top-level `client_reference`, else `id`, when a string.
fn own_reference(body: &[u8]) -> Option<String> {
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) else {
        return None;
    };
    ["client_reference", "id"]
        .into_iter()
        .find_map(|k| map.get(k).and_then(Value::as_str).map(str::to_owned))
}

fn db(error: &sqlx::Error) -> Response {
    tracing::error!("{error}");
    Problem::Internal.into_response()
}

/// The layer.
pub(crate) async fn layer(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !applies(request.method(), request.uri().path()) {
        return next.run(request).await;
    }
    let Some(key) = request.headers().get(HEADER).cloned() else {
        return next.run(request).await;
    };
    let Some(key) = key.to_str().ok().filter(|k| valid(k)).map(str::to_owned) else {
        return refused(
            RefusalKind::IdempotencyKeyInvalid,
            "Der Idempotency-Key hat 1 bis 255 druckbare ASCII-Zeichen.",
        );
    };
    // Without a credential the request is refused by its route; nothing to remember.
    let Some(scope) = scope(&request) else {
        return next.run(request).await;
    };
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_BODY).await else {
        return refused(
            RefusalKind::TooLarge,
            "Die Anfrage ist zu groß (höchstens 16 MiB).",
        );
    };
    if own_reference(&bytes).is_some_and(|own| own != key) {
        return refused(
            RefusalKind::IdempotencyKeyMismatch,
            "Der Idempotency-Key weicht von der Referenz im Inhalt ab.",
        );
    }
    let mut fingerprint = Vec::with_capacity(bytes.len() + 64);
    fingerprint.extend_from_slice(parts.method.as_str().as_bytes());
    fingerprint.push(0);
    fingerprint.extend_from_slice(parts.uri.to_string().as_bytes());
    fingerprint.push(0);
    fingerprint.extend_from_slice(&bytes);
    let fingerprint = Digest::of(&fingerprint).to_string();
    let now = state.now().unix_timestamp();
    let claim = state
        .store
        .claim(
            (&scope, &key, &fingerprint),
            now,
            (now - KEEP, now - ABANDONED),
        )
        .await;
    match claim {
        Err(e) => return db(&e),
        Ok(crate::store::Claim::New) => {}
        Ok(crate::store::Claim::Done(status, content_type, body)) => {
            let mut response = (
                StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
                body.unwrap_or_default(),
            )
                .into_response();
            if let Some(value) = content_type.and_then(|c| HeaderValue::from_str(&c).ok()) {
                response.headers_mut().insert(CONTENT_TYPE, value);
            }
            response
                .headers_mut()
                .insert(REPLAYED, HeaderValue::from_static("true"));
            return response;
        }
        Ok(crate::store::Claim::Running) => {
            return refused(
                RefusalKind::IdempotencyKeyInFlight,
                "Die erste Anfrage mit diesem Idempotency-Key läuft noch.",
            );
        }
        Ok(crate::store::Claim::Other) => {
            return refused(
                RefusalKind::IdempotencyKeyReused,
                "Dieser Idempotency-Key gehört zu einer anderen Anfrage.",
            );
        }
    }
    let response = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    remember(&state, &scope, &key, response).await
}

/// Keep the answer of a claimed request; release the key where the request may be sent
/// again.
async fn remember(state: &AppState, scope: &str, key: &str, response: Response) -> Response {
    let status = response.status();
    // A server error, a refused credential and a conflict are not answers to keep: the
    // request may be sent again under the same key.
    if status.is_server_error()
        || status == StatusCode::UNAUTHORIZED
        || status == StatusCode::CONFLICT
    {
        if let Err(e) = state.store.release(scope, key).await {
            return db(&e);
        }
        return response;
    }
    let (parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_BODY * 4).await else {
        let _ = state.store.release(scope, key).await;
        return Problem::Internal.into_response();
    };
    let content_type = parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    match std::str::from_utf8(&bytes) {
        Ok(text) => {
            if let Err(e) = state
                .store
                .keep_answer((scope, key), status.as_u16(), content_type, text)
                .await
            {
                return db(&e);
            }
        }
        // Writes answer JSON; anything else is not kept.
        Err(_) => {
            let _ = state.store.release(scope, key).await;
        }
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// A confirmation sent again after its effect committed. A crash can lose the key's answer,
/// or the client may send no key at all, but it never loses the effect: the used review holds
/// the answer it was confirmed with. The actor who confirmed it, confirming the same action,
/// gets that answer replayed; anyone else gets `review_already_used` with `used`. `None` for
/// a review not confirmed yet, and for one kontod did not issue, which the confirmation then
/// refuses as such.
///
/// # Errors
///
/// `review_already_used`, or the database's error.
pub(crate) async fn confirmed_before(
    state: &AppState,
    review: &konto_core::Review,
    (actor, action): (&str, &str),
    used: &str,
) -> Result<Option<Response>, Problem> {
    if !review.verify(&state.key) {
        return Ok(None);
    }
    let Some(before) = state
        .store
        .used_review(review.id.as_str())
        .await
        .map_err(|e| crate::routes::db(&e))?
    else {
        return Ok(None);
    };
    if before.actor != actor || before.action != action {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::ReviewAlreadyUsed,
            used,
        )));
    }
    let mut answer = (
        [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        before.outcome,
    )
        .into_response();
    answer
        .headers_mut()
        .insert(REPLAYED, HeaderValue::from_static("true"));
    Ok(Some(answer))
}

/// An answer, marked as a replay when the write found its effect already held: a retry
/// whose key's answer a crash lost is told so the same way as one the key answers.
pub(crate) fn marked(answer: impl IntoResponse, replayed: bool) -> Response {
    let mut answer = answer.into_response();
    if replayed {
        answer
            .headers_mut()
            .insert(REPLAYED, HeaderValue::from_static("true"));
    }
    answer
}

/// The used review a confirmation keeps with its effect: `outcome` is its answer.
pub(crate) fn used(
    review: &konto_core::Review,
    actor: &str,
    action: &str,
    outcome: String,
) -> crate::store::UsedReview {
    crate::store::UsedReview {
        id: review.id.as_str().to_owned(),
        actor: actor.to_owned(),
        action: action.to_owned(),
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_references() {
        assert!(valid("ORD-2026-000417") && !valid("") && !valid("ä") && !valid(&"k".repeat(256)));
        assert_eq!(
            own_reference(br#"{"client_reference":"a","id":"b"}"#).as_deref(),
            Some("a")
        );
        assert_eq!(own_reference(br#"{"id":"b"}"#).as_deref(), Some("b"));
        assert_eq!(own_reference(br#"{"id":7}"#), None);
        assert!(applies(&Method::POST, "/v1/payments"));
        assert!(!applies(&Method::POST, "/v1/events"));
        assert!(!applies(&Method::POST, "/v1/signin/finish"));
        assert!(!applies(&Method::GET, "/v1/me"));
    }
}
