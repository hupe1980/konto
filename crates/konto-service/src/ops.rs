//! The operations listener: `/livez`, `/readyz` and `/metrics` (OpenMetrics) on their own
//! address, never on the public port, and the shutdown signal.

use std::future::Future;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;

/// What the operations listener asks of the service.
pub trait Operations: Clone + Send + Sync + 'static {
    /// Whether the service can serve: its database answers.
    fn ready(&self) -> impl Future<Output = bool> + Send;
    /// Its metrics in OpenMetrics text, without the final `# EOF`. Names start with the
    /// service's prefix; no label names a customer, an account or a person.
    fn metrics(&self) -> impl Future<Output = String> + Send;
    /// What the operator should fix but that does not stop the service, one German sentence
    /// each: `/readyz` lists them and stays ready.
    fn warnings(&self) -> impl Future<Output = Vec<String>> + Send {
        std::future::ready(Vec::new())
    }
}

/// The operations router.
pub fn router<O: Operations>(ops: O) -> Router {
    let ready = ops.clone();
    Router::new()
        .route("/livez", get(|| async { "ok" }))
        .route(
            "/readyz",
            get(move || {
                let ops = ready.clone();
                async move {
                    if !ops.ready().await {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            [(header::RETRY_AFTER, "5")],
                            "not ready\n",
                        )
                            .into_response();
                    }
                    let mut text = "ok\n".to_owned();
                    for warning in ops.warnings().await {
                        text.push_str("Warnung: ");
                        text.push_str(&warning);
                        text.push('\n');
                    }
                    text.into_response()
                }
            }),
        )
        .route(
            "/metrics",
            get(move || {
                let ops = ops.clone();
                async move {
                    let mut text = ops.metrics().await;
                    text.push_str("# EOF\n");
                    (
                        [(
                            header::CONTENT_TYPE,
                            "application/openmetrics-text; version=1.0.0; charset=utf-8",
                        )],
                        text,
                    )
                        .into_response()
                }
            }),
        )
}

/// One counter or gauge in OpenMetrics text.
pub fn metric(out: &mut String, name: &str, kind: &str, help: &str, samples: &[(&str, u64)]) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "# TYPE {name} {kind}\n# HELP {name} {help}");
    let suffix = if kind == "counter" { "_total" } else { "" };
    for (labels, value) in samples {
        let _ = writeln!(out, "{name}{suffix}{labels} {value}");
    }
}

/// Resolves when the process is asked to stop: Ctrl-C, or SIGTERM where there is one.
pub async fn shutdown() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct Fake(bool);

    impl Operations for Fake {
        fn ready(&self) -> impl Future<Output = bool> + Send {
            std::future::ready(self.0)
        }
        fn metrics(&self) -> impl Future<Output = String> + Send {
            let mut out = String::new();
            metric(
                &mut out,
                "konto_events_written",
                "counter",
                "Events written.",
                &[("", 3)],
            );
            std::future::ready(out)
        }
    }

    async fn get(app: Router, path: &str) -> (StatusCode, String) {
        let response = app
            .oneshot(
                axum::http::Request::get(path)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn probes_and_metrics_answer() {
        assert_eq!(get(router(Fake(true)), "/livez").await.0, StatusCode::OK);
        assert_eq!(
            get(router(Fake(false)), "/readyz").await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            get(router(Fake(true)), "/readyz").await,
            (StatusCode::OK, "ok\n".to_owned())
        );
        let (_, text) = get(router(Fake(true)), "/metrics").await;
        assert!(
            text.contains("konto_events_written_total 3\n") && text.ends_with("# EOF\n"),
            "{text}"
        );
    }
}
