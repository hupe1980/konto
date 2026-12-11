//! The transactional outbox: an event is written in the same transaction as the fact it
//! reports, so neither exists without the other, and read back in the order it was written.
//!
//! Every event has a tenant and an audience (space-separated keys such as `operator` or
//! `engine:mako`); a reader names its tenant and its key and sees only what is addressed to
//! it. Positions are dense and only grow: [`Outbox::writer`] is held from [`append`] to the
//! commit, so a reader never sees position n+1 before n is committed and never skips one.

use std::sync::Arc;

use cloudevents_kit::Event;
use cloudevents_kit::filter::Filters;
use sqlx::{AnyConnection, AnyPool, Row};
use tokio::sync::{Mutex, MutexGuard, Notify};

/// The outbox's tables: add them to the service's schema.
pub const SCHEMA: [&str; 2] = [
    "CREATE TABLE outbox (position BIGINT PRIMARY KEY, id TEXT NOT NULL, tenant TEXT NOT NULL, audience TEXT NOT NULL, type TEXT NOT NULL, event TEXT NOT NULL, written BIGINT NOT NULL)",
    "CREATE TABLE subscriptions (name TEXT PRIMARY KEY, position BIGINT NOT NULL, attempts BIGINT NOT NULL, next_attempt BIGINT, last_error TEXT, delivered BIGINT)",
];

/// The outbox's tables by name, for tests that need a clean database.
pub const TABLES: [&str; 2] = ["outbox", "subscriptions"];

/// An event to write, with whom it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    /// The tenant it belongs to.
    pub tenant: String,
    /// The audience keys it is addressed to: lower-case names, `:` allowed, no spaces.
    pub audience: Vec<String>,
    /// The event.
    pub event: Event,
    /// When it was written, in Unix seconds of the service's own clock: what [`prune`] counts
    /// from, whatever business time the event states.
    pub written: i64,
}

/// The writer lock and the wake-up for delivery; one per process, shared by every writer.
#[derive(Debug, Clone, Default)]
pub struct Outbox {
    lock: Arc<Mutex<()>>,
    wake: Arc<Notify>,
}

impl Outbox {
    /// Hold this from before [`append`] until the transaction has committed.
    pub async fn writer(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().await
    }

    /// Tell delivery that something was written.
    pub fn written(&self) {
        self.wake.notify_waiters();
    }

    /// Wait until [`Outbox::written`] is called.
    pub async fn wait(&self) {
        self.wake.notified().await;
    }
}

fn audience(keys: &[String]) -> String {
    format!(" {} ", keys.join(" "))
}

/// Append `events` in the caller's transaction. Hold [`Outbox::writer`] until the
/// transaction commits.
///
/// # Errors
/// The database's error; the caller's transaction is then rolled back with its fact.
pub async fn append(tx: &mut AnyConnection, events: &[Outgoing]) -> Result<(), sqlx::Error> {
    if events.is_empty() {
        return Ok(());
    }
    let last: i64 = sqlx::query("SELECT COALESCE(MAX(position), 0) FROM outbox")
        .fetch_one(&mut *tx)
        .await?
        .get(0);
    for (position, out) in (last + 1..).zip(events) {
        debug_assert!(
            out.audience
                .iter()
                .all(|k| !k.is_empty() && !k.contains(' '))
        );
        sqlx::query("INSERT INTO outbox (position, id, tenant, audience, type, event, written) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(position)
            .bind(out.event.id())
            .bind(&out.tenant)
            .bind(audience(&out.audience))
            .bind(out.event.ty())
            .bind(String::from_utf8_lossy(&cloudevents_kit::json::to_vec(&out.event)).into_owned())
            .bind(out.written)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// One stored event and its position.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// Its position in the outbox.
    pub position: i64,
    /// The event.
    pub event: Event,
}

/// A page reads at most this many stored events, so a narrow filter cannot turn one request
/// into a scan of the whole outbox; `next` then points past what was read.
pub const SCAN: usize = 1_000;

/// A page of a reader's events.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// The events, in order.
    pub events: Vec<Stored>,
    /// Where the next page starts: past every event this read looked at, matching or not.
    pub next: i64,
}

/// The events after `after` for `tenant` and audience key `key` that match `filter`, at most
/// `limit`.
///
/// # Errors
/// The database's error, or a stored event that no longer parses (as `Decode`).
pub async fn page(
    pool: &AnyPool,
    tenant: &str,
    key: &str,
    filter: Option<&Filters>,
    after: i64,
    limit: usize,
) -> Result<Page, sqlx::Error> {
    let chunk = i64::try_from(limit.clamp(1, SCAN)).unwrap_or(1_000);
    let mut events = Vec::new();
    let mut next = after;
    let mut scanned = 0;
    loop {
        let rows = sqlx::query("SELECT position, event FROM outbox WHERE tenant = $1 AND audience LIKE $2 AND position > $3 ORDER BY position LIMIT $4")
            .bind(tenant)
            .bind(format!("% {key} %"))
            .bind(next)
            .bind(chunk)
            .fetch_all(pool)
            .await?;
        let read = rows.len();
        scanned += read;
        for row in rows {
            let position: i64 = row.get(0);
            let text: String = row.get(1);
            let event = cloudevents_kit::json::from_slice(text.as_bytes())
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            if filter.is_none_or(|f| f.matches(&event)) {
                events.push(Stored { position, event });
            }
            next = position;
            if events.len() == limit {
                return Ok(Page { events, next });
            }
        }
        if read < usize::try_from(chunk).unwrap_or(usize::MAX) || scanned >= SCAN {
            return Ok(Page { events, next });
        }
    }
}

/// The lowest position still kept, if any.
///
/// # Errors
/// The database's error.
pub async fn oldest(pool: &AnyPool) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query("SELECT MIN(position) FROM outbox")
        .fetch_one(pool)
        .await
        .map(|r| r.get(0))
}

/// The highest position written, 0 before the first.
///
/// # Errors
/// The database's error.
pub async fn head(pool: &AnyPool) -> Result<i64, sqlx::Error> {
    sqlx::query("SELECT COALESCE(MAX(position), 0) FROM outbox")
        .fetch_one(pool)
        .await
        .map(|r| r.get(0))
}

/// Remove events written before `before` (Unix seconds) that every push subscriber has
/// received; the newest event always stays, so positions keep growing. Returns how many.
///
/// # Errors
/// The database's error.
pub async fn prune(pool: &AnyPool, before: i64) -> Result<u64, sqlx::Error> {
    let done = sqlx::query(
        "DELETE FROM outbox WHERE written < $1 \
         AND position < (SELECT MAX(position) FROM outbox) \
         AND position <= COALESCE((SELECT MIN(position) FROM subscriptions), position)",
    )
    .bind(before)
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sqlx::any::{AnyPoolOptions, install_default_drivers};

    pub(crate) async fn pool(dir: &tempfile::TempDir) -> AnyPool {
        install_default_drivers();
        let url = format!("sqlite://{}?mode=rwc", dir.path().join("o.db").display());
        let pool = AnyPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        for statement in SCHEMA {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool
    }

    pub(crate) fn event(id: &str, ty: &str) -> Event {
        Event::builder(id, "/t/a", ty).build().unwrap()
    }

    pub(crate) async fn write(pool: &AnyPool, outbox: &Outbox, events: &[(&str, &str, &[&str])]) {
        let _writer = outbox.writer().await;
        let mut tx = pool.begin().await.unwrap();
        let out: Vec<Outgoing> = events
            .iter()
            .map(|(tenant, id, keys)| Outgoing {
                tenant: (*tenant).into(),
                audience: keys.iter().map(|k| (*k).to_owned()).collect(),
                event: event(id, "de.konto.payment.booked"),
                written: 100,
            })
            .collect();
        append(&mut tx, &out).await.unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn a_reader_sees_its_tenant_and_audience_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let outbox = Outbox::default();
        write(
            &pool,
            &outbox,
            &[
                ("a", "1", &["operator"]),
                ("a", "2", &["operator", "engine:mako"]),
                ("b", "3", &["operator"]),
            ],
        )
        .await;
        write(
            &pool,
            &outbox,
            &[("a", "4", &["engine:telco"]), ("a", "5", &["operator"])],
        )
        .await;
        let ids = |p: &Page| {
            p.events
                .iter()
                .map(|s| s.event.id().to_owned())
                .collect::<Vec<_>>()
        };
        let operator = page(&pool, "a", "operator", None, 0, 10).await.unwrap();
        assert_eq!(ids(&operator), ["1", "2", "5"]);
        assert_eq!(operator.next, 5);
        let mako = page(&pool, "a", "engine:mako", None, 0, 10).await.unwrap();
        assert_eq!(ids(&mako), ["2"]);
        let first = page(&pool, "a", "operator", None, 0, 2).await.unwrap();
        assert_eq!(
            (ids(&first), first.next),
            (vec!["1".to_owned(), "2".to_owned()], 2)
        );
        let rest = page(&pool, "a", "operator", None, first.next, 2)
            .await
            .unwrap();
        assert_eq!(ids(&rest), ["5"]);
        assert_eq!(head(&pool).await.unwrap(), 5);
    }

    #[tokio::test]
    async fn a_rolled_back_fact_leaves_no_event() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let mut tx = pool.begin().await.unwrap();
        let out = Outgoing {
            tenant: "a".into(),
            audience: vec!["operator".into()],
            event: event("x", "t"),
            written: 1,
        };
        append(&mut tx, &[out]).await.unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(head(&pool).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_filter_skips_without_holding_the_cursor_back() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let outbox = Outbox::default();
        write(
            &pool,
            &outbox,
            &[("a", "1", &["operator"]), ("a", "2", &["operator"])],
        )
        .await;
        let none = Filters::parse(r#"[{"exact": {"type": "de.konto.bill.delivered"}}]"#).unwrap();
        let read = page(&pool, "a", "operator", Some(&none), 0, 10)
            .await
            .unwrap();
        assert_eq!((read.events.len(), read.next), (0, 2));
    }

    #[tokio::test]
    async fn pruning_keeps_the_newest_and_what_a_subscriber_still_owes() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let outbox = Outbox::default();
        write(
            &pool,
            &outbox,
            &[
                ("a", "1", &["operator"]),
                ("a", "2", &["operator"]),
                ("a", "3", &["operator"]),
            ],
        )
        .await;
        sqlx::query("INSERT INTO subscriptions (name, position, attempts) VALUES ('erp', 1, 0)")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(prune(&pool, 1_000).await.unwrap(), 1);
        assert_eq!(oldest(&pool).await.unwrap(), Some(2));
        sqlx::query("UPDATE subscriptions SET position = 3")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(prune(&pool, 1_000).await.unwrap(), 1);
        assert_eq!(oldest(&pool).await.unwrap(), Some(3), "the newest stays");
    }
}
