//! Errors as RFC 9457 problem documents, in German, with konto's stable refusal codes.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use konto_core::{Refusal, RefusalKind};
use serde::Serialize;

/// An error answer.
#[derive(Debug)]
pub enum Problem {
    /// A domain refusal.
    Refused(Refusal),
    /// No or an unknown token. No detail, on purpose.
    Unauthorized,
    /// Unknown resource.
    NotFound(String),
    /// A body the server could not read: its status (400 syntax, 422 data) and why.
    Rejected(StatusCode, String),
    /// What was asked for is no longer kept: why, and the cursor to go on from, which the
    /// document carries as `next` [RFC 9457 § 3.2].
    Gone {
        /// Why, in German.
        detail: String,
        /// Where a reader goes on.
        next: Option<i64>,
    },
    /// Anything the caller cannot fix. The cause stays in the server.
    Internal,
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "type")]
    kind: String,
    title: &'a str,
    status: u16,
    detail: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<i64>,
}

/// The HTTP status for a refusal kind. `409` says the state may change, so the same request
/// can succeed later or after a fresh review; an id already taken by other content never
/// becomes free and is `422`, so an outbox does not send it again.
#[must_use]
pub fn status(kind: RefusalKind) -> StatusCode {
    match kind {
        RefusalKind::ForeignInput
        | RefusalKind::ForeignContract
        | RefusalKind::RoleForbidden
        | RefusalKind::ForeignOrigin
        | RefusalKind::StatementForeign
        | RefusalKind::ReauthRequired => StatusCode::FORBIDDEN,
        RefusalKind::NotSignedIn
        | RefusalKind::EventSignature
        | RefusalKind::SigninFailed
        | RefusalKind::SigninCancelled
        | RefusalKind::SigninUnlinked => StatusCode::UNAUTHORIZED,
        RefusalKind::NotBooked => StatusCode::NOT_FOUND,
        RefusalKind::StaleEvidence
        | RefusalKind::ReviewAlreadyUsed
        | RefusalKind::NumberNotNext
        | RefusalKind::DeliverySettled
        | RefusalKind::TransmissionSettled
        | RefusalKind::CorrectionConflict
        | RefusalKind::SiteBound
        | RefusalKind::SitePurposeMixed
        | RefusalKind::PayoutAccountUnverified
        | RefusalKind::FourEyes
        | RefusalKind::EvidenceMissing
        | RefusalKind::ClockReal
        | RefusalKind::LedgerOff
        | RefusalKind::HandoverSettled
        | RefusalKind::ImportConflict
        | RefusalKind::StaffLast
        | RefusalKind::IdempotencyKeyInFlight => StatusCode::CONFLICT,
        RefusalKind::IdempotencyKeyInvalid | RefusalKind::IdempotencyKeyMismatch => {
            StatusCode::BAD_REQUEST
        }
        RefusalKind::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        RefusalKind::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
        RefusalKind::PreconditionFailed => StatusCode::PRECONDITION_FAILED,
        RefusalKind::IntegrityFailure | RefusalKind::SigninUnavailable => {
            StatusCode::SERVICE_UNAVAILABLE
        }
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// The seconds to wait before sending the same request again: for 429 and 503, and for the
/// two conflicts that pass on their own.
#[must_use]
pub const fn retry_after(status: StatusCode, kind: Option<RefusalKind>) -> Option<&'static str> {
    match (status.as_u16(), kind) {
        (429, _)
        | (_, Some(RefusalKind::CorrectionConflict | RefusalKind::IdempotencyKeyInFlight)) => {
            Some("1")
        }
        (503, _) => Some("5"),
        _ => None,
    }
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, kind, title, detail, subject) = match &self {
            Self::Refused(r) => (
                status(r.kind),
                r.kind.code().to_owned(),
                r.kind.hint_de(),
                r.message.as_str(),
                r.subject.as_deref(),
            ),
            Self::Unauthorized => return StatusCode::UNAUTHORIZED.into_response(),
            Self::NotFound(what) => (
                StatusCode::NOT_FOUND,
                "not_found".to_owned(),
                "Nicht gefunden.",
                what.as_str(),
                None,
            ),
            Self::Gone { detail, .. } => (
                StatusCode::GONE,
                "gone".to_owned(),
                "Nicht mehr vorhanden.",
                detail.as_str(),
                None,
            ),
            Self::Rejected(status, why) => (
                *status,
                if status.as_u16() == 422 {
                    "unprocessable_body"
                } else {
                    "bad_request"
                }
                .to_owned(),
                "Die Anfrage ist nicht lesbar; Feld und Grund stehen im Detail.",
                why.as_str(),
                None,
            ),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal".to_owned(),
                "Interner Fehler.",
                "Die Anfrage konnte nicht ausgeführt werden. Bitte später erneut versuchen.",
                None,
            ),
        };
        let refused = match &self {
            Self::Refused(r) => Some(r.kind),
            _ => None,
        };
        let body = Body {
            kind: format!("urn:konto:refusal:{kind}"),
            title,
            status: status.as_u16(),
            detail,
            subject,
            next: match &self {
                Self::Gone { next, .. } => *next,
                _ => None,
            },
        };
        let mut response = (status, Json(body)).into_response();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        // Every answer that asks the client to come back says when [RFC 9110 § 10.2.3].
        if let Some(seconds) = retry_after(status, refused) {
            headers.insert(header::RETRY_AFTER, HeaderValue::from_static(seconds));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(kind: RefusalKind) -> (u16, Option<String>) {
        let response = Problem::Refused(Refusal::new(kind, "x")).into_response();
        let wait = response.headers().get(header::RETRY_AFTER);
        (
            response.status().as_u16(),
            wait.map(|v| v.to_str().unwrap_or_default().to_owned()),
        )
    }

    /// What an outbox may do follows from the status and `Retry-After` alone.
    #[test]
    fn a_taken_id_is_final_and_only_passing_conflicts_say_when_to_retry() {
        for kind in [
            RefusalKind::DuplicateId,
            RefusalKind::EventConflict,
            RefusalKind::BankFileChanged,
            RefusalKind::CancellationMismatch,
        ] {
            assert_eq!(answer(kind), (422, None), "{kind}");
        }
        let waits: Vec<RefusalKind> = RefusalKind::ALL
            .into_iter()
            .filter(|k| status(*k) == StatusCode::CONFLICT && answer(*k).1.is_some())
            .collect();
        assert_eq!(
            waits,
            [
                RefusalKind::CorrectionConflict,
                RefusalKind::IdempotencyKeyInFlight
            ]
        );
    }
}
