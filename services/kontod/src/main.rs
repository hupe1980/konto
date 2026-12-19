//! `kontod`: read the configuration, open the database, serve the API and the operations
//! listener, and deliver events until asked to stop. `kontod healthcheck` asks a running
//! kontod on this machine whether it is ready, for images without a shell.

use std::process::ExitCode;

use kontod::config::OPS_BIND;
use kontod::operations::Ops;
use kontod::{AppState, Config, Store, app};

async fn listen(bind: &str) -> Result<tokio::net::TcpListener, ExitCode> {
    tokio::net::TcpListener::bind(bind).await.map_err(|e| {
        tracing::error!("{bind} nicht nutzbar: {e}");
        ExitCode::from(2)
    })
}

/// Ask `/readyz` on the operations listener bound at `bind`: success when it answers 200.
async fn healthcheck(bind: &str) -> ExitCode {
    // A listener on every address is asked on this machine's own.
    let address = match bind.parse::<std::net::SocketAddr>() {
        Ok(a) if a.ip().is_unspecified() => format!("127.0.0.1:{}", a.port()),
        _ => bind.to_owned(),
    };
    let asked = reqwest::Client::new()
        .get(format!("http://{address}/readyz"))
        .timeout(std::time::Duration::from_secs(3))
        .send()
        .await;
    match asked {
        Ok(answer) if answer.status().is_success() => ExitCode::SUCCESS,
        Ok(answer) => {
            eprintln!("kontod: not ready: {}", answer.status());
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("kontod: {address} does not answer: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `kontod security-txt …`: print a security.txt draft for the operator to sign.
#[expect(
    clippy::disallowed_methods,
    reason = "the command reads the deployment's public origins from the environment"
)]
fn security_txt(arguments: impl Iterator<Item = String>) -> ExitCode {
    let hosts: Vec<String> = ["KONTO_PUBLIC_URL", "KONTO_SIGNIN_ORIGIN"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(|url| url.trim().trim_end_matches('/').to_owned())
        .filter(|url| !url.is_empty())
        .fold(Vec::new(), |mut all, url| {
            if !all.contains(&url) {
                all.push(url);
            }
            all
        });
    let now = time::OffsetDateTime::now_utc();
    match kontod::security_txt::Draft::from_args(arguments, &hosts).and_then(|d| d.render(now)) {
        Ok(text) => {
            print!("{text}");
            eprintln!(
                "kontod: Entwurf geschrieben. Mit `gpg --clearsign` signieren und die signierte Datei in KONTO_SECURITY_TXT nennen; kontod liefert sie dann unverändert aus."
            );
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("kontod: {why}");
            ExitCode::from(2)
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the binary reads its arguments and environment"
)]
#[tokio::main]
async fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        None => {}
        Some("healthcheck") => {
            let bind = std::env::var("KONTO_OPS_BIND").unwrap_or_default();
            return healthcheck(if bind.is_empty() { OPS_BIND } else { &bind }).await;
        }
        Some("security-txt") => return security_txt(arguments),
        Some(other) => {
            eprintln!(
                "kontod: unknown argument {other:?}; `kontod`, `kontod healthcheck` or `kontod security-txt`"
            );
            return ExitCode::from(2);
        }
    }
    if let Err(e) = kontod::logging(
        std::env::var("RUST_LOG").ok().as_deref(),
        std::env::var("LOG_FORMAT").ok().as_deref(),
    ) {
        eprintln!("kontod: {e}");
        return ExitCode::from(2);
    }
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    let store = match Store::open(&config.database_url).await {
        Ok(store) => store,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    let (bind, ops_bind) = (config.bind.clone(), config.ops_bind.clone());
    let (api, ops) = match (listen(&bind).await, listen(&ops_bind).await) {
        (Ok(api), Ok(ops)) => (api, ops),
        (Err(code), _) | (_, Err(code)) => return code,
    };
    if config.development {
        tracing::warn!("development mode: anyone who reaches {bind} may set the clock");
    }
    let state = AppState::new(store, config);
    if let Some(warning) = kontod::security_txt::read(&state).await.1.warning() {
        tracing::warn!("{warning}");
    }
    for warning in kontod::legal::warnings(&state).await {
        tracing::warn!("{warning}");
    }
    let operations = match Ops::start(&state).await {
        Ok(ops) => konto_service::ops::router(ops),
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    tokio::spawn(async move {
        if let Err(e) = axum::serve(ops, operations).await {
            tracing::error!("operations listener: {e}");
        }
    });
    tracing::info!("listening on {bind}, operations on {ops_bind}");
    let served = axum::serve(api, app(state))
        .with_graceful_shutdown(konto_service::ops::shutdown())
        .await;
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}
