//! # kontod
//!
//! konto as a service: the bill, its documents and delivery, the ledger, collections and
//! the account screen over HTTP.
//!
//! - **One tenant per creditor.** The bearer token names the creditor, the actor and the
//!   role (`clerk`, `producer`, `courier`, `portal`); no route takes a creditor from the
//!   caller, and each route admits its roles before the body is read.
//! - **Customers sign in with passkeys.** A session cookie reaches only the accounts of the
//!   person's current grants, read on every request; holders share read-only until a date.
//!   One person may hold accounts at every creditor of the sign-in group, and each request
//!   reaches one creditor's (`?creditor=`).
//! - **The charge inbox.** Producers deliver `rated-charge@1` and their sections; konto
//!   assembles each account's bill from what it holds and previews the next one.
//! - **Evidence under the sealed digest.** A producer's trace of a line is taken only when it
//!   is the document the charge names and adds up to the billed quantity; the customer's
//!   browser checks it again with the same code.
//! - **Review, then confirm.** Sealing and allocation are two calls; a confirmed review is
//!   recorded in the same transaction as its effect and refused the second time. Sealing
//!   also queues the bill's delivery for a courier.
//! - **Commands, replayed.** Every booking appends one command with the journal head after
//!   it; on first use a tenant's books are rebuilt by replaying the commands and every head
//!   must match, which finds a changed or lost command. The heads are plain digests, so a
//!   writer who rewrites a head with its command is the database's access control to stop.
//! - **Mandate and delivery are konto's.** The holder, signed in, or a clerk grants or ends
//!   the SEPA mandate and chooses e-mail or post; every change is logged.
//! - **One clock, for the customer's own actions.** Expiry, consent and change times; every
//!   booking date is in the request. In development it can be simulated; what other machines
//!   judge, signatures and retries, stays on the real time.
//! - **German problems.** Errors are RFC 9457 documents with konto's refusal codes.

#![forbid(unsafe_code)]

pub mod access;
pub mod auth;
pub mod bank;
pub mod catalog;
pub mod conditional;
pub mod config;
pub mod debits;
pub mod desk;
mod dev;
pub mod earmarks;
mod emit;
pub mod erasure;
pub mod events;
pub mod evidence;
pub mod feed;
pub mod headers;
pub mod holders;
pub mod idempotency;
pub mod import;
pub mod ledger;
pub mod legal;
pub mod oidc;
pub mod operations;
pub mod payouts;
pub mod policy;
pub mod portal;
pub mod problem;
pub mod profiles;
pub mod receivables;
pub mod returns;
pub mod routes;
pub mod security_txt;
pub mod settings;
pub mod sites;
pub mod state;
pub mod store;
pub mod suspension;
pub mod transmissions;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};

pub use config::Config;
pub use state::AppState;
pub use store::Store;

/// The largest request body, in bytes.
pub const MAX_BODY: usize = 16 * 1024 * 1024;

/// The service's router; the development routes and the Kundenportal only when configured.
#[expect(clippy::too_many_lines, reason = "the route table, one route per line")]
pub fn app(state: AppState) -> Router {
    let mut router = Router::new()
        .route("/health", get(routes::health))
        .route(security_txt::PATH, get(security_txt::serve))
        .route("/security.txt", get(security_txt::legacy))
        .route(catalog::PATH, get(catalog::serve))
        .route("/openapi.json", get(routes::openapi))
        .route("/v1/legal", get(legal::read))
        .route("/v1/bills/preview", post(routes::bill_preview))
        .route("/v1/charges", post(routes::deliver_charges))
        .route(
            "/v1/charges/{charge}/evidence",
            put(evidence::put).layer(DefaultBodyLimit::max(evidence::MAX_DOCUMENT)),
        )
        .route("/v1/sections", post(routes::sections))
        .route("/v1/accounts/{account}/charges", get(routes::inbox))
        .route(
            "/v1/accounts/{account}/bills/preview",
            post(routes::account_preview),
        )
        .route(
            "/v1/accounts/{account}/bills/review",
            post(routes::account_review),
        )
        .route(
            "/v1/accounts/{account}/bills/confirm",
            post(routes::account_confirm),
        )
        .route("/v1/bills/{number}", get(routes::bill_read))
        .route(
            "/v1/bills/{number}/document",
            get(routes::bill_profile_document),
        )
        .route("/v1/bills/{number}/evidence/{charge}", get(evidence::read))
        .route("/v1/accounts/{account}/erasure", post(erasure::erase))
        .route("/v1/erasures/{id}", get(erasure::read))
        .route("/v1/erasures/{id}/confirmations", post(erasure::confirm))
        .route("/v1/bills/{number}/xrechnung", get(routes::xrechnung))
        .route("/v1/bills/{number}/html", get(routes::bill_html))
        .route("/v1/bills/{number}/pdf", get(routes::bill_pdf))
        .route("/v1/deliveries", get(routes::deliveries))
        .route("/v1/deliveries/{number}/sent", post(routes::delivery_sent))
        .route(
            "/v1/deliveries/{number}/failed",
            post(routes::delivery_failed),
        )
        .route(
            "/v1/deliveries/{number}/requeue",
            post(routes::delivery_requeue),
        )
        .route(
            "/v1/accounts/{account}/holder",
            get(holders::read)
                .put(holders::put)
                .post(holders::state_holder),
        )
        .route("/v1/payments", post(routes::payment))
        .route("/v1/payments/{id}", get(earmarks::read))
        .route("/v1/payments/{id}/release", post(earmarks::release))
        .route("/v1/payments/{id}/return", post(returns::take_back))
        .route(
            "/v1/payment-references/{reference}",
            put(earmarks::register).delete(earmarks::forget),
        )
        .route("/v1/receivables", post(receivables::receive))
        .route(
            "/v1/accounts/{account}/allocations/review",
            post(routes::allocation_review),
        )
        .route(
            "/v1/accounts/{account}/allocations/confirm",
            post(routes::allocation_confirm),
        )
        .route("/v1/accounts/{account}/items", get(routes::items))
        .route("/v1/accounts/{account}/statement", get(routes::statement))
        .route("/v1/accounts/{account}/overview", get(routes::overview))
        .route(
            "/v1/accounts/{account}/collections/assess",
            post(routes::collections),
        )
        .route(
            "/v1/accounts/{account}/invitations",
            post(access::invite_holder),
        )
        .route("/v1/accounts/{account}/access", get(access::access))
        .route("/v1/accounts/{account}/access/{id}", delete(access::revoke))
        .route("/v1/passkeys/{id}", delete(access::remove_passkey))
        .route("/v1/identities/{id}", delete(access::remove_identity))
        .route("/v1/accounts/{account}/settings", get(settings::settings))
        .route("/v1/accounts/{account}/payment", put(settings::payment))
        .route("/v1/accounts/{account}/delivery", put(settings::delivery))
        .route("/v1/signin", get(oidc::methods).post(access::signin_start))
        .route("/v1/signin/oidc", post(oidc::start))
        .route("/v1/signin/oidc/callback", get(oidc::callback))
        .route("/v1/signin/finish", post(access::signin_finish))
        .route("/v1/signin/register", post(access::register_start))
        .route("/v1/signin/register/finish", post(access::register_finish))
        .route("/v1/signout", post(access::signout))
        .route("/v1/me", get(access::me_read))
        .route("/v1/staff", get(access::staff))
        .route("/v1/staff/invitations", post(access::invite_staff))
        .route("/v1/staff/{id}", delete(access::end_staff))
        .route("/v1/search", get(desk::search))
        .route("/v1/worklist", get(desk::worklist))
        .route("/v1/me/invitations", post(access::redeem))
        .route(
            "/v1/me/delegations",
            get(access::delegations).post(access::share),
        )
        .route("/v1/me/delegations/{id}", delete(access::unshare))
        .route("/v1/events", post(events::receive))
        .route("/v1/accounts/{account}/suspensions", get(suspension::list))
        .route(
            "/v1/accounts/{account}/suspensions/proposal",
            post(suspension::proposal),
        )
        .route(
            "/v1/accounts/{account}/suspensions/decision",
            post(suspension::decision),
        )
        .route("/v1/orders", get(suspension::orders))
        .route("/v1/orders/claims", get(suspension::claims))
        .route("/v1/sites", get(sites::lookup).post(sites::bind))
        .route("/v1/sites/{id}", delete(sites::revoke))
        .route(
            "/v1/accounts/{account}/payout-account",
            put(payouts::put).delete(payouts::end),
        )
        .route(
            "/v1/accounts/{account}/payout-account/verification",
            post(payouts::verify),
        )
        .route("/v1/payouts/review", post(payouts::review))
        .route("/v1/payouts", get(payouts::list).post(payouts::confirm))
        .route("/v1/payouts/{id}/outcome", post(payouts::outcome))
        .route("/v1/payout-runs/{run}", get(payouts::run))
        .route("/v1/payout-runs/{run}/pain.001", get(payouts::file))
        .route("/v1/bank/files", post(bank::upload))
        .route("/v1/bank/outbox", get(transmissions::list))
        .route("/v1/bank/outbox/{run}", get(transmissions::file))
        .route("/v1/bank/outbox/{run}/claim", post(transmissions::claim))
        .route("/v1/bank/outbox/{run}/sent", post(transmissions::sent))
        .route("/v1/bank/outbox/{run}/failed", post(transmissions::failed))
        .route(
            "/v1/bank/outbox/{run}/requeue",
            post(transmissions::requeue),
        )
        .route("/v1/bank/lines", get(bank::lines))
        .route("/v1/bank/lines/{id}/assign", post(bank::assign))
        .route("/v1/bank/lines/{id}/dismiss", post(bank::dismiss))
        .route("/v1/debits/review", post(debits::review))
        .route("/v1/debits", get(debits::list).post(debits::confirm))
        .route("/v1/debits/{id}/return", post(debits::returned))
        .route("/v1/debit-runs/{run}", get(debits::run))
        .route("/v1/debit-runs/{run}/pain.008", get(debits::file))
        .route("/v1/ledger/handovers", get(ledger::list).post(ledger::cut))
        .route("/v1/ledger/handovers/{number}", get(ledger::read))
        .route(
            "/v1/ledger/handovers/{number}/outcome",
            post(ledger::outcome),
        )
        .route(
            "/v1/ledger/handovers/{number}/datev/{month}",
            get(ledger::datev),
        )
        .route("/v1/ledger/months/{month}", get(ledger::read_month))
        .route("/v1/ledger/imports", post(import::import))
        .route("/v1/feed", get(feed::feed))
        .route("/v1/subscriptions", get(feed::subscriptions))
        .route("/v1/event-types", get(feed::event_types))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            idempotency::layer,
        ))
        .layer(DefaultBodyLimit::max(MAX_BODY));
    if state.development {
        router = router.merge(dev::router());
    }
    if let Some(dir) = &state.portal {
        router = router.merge(portal::router(dir.clone()));
    }
    router
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            headers::layer,
        ))
        .with_state(state)
}

/// Logs to stderr: `RUST_LOG` filters (default `info`), `LOG_FORMAT` is `text` (default) or
/// `json`, one object per line for a log collector.
///
/// # Errors
///
/// A German sentence naming the variable that is not understood.
pub fn logging(filter: Option<&str>, format: Option<&str>) -> Result<(), String> {
    let filter = tracing_subscriber::EnvFilter::try_new(filter.unwrap_or("info"))
        .map_err(|e| format!("RUST_LOG ist ungültig: {e}"))?;
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()));
    match format.unwrap_or("text") {
        "text" | "" => builder.with_target(false).init(),
        "json" => builder.json().flatten_event(true).init(),
        other => {
            return Err(format!(
                "LOG_FORMAT ist „{other}“; erlaubt sind text und json."
            ));
        }
    }
    Ok(())
}
