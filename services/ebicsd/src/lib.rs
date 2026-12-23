//! ebicsd: konto's bank channel over EBICS 3.0.
//!
//! It holds the bank keys, which kontod never sees. Each pass takes the payment files of
//! confirmed runs from kontod's outbox to the bank, and brings the bank's statements,
//! notifications and status reports to kontod. Nothing is sent twice: a run is claimed before
//! it is sent, and an upload whose outcome is unknown waits until the bank's customer protocol
//! or a clerk settles it.

#![forbid(unsafe_code)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "ebicsd is a service: it reads its environment, files, the clock and the network"
)]

pub mod config;
pub mod files;
pub mod konto;
pub mod pass;

pub use config::{Config, ConfigError};
pub use konto::Konto;
pub use pass::{Report, check, once, recover, settle};
