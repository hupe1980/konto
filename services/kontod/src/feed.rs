//! The event feed: the outbox read by cursor, the push subscriptions' state, and the
//! catalogue of what kontod emits and takes.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use cloudevents_kit::filter::Filters;
use konto_service::{delivery, outbox};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Caller, Watcher};
use crate::problem::Problem;
use crate::profiles::catalogue::ROLE;
use crate::profiles::event::Profile;
use crate::state::AppState;

/// At most this many events in one page.
pub const PAGE: usize = 500;

/// `GET /v1/feed` parameters.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FeedQuery {
    /// Events after this position: the previous page's `next`, 0 from the start.
    #[serde(default)]
    after: i64,
    /// At most this many, 1 to 500; 100 when absent.
    limit: Option<usize>,
    /// A Subscriptions API filter list as JSON.
    filter: Option<String>,
}

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn invalid(why: String) -> Problem {
    Problem::Rejected(StatusCode::UNPROCESSABLE_ENTITY, why)
}

/// `GET /v1/feed`: the caller's events in the order they were written. A producer reads its
/// engine's, a subscriber the operator's.
pub(crate) async fn feed(
    State(state): State<AppState>,
    caller: Caller,
    Query(q): Query<FeedQuery>,
) -> Result<Json<Value>, Problem> {
    let audience = caller.feed(&state.policy)?;
    let limit = q.limit.unwrap_or(100);
    if !(1..=PAGE).contains(&limit) || q.after < 0 {
        return Err(invalid(format!(
            "limit ist 1 bis {PAGE}, after ist 0 oder eine frühere Antwort von next."
        )));
    }
    let filter = q
        .filter
        .as_deref()
        .map(Filters::parse)
        .transpose()
        .map_err(|e| invalid(format!("filter ist keine gültige Filterliste: {e}.")))?;
    let pool = state.store.pool();
    // Events the caller has not read were pruned: say so instead of skipping them silently.
    if let Some(oldest) = outbox::oldest(pool).await.map_err(|e| db(&e))?
        && q.after < oldest - 1
    {
        return Err(Problem::Gone {
            detail: format!(
                "Die Ereignisse nach {} werden nicht mehr aufbewahrt; ab after={} weiterlesen und den Rest über die API abgleichen.",
                q.after,
                oldest - 1
            ),
            next: Some(oldest - 1),
        });
    }
    let page = outbox::page(
        pool,
        caller.creditor.as_str(),
        &audience,
        filter.as_ref(),
        q.after,
        limit,
    )
    .await
    .map_err(|e| db(&e))?;
    let events: Vec<Value> = page
        .events
        .iter()
        .map(|s| serde_json::from_slice(&cloudevents_kit::json::to_vec(&s.event)))
        .collect::<Result<_, _>>()
        .map_err(|_| Problem::Internal)?;
    Ok(Json(json!({ "events": events, "next": page.next })))
}

/// `GET /v1/subscriptions`: where the creditor's events are pushed and how far each got.
/// Never a key.
pub(crate) async fn subscriptions(
    State(state): State<AppState>,
    Watcher(caller): Watcher,
) -> Result<Json<Value>, Problem> {
    let status = delivery::status(state.store.pool())
        .await
        .map_err(|e| db(&e))?;
    let head = outbox::head(state.store.pool()).await.map_err(|e| db(&e))?;
    let list: Vec<Value> = state
        .subscribers
        .iter()
        .filter(|s| s.tenant == caller.creditor.as_str())
        .map(|s| {
            let st = status.iter().find(|t| t.name == s.name);
            json!({
                "name": s.name,
                "audience": s.audience,
                "url": s.url.as_str(),
                "position": st.map(|t| t.position),
                "head": head,
                "attempts": st.map_or(0, |t| t.attempts),
                "next_attempt": st.and_then(|t| t.next_attempt),
                "last_error": st.and_then(|t| t.last_error.clone()),
                "delivered": st.and_then(|t| t.delivered),
            })
        })
        .collect();
    Ok(Json(json!({ "subscriptions": list })))
}

/// `GET /v1/event-types`: every type kontod emits, with its schema, and every document its
/// inbox takes. Names no customer; needs no token.
pub(crate) async fn event_types() -> Json<Value> {
    let own = konto_events::ALL.iter().map(|t| {
        json!({
            "type": t.name,
            "dataschema": t.dataschema,
            "summary": t.summary,
            "dataclassification": t.classification.level,
        })
    });
    let role = ROLE.iter().map(|t| {
        json!({
            "type": t.name,
            "dataschema": t.dataschema,
            "summary": t.summary,
            "dataclassification": t.classification.level,
        })
    });
    Json(json!({
        "specversion": "1.0",
        "datacontenttype": "application/json",
        "emits": own.chain(role).collect::<Vec<_>>(),
        "takes": Profile::ALL
            .iter()
            .map(|p| json!({
                "dataschema": p.dataschema(),
                "summary": p.summary(),
                "route": "/v1/events",
            }))
            .collect::<Vec<_>>(),
    }))
}
