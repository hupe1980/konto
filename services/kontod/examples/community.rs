//! Two months of an energy community, for a running kontod or for a checker of one's own.
//!
//! ```bash
//! community seed http://localhost:8080   # deliver and seal October and November 2026
//! community print                        # readings, shares and prices, as JSON
//! ```
//!
//! `seed` sends what two companies' contract engines and clerks send, with the test suite's tokens, and
//! moves a simulated clock to the day each month is billed. On a kontod that has the bills it
//! does nothing. `print` is what an independent program recomputes the bills from.

#[path = "../tests/common/mod.rs"]
mod common;

use std::process::ExitCode;
use std::time::Duration;

use common::community::{self, CORRECTED, CORRECTED_RESIDUAL, Month, PLANT, Who};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

/// Ask until kontod answers, at most a minute.
async fn wait(client: &Client, url: &str) -> bool {
    for _ in 0..120 {
        if let Ok(answer) = client.get(format!("{url}/health")).send().await
            && answer.status().is_success()
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    false
}

#[expect(clippy::disallowed_methods, reason = "a program reads its environment")]
async fn seed(url: &str) -> Result<(), String> {
    let client = Client::new();
    if !wait(&client, url).await {
        return Err(format!("{url} does not answer"));
    }
    let there = client
        .get(format!("{url}/v1/bills/G-2026-000002"))
        .bearer_auth(Who::Clerk.token())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if there.status() != StatusCode::OK {
        let send = async |who: Who, method: &'static str, path: String, body: Value| {
            let mut request = client
                .request(
                    Method::from_bytes(method.as_bytes()).unwrap_or_default(),
                    format!("{url}{path}"),
                )
                .bearer_auth(who.token())
                .json(&body);
            // A change of a conditional resource names the tag it read first.
            if let Some(source) = common::tag_source(method, &path)
                && let Ok(read) = client
                    .get(format!("{url}{source}"))
                    .bearer_auth(who.token())
                    .send()
                    .await
                && let Some(tag) = read.headers().get(reqwest::header::ETAG)
            {
                request = request.header(reqwest::header::IF_MATCH, tag);
            }
            let answer = request
                .send()
                .await
                .unwrap_or_else(|e| panic!("{method} {path}: {e}"));
            let status = answer.status();
            let value: Value = answer.json().await.unwrap_or_default();
            assert!(status.is_success(), "{method} {path}: {status} {value}");
            value
        };
        // Without a simulated clock kontod answers 404 or 409, and the months are billed now.
        let begin = async |month: &Month| {
            let at = json!({ "now": format!("{}T08:00:00Z", month.issued) });
            let _ = client
                .put(format!("{url}/api/v1/dev/clock"))
                .json(&at)
                .send()
                .await;
        };
        for (account, number) in community::live(&send, &begin).await {
            println!("{number}  {account}");
        }
    }
    // The books handed to the general ledger: the open Übergabe, or a new one.
    let handover = match client
        .post(format!("{url}/v1/ledger/handovers"))
        .bearer_auth(common::TOKEN_ACCOUNTING)
        .send()
        .await
    {
        Ok(answer) => answer
            .json::<Value>()
            .await
            .ok()
            .and_then(|body| body["number"].as_u64()),
        Err(_) => None,
    };
    // In a container the browser reaches kontod under another address than this program.
    let page = std::env::var("KONTO_DEMO_URL").unwrap_or_else(|_| url.to_owned());
    println!(
        "\nEnergiegemeinschaft Lindenhof, Oktober und November 2026:\n  Mitglied:             {page}/portal/#token={token}&account={CORRECTED}\n  Anlage (Gutschrift):  {page}/portal/#token={token}&account={PLANT}\n  Reststrom (Musterwerke Nord, Oktober neu berechnet):\n                        {page}/portal/#token={nord}&account={CORRECTED_RESIDUAL}\n  Hauptbuch:            curl -H 'Authorization: Bearer {accounting}' {page}/v1/ledger/months/2026-11{datev}",
        datev = handover.map_or_else(String::new, |n| format!("\n  DATEV-Stapel November: curl -OJ -H 'Authorization: Bearer {accounting}' {page}/v1/ledger/handovers/{n}/datev/2026-11", accounting = common::TOKEN_ACCOUNTING)),
        token = common::TOKEN_PORTAL,
        nord = common::TOKEN_NORD_PORTAL,
        accounting = common::TOKEN_ACCOUNTING,
    );
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "a program reads its arguments")]
#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["print"] => {
            println!("{}", community::inputs());
            ExitCode::SUCCESS
        }
        ["seed", url] => match seed(url.trim_end_matches('/')).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("community: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("community seed <url> | community print");
            ExitCode::from(2)
        }
    }
}
