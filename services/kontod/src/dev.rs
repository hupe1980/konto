//! Development mode: read, set and advance the business clock, so that a demo or a test
//! lives through months in seconds. Mounted only with `KONTO_ENVIRONMENT=development`;
//! otherwise the addresses lead nowhere.

use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use konto_core::{Refusal, RefusalKind};
use serde::Deserialize;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

use crate::problem::Problem;
use crate::routes::Body;
use crate::state::AppState;

/// The most days or hours one step moves the clock.
const FAR: u32 = 3_650;

/// The years a simulated clock runs in: far from where adding to a date leaves the calendar.
pub(crate) const YEARS: std::ops::Range<i32> = 2000..3000;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/dev/clock", get(read).put(set))
        .route("/api/v1/dev/clock/advance", post(advance))
}

/// These routes ask for no credential, so a page of another site in the same browser must not
/// reach them. A client that is no browser sends no `Sec-Fetch-Site` and passes.
struct SameSite;

impl<S: Send + Sync> FromRequestParts<S> for SameSite {
    type Rejection = Problem;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Problem>> + Send {
        std::future::ready(match parts.headers.get("sec-fetch-site") {
            Some(site) if site != "same-origin" => Err(Problem::Refused(Refusal::new(
                RefusalKind::ForeignOrigin,
                "Die Uhr stellt nur eine Seite von kontod selbst.",
            ))),
            _ => Ok(Self),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    now: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Advance {
    #[serde(default)]
    days: u32,
    #[serde(default)]
    hours: u32,
}

fn invalid() -> Problem {
    Problem::Rejected(
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        format!(
            "now ist ein Zeitpunkt wie 2026-11-05T08:00:00Z in den Jahren 2000 bis 2999, days und hours sind höchstens {FAR}."
        ),
    )
}

fn shown(state: &AppState) -> Json<Value> {
    let now = state.now();
    Json(json!({
        "now": now.replace_nanosecond(0).unwrap_or(now).format(&Rfc3339).unwrap_or_default(),
        "simulated": state.simulated,
    }))
}

fn put(state: &AppState, now: OffsetDateTime) -> Result<Json<Value>, Problem> {
    let now = now
        .checked_to_offset(time::UtcOffset::UTC)
        .filter(|now| YEARS.contains(&now.year()))
        .ok_or_else(invalid)?;
    if !state.clock.set(now) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::ClockReal,
            "kontod läuft auf der Systemuhr; KONTO_CLOCK=simulated:… startet eine, die sich stellen lässt.",
        )));
    }
    Ok(shown(state))
}

/// `GET /api/v1/dev/clock`.
async fn read(State(state): State<AppState>) -> Json<Value> {
    shown(&state)
}

/// `PUT /api/v1/dev/clock`: `{"now": "2026-11-05T08:00:00Z"}`.
async fn set(
    State(state): State<AppState>,
    _: SameSite,
    Body(body): Body<Set>,
) -> Result<Json<Value>, Problem> {
    let now = OffsetDateTime::parse(&body.now, &Rfc3339).map_err(|_| invalid())?;
    put(&state, now)
}

/// `POST /api/v1/dev/clock/advance`: `{"days": 1, "hours": 2}`.
async fn advance(
    State(state): State<AppState>,
    _: SameSite,
    Body(by): Body<Advance>,
) -> Result<Json<Value>, Problem> {
    if by.days > FAR || by.hours > FAR {
        return Err(invalid());
    }
    let step = Duration::days(by.days.into()) + Duration::hours(by.hours.into());
    put(&state, state.now().checked_add(step).ok_or_else(invalid)?)
}
