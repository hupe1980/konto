//! Webhook delivery from the outbox: each push subscriber gets its events one at a time, in
//! outbox order, signed with its key, until it answers 2xx.
//!
//! A subscriber's whole state is one cursor: the position it has received up to. A failed
//! attempt leaves the cursor and waits 2, 4, 8 … seconds, at most an hour, before the same
//! event again; nothing later is sent first and nothing is skipped. Every subscriber runs on
//! its own task, so a dead one delays nobody else.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cloudevents_kit::filter::Filters;
use sqlx::{AnyPool, Row};

use crate::outbox::{self, Outbox};
use crate::webhook::Keys;

/// How long one attempt may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The longest wait between two attempts, in seconds.
pub const MAX_BACKOFF: i64 = 3_600;
/// How often an idle subscriber looks for work without being woken.
const POLL: Duration = Duration::from_millis(500);

/// A push subscriber.
#[derive(Debug, Clone)]
pub struct Subscriber {
    /// Its name: the key of its cursor.
    pub name: String,
    /// The tenant it belongs to.
    pub tenant: String,
    /// Its audience key.
    pub audience: String,
    /// Where events are posted.
    pub url: reqwest::Url,
    /// The keys it issued; the first signs.
    pub keys: Keys,
    /// Which of its events it wants.
    pub filter: Option<Filters>,
}

/// Counters for the operations listener.
#[derive(Debug, Default)]
pub struct Metrics {
    /// Events delivered.
    pub delivered: AtomicU64,
    /// Attempts that failed.
    pub failures: AtomicU64,
}

/// Where a subscriber stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Its name.
    pub name: String,
    /// The position it has received up to.
    pub position: i64,
    /// Failed attempts at the next event.
    pub attempts: i64,
    /// When the next attempt is due (Unix seconds), while failing.
    pub next_attempt: Option<i64>,
    /// Why the last attempt failed: a status code or a transport error, never a body.
    pub last_error: Option<String>,
    /// When it last received an event.
    pub delivered: Option<i64>,
}

/// The clock delivery reads, in Unix seconds; injected so tests can move it.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Delivery for a set of subscribers.
#[derive(Clone)]
pub struct Delivery {
    pool: AnyPool,
    outbox: Outbox,
    client: reqwest::Client,
    clock: Clock,
    metrics: Arc<Metrics>,
}

impl std::fmt::Debug for Delivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Delivery").finish_non_exhaustive()
    }
}

impl Delivery {
    /// Delivery over `pool`, woken by `outbox`.
    ///
    /// # Panics
    /// When the HTTP client cannot be built (no TLS backend), which is a build error.
    #[must_use]
    pub fn new(pool: AnyPool, outbox: Outbox, clock: Clock) -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("an HTTP client");
        Self {
            pool,
            outbox,
            client,
            clock,
            metrics: Arc::default(),
        }
    }

    /// The counters.
    #[must_use]
    pub fn metrics(&self) -> Arc<Metrics> {
        Arc::clone(&self.metrics)
    }

    /// Give each subscriber its cursor: a new one starts at the current head and receives
    /// what is written from now on.
    ///
    /// # Errors
    /// The database's error.
    pub async fn register(&self, subscribers: &[Subscriber]) -> Result<(), sqlx::Error> {
        let head = outbox::head(&self.pool).await?;
        for s in subscribers {
            let known = sqlx::query("SELECT 1 FROM subscriptions WHERE name = $1")
                .bind(&s.name)
                .fetch_optional(&self.pool)
                .await?;
            if known.is_none() {
                sqlx::query(
                    "INSERT INTO subscriptions (name, position, attempts) VALUES ($1, $2, 0)",
                )
                .bind(&s.name)
                .bind(head)
                .execute(&self.pool)
                .await?;
            }
        }
        Ok(())
    }

    /// Deliver to `subscribers` until the process stops: one task each.
    #[must_use = "a task stops only with the process; keep or drop the handles deliberately"]
    pub fn spawn(&self, subscribers: Vec<Subscriber>) -> Vec<tokio::task::JoinHandle<()>> {
        subscribers
            .into_iter()
            .map(|s| {
                let this = self.clone();
                tokio::spawn(async move { this.run(&s).await })
            })
            .collect()
    }

    async fn run(&self, s: &Subscriber) {
        loop {
            let worked = match self.step(s).await {
                Ok(worked) => worked,
                Err(e) => {
                    eprintln!("delivery {}: {e}", s.name);
                    false
                }
            };
            if !worked {
                tokio::select! {
                    () = self.outbox.wait() => {}
                    () = tokio::time::sleep(POLL) => {}
                }
            }
        }
    }

    /// One attempt for `s`, if one is due: `true` when an event was delivered or skipped.
    ///
    /// # Errors
    /// The database's error.
    pub async fn step(&self, s: &Subscriber) -> Result<bool, sqlx::Error> {
        let now = (self.clock)();
        let row = sqlx::query(
            "SELECT position, attempts, next_attempt FROM subscriptions WHERE name = $1",
        )
        .bind(&s.name)
        .fetch_one(&self.pool)
        .await?;
        let (position, attempts, due): (i64, i64, Option<i64>) =
            (row.get(0), row.get(1), row.get(2));
        if due.is_some_and(|due| due > now) {
            return Ok(false);
        }
        let page = outbox::page(
            &self.pool,
            &s.tenant,
            &s.audience,
            s.filter.as_ref(),
            position,
            1,
        )
        .await?;
        let Some(next) = page.events.into_iter().next() else {
            if page.next > position {
                self.advance(&s.name, page.next, None).await?;
            }
            return Ok(false);
        };
        let body = cloudevents_kit::json::to_vec(&next.event);
        let outcome = match s.keys.headers(next.event.id(), now, &body) {
            None => Err("the event id is not a header value".to_owned()),
            Some(headers) => self
                .client
                .post(s.url.clone())
                .headers(headers)
                .header(http::header::CONTENT_TYPE, "application/cloudevents+json")
                .body(body)
                .send()
                .await
                .map_err(|e| transport(&e))
                .and_then(|r| {
                    if r.status().is_success() {
                        Ok(())
                    } else {
                        Err(format!("HTTP {}", r.status().as_u16()))
                    }
                }),
        };
        match outcome {
            Ok(()) => {
                self.advance(&s.name, next.position, Some(now)).await?;
                self.metrics.delivered.fetch_add(1, Ordering::Relaxed);
                Ok(true)
            }
            Err(why) => {
                let wait = 2_i64
                    .saturating_pow(u32::try_from(attempts + 1).unwrap_or(32))
                    .min(MAX_BACKOFF);
                sqlx::query("UPDATE subscriptions SET attempts = $1, next_attempt = $2, last_error = $3 WHERE name = $4")
                    .bind(attempts + 1)
                    .bind(now + wait)
                    .bind(why)
                    .bind(&s.name)
                    .execute(&self.pool)
                    .await?;
                self.metrics.failures.fetch_add(1, Ordering::Relaxed);
                Ok(false)
            }
        }
    }

    async fn advance(
        &self,
        name: &str,
        position: i64,
        delivered: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE subscriptions SET position = $1, attempts = 0, next_attempt = NULL, last_error = NULL, delivered = COALESCE($2, delivered) WHERE name = $3")
            .bind(position)
            .bind(delivered)
            .bind(name)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// A transport error without the URL (which may carry a token).
fn transport(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "connection refused or unreachable".into()
    } else {
        "transport error".into()
    }
}

/// Every push subscriber's state.
///
/// # Errors
/// The database's error.
pub async fn status(pool: &AnyPool) -> Result<Vec<Status>, sqlx::Error> {
    let rows = sqlx::query("SELECT name, position, attempts, next_attempt, last_error, delivered FROM subscriptions ORDER BY name")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|r| Status {
            name: r.get(0),
            position: r.get(1),
            attempts: r.get(2),
            next_attempt: r.get(3),
            last_error: r.get(4),
            delivered: r.get(5),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbox::tests::{pool, write};
    use axum::http::{HeaderMap, StatusCode};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicI64;

    const KEY: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";

    /// A receiver that fails `fail` times, then records what it got and verifies it.
    async fn receiver(fail: usize) -> (reqwest::Url, Arc<Mutex<Vec<String>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let left = Arc::new(Mutex::new(fail));
        let keys = Keys::parse(&[KEY]).unwrap();
        let (g, l) = (Arc::clone(&got), Arc::clone(&left));
        let app = axum::Router::new().route(
            "/hook",
            axum::routing::post(move |headers: HeaderMap, body: axum::body::Bytes| {
                let (g, l, keys) = (Arc::clone(&g), Arc::clone(&l), keys.clone());
                async move {
                    assert!(keys.verify(&headers, &body, 1_000), "signed with the key");
                    let mut left = l.lock().unwrap();
                    if *left > 0 {
                        *left -= 1;
                        return StatusCode::INTERNAL_SERVER_ERROR;
                    }
                    let event = cloudevents_kit::json::from_slice(&body).unwrap();
                    g.lock().unwrap().push(event.id().to_owned());
                    StatusCode::NO_CONTENT
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url.parse().unwrap(), got)
    }

    fn subscriber(name: &str, url: reqwest::Url) -> Subscriber {
        Subscriber {
            name: name.into(),
            tenant: "a".into(),
            audience: "operator".into(),
            url,
            keys: Keys::parse(&[KEY]).unwrap(),
            filter: None,
        }
    }

    #[tokio::test]
    async fn a_failing_subscriber_gets_each_event_in_order_once_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let outbox = Outbox::default();
        let now = Arc::new(AtomicI64::new(1_000));
        let clock = Arc::clone(&now);
        let delivery = Delivery::new(
            pool.clone(),
            outbox.clone(),
            Arc::new(move || clock.load(Ordering::Relaxed)),
        );
        let (url, got) = receiver(2).await;
        let erp = subscriber("erp", url);
        delivery.register(std::slice::from_ref(&erp)).await.unwrap();
        write(
            &pool,
            &outbox,
            &[("a", "1", &["operator"]), ("a", "2", &["operator"])],
        )
        .await;

        assert!(!delivery.step(&erp).await.unwrap(), "first attempt fails");
        assert!(!delivery.step(&erp).await.unwrap(), "not due yet");
        now.store(1_002, Ordering::Relaxed);
        assert!(!delivery.step(&erp).await.unwrap(), "second attempt fails");
        let failing = status(&pool).await.unwrap().remove(0);
        assert_eq!(
            (
                failing.attempts,
                failing.next_attempt,
                failing.last_error.as_deref()
            ),
            (2, Some(1_006), Some("HTTP 500"))
        );
        now.store(1_006, Ordering::Relaxed);
        assert!(delivery.step(&erp).await.unwrap());
        assert!(delivery.step(&erp).await.unwrap());
        assert!(!delivery.step(&erp).await.unwrap(), "nothing more");
        assert_eq!(*got.lock().unwrap(), ["1", "2"]);
        let done = status(&pool).await.unwrap().remove(0);
        assert_eq!(
            (done.position, done.attempts, done.last_error),
            (2, 0, None)
        );
        assert_eq!(delivery.metrics().failures.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn a_dead_subscriber_delays_nobody_and_backoff_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let outbox = Outbox::default();
        let delivery = Delivery::new(pool.clone(), outbox.clone(), Arc::new(|| 1_000));
        let (url, got) = receiver(0).await;
        let dead = subscriber("dead", "http://127.0.0.1:9/hook".parse().unwrap());
        let live = subscriber("live", url);
        delivery
            .register(&[dead.clone(), live.clone()])
            .await
            .unwrap();
        sqlx::query("UPDATE subscriptions SET attempts = 40 WHERE name = 'dead'")
            .execute(&pool)
            .await
            .unwrap();
        write(&pool, &outbox, &[("a", "1", &["operator"])]).await;
        let handles = delivery.spawn(vec![dead, live]);
        outbox.written();
        for _ in 0..50 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(*got.lock().unwrap(), ["1"]);
        let dead = status(&pool).await.unwrap().remove(0);
        assert_eq!(
            (dead.name.as_str(), dead.next_attempt),
            ("dead", Some(1_000 + MAX_BACKOFF))
        );
        for h in handles {
            h.abort();
        }
    }
}
