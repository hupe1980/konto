//! A dunning-letter service beside kontod: it receives konto's signed events, applies each
//! once, and writes a letter for every approved suspension.
//!
//! The whole round trip runs in one process: the service starts, then the example plays
//! kontod and posts one event twice. Run it with
//!
//! ```text
//! cargo run -p konto-service --example dunning_letters
//! ```
//!
//! In production the key and database come from the environment (`DUNNING_KEY_FILE` for a
//! mounted secret), kontod lists the service in `KONTO_SUBSCRIBERS`, and the operations
//! listener answers the orchestrator's probes.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use konto_events::envelope::{Actor, Context, Emitter, open_as};
use konto_events::{Decision, suspension};
use konto_service::inbox::{self, Received, Seen};
use konto_service::migrate::{self, Migration};
use konto_service::ops::{self, Operations};
use konto_service::webhook::Keys;
use konto_service::{Problem, config};

/// A demonstration key; kontod holds the same one for this subscriber.
const DEMO_KEY: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";

const LETTERS: &str = "CREATE TABLE letters (suspension TEXT PRIMARY KEY, account TEXT NOT NULL, on_day TEXT NOT NULL)";

const MIGRATIONS: [Migration; 1] = [Migration {
    name: "inbox and letters",
    statements: &[inbox::SCHEMA, LETTERS],
}];

#[derive(Clone)]
struct App {
    db: migrate::Database,
    keys: Keys,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a service reads the clock; konto's domain crates take it as an argument"
)]
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

fn db(e: &sqlx::Error) -> Problem {
    eprintln!("dunning: {e}");
    Problem::Internal
}

/// `POST /events`: one `CloudEvent` in structured mode, signed by kontod.
async fn receive(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, Problem> {
    // The signature is checked on the raw bytes before anything is parsed.
    if !app.keys.verify(&headers, &body, now()) {
        return Err(Problem::Unauthorized);
    }
    let event = cloudevents_kit::json::from_slice(&body)
        .map_err(|e| Problem::Rejected(StatusCode::BAD_REQUEST, e.to_string()))?;
    // Only the type this service handles; anything else is acknowledged and ignored.
    let Ok(decided) = open_as::<suspension::Decided>(&event) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let digest = format!("{:016x}", digest(&body));
    match inbox::seen(&app.db.pool, "kontod", event.source(), event.id(), &digest)
        .await
        .map_err(|e| db(&e))?
    {
        Seen::Replay(_) => return Ok(StatusCode::NO_CONTENT),
        Seen::Conflict => {
            return Err(Problem::Rejected(
                StatusCode::CONFLICT,
                "Dieses Ereignis kam bereits mit anderem Inhalt.".into(),
            ));
        }
        Seen::Fresh => {}
    }
    let outcome = if decided.decision == Decision::Approved {
        sqlx::query("INSERT INTO letters (suspension, account, on_day) VALUES ($1, $2, $3)")
            .bind(&decided.suspension)
            .bind(&decided.account)
            .bind(decided.on.to_string())
            .execute(&app.db.pool)
            .await
            .map_err(|e| db(&e))?;
        "letter"
    } else {
        "declined"
    };
    let received = Received {
        sender: "kontod",
        tenant: &decided.creditor,
        source: event.source(),
        id: event.id(),
        kind: event.ty(),
        dataschema: suspension::DECIDED.dataschema,
        digest: &digest,
        outcome,
    };
    inbox::record(&app.db.pool, &received, now())
        .await
        .map_err(|e| db(&e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// A content digest for the inbox (FNV-1a): any stable hash of the bytes does.
fn digest(body: &[u8]) -> u64 {
    body.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Operations for App {
    async fn ready(&self) -> bool {
        sqlx::query("SELECT 1").execute(&self.db.pool).await.is_ok()
    }

    async fn metrics(&self) -> String {
        let letters: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM letters")
            .fetch_one(&self.db.pool)
            .await
            .unwrap_or_default();
        let mut out = String::new();
        ops::metric(
            &mut out,
            "dunning_letters",
            "gauge",
            "Letters written.",
            &[("", u64::try_from(letters).unwrap_or_default())],
        );
        out
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vars = config::environment("DUNNING_")?;
    let key = vars.get("DUNNING_KEY").map_or(DEMO_KEY, String::as_str);
    let url = vars
        .get("DUNNING_DATABASE_URL")
        .map_or("sqlite::memory:", String::as_str);
    let app = App {
        db: migrate::open(url, &MIGRATIONS).await?,
        keys: Keys::parse(&[key])?,
    };

    let api = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let probes = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = api.local_addr()?;
    let routes = Router::new()
        .route("/events", post(receive))
        .with_state(app.clone());
    tokio::spawn(async move { axum::serve(api, routes).await });
    tokio::spawn(axum::serve(probes, ops::router(app.clone())).into_future());

    // Now play kontod: an approved suspension, posted twice as a retry would.
    let decided = suspension::Decided {
        creditor: "stadtwerke".into(),
        account: "VK-1000123".into(),
        suspension: "s-42".into(),
        engine: "mako".into(),
        contract: "mako:vertrag/V-77".into(),
        decision: Decision::Approved,
        on: time::macros::date!(2027 - 04 - 01),
    };
    let context = Context {
        id: "0190f5c2-7d1e-7000-8000-000000000042",
        time: now(),
        correlationid: "s-42",
        causationid: None,
        actor: Actor::user("clerk:anna"),
    };
    let event =
        Emitter::new("https://konto.example/tenants/stadtwerke/kontod").emit(&decided, &context)?;
    let body = cloudevents_kit::json::to_vec(&event);
    let client = reqwest::Client::new();
    for attempt in 1..=2 {
        let headers = app
            .keys
            .headers(&format!("msg-{attempt}"), now(), &body)
            .ok_or("unsignable id")?;
        let status = client
            .post(format!("http://{address}/events"))
            .headers(headers)
            .header("content-type", "application/cloudevents+json")
            .body(body.clone())
            .send()
            .await?
            .status();
        println!("delivery {attempt}: {status}");
    }

    let letters: Vec<(String, String, String)> =
        sqlx::query_as("SELECT suspension, account, on_day FROM letters")
            .fetch_all(&app.db.pool)
            .await?;
    for (suspension, account, day) in &letters {
        let day = time::Date::parse(
            day,
            time::macros::format_description!("[year]-[month]-[day]"),
        )?;
        println!(
            "Mahnschreiben für {account}: Sperrung {suspension} genehmigt am {:02}.{:02}.{}.",
            day.day(),
            u8::from(day.month()),
            day.year()
        );
    }
    assert_eq!(letters.len(), 1, "applied once");
    Ok(())
}
