//! `kontod`: read the configuration, open the database, serve.

use std::process::ExitCode;

use kontod::{AppState, Config, Store, app};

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
    let bind = config.bind.clone();
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("kontod: {bind} nicht nutzbar: {e}");
            return ExitCode::from(2);
        }
    };
    eprintln!("kontod: listening on {bind}");
    let served = axum::serve(listener, app(AppState::new(store, config)))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kontod: {e}");
            ExitCode::FAILURE
        }
    }
}
