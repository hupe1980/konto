//! Build a service that sits beside kontod as one of konto's own.
//!
//! kontod is the reference implementation; this is the shell it runs on, domain-free and
//! published, so a dunning-letter printer, a collection agency's connector or an ERP bridge
//! is written in an afternoon and behaves like kontod on the wire and in operations:
//!
//! - [`migrate`]: the schema, one migration at a time, on SQLite or PostgreSQL;
//! - [`config`]: variables from the environment, each also as `<NAME>_FILE`;
//! - [`problem`]: errors as RFC 9457 problem documents with konto's refusal codes;
//! - [`webhook`]: Standard Webhooks signing and verification, with key rotation;
//! - [`inbox`]: each received event applied once;
//! - [`outbox`]: events written with their fact, read in order by audience;
//! - [`delivery`]: the outbox pushed to subscribers, signed, in order, with backoff;
//! - [`ops`]: `/livez`, `/readyz` and `/metrics` on their own listener, and shutdown.
//!
//! `examples/dunning_letters.rs` is a complete service in under 250 lines. The event types
//! and payloads are in `konto-events`.

#![forbid(unsafe_code)]

pub mod config;
pub mod delivery;
pub mod inbox;
pub mod migrate;
pub mod ops;
pub mod outbox;
pub mod problem;
pub mod webhook;

pub use problem::Problem;
