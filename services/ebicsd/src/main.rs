//! `ebicsd`: konto's bank channel. `ebicsd` runs a pass every `EBICSD_INTERVAL` until
//! SIGTERM, `ebicsd once` runs one, `ebicsd check` checks the setup.

#![expect(
    clippy::disallowed_methods,
    reason = "the binary reads its arguments, environment and keyring"
)]

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ebics_kit::{Client, Keyring};
use ebicsd::{Config, Konto, Report};

const USAGE: &str = "\
ebicsd: konto's bank channel over EBICS 3.0

Usage: ebicsd [run | once | check]

  run    a pass every EBICSD_INTERVAL until SIGTERM (the default)
  once   one pass, then exit; exit code 1 when anything went wrong
  check  check the keyring, the bank's rights and kontod, then exit

Environment:
  EBICS_KEYRING                          the keyring `ebics setup` wrote
  EBICS_PASSPHRASE | EBICS_PASSPHRASE_FILE
  EBICSD_KONTO_URL                       kontod, such as http://127.0.0.1:8080
  EBICSD_TOKEN | EBICSD_TOKEN_FILE       a kontod token of role bank
  EBICSD_DOWNLOADS                       default camt.053,camt.054,pain.002-sdd,pain.002-sct
  EBICSD_INTERVAL                        default 5m
  EBICSD_QUARANTINE                      default ./quarantine: files kontod refused
  RUST_LOG, LOG_FORMAT (text | json)
";

fn logging() -> Result<(), String> {
    let filter = tracing_subscriber::EnvFilter::try_new(
        std::env::var("RUST_LOG").as_deref().unwrap_or("info"),
    )
    .map_err(|e| format!("RUST_LOG: {e}"))?;
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()));
    match std::env::var("LOG_FORMAT").as_deref().unwrap_or("text") {
        "text" | "" => builder.with_target(false).init(),
        "json" => builder.json().flatten_event(true).init(),
        other => return Err(format!("LOG_FORMAT is {other}; text or json")),
    }
    Ok(())
}

/// The UTC time as `20270301T090000Z`, naming a pass's quarantined files.
fn stamp() -> String {
    let t = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

fn bank(config: &Config) -> Result<Client<ebics_kit::transport::Ureq>, String> {
    let keyring = Keyring::open(&config.keyring, config.passphrase.expose())
        .map_err(|e| format!("keyring {}: {e}", config.keyring.display()))?;
    let session = keyring
        .session()
        .map_err(|e| format!("keyring {}: {e}", config.keyring.display()))?;
    Client::new(session).map_err(|e| format!("bank: {e}"))
}

fn log(report: &Report) {
    tracing::info!(
        sent = report.sent.len(),
        refused = report.refused.len(),
        uncertain = report.uncertain.len(),
        unsent = report.unsent.len(),
        delivered = report.delivered,
        quarantined = report.quarantined,
        acknowledged = report.acknowledged,
        "pass"
    );
    for problem in &report.problems {
        tracing::error!("{problem}");
    }
}

fn check(config: &Config) -> ExitCode {
    let konto = Konto::new(&config.konto, config.token.expose());
    let mut lines = Vec::new();
    match bank(config) {
        Ok(mut client) => {
            let who = client.session().subscriber();
            lines.push((
                true,
                format!(
                    "keyring {}: {} at {}, partner {}, user {}",
                    config.keyring.display(),
                    who.host().as_str(),
                    who.url(),
                    who.partner().as_str(),
                    who.user().as_str()
                ),
            ));
            lines.extend(ebicsd::check(&mut client, &konto, &config.downloads));
        }
        Err(e) => lines.push((false, e)),
    }
    for (ok, line) in &lines {
        println!("{} {line}", if *ok { "✓" } else { "✗" });
    }
    if lines.iter().all(|(ok, _)| *ok) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run(config: &Config, forever: bool) -> ExitCode {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        if let Err(e) = signal_hook::flag::register(signal, stop.clone()) {
            tracing::error!("signal {signal}: {e}");
            return ExitCode::from(2);
        }
    }
    let konto = Konto::new(&config.konto, config.token.expose());
    let mut client = match bank(config) {
        Ok(client) => client,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    // Every claim left by a stopped ebicsd is reported before anything else is sent.
    loop {
        match ebicsd::recover(&konto) {
            Ok(_) => break,
            Err(e) if forever && !stop.load(Ordering::Relaxed) => {
                tracing::error!("{e}; asking again in a minute");
                pause(&stop, Duration::from_secs(60));
            }
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    loop {
        let report = ebicsd::once(
            &mut client,
            &konto,
            (&config.downloads, &config.quarantine, &stamp()),
        );
        log(&report);
        if !forever {
            return if report.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        pause(&stop, config.interval);
        if stop.load(Ordering::Relaxed) {
            tracing::info!("stopped");
            return ExitCode::SUCCESS;
        }
    }
}

/// Sleep for `wait`, waking within a second of a stop signal.
fn pause(stop: &AtomicBool, wait: Duration) {
    let mut left = wait;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let nap = left.min(Duration::from_secs(1));
        std::thread::sleep(nap);
        left -= nap;
    }
}

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_else(|| "run".to_owned());
    match command.as_str() {
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        "-V" | "--version" => {
            println!("ebicsd {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        "run" | "once" | "check" => {}
        other => {
            eprint!("ebicsd: unknown command {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    if let Err(e) = logging() {
        eprintln!("ebicsd: {e}");
        return ExitCode::from(2);
    }
    let vars: BTreeMap<String, String> = std::env::vars().collect();
    let config = match Config::from_vars(&vars) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("ebicsd: {e}");
            return ExitCode::from(2);
        }
    };
    match command.as_str() {
        "check" => check(&config),
        "once" => run(&config, false),
        _ => run(&config, true),
    }
}
