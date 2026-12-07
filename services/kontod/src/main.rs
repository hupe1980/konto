//! `kontod`: read the configuration, open the database, serve the API and the operations
//! listener, and deliver events until asked to stop.

use std::process::ExitCode;

use kontod::operations::Ops;
use kontod::{AppState, Config, Store, app};

async fn listen(bind: &str) -> Result<tokio::net::TcpListener, ExitCode> {
    tokio::net::TcpListener::bind(bind).await.map_err(|e| {
        eprintln!("kontod: {bind} nicht nutzbar: {e}");
        ExitCode::from(2)
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("kontod: {e}");
            return ExitCode::from(2);
        }
    };
    let store = match Store::open(&config.database_url).await {
        Ok(store) => store,
        Err(e) => {
            eprintln!("kontod: {e}");
            return ExitCode::from(2);
        }
    };
    let (bind, ops_bind) = (config.bind.clone(), config.ops_bind.clone());
    let (api, ops) = match (listen(&bind).await, listen(&ops_bind).await) {
        (Ok(api), Ok(ops)) => (api, ops),
        (Err(code), _) | (_, Err(code)) => return code,
    };
    let state = AppState::new(store, config);
    let operations = match Ops::start(&state).await {
        Ok(ops) => konto_service::ops::router(ops),
        Err(e) => {
            eprintln!("kontod: {e}");
            return ExitCode::from(2);
        }
    };
    tokio::spawn(async move {
        if let Err(e) = axum::serve(ops, operations).await {
            eprintln!("kontod: operations listener: {e}");
        }
    });
    eprintln!("kontod: listening on {bind}, operations on {ops_bind}");
    let served = axum::serve(api, app(state))
        .with_graceful_shutdown(konto_service::ops::shutdown())
        .await;
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kontod: {e}");
            ExitCode::FAILURE
        }
    }
}
