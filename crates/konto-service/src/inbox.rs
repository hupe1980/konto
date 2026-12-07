//! The inbox: each received event is applied once per sender, `source` and `id`. The same
//! event again (same content digest) is a replay; another content under the same triple is a
//! conflict, never applied.

use sqlx::{AnyPool, Row};

/// The inbox's table: add it to the service's schema.
pub const SCHEMA: &str = "CREATE TABLE events (sender TEXT NOT NULL, source TEXT NOT NULL, id TEXT NOT NULL, creditor TEXT NOT NULL, type TEXT NOT NULL, dataschema TEXT NOT NULL, digest TEXT NOT NULL, outcome TEXT NOT NULL, received BIGINT NOT NULL, PRIMARY KEY (sender, source, id))";

/// What the inbox knows of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Not received before.
    Fresh,
    /// Received with this content; its outcome then.
    Replay(String),
    /// Received with other content.
    Conflict,
}

/// Whether `sender` sent the event `source`/`id` before, with content `digest`.
///
/// # Errors
/// The database's error.
pub async fn seen(
    pool: &AnyPool,
    sender: &str,
    source: &str,
    id: &str,
    digest: &str,
) -> Result<Seen, sqlx::Error> {
    let row = sqlx::query(
        "SELECT digest, outcome FROM events WHERE sender = $1 AND source = $2 AND id = $3",
    )
    .bind(sender)
    .bind(source)
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        None => Seen::Fresh,
        Some(r) if r.get::<String, _>(0) == digest => Seen::Replay(r.get(1)),
        Some(_) => Seen::Conflict,
    })
}

/// A received event, as recorded.
#[derive(Debug, Clone, Copy)]
pub struct Received<'a> {
    /// The authenticated sender.
    pub sender: &'a str,
    /// Its tenant.
    pub tenant: &'a str,
    /// The event's `source`, `id`, `type` and `dataschema`.
    pub source: &'a str,
    /// The event's `id`.
    pub id: &'a str,
    /// The event's `type`.
    pub kind: &'a str,
    /// The event's `dataschema`.
    pub dataschema: &'a str,
    /// The content digest.
    pub digest: &'a str,
    /// What applying it did.
    pub outcome: &'a str,
}

/// Record a received event at `at`; `false` when another delivery recorded it first.
///
/// # Errors
/// The database's error other than that key conflict.
pub async fn record(pool: &AnyPool, r: &Received<'_>, at: i64) -> Result<bool, sqlx::Error> {
    let done = sqlx::query("INSERT INTO events (sender, source, id, creditor, type, dataschema, digest, outcome, received) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
        .bind(r.sender)
        .bind(r.source)
        .bind(r.id)
        .bind(r.tenant)
        .bind(r.kind)
        .bind(r.dataschema)
        .bind(r.digest)
        .bind(r.outcome)
        .bind(at)
        .execute(pool)
        .await;
    match done {
        Ok(_) => Ok(true),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Ok(false),
        Err(e) => Err(e),
    }
}
