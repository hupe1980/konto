//! What the operations listener reports: readiness, and counters that name no customer.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use std::time::Duration;

use konto_service::delivery::{self, Delivery, Metrics};
use konto_service::ops::{Operations, metric};
use konto_service::outbox;

use crate::state::AppState;

/// kontod's readiness and metrics.
#[derive(Clone)]
pub struct Ops {
    /// The service.
    pub state: AppState,
    /// Delivery's counters.
    pub delivery: Arc<Metrics>,
}

/// Events every push subscriber has received are kept this long for the feed's readers.
pub const KEEP: i64 = 30 * 24 * 3_600;

// A reader that was away for a week must find every event it missed.
const _: () = assert!(KEEP >= 7 * 24 * 3_600);

impl Ops {
    /// Start delivering to the configured subscribers and pruning what all of them received
    /// and is older than [`KEEP`]; the operations listener's state.
    ///
    /// # Errors
    ///
    /// The database's error while giving a new subscriber its cursor.
    pub async fn start(state: &AppState) -> Result<Self, sqlx::Error> {
        let clock = {
            let state = state.clone();
            Arc::new(move || state.transport())
        };
        let delivery = Delivery::new(
            state.store.pool().clone(),
            state.store.outbox().clone(),
            clock,
        );
        delivery.register(&state.subscribers).await?;
        // The tasks run as long as the process; nothing waits for them.
        drop(delivery.spawn(state.subscribers.clone()));
        let pruning = state.clone();
        tokio::spawn(async move {
            loop {
                let before = pruning.transport() - KEEP;
                if let Err(e) = outbox::prune(pruning.store.pool(), before).await {
                    tracing::error!("pruning the outbox: {e}");
                }
                tokio::time::sleep(Duration::from_secs(3_600)).await;
            }
        });
        Ok(Self {
            state: state.clone(),
            delivery: delivery.metrics(),
        })
    }
}

impl Operations for Ops {
    async fn ready(&self) -> bool {
        match self.state.store.ping().await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("not ready: {e}");
                false
            }
        }
    }

    async fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(crate::security_txt::read(&self.state).await.1.warning());
        out.extend(crate::legal::warnings(&self.state).await);
        out
    }

    async fn metrics(&self) -> String {
        let mut out = String::new();
        let pool = self.state.store.pool();
        let head = outbox::head(pool).await.unwrap_or_default();
        metric(
            &mut out,
            "konto_outbox_head",
            "gauge",
            "The position of the newest event written.",
            &[("", u64::try_from(head).unwrap_or_default())],
        );
        metric(
            &mut out,
            "konto_events_delivered",
            "counter",
            "Events delivered to push subscribers.",
            &[("", self.delivery.delivered.load(Ordering::Relaxed))],
        );
        metric(
            &mut out,
            "konto_delivery_failures",
            "counter",
            "Failed delivery attempts.",
            &[("", self.delivery.failures.load(Ordering::Relaxed))],
        );
        // Subscribers are named by the operator's configuration, never after a customer.
        let status = delivery::status(pool).await.unwrap_or_default();
        let lag: Vec<(String, u64)> = status
            .iter()
            .map(|s| {
                (
                    format!("{{subscriber=\"{}\"}}", s.name),
                    u64::try_from(head - s.position).unwrap_or_default(),
                )
            })
            .collect();
        let samples: Vec<(&str, u64)> = lag.iter().map(|(l, v)| (l.as_str(), *v)).collect();
        metric(
            &mut out,
            "konto_subscriber_lag",
            "gauge",
            "Events a push subscriber has not received yet.",
            &samples,
        );
        out
    }
}
