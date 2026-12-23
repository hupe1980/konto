//! Tenants in memory, rebuilt from the command log, and the commit-or-rebuild rule.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use konto_bill::{Bill, PaymentReceived};
use konto_core::{
    AccountId, ContractRef, CreditorId, Digest, PaymentId, Refusal, RefusalKind, Review, ReviewKey,
    day,
};
use konto_ledger::{Books, Purpose, Receivable, SetOff};
use serde::{Deserialize, Serialize};
use time::Date;
use tokio::sync::Mutex;

use crate::config::{Config, TokenEntry};
use crate::problem::Problem;
use crate::store::{CommitError, Store, Write};

/// One confirmed booking, as stored and replayed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Command {
    /// A bill sealed under its review and booked.
    Seal {
        /// The sealed bill.
        bill: Box<Bill>,
        /// The review it was confirmed under.
        review: Review,
    },
    /// An invoice another system sealed, or its cancellation.
    Receivable {
        /// The invoice.
        receivable: Receivable,
    },
    /// A payment received.
    Receive {
        /// The payment.
        payment: PaymentReceived,
    },
    /// What is left of a payment made for one contract, freed for anything open.
    Release {
        /// The payment.
        payment: PaymentId,
        /// The day of the release.
        #[serde(with = "day")]
        on: Date,
    },
    /// Which debits a contract's credits may settle, as its engine's terms state it.
    SetOff {
        /// The contract.
        contract: ContractRef,
        /// The rule.
        rule: SetOff,
    },
    /// A payment taken back: by the bank's reason code, or `NARR` with a clerk's words.
    PaymentReturn {
        /// The payment.
        payment: PaymentId,
        /// The reason code.
        code: String,
        /// A clerk's words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The day it was taken back.
        #[serde(with = "day")]
        on: Date,
    },
    /// An allocation confirmed under its review.
    Allocate {
        /// The account.
        account: AccountId,
        /// The payment allocated.
        payment: PaymentId,
        /// What the customer named.
        purpose: Purpose,
        /// The allocation date.
        #[serde(with = "day")]
        on: Date,
        /// The review it was confirmed under.
        review: Review,
    },
    /// A payout run confirmed under its review.
    Payout {
        /// The booking date.
        #[serde(with = "day")]
        on: Date,
        /// The accounts paid, with the payout-account revision each was reviewed with.
        payees: Vec<(AccountId, Digest)>,
        /// The review it was confirmed under; its id is the run's.
        review: Review,
    },
    /// A transfer the bank returned, booked back as an open credit.
    PayoutReturn {
        /// The transfer.
        payout: String,
        /// The account it paid.
        account: AccountId,
        /// Its amount.
        #[serde(with = "rust_decimal::serde::str")]
        amount: rust_decimal::Decimal,
        /// The day of the return.
        #[serde(with = "day")]
        on: Date,
    },
    /// A direct debit run confirmed under its review.
    Collect {
        /// The booking date of the run.
        #[serde(with = "day")]
        on: Date,
        /// The collection day.
        #[serde(with = "day")]
        collection: Date,
        /// The accounts debited, with their mandate's revision and announced bills.
        debtors: Vec<konto_ledger::Debtor>,
        /// The review it was confirmed under; its id is the run's.
        review: Review,
    },
    /// A debit the bank rejected or returned: its items open again, with the bank's fee.
    DebitReturn {
        /// The debit.
        debit: String,
        /// The account it debited.
        account: AccountId,
        /// The items it cleared.
        cleared: Vec<konto_ledger::Cleared>,
        /// The bank's return fee.
        #[serde(with = "rust_decimal::serde::str")]
        fee: rust_decimal::Decimal,
        /// The bank's reason code.
        code: String,
        /// The day of the return.
        #[serde(with = "day")]
        on: Date,
    },
    /// Another ledger's open items, proven and booked as opening entries.
    Import {
        /// The import's id.
        id: String,
        /// The booking day.
        #[serde(with = "day")]
        on: Date,
        /// The accounts and their items.
        accounts: Vec<konto_ledger::OpeningAccount>,
    },
}

/// The ledger's payees of a stored run.
#[must_use]
pub fn payees(stored: &[(AccountId, Digest)]) -> Vec<konto_ledger::Payee> {
    stored
        .iter()
        .map(|(account, revision)| konto_ledger::Payee {
            account: account.clone(),
            revision: *revision,
        })
        .collect()
}

impl Command {
    /// The stored kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Seal { .. } => "seal",
            Self::Receivable { .. } => "receivable",
            Self::Receive { .. } => "receive",
            Self::Release { .. } => "release",
            Self::SetOff { .. } => "set_off",
            Self::PaymentReturn { .. } => "payment_return",
            Self::Allocate { .. } => "allocate",
            Self::Payout { .. } => "payout",
            Self::PayoutReturn { .. } => "payout_return",
            Self::Collect { .. } => "collect",
            Self::DebitReturn { .. } => "debit_return",
            Self::Import { .. } => "import",
        }
    }

    fn apply(&self, books: &mut Books, key: &ReviewKey) -> Result<(), Refusal> {
        match self {
            Self::Seal { bill, .. } => books.post_bill(bill).map(|_| ()),
            Self::Receivable { receivable } => books.post_receivable(receivable).map(|_| ()),
            Self::Receive { payment } => books.receive(payment).map(|_| ()),
            Self::Release { payment, .. } => books.release(payment).map(|_| ()),
            Self::SetOff { contract, rule } => {
                books.set_off(contract, *rule);
                Ok(())
            }
            Self::PaymentReturn {
                payment,
                code,
                text,
                on,
            } => books
                .return_payment(payment, (code, text.as_deref()), *on)
                .map(|_| ()),
            Self::Allocate {
                account,
                payment,
                purpose,
                on,
                review,
            } => books
                .confirm_allocation(
                    key,
                    review,
                    &review.actor,
                    account,
                    payment,
                    purpose,
                    *on,
                    false,
                )
                .map(|_| ()),
            Self::Payout {
                on,
                payees: stored,
                review,
            } => books
                .confirm_payouts(key, review, &review.actor, *on, &payees(stored), false)
                .map(|_| ()),
            Self::PayoutReturn {
                payout,
                account,
                amount,
                on,
            } => books
                .return_payout(payout, account, *amount, *on)
                .map(|_| ()),
            Self::Collect {
                on,
                collection,
                debtors,
                review,
            } => books
                .confirm_collections(key, review, &review.actor, (*on, *collection), debtors)
                .map(|_| ()),
            Self::DebitReturn {
                debit,
                account,
                cleared,
                fee,
                code,
                on,
            } => books
                .return_debit(debit, account, cleared, (*fee, code), *on)
                .map(|_| ()),
            Self::Import { id, on, accounts } => accounts
                .iter()
                .try_for_each(|a| books.open_account(id, *on, a).map(|_| ())),
        }
    }
}

/// The one clock kontod reads, for the customer's own actions: when invitations,
/// ceremonies, sessions and delegations expire, the day a mandate or consent was given, and
/// when access, payment or delivery changed. Booking dates stay in the request.
pub trait Clock: Send + Sync {
    /// Now, in UTC.
    fn now(&self) -> time::OffsetDateTime;

    /// Today in Germany: the day a booking a person confirms now carries.
    fn today(&self) -> time::Date {
        konto_core::local::german_date(self.now().unix_timestamp())
    }

    /// Now for what other machines judge: webhook signatures, delivery and its retries, the
    /// outbox's age, a provider's tokens. A simulated clock answers the real time here.
    fn transport(&self) -> time::OffsetDateTime {
        self.now()
    }

    /// Set a simulated clock; `false` on a clock that cannot be set.
    fn set(&self, _now: time::OffsetDateTime) -> bool {
        false
    }
}

/// The system clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one clock; expiry needs the time of day"
    )]
    fn now(&self) -> time::OffsetDateTime {
        time::OffsetDateTime::from(std::time::SystemTime::now())
    }
}

/// A clock for development: it starts at a chosen instant and runs on from there, and can be
/// set. Only [`Clock::now`] is simulated.
#[derive(Debug)]
pub struct SimulatedClock(std::sync::Mutex<time::Duration>);

impl SimulatedClock {
    /// A clock showing `now`.
    #[must_use]
    pub fn new(now: time::OffsetDateTime) -> Self {
        Self(std::sync::Mutex::new(now - SystemClock.now()))
    }

    fn ahead(&self) -> std::sync::MutexGuard<'_, time::Duration> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Clock for SimulatedClock {
    fn now(&self) -> time::OffsetDateTime {
        let real = SystemClock.now();
        real.checked_add(*self.ahead()).unwrap_or(real)
    }

    fn transport(&self) -> time::OffsetDateTime {
        SystemClock.now()
    }

    fn set(&self, now: time::OffsetDateTime) -> bool {
        *self.ahead() = now - SystemClock.now();
        true
    }
}

/// A clock that stands still until moved, for tests and the sandbox's demonstrations.
#[derive(Debug)]
pub struct TestClock(std::sync::Mutex<time::OffsetDateTime>);

impl TestClock {
    /// A clock at `now`.
    #[must_use]
    pub const fn new(now: time::OffsetDateTime) -> Self {
        Self(std::sync::Mutex::new(now))
    }

    /// Move the clock by `by`.
    pub fn advance(&self, by: time::Duration) {
        let mut now = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *now += by;
    }
}

impl Clock for TestClock {
    fn now(&self) -> time::OffsetDateTime {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Customer sign-in, when configured.
pub struct Signin {
    /// The relying party.
    pub webauthn: webauthn_rs::Webauthn,
    /// The origin as browsers send it.
    pub origin: String,
    /// The creditors whose customers sign in here.
    pub creditors: std::collections::BTreeSet<CreditorId>,
    /// The operator's OpenID Connect provider, when configured.
    pub oidc: Option<crate::oidc::Provider>,
}

/// One creditor's books and the position of its last command.
pub struct Tenant {
    /// The books, rebuilt from the commands.
    pub books: Books,
    /// The last command's position.
    pub seq: u64,
}

/// What every handler shares.
pub struct Inner {
    /// The database.
    pub store: Store,
    /// The review key.
    pub key: ReviewKey,
    /// Token hashes and what they grant.
    pub tokens: Vec<(Digest, TokenEntry)>,
    /// The year range for new books.
    pub years: (i32, i32),
    /// How many days before a collection its bill must have been issued.
    pub prenotification: u8,
    /// Each creditor's seller profile, from configuration only.
    pub sellers: std::collections::BTreeMap<CreditorId, konto_bill::Seller>,
    /// The clock, for expiry only.
    pub clock: Arc<dyn Clock>,
    /// Whether the development routes are mounted.
    pub development: bool,
    /// Whether the clock was configured as simulated.
    pub simulated: bool,
    /// The built Kundenportal served at `/portal/`, when configured.
    pub portal: Option<std::path::PathBuf>,
    /// Customer sign-in, when an origin is configured.
    pub signin: Option<Signin>,
    /// Where the contract engines reach kontod.
    pub public_url: Option<String>,
    /// The operator's signed security.txt.
    pub security_txt: Option<std::path::PathBuf>,
    /// The operator's legal texts for the Kundenportal.
    pub legal: Option<std::path::PathBuf>,
    /// The operator's additions to `Strict-Transport-Security`.
    pub hsts: Option<String>,
    /// The engines whose signed events the inbox accepts.
    pub senders: Vec<crate::config::Sender>,
    /// Where konto pushes its events.
    pub subscribers: Vec<konto_service::delivery::Subscriber>,
    /// Each creditor's mapping to the general ledger, from configuration only.
    pub ledgers: std::collections::BTreeMap<CreditorId, konto_ledger::handover::Mapping>,
    /// Who may do what.
    pub policy: crate::policy::Policy,
    tenants: Mutex<HashMap<CreditorId, Arc<Mutex<Tenant>>>>,
}

/// The service's shared state.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

impl Deref for AppState {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn internal(error: &impl std::fmt::Display) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

impl AppState {
    /// State over an opened store, on the configured clock: the system's, or in development
    /// a simulated one.
    ///
    /// # Panics
    ///
    /// Never for a configuration [`Config::from_vars`] accepted.
    #[must_use]
    pub fn new(store: Store, config: Config) -> Self {
        let clock: Arc<dyn Clock> = match config.clock {
            Some(at) => Arc::new(SimulatedClock::new(at)),
            None => Arc::new(SystemClock),
        };
        Self::with_clock(store, config, clock)
    }

    /// State over an opened store, on `clock`.
    ///
    /// # Panics
    ///
    /// Never for a configuration [`Config::from_vars`] accepted: its sign-in origin is
    /// checked there.
    #[must_use]
    pub fn with_clock(store: Store, config: Config, clock: Arc<dyn Clock>) -> Self {
        Self::with_policy(store, config, clock, crate::policy::Policy::shipped())
    }

    /// State over an opened store, on `clock`, deciding by `policy`: for tests that prove
    /// the shipped policy's rules matter.
    ///
    /// # Panics
    ///
    /// As [`AppState::with_clock`].
    #[must_use]
    pub fn with_policy(
        store: Store,
        config: Config,
        clock: Arc<dyn Clock>,
        policy: crate::policy::Policy,
    ) -> Self {
        let signin = config.signin.as_ref().map(|s| Signin {
            webauthn: webauthn_rs::WebauthnBuilder::new(&s.rp_id, &s.origin)
                .and_then(|b| b.rp_name(&s.name).build())
                .expect("a checked origin builds a relying party"),
            origin: s.origin_header(),
            creditors: s.creditors.clone(),
            oidc: s
                .oidc
                .clone()
                .map(|o| crate::oidc::Provider::new(o, &s.origin_header())),
        });
        Self(Arc::new(Inner {
            store,
            key: config.review_key,
            tokens: config.tokens,
            years: config.years,
            prenotification: config.prenotification,
            sellers: config.sellers,
            clock,
            development: config.development,
            simulated: config.clock.is_some(),
            portal: config.portal,
            signin,
            public_url: config.public_url,
            security_txt: config.security_txt,
            legal: config.legal,
            hsts: config.hsts,
            senders: config.senders,
            subscribers: config.subscribers,
            ledgers: config.ledgers,
            policy,
            tenants: Mutex::new(HashMap::new()),
        }))
    }

    /// Rebuild a creditor's books by replaying its commands; every head must match.
    /// Rebuild `tenant` from the store, after books that ran ahead of it.
    ///
    /// # Errors
    ///
    /// As loading.
    pub async fn rebuild(&self, creditor: &CreditorId, tenant: &mut Tenant) -> Result<(), Problem> {
        *tenant = self.load(creditor).await?;
        Ok(())
    }

    async fn load(&self, creditor: &CreditorId) -> Result<Tenant, Problem> {
        let store = &self.store;
        let stored = store
            .tenant_years(creditor.as_str())
            .await
            .map_err(|e| internal(&e))?;
        let years = if let Some(years) = stored {
            years
        } else {
            store
                .create_tenant(creditor.as_str(), self.years)
                .await
                .map_err(|e| internal(&e))?;
            self.years
        };
        let mut books = Books::new(creditor, years.0..=years.1)?;
        let commands = store
            .commands(creditor.as_str())
            .await
            .map_err(|e| internal(&e))?;
        let mut seq = 0;
        for stored in commands {
            let integrity = |why: &str| {
                Problem::Refused(Refusal::new(
                    RefusalKind::IntegrityFailure,
                    format!(
                        "Die gespeicherte Buchung {} von {creditor} ist nicht prüfbar: {why}.",
                        stored.seq
                    ),
                ))
            };
            let command: Command =
                serde_json::from_str(&stored.body).map_err(|_| integrity("unlesbar"))?;
            command
                .apply(&mut books, &self.key)
                .map_err(|r| integrity(&r.message))?;
            if books.head() != stored.head {
                return Err(integrity("der Hauptbuchstand weicht ab"));
            }
            seq = stored.seq;
        }
        Ok(Tenant { books, seq })
    }

    /// The tenant of `creditor`, loading it on first use.
    ///
    /// # Errors
    ///
    /// An integrity refusal when its commands do not replay to their heads.
    pub async fn tenant(&self, creditor: &CreditorId) -> Result<Arc<Mutex<Tenant>>, Problem> {
        let mut tenants = self.tenants.lock().await;
        if let Some(t) = tenants.get(creditor) {
            return Ok(t.clone());
        }
        let tenant = Arc::new(Mutex::new(self.load(creditor).await?));
        tenants.insert(creditor.clone(), tenant.clone());
        Ok(tenant)
    }

    /// Commit a command already applied to `tenant`'s books. On any failure the books are
    /// rebuilt from the store, so memory never runs ahead of it.
    ///
    /// # Errors
    ///
    /// A conflict as a stale refusal, a database failure as an internal problem.
    pub async fn commit(
        &self,
        creditor: &CreditorId,
        actor: &str,
        tenant: &mut Tenant,
        command: &Command,
        extra: impl FnOnce(&mut Write),
    ) -> Result<(), Problem> {
        let seq = tenant.seq + 1;
        let mut write = Write {
            creditor: creditor.as_str().to_owned(),
            seq,
            kind: command.kind(),
            body: serde_json::to_string(command).map_err(|e| internal(&e))?,
            head: tenant.books.head(),
            actor: actor.to_owned(),
            series: None,
            bill: None,
            receivable: None,
            review: None,
            payment: None,
            billed: None,
            delivery: None,
            payout_run: None,
            payout_return: None,
            debit_run: None,
            transmission: None,
            debit_outcome: None,
            mandate_end: None,
            bank_line: None,
            import: None,
            at: self.now().unix_timestamp(),
            events: Vec::new(),
        };
        extra(&mut write);
        match self.store.commit(&write).await {
            Ok(()) => {
                tenant.seq = seq;
                Ok(())
            }
            Err(failure) => {
                *tenant = self.load(creditor).await?;
                match failure {
                    CommitError::Conflict => Err(Problem::Refused(Refusal::new(
                        RefusalKind::StaleEvidence,
                        "Eine andere Buchung war schneller; bitte neu prüfen.",
                    ))),
                    CommitError::Database(e) => Err(internal(&e)),
                }
            }
        }
    }
}
