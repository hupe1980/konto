//! The service's own data: tenants, the command log, number series, bills, used reviews,
//! the charge inbox, holders, the delivery outbox, and customer access (people, passkeys,
//! invitations, grants, ceremonies, sessions).
//!
//! Portable SQL (SQLite in development and tests, PostgreSQL in production) through
//! `sqlx::AnyPool`; every input is a bound parameter.

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::{AnyPool, Row};

mod bank;
mod desk;
mod earmarks;
mod handovers;
mod holders;
mod payouts;
mod profiles;
mod receivables;
mod transmissions;

pub use konto_service::migrate::{Migration, OpenError};
use konto_service::outbox::{self, Outbox, Outgoing};

pub use bank::{
    BankFile, DebitOutcome, DebitRow, DebitRunRow, ImportRow, Imported, LineRow, MandateEnd,
};
pub use earmarks::ReferenceRow;
pub use handovers::{HandoverRow, Report};
pub use holders::{Kept, StatementRow, Use};
pub use payouts::{PayoutAccount, PayoutRow, RunRow};
pub use profiles::{BindingRow, Bound, Claim, OrderRow, ProductRow, SuspensionRow};
pub use receivables::ReceivableRow;
pub use transmissions::{Opened, Step, Transmission};

/// Every migration, in order; version `n` is `MIGRATIONS[n - 1]`. Until konto's first
/// production deployment the schema is this one baseline, edited in place; a database of an
/// older kontod is refused and recreated. From then on a change is a new migration at the
/// end, and a released one is never edited. The baseline's name carries its statements'
/// digest (a test keeps it so), so an older database is refused by name instead of failing on
/// a column.
pub const MIGRATIONS: &[Migration] = &[Migration {
    name: "kontod baseline 67b5a027c094",
    statements: &[
        "CREATE TABLE tenants (creditor TEXT PRIMARY KEY, first_year BIGINT NOT NULL, last_year BIGINT NOT NULL)",
        "CREATE TABLE commands (creditor TEXT NOT NULL, seq BIGINT NOT NULL, kind TEXT NOT NULL, body TEXT NOT NULL, head TEXT NOT NULL, actor TEXT NOT NULL, PRIMARY KEY (creditor, seq))",
        "CREATE TABLE series (creditor TEXT NOT NULL, series TEXT NOT NULL, last BIGINT NOT NULL, PRIMARY KEY (creditor, series))",
        "CREATE TABLE bills (creditor TEXT NOT NULL, number TEXT NOT NULL, account TEXT NOT NULL, seq BIGINT NOT NULL, digest TEXT NOT NULL, body TEXT NOT NULL, context TEXT NOT NULL, PRIMARY KEY (creditor, number))",
        // Invoices other systems sealed. One is cancelled at most once.
        "CREATE TABLE receivables (creditor TEXT NOT NULL, number TEXT NOT NULL, account TEXT NOT NULL, seq BIGINT NOT NULL, issued TEXT NOT NULL, mandate TEXT, cancels TEXT, engine TEXT, PRIMARY KEY (creditor, number))",
        "CREATE UNIQUE INDEX receivables_cancels ON receivables (creditor, cancels)",
        // A confirmed review with the answer it was confirmed with, written with its effect, so a
        // retry after a crash past the commit gets that answer instead of a refusal.
        "CREATE TABLE used_reviews (review_id TEXT PRIMARY KEY, creditor TEXT NOT NULL, actor TEXT NOT NULL, action TEXT NOT NULL, seq BIGINT NOT NULL, outcome TEXT NOT NULL)",
        // A correction names its line in `corrects` and takes the next `position`, unique per
        // creditor and line, so two deliveries that race on one line cannot both land.
        "CREATE TABLE charges (creditor TEXT NOT NULL, reference TEXT NOT NULL, account TEXT NOT NULL, body TEXT NOT NULL, bill TEXT, zone TEXT NOT NULL, corrects TEXT, position BIGINT, engine TEXT, PRIMARY KEY (creditor, reference))",
        "CREATE UNIQUE INDEX charges_position ON charges (creditor, corrects, position)",
        // The producer's evidence for a charge, as its RFC 8785 text: the digest is the stored
        // bytes' own, so another document cannot take its place.
        "CREATE TABLE evidence (creditor TEXT NOT NULL, charge TEXT NOT NULL, account TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (creditor, charge))",
        "CREATE TABLE sections (creditor TEXT NOT NULL, contract TEXT NOT NULL, key TEXT NOT NULL, body TEXT NOT NULL, digest TEXT NOT NULL, PRIMARY KEY (creditor, contract, key))",
        "CREATE TABLE payments (creditor TEXT NOT NULL, id TEXT NOT NULL, account TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (creditor, id))",
        // The ISO 11649 reference a contract is paid under: payments that carry it are for it.
        "CREATE TABLE payment_references (creditor TEXT NOT NULL, reference TEXT NOT NULL, account TEXT NOT NULL, contract TEXT NOT NULL, created BIGINT NOT NULL, PRIMARY KEY (creditor, reference))",
        "CREATE TABLE holders (creditor TEXT NOT NULL, account TEXT NOT NULL, body TEXT NOT NULL, delivery TEXT NOT NULL, self_billing TEXT, folded TEXT NOT NULL, lead TEXT, since TEXT, stated BIGINT, PRIMARY KEY (creditor, account))",
        // What engines stated about an account's holder, in the order received. `holders`
        // names the holder id that leads (`lead`) and the statement in use (`since`, `stated`).
        "CREATE TABLE holder_statements (creditor TEXT NOT NULL, engine TEXT NOT NULL, reference TEXT NOT NULL, account TEXT NOT NULL, seq BIGINT NOT NULL, holder TEXT NOT NULL, valid_from TEXT NOT NULL, digest TEXT NOT NULL, body TEXT NOT NULL, delivery TEXT NOT NULL, contracts TEXT NOT NULL, document TEXT NOT NULL, PRIMARY KEY (creditor, engine, reference), UNIQUE (creditor, account, seq))",
        "CREATE TABLE deliveries (creditor TEXT NOT NULL, number TEXT NOT NULL, seq BIGINT NOT NULL, account TEXT NOT NULL, channel TEXT NOT NULL, address TEXT NOT NULL, document TEXT NOT NULL, subject TEXT NOT NULL, text TEXT NOT NULL, status TEXT NOT NULL, reference TEXT, reason TEXT, updated BIGINT NOT NULL, PRIMARY KEY (creditor, number))",
        "CREATE TABLE people (id TEXT PRIMARY KEY, name TEXT NOT NULL, created BIGINT NOT NULL)",
        "CREATE TABLE passkeys (id TEXT PRIMARY KEY, person TEXT NOT NULL, body TEXT NOT NULL, created BIGINT NOT NULL, used BIGINT)",
        "CREATE TABLE identities (id TEXT PRIMARY KEY, person TEXT NOT NULL, issuer TEXT NOT NULL, subject TEXT NOT NULL, created BIGINT NOT NULL, used BIGINT, UNIQUE (issuer, subject))",
        "CREATE TABLE invitations (hash TEXT PRIMARY KEY, id TEXT NOT NULL UNIQUE, creditor TEXT NOT NULL, account TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, ends TEXT, issued_by TEXT NOT NULL, issued BIGINT NOT NULL, expires BIGINT NOT NULL, ended_by TEXT, ended BIGINT)",
        "CREATE TABLE grants (id TEXT PRIMARY KEY, creditor TEXT NOT NULL, person TEXT NOT NULL, account TEXT NOT NULL, kind TEXT NOT NULL, ends TEXT, granted_by TEXT NOT NULL, granted BIGINT NOT NULL, name TEXT NOT NULL, revoked_by TEXT, revoked BIGINT)",
        "CREATE TABLE ceremonies (id TEXT PRIMARY KEY, kind TEXT NOT NULL, invitation TEXT, state TEXT NOT NULL, expires BIGINT NOT NULL)",
        "CREATE TABLE sessions (hash TEXT PRIMARY KEY, person TEXT NOT NULL, credential TEXT NOT NULL, expires BIGINT NOT NULL, method TEXT NOT NULL, authenticated BIGINT NOT NULL)",
        "CREATE TABLE mandates (creditor TEXT NOT NULL, reference TEXT NOT NULL, account TEXT NOT NULL, iban TEXT NOT NULL, account_holder TEXT NOT NULL, signed TEXT NOT NULL, channel TEXT NOT NULL, text TEXT NOT NULL, issued_by TEXT NOT NULL, issued BIGINT NOT NULL, ended_by TEXT, ended BIGINT, used TEXT, end_reason TEXT, PRIMARY KEY (creditor, reference))",
        "CREATE TABLE account_changes (creditor TEXT NOT NULL, account TEXT NOT NULL, seq BIGINT NOT NULL, at BIGINT NOT NULL, actor TEXT NOT NULL, kind TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY (creditor, account, seq))",
        "CREATE TABLE erasures (creditor TEXT NOT NULL, id TEXT NOT NULL, account TEXT NOT NULL, document TEXT NOT NULL, created BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        "CREATE TABLE erasure_confirmations (creditor TEXT NOT NULL, erasure TEXT NOT NULL, consumer TEXT NOT NULL, document TEXT NOT NULL, received BIGINT NOT NULL, PRIMARY KEY (creditor, erasure, consumer))",
        // Events by authenticated sender, source and id (CloudEvents CE-1), with their digest
        // to tell a replay from a conflict.
        konto_service::inbox::SCHEMA,
        konto_service::outbox::SCHEMA[0],
        konto_service::outbox::SCHEMA[1],
        "CREATE TABLE collection_terms (creditor TEXT NOT NULL, contract TEXT NOT NULL, producer TEXT NOT NULL, body TEXT NOT NULL, digest TEXT NOT NULL, received BIGINT NOT NULL, PRIMARY KEY (creditor, contract))",
        "CREATE TABLE products (creditor TEXT NOT NULL, engine TEXT NOT NULL, product TEXT NOT NULL, account TEXT, contract TEXT, state TEXT NOT NULL, sector TEXT NOT NULL, number TEXT, zone TEXT NOT NULL, energy TEXT, updated TEXT NOT NULL, client_reference TEXT, PRIMARY KEY (creditor, engine, product))",
        "CREATE TABLE suspensions (creditor TEXT NOT NULL, id TEXT NOT NULL, account TEXT NOT NULL, contract TEXT NOT NULL, engine TEXT NOT NULL, decision TEXT NOT NULL, reviewer TEXT NOT NULL, reason TEXT, decided_on TEXT NOT NULL, evidence TEXT NOT NULL, earliest TEXT, client_reference TEXT, lifted TEXT, claims TEXT, created BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        // Each suspended item is lifted by one resume order at most, whatever lifts it first.
        "CREATE TABLE order_lifts (creditor TEXT NOT NULL, suspend TEXT NOT NULL, item TEXT NOT NULL, resume TEXT NOT NULL, PRIMARY KEY (creditor, suspend, item))",
        "CREATE TABLE orders (creditor TEXT NOT NULL, client_reference TEXT NOT NULL, suspension TEXT NOT NULL, account TEXT NOT NULL, engine TEXT NOT NULL, body TEXT NOT NULL, state TEXT NOT NULL, finished BIGINT NOT NULL, reason_code TEXT, items TEXT NOT NULL, created BIGINT NOT NULL, updated BIGINT NOT NULL, last_event TEXT, PRIMARY KEY (creditor, client_reference))",
        // Which account a site of an engine's contract belongs to; at most one active binding
        // per site, revoked bindings stay on record.
        "CREATE TABLE site_bindings (id TEXT PRIMARY KEY, creditor TEXT NOT NULL, account TEXT NOT NULL, engine TEXT NOT NULL, contract TEXT NOT NULL, component TEXT NOT NULL, product TEXT NOT NULL, purpose TEXT NOT NULL, extensions TEXT, bound_at BIGINT NOT NULL, bound_by TEXT NOT NULL, revoked_at BIGINT, revoked_by TEXT)",
        "CREATE UNIQUE INDEX site_bindings_active ON site_bindings (creditor, engine, component) WHERE revoked_at IS NULL",
        // Where an account's credit is paid out: a change is a new row, verified by a second person.
        "CREATE TABLE payout_accounts (creditor TEXT NOT NULL, account TEXT NOT NULL, seq BIGINT NOT NULL, iban TEXT NOT NULL, name TEXT NOT NULL, entered_by TEXT NOT NULL, entered BIGINT NOT NULL, verified_by TEXT, verified BIGINT, ended_by TEXT, ended BIGINT, PRIMARY KEY (creditor, account, seq))",
        // A confirmed payout run and its credit transfer file, written once.
        "CREATE TABLE payout_runs (creditor TEXT NOT NULL, id TEXT NOT NULL, on_date TEXT NOT NULL, execution TEXT NOT NULL, created TEXT NOT NULL, confirmed_by TEXT NOT NULL, count BIGINT NOT NULL, total TEXT NOT NULL, file TEXT NOT NULL, PRIMARY KEY (creditor, id))",
        "CREATE TABLE payouts (creditor TEXT NOT NULL, id TEXT NOT NULL, run TEXT NOT NULL, account TEXT NOT NULL, amount TEXT NOT NULL, iban TEXT NOT NULL, name TEXT NOT NULL, remittance TEXT NOT NULL, state TEXT NOT NULL, outcome_on TEXT, reason TEXT, outcome_by TEXT, updated BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        // A confirmed direct debit run and its pain.008 file, written once; each debit keeps
        // the items it cleared, so a return reopens exactly those.
        "CREATE TABLE debit_runs (creditor TEXT NOT NULL, id TEXT NOT NULL, on_date TEXT NOT NULL, collection TEXT NOT NULL, created TEXT NOT NULL, confirmed_by TEXT NOT NULL, count BIGINT NOT NULL, total TEXT NOT NULL, file TEXT NOT NULL, PRIMARY KEY (creditor, id))",
        "CREATE TABLE debits (creditor TEXT NOT NULL, id TEXT NOT NULL, run TEXT NOT NULL, account TEXT NOT NULL, mandate TEXT NOT NULL, signed TEXT NOT NULL, sequence TEXT NOT NULL, amount TEXT NOT NULL, iban TEXT NOT NULL, name TEXT NOT NULL, remittance TEXT NOT NULL, cleared TEXT NOT NULL, state TEXT NOT NULL, outcome_on TEXT, reason TEXT, fee TEXT, updated BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        // A bank file read once, by the bank's message id: the same bytes again are a replay.
        // A run's way to the bank: open, claimed by the bank channel (sending), then sent,
        // uncertain or refused. Written with a run confirmed while a bank channel exists.
        "CREATE TABLE transmissions (creditor TEXT NOT NULL, run TEXT NOT NULL, kind TEXT NOT NULL, digest TEXT NOT NULL, state TEXT NOT NULL, order_id TEXT, reason TEXT, actor TEXT NOT NULL, updated BIGINT NOT NULL, PRIMARY KEY (creditor, run))",
        "CREATE TABLE bank_files (creditor TEXT NOT NULL, message TEXT NOT NULL, kind TEXT NOT NULL, digest TEXT NOT NULL, lines BIGINT NOT NULL, received_by TEXT NOT NULL, received BIGINT NOT NULL, PRIMARY KEY (creditor, message))",
        // One line of a statement or notification, by the bank's reference: what konto made
        // of it (`target`), or open for a clerk.
        "CREATE TABLE bank_lines (creditor TEXT NOT NULL, id TEXT NOT NULL, file TEXT NOT NULL, booked TEXT NOT NULL, amount TEXT NOT NULL, iban TEXT, name TEXT, remittance TEXT, end_to_end TEXT, mandate TEXT, reason TEXT, fee TEXT, state TEXT NOT NULL, target TEXT, account TEXT, rule TEXT, note TEXT, decided_by TEXT, updated BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        // A ledger import: the proof it passed, written with its bookings.
        "CREATE TABLE imports (creditor TEXT NOT NULL, id TEXT NOT NULL, on_date TEXT NOT NULL, accounts BIGINT NOT NULL, items BIGINT NOT NULL, total TEXT NOT NULL, digest TEXT NOT NULL, imported_by TEXT NOT NULL, imported BIGINT NOT NULL, PRIMARY KEY (creditor, id))",
        // The Übergaben to the general ledger: written once at the cut, then only their outcome
        // changes. The partial index keeps one open per creditor, whatever runs the cut.
        "CREATE TABLE handovers (creditor TEXT NOT NULL, number BIGINT NOT NULL, start_pos BIGINT NOT NULL, end_pos BIGINT NOT NULL, root TEXT NOT NULL, body TEXT NOT NULL, digest TEXT NOT NULL, days TEXT NOT NULL, postings BIGINT NOT NULL, documents BIGINT NOT NULL, total TEXT NOT NULL, status TEXT NOT NULL, reference TEXT, message TEXT, turnover TEXT, comparison TEXT, cut_by TEXT NOT NULL, cut_at TEXT NOT NULL, reported_by TEXT, reported_at TEXT, superseded_by BIGINT, PRIMARY KEY (creditor, number))",
        "CREATE UNIQUE INDEX handovers_open ON handovers (creditor) WHERE status = 'open'",
        // Idempotency-Key records, by the hash of the credential that sent them.
        "CREATE TABLE idempotency (scope TEXT NOT NULL, key TEXT NOT NULL, fingerprint TEXT NOT NULL, state TEXT NOT NULL, status BIGINT, content_type TEXT, body TEXT, created BIGINT NOT NULL, PRIMARY KEY (scope, key))",
    ],
}];

/// The schema version this kontod writes and reads.
#[expect(
    clippy::cast_possible_wrap,
    reason = "a handful of migrations, far below i64::MAX"
)]
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// The tables, for tests that need a clean database.
pub const TABLES: [&str; 46] = [
    "schema_migrations",
    "tenants",
    "commands",
    "series",
    "bills",
    "receivables",
    "used_reviews",
    "charges",
    "evidence",
    "sections",
    "payments",
    "payment_references",
    "holders",
    "holder_statements",
    "deliveries",
    "people",
    "passkeys",
    "identities",
    "invitations",
    "grants",
    "ceremonies",
    "sessions",
    "mandates",
    "account_changes",
    "erasures",
    "erasure_confirmations",
    "events",
    "collection_terms",
    "products",
    "suspensions",
    "orders",
    "order_lifts",
    "payout_accounts",
    "payout_runs",
    "payouts",
    "debit_runs",
    "debits",
    "transmissions",
    "bank_files",
    "bank_lines",
    "imports",
    "idempotency",
    "site_bindings",
    "outbox",
    "subscriptions",
    "handovers",
];

/// The service's database.
#[derive(Debug, Clone)]
pub struct Store {
    pool: AnyPool,
    outbox: Outbox,
    // Holds an in-memory database open while any clone of the store lives.
    _database: konto_service::migrate::Database,
}

/// One stored command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCommand {
    /// Its position in the creditor's log, from 1.
    pub seq: u64,
    /// The command as JSON.
    pub body: String,
    /// The journal head after it.
    pub head: String,
}

/// A confirmed review: who confirmed it, as which action, and the JSON answer they got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedReview {
    /// The review's id.
    pub id: String,
    /// Who confirmed it.
    pub actor: String,
    /// What it confirmed: `seal`, `allocate`, `collect` or `payout`.
    pub action: String,
    /// The answer of the confirmation, as JSON.
    pub outcome: String,
}

/// Everything one booking writes, in one transaction.
#[derive(Debug, Clone)]
pub struct Write {
    /// The tenant.
    pub creditor: String,
    /// The command's position.
    pub seq: u64,
    /// `seal`, `receive` or `allocate`.
    pub kind: &'static str,
    /// The command as JSON.
    pub body: String,
    /// The journal head after it.
    pub head: String,
    /// Who confirmed it.
    pub actor: String,
    /// `(series, previous, next)`: a compare-and-set on the series.
    pub series: Option<(String, u64, u64)>,
    /// A sealed bill.
    pub bill: Option<BillRow>,
    /// An invoice another system sealed.
    pub receivable: Option<ReceivableRow>,
    /// The confirmed review, with the answer it is confirmed with.
    pub review: Option<UsedReview>,
    /// `(id, account, body)` of a received payment.
    pub payment: Option<(String, String, String)>,
    /// `(bill number, charge references)`: charges this bill takes from the inbox.
    pub billed: Option<(String, Vec<String>)>,
    /// The sealed bill's delivery, queued with the seal.
    pub delivery: Option<Delivery>,
    /// A confirmed payout run and its transfers.
    pub payout_run: Option<(RunRow, Vec<PayoutRow>)>,
    /// `(payout, day, reason)` of a returned transfer.
    pub payout_return: Option<(String, String, Option<String>)>,
    /// A confirmed direct debit run and its debits.
    pub debit_run: Option<(DebitRunRow, Vec<DebitRow>)>,
    /// The transmission a run is confirmed with, when a bank channel takes it to the bank.
    pub transmission: Option<Opened>,
    /// A debit the bank rejected or returned.
    pub debit_outcome: Option<DebitOutcome>,
    /// The bank line this booking accounts for: a new line, or an open one decided.
    pub bank_line: Option<LineRow>,
    /// A ledger import and the mandates it brings.
    pub import: Option<Imported>,
    /// A mandate a return proved unusable, ended in this booking.
    pub mandate_end: Option<MandateEnd>,
    /// When it is written, Unix seconds.
    pub at: i64,
    /// The events reporting it, written with it.
    pub events: Vec<Outgoing>,
}

/// A sealed bill as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillRow {
    /// Its number.
    pub number: String,
    /// The contract account.
    pub account: String,
    /// konto's digest of the bill.
    pub digest: String,
    /// The bill as JSON.
    pub body: String,
    /// What the umbrella's `bill@1` needs beyond the bill: the zone and the section digests.
    pub context: String,
}

/// One received charge, with the zone its dates are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeRow {
    /// The producer's reference.
    pub reference: String,
    /// The contract account.
    pub account: String,
    /// konto's charge as JSON.
    pub body: String,
    /// The IANA zone of its service period.
    pub zone: String,
    /// The line it corrects and its position there, if it is a correction.
    pub correction: Option<(String, i64)>,
    /// The engine that delivered it, from its token or signed sender; `None` for a producer
    /// token without an engine.
    pub engine: Option<String>,
}

/// A received charge with the bill that took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCharge {
    /// konto's charge as JSON.
    pub body: String,
    /// The bill it is on, once sealed.
    pub bill: Option<String>,
    /// The IANA zone of its service period.
    pub zone: String,
}

/// One sealed bill on its way to the customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Delivery {
    /// The bill number.
    pub number: String,
    /// The contract account.
    pub account: String,
    /// `email` or `post`.
    pub channel: String,
    /// The e-mail address, or the postal address as lines.
    pub address: String,
    /// `pdf` or `xrechnung`.
    pub document: String,
    /// The message subject.
    pub subject: String,
    /// The message text.
    pub text: String,
    /// `pending`, `sent` or `failed`.
    pub status: String,
    /// The courier's reference for a sent delivery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

const DELIVERY_COLUMNS: &str =
    "number, account, channel, address, document, subject, text, status, reference, reason";

fn delivery(r: &sqlx::any::AnyRow) -> Delivery {
    Delivery {
        number: r.get(0),
        account: r.get(1),
        channel: r.get(2),
        address: r.get(3),
        document: r.get(4),
        subject: r.get(5),
        text: r.get(6),
        status: r.get(7),
        reference: r.get(8),
        reason: r.get(9),
    }
}

/// Why delivered charges did not store.
#[derive(Debug)]
pub enum ChargeError {
    /// A reference is already stored with another body.
    Changed(String),
    /// Another delivery took the position of the correction named.
    Conflict(String),
    /// The database failed.
    Database(sqlx::Error),
}

/// Why a write did not commit.
#[derive(Debug)]
pub enum CommitError {
    /// Another booking won: the series moved or the review or position is taken.
    Conflict,
    /// The database failed.
    Database(sqlx::Error),
}

fn int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn uint(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

/// Store a sealed bill `(number, account, digest, body)` inside the sealing transaction.
async fn keep_bill(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
    row: &BillRow,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO bills (creditor, number, account, seq, digest, body, context) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&w.creditor)
    .bind(&row.number)
    .bind(&row.account)
    .bind(int(w.seq))
    .bind(&row.digest)
    .bind(&row.body)
    .bind(&row.context)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Queue a sealed bill's delivery inside the sealing transaction.
async fn queue(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
    d: &Delivery,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO deliveries (creditor, number, seq, account, channel, address, document, subject, text, status, updated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)")
        .bind(&w.creditor)
        .bind(&d.number)
        .bind(int(w.seq))
        .bind(&d.account)
        .bind(&d.channel)
        .bind(&d.address)
        .bind(&d.document)
        .bind(&d.subject)
        .bind(&d.text)
        .bind(&d.status)
        .bind(w.at)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Store {
    /// The pool, for checks of what is stored.
    #[must_use]
    pub const fn pool(&self) -> &AnyPool {
        &self.pool
    }

    /// Connect and bring the schema to [`SCHEMA_VERSION`].
    ///
    /// # Errors
    ///
    /// An [`OpenError`]: the database's error, a failed migration (rolled back), or a
    /// database a newer kontod has migrated.
    pub async fn open(url: &str) -> Result<Self, OpenError> {
        let database = konto_service::migrate::open(url, MIGRATIONS).await?;
        Ok(Self {
            pool: database.pool.clone(),
            outbox: Outbox::default(),
            _database: database,
        })
    }

    /// Whether the database answers.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn ping(&self) -> Result<(), sqlx::Error> {
        sqlx::query("SELECT 1")
            .fetch_one(&self.pool)
            .await
            .map(|_| ())
    }

    /// The year range a tenant's books were created with.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn tenant_years(&self, creditor: &str) -> Result<Option<(i32, i32)>, sqlx::Error> {
        let row = sqlx::query("SELECT first_year, last_year FROM tenants WHERE creditor = $1")
            .bind(creditor)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| {
            let (a, b): (i64, i64) = (r.get(0), r.get(1));
            (i32::try_from(a).unwrap_or(0), i32::try_from(b).unwrap_or(0))
        }))
    }

    /// Record a new tenant's year range.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn create_tenant(
        &self,
        creditor: &str,
        years: (i32, i32),
    ) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO tenants (creditor, first_year, last_year) VALUES ($1, $2, $3)")
            .bind(creditor)
            .bind(i64::from(years.0))
            .bind(i64::from(years.1))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A tenant's commands in order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn commands(&self, creditor: &str) -> Result<Vec<StoredCommand>, sqlx::Error> {
        let rows =
            sqlx::query("SELECT seq, body, head FROM commands WHERE creditor = $1 ORDER BY seq")
                .bind(creditor)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|r| StoredCommand {
                seq: uint(r.get(0)),
                body: r.get(1),
                head: r.get(2),
            })
            .collect())
    }

    /// The last sequence used in a series, 0 for a new series.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn last_number(&self, creditor: &str, series: &str) -> Result<u64, sqlx::Error> {
        let row = sqlx::query("SELECT last FROM series WHERE creditor = $1 AND series = $2")
            .bind(creditor)
            .bind(series)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map_or(0, |r| uint(r.get(0))))
    }

    /// A sealed bill as JSON.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bill(&self, creditor: &str, number: &str) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query("SELECT body FROM bills WHERE creditor = $1 AND number = $2")
            .bind(creditor)
            .bind(number)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// A sealed bill's `bill@1` context as JSON: the zone and the section digests.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bill_context(
        &self,
        creditor: &str,
        number: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query("SELECT context FROM bills WHERE creditor = $1 AND number = $2")
            .bind(creditor)
            .bind(number)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// An account's sealed bills as JSON, in the order they were sealed.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bills_of(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows =
            sqlx::query("SELECT body FROM bills WHERE creditor = $1 AND account = $2 ORDER BY seq")
                .bind(creditor)
                .bind(account)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    /// A review confirmed before: who confirmed it, as what, and the answer they got.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn used_review(&self, review_id: &str) -> Result<Option<UsedReview>, sqlx::Error> {
        let row =
            sqlx::query("SELECT actor, action, outcome FROM used_reviews WHERE review_id = $1")
                .bind(review_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| UsedReview {
            id: review_id.to_owned(),
            actor: r.get(0),
            action: r.get(1),
            outcome: r.get(2),
        }))
    }

    /// Commit one booking: command, series advance, bill and used review, or nothing.
    ///
    /// # Errors
    ///
    /// [`CommitError::Conflict`] when another booking won; [`CommitError::Database`] otherwise.
    #[expect(
        clippy::too_many_lines,
        reason = "one write per part of a booking, in order"
    )]
    pub async fn commit(&self, w: &Write) -> Result<(), CommitError> {
        let db = CommitError::Database;
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await.map_err(db)?;
        let conflict = |e: sqlx::Error| match e.as_database_error() {
            Some(d) if d.is_unique_violation() => CommitError::Conflict,
            _ => CommitError::Database(e),
        };
        sqlx::query("INSERT INTO commands (creditor, seq, kind, body, head, actor) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(&w.creditor)
            .bind(int(w.seq))
            .bind(w.kind)
            .bind(&w.body)
            .bind(&w.head)
            .bind(&w.actor)
            .execute(&mut *tx)
            .await
            .map_err(conflict)?;
        if let Some((series, previous, next)) = &w.series {
            let moved = if *previous == 0 {
                sqlx::query("INSERT INTO series (creditor, series, last) VALUES ($1, $2, $3)")
                    .bind(&w.creditor)
                    .bind(series)
                    .bind(int(*next))
                    .execute(&mut *tx)
                    .await
                    .map_err(conflict)?
                    .rows_affected()
            } else {
                sqlx::query(
                    "UPDATE series SET last = $1 WHERE creditor = $2 AND series = $3 AND last = $4",
                )
                .bind(int(*next))
                .bind(&w.creditor)
                .bind(series)
                .bind(int(*previous))
                .execute(&mut *tx)
                .await
                .map_err(db)?
                .rows_affected()
            };
            if moved != 1 {
                return Err(CommitError::Conflict);
            }
        }
        if let Some(bill) = &w.bill {
            keep_bill(&mut tx, w, bill).await.map_err(conflict)?;
        }
        if let Some(receivable) = &w.receivable {
            receivables::keep(&mut tx, w, receivable)
                .await
                .map_err(conflict)?;
        }
        if let Some(review) = &w.review {
            sqlx::query("INSERT INTO used_reviews (review_id, creditor, actor, action, seq, outcome) VALUES ($1, $2, $3, $4, $5, $6)")
                .bind(&review.id)
                .bind(&w.creditor)
                .bind(&w.actor)
                .bind(&review.action)
                .bind(int(w.seq))
                .bind(&review.outcome)
                .execute(&mut *tx)
                .await
                .map_err(conflict)?;
        }
        if let Some((id, account, body)) = &w.payment {
            sqlx::query(
                "INSERT INTO payments (creditor, id, account, body) VALUES ($1, $2, $3, $4)",
            )
            .bind(&w.creditor)
            .bind(id)
            .bind(account)
            .bind(body)
            .execute(&mut *tx)
            .await
            .map_err(conflict)?;
        }
        if let Some((number, references)) = &w.billed {
            for reference in references {
                let taken = sqlx::query("UPDATE charges SET bill = $1 WHERE creditor = $2 AND reference = $3 AND bill IS NULL")
                    .bind(number)
                    .bind(&w.creditor)
                    .bind(reference)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?
                    .rows_affected();
                if taken != 1 {
                    return Err(CommitError::Conflict);
                }
            }
        }
        if let Some(d) = &w.delivery {
            queue(&mut tx, w, d).await.map_err(conflict)?;
        }
        payouts::keep(&mut tx, w).await?;
        bank::keep(&mut tx, w).await?;
        if let Some(t) = &w.transmission {
            transmissions::keep(&mut tx, &w.creditor, t, (&w.actor, w.at))
                .await
                .map_err(conflict)?;
        }
        outbox::append(&mut tx, &w.events).await.map_err(db)?;
        tx.commit().await.map_err(db)?;
        drop(writer);
        self.outbox.written();
        Ok(())
    }

    /// Append `events` to `tx`, commit it, release the outbox `writer` and wake delivery.
    pub(crate) async fn publish(
        &self,
        mut tx: sqlx::Transaction<'_, sqlx::Any>,
        writer: tokio::sync::MutexGuard<'_, ()>,
        events: &[Outgoing],
    ) -> Result<(), sqlx::Error> {
        outbox::append(&mut tx, events).await?;
        tx.commit().await?;
        drop(writer);
        if !events.is_empty() {
            self.outbox.written();
        }
        Ok(())
    }

    /// The outbox events are written to.
    #[must_use]
    pub const fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    /// Store delivered charges `(reference, body)` for `account`, all or none. An identical
    /// body is a replay; another body under a stored reference refuses the whole delivery.
    ///
    /// A delivery that collides with another committing at the same moment is tried once
    /// more against what that one stored: an engine's retry that overtook its own first
    /// attempt, after a timeout, is then a replay, not a conflict.
    ///
    /// # Errors
    ///
    /// [`ChargeError::Changed`] naming the reference, [`ChargeError::Conflict`] for a
    /// correction whose position another delivery took, or the database's error.
    pub async fn put_charges(
        &self,
        creditor: &str,
        charges: &[ChargeRow],
    ) -> Result<(usize, usize), ChargeError> {
        match self.put_charges_once(creditor, charges).await {
            Err(ChargeError::Conflict(_)) => self.put_charges_once(creditor, charges).await,
            stored => stored,
        }
    }

    async fn put_charges_once(
        &self,
        creditor: &str,
        charges: &[ChargeRow],
    ) -> Result<(usize, usize), ChargeError> {
        let db = ChargeError::Database;
        let mut tx = self.pool.begin().await.map_err(db)?;
        let (mut received, mut replayed) = (0, 0);
        for c in charges {
            let stored = sqlx::query(
                "SELECT body, zone, engine FROM charges WHERE creditor = $1 AND reference = $2",
            )
            .bind(creditor)
            .bind(&c.reference)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
            match stored {
                // A replay is the same document from the same engine.
                Some(row)
                    if row.get::<String, _>(0) == c.body
                        && row.get::<String, _>(1) == c.zone
                        && row.get::<Option<String>, _>(2) == c.engine =>
                {
                    replayed += 1;
                }
                Some(_) => return Err(ChargeError::Changed(c.reference.clone())),
                None => {
                    let (corrects, position) = c.correction.clone().unzip();
                    sqlx::query("INSERT INTO charges (creditor, reference, account, body, zone, corrects, position, engine) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
                        .bind(creditor)
                        .bind(&c.reference)
                        .bind(&c.account)
                        .bind(&c.body)
                        .bind(&c.zone)
                        .bind(corrects)
                        .bind(position)
                        .bind(&c.engine)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| match &e {
                            sqlx::Error::Database(d) if d.is_unique_violation() => {
                                ChargeError::Conflict(c.reference.clone())
                            }
                            _ => db(e),
                        })?;
                    received += 1;
                }
            }
        }
        tx.commit().await.map_err(db)?;
        Ok((received, replayed))
    }

    /// The charges a bill took, by reference, with the engine that delivered each.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn charge_engines(
        &self,
        creditor: &str,
        bill: &str,
    ) -> Result<BTreeMap<String, Option<String>>, sqlx::Error> {
        Ok(
            sqlx::query("SELECT reference, engine FROM charges WHERE creditor = $1 AND bill = $2")
                .bind(creditor)
                .bind(bill)
                .fetch_all(&self.pool)
                .await?
                .into_iter()
                .map(|row| (row.get(0), row.get(1)))
                .collect(),
        )
    }

    /// Store sections `(contract, key, body, digest)`, each replacing the contract's earlier
    /// section of that key.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_sections(
        &self,
        creditor: &str,
        sections: &[(String, String, String, String)],
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        for (contract, key, body, digest) in sections {
            sqlx::query("DELETE FROM sections WHERE creditor = $1 AND contract = $2 AND key = $3")
                .bind(creditor)
                .bind(contract)
                .bind(key)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO sections (creditor, contract, key, body, digest) VALUES ($1, $2, $3, $4, $5)")
                .bind(creditor)
                .bind(contract)
                .bind(key)
                .bind(body)
                .bind(digest)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }

    /// A received charge: `(account, body, bill)`, the bill set once it is billed.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn charge(
        &self,
        creditor: &str,
        reference: &str,
    ) -> Result<Option<(String, String, Option<String>)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT account, body, bill FROM charges WHERE creditor = $1 AND reference = $2",
        )
        .bind(creditor)
        .bind(reference)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1), r.get(2))))
    }

    /// The stored corrections of the line `original`, by position.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn line(&self, creditor: &str, original: &str) -> Result<Vec<String>, sqlx::Error> {
        Ok(sqlx::query(
            "SELECT body FROM charges WHERE creditor = $1 AND corrects = $2 ORDER BY position",
        )
        .bind(creditor)
        .bind(original)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|row| row.get(0))
        .collect())
    }

    /// A charge by its producer's reference, with its bill and zone.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn charge_with_zone(
        &self,
        creditor: &str,
        reference: &str,
    ) -> Result<Option<StoredCharge>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT body, bill, zone FROM charges WHERE creditor = $1 AND reference = $2",
        )
        .bind(creditor)
        .bind(reference)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| StoredCharge {
            body: r.get(0),
            bill: r.get(1),
            zone: r.get(2),
        }))
    }

    /// Keep a charge's evidence: `Some(replayed)`, or `None` when the account was erased.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_evidence(
        &self,
        creditor: &str,
        charge: &str,
        account: &str,
        body: &str,
    ) -> Result<Option<bool>, sqlx::Error> {
        // The writer lock orders this against an erasure, which holds it while it deletes.
        let writer = self.outbox.writer().await;
        let erased: i64 =
            sqlx::query("SELECT COUNT(*) FROM erasures WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(account)
                .fetch_one(&self.pool)
                .await?
                .get(0);
        if erased > 0 {
            return Ok(None);
        }
        let new = sqlx::query("INSERT INTO evidence (creditor, charge, account, body) VALUES ($1, $2, $3, $4) ON CONFLICT (creditor, charge) DO NOTHING")
            .bind(creditor)
            .bind(charge)
            .bind(account)
            .bind(body)
            .execute(&self.pool)
            .await?
            .rows_affected();
        drop(writer);
        Ok(Some(new == 0))
    }

    /// A charge's evidence document.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn evidence(
        &self,
        creditor: &str,
        charge: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        Ok(
            sqlx::query("SELECT body FROM evidence WHERE creditor = $1 AND charge = $2")
                .bind(creditor)
                .bind(charge)
                .fetch_optional(&self.pool)
                .await?
                .map(|r| r.get(0)),
        )
    }

    /// The charges of a bill that have evidence, in order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn evidenced(
        &self,
        creditor: &str,
        number: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        Ok(sqlx::query("SELECT e.charge FROM evidence e JOIN charges c ON c.creditor = e.creditor AND c.reference = e.charge WHERE c.creditor = $1 AND c.bill = $2 ORDER BY e.charge")
            .bind(creditor)
            .bind(number)
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect())
    }

    /// The bodies and zones of `account`'s charges not yet billed, each line followed by its
    /// corrections in the order of its history.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_charges(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        let rows = sqlx::query("SELECT body, zone FROM charges WHERE creditor = $1 AND account = $2 AND bill IS NULL ORDER BY COALESCE(corrects, reference), COALESCE(position, 0), reference")
            .bind(creditor)
            .bind(account)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    /// A contract's sections: `(key, body, digest)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn sections_of(
        &self,
        creditor: &str,
        contract: &str,
    ) -> Result<Vec<(String, String, String)>, sqlx::Error> {
        let rows = sqlx::query("SELECT key, body, digest FROM sections WHERE creditor = $1 AND contract = $2 ORDER BY key")
            .bind(creditor)
            .bind(contract)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect())
    }

    /// The bodies of `account`'s received payments.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payments(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        Self::bodies(
            sqlx::query(
                "SELECT body FROM payments WHERE creditor = $1 AND account = $2 ORDER BY id",
            )
            .bind(creditor)
            .bind(account)
            .fetch_all(&self.pool)
            .await?,
        )
    }

    /// The charge references a bill took.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn billed(&self, creditor: &str, number: &str) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT reference FROM charges WHERE creditor = $1 AND bill = $2 ORDER BY reference",
        )
        .bind(creditor)
        .bind(number)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    /// Record the account holder (the buyer without mandate and IBAN), keeping its delivery
    /// channel, by post for a new holder; the change is logged.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_holder(
        &self,
        creditor: &str,
        account: &str,
        (body, self_billing): (&str, Option<&str>),
        (actor, at): (&str, i64),
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let kept = sqlx::query(
            "UPDATE holders SET body = $1, self_billing = $2, folded = $3 WHERE creditor = $4 AND account = $5",
        )
        .bind(body)
        .bind(self_billing)
        .bind(crate::desk::search_key(account, body))
        .bind(creditor)
        .bind(account)
        .execute(&mut *tx)
        .await?;
        if kept.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO holders (creditor, account, body, delivery, self_billing, folded) VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(creditor)
            .bind(account)
            .bind(body)
            .bind(r#"{"channel":"post"}"#)
            .bind(self_billing)
            .bind(crate::desk::search_key(account, body))
            .execute(&mut *tx)
            .await?;
        }
        let change = match self_billing {
            Some(agreement) => format!(r#"{{"buyer":{body},"self_billing":{agreement}}}"#),
            None => body.to_owned(),
        };
        log(&mut tx, creditor, account, (actor, at), "holder", &change).await?;
        tx.commit().await
    }

    /// Change how the holder receives bills, and the buyer's electronic address with it;
    /// false when no holder is recorded.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_delivery(
        &self,
        creditor: &str,
        account: &str,
        (body, delivery): (&str, &str),
        (actor, at): (&str, i64),
        events: &[Outgoing],
    ) -> Result<bool, sqlx::Error> {
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE holders SET body = $1, delivery = $2, folded = $3 WHERE creditor = $4 AND account = $5",
        )
        .bind(body)
        .bind(delivery)
        .bind(crate::desk::search_key(account, body))
        .bind(creditor)
        .bind(account)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(false);
        }
        log(
            &mut tx,
            creditor,
            account,
            (actor, at),
            "delivery",
            delivery,
        )
        .await?;
        self.publish(tx, writer, events).await?;
        Ok(true)
    }

    /// The engine's statement in use, `(engine, document)`, when an engine stated the holder.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn leading_statement(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<(String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT s.engine, s.document FROM holder_statements s JOIN holders h ON h.creditor = s.creditor AND h.account = s.account WHERE s.creditor = $1 AND s.account = $2 AND s.holder = h.lead AND s.seq = h.stated",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }

    /// The account holder and its delivery channel, both as JSON.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn holder(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<(String, String)>, sqlx::Error> {
        let row =
            sqlx::query("SELECT body, delivery FROM holders WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(account)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }

    /// The holder's self-billing agreement, as JSON.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn self_billing(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let row =
            sqlx::query("SELECT self_billing FROM holders WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(account)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.and_then(|r| r.get(0)))
    }

    /// Deliveries in one status, oldest first, at most `limit`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn deliveries(
        &self,
        creditor: &str,
        status: &str,
        limit: u64,
    ) -> Result<Vec<Delivery>, sqlx::Error> {
        let sql = format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE creditor = $1 AND status = $2 ORDER BY seq LIMIT $3"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(creditor)
            .bind(status)
            .bind(int(limit))
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(delivery).collect())
    }

    /// One bill's delivery.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn delivery(
        &self,
        creditor: &str,
        number: &str,
    ) -> Result<Option<Delivery>, sqlx::Error> {
        let sql = format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE creditor = $1 AND number = $2"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(creditor)
            .bind(number)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.as_ref().map(delivery))
    }

    /// Move a delivery from status `from` to `to`, with the courier's reference or reason
    /// and, for a requeue by post, the new channel and address. Returns whether it moved:
    /// a compare-and-set, so two reports cannot both win.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn move_delivery(
        &self,
        creditor: &str,
        number: &str,
        from: &str,
        to: &Delivery,
        (events, at): (&[Outgoing], i64),
    ) -> Result<bool, sqlx::Error> {
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        let moved = sqlx::query("UPDATE deliveries SET status = $1, reference = $2, reason = $3, channel = $4, address = $5, updated = $6 WHERE creditor = $7 AND number = $8 AND status = $9")
            .bind(&to.status)
            .bind(&to.reference)
            .bind(&to.reason)
            .bind(&to.channel)
            .bind(&to.address)
            .bind(at)
            .bind(creditor)
            .bind(number)
            .bind(from)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if moved != 1 {
            return Ok(false);
        }
        self.publish(tx, writer, events).await?;
        Ok(true)
    }

    #[expect(clippy::unnecessary_wraps, reason = "keeps the callers' `?` uniform")]
    fn bodies(rows: Vec<sqlx::any::AnyRow>) -> Result<Vec<String>, sqlx::Error> {
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }
}

/// An invitation as stored: the code itself never is, only its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// SHA-256 of the code, hex.
    pub hash: String,
    /// Its id, which the grant it creates keeps.
    pub id: String,
    /// The tenant.
    pub creditor: String,
    /// The account it opens.
    pub account: String,
    /// `holder` or `delegate`.
    pub kind: String,
    /// The invited person's name.
    pub name: String,
    /// A delegation's last day, `YYYY-MM-DD`.
    pub ends: Option<String>,
    /// Who issued it.
    pub issued_by: String,
    /// When, in Unix seconds.
    pub issued: i64,
    /// Until when it can be used, in Unix seconds.
    pub expires: i64,
    /// When it was used, replaced or revoked.
    pub ended: Option<i64>,
}

macro_rules! invitation_columns {
    () => {
        "hash, id, creditor, account, kind, name, ends, issued_by, issued, expires, ended"
    };
}

fn invitation(r: &sqlx::any::AnyRow) -> Invitation {
    Invitation {
        hash: r.get(0),
        id: r.get(1),
        creditor: r.get(2),
        account: r.get(3),
        kind: r.get(4),
        name: r.get(5),
        ends: r.get(6),
        issued_by: r.get(7),
        issued: r.get(8),
        expires: r.get(9),
        ended: r.get(10),
    }
}

/// A person's access to an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// The tenant.
    pub creditor: String,
    /// Its id: the id of the invitation it came from.
    pub id: String,
    /// The person.
    pub person: String,
    /// The account.
    pub account: String,
    /// `holder` or `delegate`.
    pub kind: String,
    /// A delegation's last day, `YYYY-MM-DD`.
    pub ends: Option<String>,
    /// Who granted it: the invitation's issuer.
    pub granted_by: String,
    /// When, in Unix seconds.
    pub granted: i64,
    /// The name the invitation gave the person: what this creditor knows them as.
    pub name: String,
}

macro_rules! grant_columns {
    () => {
        "creditor, id, person, account, kind, ends, granted_by, granted, name"
    };
}

fn grant(r: &sqlx::any::AnyRow) -> Grant {
    Grant {
        creditor: r.get(0),
        id: r.get(1),
        person: r.get(2),
        account: r.get(3),
        kind: r.get(4),
        ends: r.get(5),
        granted_by: r.get(6),
        granted: r.get(7),
        name: r.get(8),
    }
}

/// A registered passkey, as listed to a clerk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyRow {
    /// The credential id, hex.
    pub id: String,
    /// The person.
    pub person: String,
    /// The library's passkey, as JSON.
    pub body: String,
    /// When registered, in Unix seconds.
    pub created: i64,
    /// Last sign-in, in Unix seconds.
    pub used: Option<i64>,
}

fn passkey(r: &sqlx::any::AnyRow) -> PasskeyRow {
    PasskeyRow {
        id: r.get(0),
        person: r.get(1),
        body: r.get(2),
        created: r.get(3),
        used: r.get(4),
    }
}

/// A person's login at the sign-in provider, as listed to a clerk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityRow {
    /// The link's own id, never the provider's subject.
    pub id: String,
    /// The person.
    pub person: String,
    /// The provider's issuer.
    pub issuer: String,
    /// When linked, in Unix seconds.
    pub created: i64,
    /// Last sign-in, in Unix seconds.
    pub used: Option<i64>,
}

fn identity(r: &sqlx::any::AnyRow) -> IdentityRow {
    IdentityRow {
        id: r.get(0),
        person: r.get(1),
        issuer: r.get(2),
        created: r.get(3),
        used: r.get(4),
    }
}

/// How a session was started: `passkey` or `oidc`.
pub type Method = &'static str;

/// A signed-in session, by the hash of its token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    /// The person.
    pub person: String,
    /// The passkey's or the login link's id it was started with.
    pub credential: String,
    /// `passkey` or `oidc`.
    pub method: String,
    /// When the person last authenticated, in Unix seconds; 0 when unknown.
    pub authenticated: i64,
    /// Until when, in Unix seconds.
    pub expires: i64,
}

/// A session to start.
#[derive(Debug, Clone)]
pub struct NewSession {
    /// The token's hash.
    pub hash: String,
    /// Until when, in Unix seconds.
    pub expires: i64,
    /// `passkey` or `oidc`.
    pub method: Method,
    /// When the person authenticated, in Unix seconds; 0 when unknown.
    pub authenticated: i64,
}

/// The credential a registration adds.
#[derive(Debug, Clone)]
pub enum NewCredential {
    /// A passkey: its credential id in hex and the library's state as JSON.
    Passkey {
        /// The credential id.
        id: String,
        /// The library's passkey.
        body: String,
    },
    /// A login at the provider.
    Identity {
        /// The link's id.
        id: String,
        /// The provider's issuer.
        issuer: String,
        /// The provider's subject.
        subject: String,
    },
}

impl NewCredential {
    fn id(&self) -> &str {
        match self {
            Self::Passkey { id, .. } | Self::Identity { id, .. } => id,
        }
    }
}

/// Everything a finished registration writes, in one transaction.
#[derive(Debug, Clone)]
pub struct Registration {
    /// The invitation it uses up.
    pub invitation: Invitation,
    /// The new person's id, or the signed-in person's.
    pub person: String,
    /// Whether the person is new.
    pub new_person: bool,
    /// The passkey or login it registers; none when an invitation joins a signed-in person.
    pub credential: Option<NewCredential>,
    /// The session it starts, with the credential.
    pub session: Option<NewSession>,
    /// Now, in Unix seconds.
    pub now: i64,
}

impl Store {
    /// Store an invitation. A holder invitation ends the account's pending one.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_invitation(&self, i: &Invitation) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        if i.kind == "holder" {
            sqlx::query(
                "UPDATE invitations SET ended = $1, ended_by = $2 WHERE creditor = $3 AND account = $4 AND kind = 'holder' AND ended IS NULL",
            )
            .bind(i.issued)
            .bind(&i.issued_by)
            .bind(&i.creditor)
            .bind(&i.account)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(concat!(
            "INSERT INTO invitations (",
            invitation_columns!(),
            ") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"
        ))
        .bind(&i.hash)
        .bind(&i.id)
        .bind(&i.creditor)
        .bind(&i.account)
        .bind(&i.kind)
        .bind(&i.name)
        .bind(&i.ends)
        .bind(&i.issued_by)
        .bind(i.issued)
        .bind(i.expires)
        .bind(i.ended)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// The invitation with this code hash.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn invitation(&self, hash: &str) -> Result<Option<Invitation>, sqlx::Error> {
        let row = sqlx::query(concat!(
            "SELECT ",
            invitation_columns!(),
            " FROM invitations WHERE hash = $1"
        ))
        .bind(hash)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(invitation))
    }

    /// An account's invitations that have not ended, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_invitations(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<Invitation>, sqlx::Error> {
        let rows = sqlx::query(concat!("SELECT ", invitation_columns!(), " FROM invitations WHERE creditor = $1 AND account = $2 AND ended IS NULL ORDER BY issued, id"))
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(invitation).collect())
    }

    /// End a pending invitation of an account; false when there was none.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn end_invitation(
        &self,
        creditor: &str,
        account: &str,
        id: &str,
        actor: &str,
        now: i64,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE invitations SET ended = $1, ended_by = $2 WHERE creditor = $3 AND account = $4 AND id = $5 AND ended IS NULL",
        )
        .bind(now)
        .bind(actor)
        .bind(creditor)
        .bind(account)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Write a finished registration: the invitation ends, the person, passkey, grant and
    /// session start. False, and nothing written, when the invitation ended meanwhile.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn register(&self, r: &Registration) -> Result<bool, sqlx::Error> {
        let i = &r.invitation;
        let mut tx = self.pool.begin().await?;
        let used = sqlx::query(
            "UPDATE invitations SET ended = $1, ended_by = $2 WHERE hash = $3 AND ended IS NULL",
        )
        .bind(r.now)
        .bind(format!("person:{}", r.person))
        .bind(&i.hash)
        .execute(&mut *tx)
        .await?;
        if used.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(false);
        }
        if r.new_person {
            sqlx::query("INSERT INTO people (id, name, created) VALUES ($1, $2, $3)")
                .bind(&r.person)
                .bind(&i.name)
                .bind(r.now)
                .execute(&mut *tx)
                .await?;
        }
        match &r.credential {
            Some(NewCredential::Passkey { id, body }) => {
                sqlx::query(
                    "INSERT INTO passkeys (id, person, body, created, used) VALUES ($1, $2, $3, $4, $5)",
                )
                .bind(id)
                .bind(&r.person)
                .bind(body)
                .bind(r.now)
                .bind(r.now)
                .execute(&mut *tx)
                .await?;
            }
            Some(NewCredential::Identity {
                id,
                issuer,
                subject,
            }) => {
                // Two browsers linking the same login race here: the second violates the
                // unique pair and rolls back.
                let linked = sqlx::query(
                    "INSERT INTO identities (id, person, issuer, subject, created, used) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (issuer, subject) DO NOTHING",
                )
                .bind(id)
                .bind(&r.person)
                .bind(issuer)
                .bind(subject)
                .bind(r.now)
                .bind(r.now)
                .execute(&mut *tx)
                .await?;
                if linked.rows_affected() != 1 {
                    tx.rollback().await?;
                    return Ok(false);
                }
            }
            None => {}
        }
        sqlx::query(concat!(
            "INSERT INTO grants (",
            grant_columns!(),
            ") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"
        ))
        .bind(&i.creditor)
        .bind(&i.id)
        .bind(&r.person)
        .bind(&i.account)
        .bind(&i.kind)
        .bind(&i.ends)
        .bind(&i.issued_by)
        .bind(r.now)
        .bind(&i.name)
        .execute(&mut *tx)
        .await?;
        if let (Some(session), Some(credential)) = (&r.session, &r.credential) {
            insert_session(&mut tx, session, &r.person, credential.id()).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// A person's name, as they set up their first access.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn person(&self, id: &str) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query("SELECT name FROM people WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// The passkey with this credential id.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn passkey(&self, id: &str) -> Result<Option<PasskeyRow>, sqlx::Error> {
        let row = sqlx::query("SELECT id, person, body, created, used FROM passkeys WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.as_ref().map(passkey))
    }

    /// A person's passkeys, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn passkeys_of(&self, person: &str) -> Result<Vec<PasskeyRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, person, body, created, used FROM passkeys WHERE person = $1 ORDER BY created, id",
        )
        .bind(person)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(passkey).collect())
    }

    /// Record a sign-in: the passkey's new state and the session it starts.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn signed_in(
        &self,
        key: &PasskeyRow,
        session: &NewSession,
        now: i64,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE passkeys SET body = $1, used = $2 WHERE id = $3")
            .bind(&key.body)
            .bind(now)
            .bind(&key.id)
            .execute(&mut *tx)
            .await?;
        insert_session(&mut tx, session, &key.person, &key.id).await?;
        tx.commit().await
    }

    /// The link of a login, by the provider's issuer and subject.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn identity(
        &self,
        issuer: &str,
        subject: &str,
    ) -> Result<Option<IdentityRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, person, issuer, created, used FROM identities WHERE issuer = $1 AND subject = $2",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(identity))
    }

    /// A person's links, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn identities_of(&self, person: &str) -> Result<Vec<IdentityRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, person, issuer, created, used FROM identities WHERE person = $1 ORDER BY created, id",
        )
        .bind(person)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(identity).collect())
    }

    /// Record a sign-in with a linked login and the session it starts.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn signed_in_with(
        &self,
        link: &IdentityRow,
        session: &NewSession,
        now: i64,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE identities SET used = $1 WHERE id = $2")
            .bind(now)
            .bind(&link.id)
            .execute(&mut *tx)
            .await?;
        insert_session(&mut tx, session, &link.person, &link.id).await?;
        tx.commit().await
    }

    /// Remove a login link of a person who has or had a grant at `creditor`, and end every
    /// session started with it; false when there was none.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn remove_identity(&self, creditor: &str, id: &str) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let gone = sqlx::query(
            "DELETE FROM identities WHERE id = $1 AND person IN (SELECT person FROM grants WHERE creditor = $2)",
        )
        .bind(id)
        .bind(creditor)
        .execute(&mut *tx)
        .await?;
        if gone.rows_affected() == 1 {
            sqlx::query("DELETE FROM sessions WHERE credential = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(gone.rows_affected() == 1)
    }

    /// Remove a passkey of a person who has or had a grant at `creditor`, and end every
    /// session started with it; false when there was none. A lost device is lost for every
    /// creditor, so the sessions end everywhere.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn remove_passkey(&self, creditor: &str, id: &str) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let gone = sqlx::query(
            "DELETE FROM passkeys WHERE id = $1 AND person IN (SELECT person FROM grants WHERE creditor = $2)",
        )
        .bind(id)
        .bind(creditor)
        .execute(&mut *tx)
        .await?;
        if gone.rows_affected() == 1 {
            sqlx::query("DELETE FROM sessions WHERE credential = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(gone.rows_affected() == 1)
    }

    /// The session with this token hash.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn session(&self, hash: &str) -> Result<Option<SessionRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT person, credential, method, authenticated, expires FROM sessions WHERE hash = $1",
        )
        .bind(hash)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| SessionRow {
            person: r.get(0),
            credential: r.get(1),
            method: r.get(2),
            authenticated: r.get(3),
            expires: r.get(4),
        }))
    }

    /// End a session.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn end_session(&self, hash: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM sessions WHERE hash = $1")
            .bind(hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A person's grants at every creditor that are not revoked, by creditor and account.
    /// Their end dates are the caller's to check.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn grants_of(&self, person: &str) -> Result<Vec<Grant>, sqlx::Error> {
        let rows = sqlx::query(concat!("SELECT ", grant_columns!(), " FROM grants WHERE person = $1 AND revoked IS NULL ORDER BY creditor, account, granted, id"))
        .bind(person)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(grant).collect())
    }

    /// An account's grants that are not revoked, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn grants_on(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<Grant>, sqlx::Error> {
        let rows = sqlx::query(concat!("SELECT ", grant_columns!(), " FROM grants WHERE creditor = $1 AND account = $2 AND revoked IS NULL ORDER BY granted, id"))
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(grant).collect())
    }

    /// The ended grants on `account`, newest first, at most 50: `(grant, revoked_by, revoked)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn ended_grants_on(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<(Grant, String, i64)>, sqlx::Error> {
        let rows = sqlx::query(concat!("SELECT ", grant_columns!(), ", revoked_by, revoked FROM grants WHERE creditor = $1 AND account = $2 AND revoked IS NOT NULL ORDER BY revoked DESC, id LIMIT 50"))
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| (grant(r), r.get(9), r.get(10)))
            .collect())
    }

    /// Revoke a grant on an account, keeping its row; false when there was none.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn revoke_grant(
        &self,
        creditor: &str,
        account: &str,
        id: &str,
        actor: &str,
        now: i64,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE grants SET revoked = $1, revoked_by = $2 WHERE creditor = $3 AND account = $4 AND id = $5 AND revoked IS NULL",
        )
        .bind(now)
        .bind(actor)
        .bind(creditor)
        .bind(account)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// A grant's revocation record: `(revoked_by, revoked)`, for audits and tests.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn revocation(&self, id: &str) -> Result<Option<(String, i64)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT revoked_by, revoked FROM grants WHERE id = $1 AND revoked IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }

    /// Open a ceremony: purge expired ones, refuse when `limit` are open. False when full.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_ceremony(
        &self,
        id: &str,
        kind: &str,
        invitation: Option<&str>,
        state: &str,
        (now, expires): (i64, i64),
        limit: i64,
    ) -> Result<bool, sqlx::Error> {
        sqlx::query("DELETE FROM ceremonies WHERE expires <= $1")
            .bind(now)
            .execute(&self.pool)
            .await?;
        let open: i64 = sqlx::query("SELECT COUNT(*) FROM ceremonies")
            .fetch_one(&self.pool)
            .await?
            .get(0);
        if open >= limit {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO ceremonies (id, kind, invitation, state, expires) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id)
        .bind(kind)
        .bind(invitation)
        .bind(state)
        .bind(expires)
        .execute(&self.pool)
        .await?;
        Ok(true)
    }

    /// Take a ceremony that has not expired: it is deleted, so only the first finish gets it.
    /// Returns `(invitation hash, state)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn take_ceremony(
        &self,
        id: &str,
        kind: &str,
        now: i64,
    ) -> Result<Option<(Option<String>, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT invitation, state FROM ceremonies WHERE id = $1 AND kind = $2 AND expires > $3",
        )
        .bind(id)
        .bind(kind)
        .bind(now)
        .fetch_optional(&self.pool)
        .await?;
        let taken = sqlx::query("DELETE FROM ceremonies WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(row
            .filter(|_| taken.rows_affected() == 1)
            .map(|r| (r.get(0), r.get(1))))
    }
}

/// Start a session, in the caller's transaction.
async fn insert_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    session: &NewSession,
    person: &str,
    credential: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sessions (hash, person, credential, method, authenticated, expires) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&session.hash)
    .bind(person)
    .bind(credential)
    .bind(session.method)
    .bind(session.authenticated)
    .bind(session.expires)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Append one change to an account's log, in the caller's transaction.
pub(crate) async fn log(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    account: &str,
    (actor, at): (&str, i64),
    kind: &str,
    body: &str,
) -> Result<(), sqlx::Error> {
    let last: Option<i64> =
        sqlx::query("SELECT MAX(seq) FROM account_changes WHERE creditor = $1 AND account = $2")
            .bind(creditor)
            .bind(account)
            .fetch_one(&mut **tx)
            .await?
            .get(0);
    sqlx::query(
        "INSERT INTO account_changes (creditor, account, seq, at, actor, kind, body) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(creditor)
    .bind(account)
    .bind(last.unwrap_or(0) + 1)
    .bind(at)
    .bind(actor)
    .bind(kind)
    .bind(body)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// A SEPA direct debit mandate, as issued; ended, never edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mandate {
    /// The mandate reference, `{account}-{nn}`.
    pub reference: String,
    /// The account.
    pub account: String,
    /// The debtor's IBAN, normalised.
    pub iban: String,
    /// The name of the bank account's holder.
    pub account_holder: String,
    /// The day it was signed, `YYYY-MM-DD`.
    pub signed: String,
    /// `online` or `paper`.
    pub channel: String,
    /// The text the debtor agreed to.
    pub text: String,
    /// Who issued it.
    pub issued_by: String,
    /// When, in Unix seconds.
    pub issued: i64,
}

/// One logged change of an account's holder, payment or delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// When, in Unix seconds.
    pub at: i64,
    /// Who.
    pub actor: String,
    /// `holder`, `payment` or `delivery`.
    pub kind: String,
    /// What, as JSON.
    pub body: String,
}

impl Store {
    /// The account's current mandate.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn mandate(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<Mandate>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT reference, account, iban, account_holder, signed, channel, text, issued_by, issued FROM mandates WHERE creditor = $1 AND account = $2 AND ended IS NULL",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| Mandate {
            reference: r.get(0),
            account: r.get(1),
            iban: r.get(2),
            account_holder: r.get(3),
            signed: r.get(4),
            channel: r.get(5),
            text: r.get(6),
            issued_by: r.get(7),
            issued: r.get(8),
        }))
    }

    /// How many mandates the account ever had, ended ones included.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn mandates_issued(&self, creditor: &str, account: &str) -> Result<i64, sqlx::Error> {
        Ok(
            sqlx::query("SELECT COUNT(*) FROM mandates WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(account)
                .fetch_one(&self.pool)
                .await?
                .get(0),
        )
    }

    /// End the account's current mandate and issue `next`, if any, logging the change.
    ///
    /// # Errors
    ///
    /// The database's error, also when another change issued the same reference first.
    pub async fn replace_mandate(
        &self,
        creditor: &str,
        account: &str,
        next: Option<&Mandate>,
        (actor, at): (&str, i64),
        change: &str,
        events: &[Outgoing],
    ) -> Result<(), sqlx::Error> {
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE mandates SET ended = $1, ended_by = $2 WHERE creditor = $3 AND account = $4 AND ended IS NULL",
        )
        .bind(at)
        .bind(actor)
        .bind(creditor)
        .bind(account)
        .execute(&mut *tx)
        .await?;
        if let Some(m) = next {
            sqlx::query(
                "INSERT INTO mandates (creditor, reference, account, iban, account_holder, signed, channel, text, issued_by, issued) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(creditor)
            .bind(&m.reference)
            .bind(&m.account)
            .bind(&m.iban)
            .bind(&m.account_holder)
            .bind(&m.signed)
            .bind(&m.channel)
            .bind(&m.text)
            .bind(&m.issued_by)
            .bind(m.issued)
            .execute(&mut *tx)
            .await?;
        }
        log(&mut tx, creditor, account, (actor, at), "payment", change).await?;
        self.publish(tx, writer, events).await
    }

    /// The ended mandates of an account, for audits and tests: `(reference, ended_by, ended)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn ended_mandates(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<(String, String, i64)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT reference, ended_by, ended FROM mandates WHERE creditor = $1 AND account = $2 AND ended IS NOT NULL ORDER BY reference",
        )
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect())
    }

    /// The account's changes, newest first, at most `limit`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn changes(
        &self,
        creditor: &str,
        account: &str,
        limit: i64,
    ) -> Result<Vec<Change>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT at, actor, kind, body FROM account_changes WHERE creditor = $1 AND account = $2 ORDER BY seq DESC LIMIT $3",
        )
        .bind(creditor)
        .bind(account)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| Change {
                at: r.get(0),
                actor: r.get(1),
                kind: r.get(2),
                body: r.get(3),
            })
            .collect())
    }
}

/// What an erasure removes and records, in one transaction.
#[derive(Debug, Clone)]
pub struct Erasure {
    /// Its id, the id of the `erasure@1` konto emits.
    pub id: String,
    /// The contract account.
    pub account: String,
    /// The `erasure@1` document.
    pub document: String,
    /// When, in Unix seconds.
    pub at: i64,
}

impl Store {
    /// The bodies of every charge ever received for `account`, billed or not.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn charges_ever(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        Self::bodies(
            sqlx::query(
                "SELECT body FROM charges WHERE creditor = $1 AND account = $2 ORDER BY reference",
            )
            .bind(creditor)
            .bind(account)
            .fetch_all(&self.pool)
            .await?,
        )
    }

    /// Erase an account's personal data that no law requires konto to keep: the holder and
    /// delivery choice, mandates, the change log, unbilled charges, pending invitations and
    /// grants, and the sign-in of every person left without a grant. Sealed bills, their
    /// deliveries, payments and the books stay. Records the `erasure@1` document.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn erase(
        &self,
        creditor: &str,
        e: &Erasure,
        events: &[Outgoing],
    ) -> Result<(), sqlx::Error> {
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        let account = e.account.as_str();
        for statement in [
            "DELETE FROM holders WHERE creditor = $1 AND account = $2",
            "DELETE FROM holder_statements WHERE creditor = $1 AND account = $2",
            "DELETE FROM mandates WHERE creditor = $1 AND account = $2",
            "DELETE FROM payment_references WHERE creditor = $1 AND account = $2",
            "DELETE FROM account_changes WHERE creditor = $1 AND account = $2",
            "DELETE FROM charges WHERE creditor = $1 AND account = $2 AND bill IS NULL",
            "DELETE FROM evidence WHERE creditor = $1 AND account = $2",
            "DELETE FROM invitations WHERE creditor = $1 AND account = $2",
        ] {
            sqlx::query(statement)
                .bind(creditor)
                .bind(account)
                .execute(&mut *tx)
                .await?;
        }
        let people: Vec<String> =
            sqlx::query("SELECT DISTINCT person FROM grants WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(account)
                .fetch_all(&mut *tx)
                .await?
                .iter()
                .map(|r| r.get(0))
                .collect();
        sqlx::query("DELETE FROM grants WHERE creditor = $1 AND account = $2")
            .bind(creditor)
            .bind(account)
            .execute(&mut *tx)
            .await?;
        for person in &people {
            let left: i64 = sqlx::query("SELECT COUNT(*) FROM grants WHERE person = $1")
                .bind(person)
                .fetch_one(&mut *tx)
                .await?
                .get(0);
            if left == 0 {
                for statement in [
                    "DELETE FROM sessions WHERE person = $1",
                    "DELETE FROM passkeys WHERE person = $1",
                    "DELETE FROM identities WHERE person = $1",
                    "DELETE FROM people WHERE id = $1",
                ] {
                    sqlx::query(statement)
                        .bind(person)
                        .execute(&mut *tx)
                        .await?;
                }
            }
        }
        sqlx::query(
            "INSERT INTO erasures (creditor, id, account, document, created) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(creditor)
        .bind(&e.id)
        .bind(account)
        .bind(&e.document)
        .bind(e.at)
        .execute(&mut *tx)
        .await?;
        self.publish(tx, writer, events).await
    }

    /// An erasure's document and its confirmations, by consumer.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn erasure(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<(String, Vec<String>)>, sqlx::Error> {
        let Some(row) =
            sqlx::query("SELECT document FROM erasures WHERE creditor = $1 AND id = $2")
                .bind(creditor)
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
        else {
            return Ok(None);
        };
        let confirmations = Self::bodies(
            sqlx::query("SELECT document FROM erasure_confirmations WHERE creditor = $1 AND erasure = $2 ORDER BY consumer")
                .bind(creditor)
                .bind(id)
                .fetch_all(&self.pool)
                .await?,
        )?;
        Ok(Some((row.get(0), confirmations)))
    }

    /// Record a consumer's confirmation `(erasure, consumer, document, at)`, replacing its
    /// earlier one.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn confirm_erasure(
        &self,
        creditor: &str,
        (erasure, consumer, document, at): (&str, &str, &str, i64),
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "DELETE FROM erasure_confirmations WHERE creditor = $1 AND erasure = $2 AND consumer = $3",
        )
        .bind(creditor)
        .bind(erasure)
        .bind(consumer)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO erasure_confirmations (creditor, erasure, consumer, document, received) VALUES ($1, $2, $3, $4, $5)")
            .bind(creditor)
            .bind(erasure)
            .bind(consumer)
            .bind(document)
            .bind(at)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use konto_service::migrate::version;

    #[tokio::test]
    async fn two_instances_starting_together_both_find_the_schema_current() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}?mode=rwc", dir.path().join("k.db").display());
        let (a, b) = tokio::join!(Store::open(&url), Store::open(&url));
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(version(&a.pool).await.unwrap(), SCHEMA_VERSION);
        assert_eq!(version(&b.pool).await.unwrap(), SCHEMA_VERSION);
    }

    /// The baseline is edited in place until production; its name carries its statements'
    /// digest, so an older database is refused by name instead of failing on a column.
    #[test]
    fn the_baseline_is_named_after_its_statements() {
        let digest = konto_core::Digest::of(MIGRATIONS[0].statements.join("\n").as_bytes());
        let short = &digest.to_string()[..12];
        assert_eq!(MIGRATIONS[0].name, format!("kontod baseline {short}"));
    }
}
