//! Who is calling: a bearer token (one creditor and one actor each), or a person's session
//! cookie: a customer (the accounts of their current grants, at every creditor of the
//! sign-in), or a staff member acting as clerk where they hold a staff grant. A request
//! names its creditor with `?creditor=`; a session whose grants are at one creditor may
//! leave it out.

use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN};
use axum::http::request::Parts;
use konto_core::{AccountId, CreditorId, Digest, Refusal, RefusalKind};

use crate::config::Role;
use crate::policy::{Action, Policy, Resource};
use crate::problem::Problem;
use crate::state::AppState;

/// Who is calling: the tenant and the actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The creditor the request acts for: the one it names with `?creditor=`, else the
    /// caller's own. The policy decides whether the caller may act there; every handler
    /// reads and writes this creditor's data only.
    pub creditor: CreditorId,
    /// The creditor the credential belongs to: the token's, or the creditor of a session's
    /// current grants.
    pub home: CreditorId,
    /// Who acts, recorded with every confirmed review.
    pub actor: String,
    /// What the caller may do.
    pub role: Role,
    /// The engine a producer token speaks for.
    pub engine: Option<String>,
    /// A signed-in customer's scope; `None` for a token or a staff member, who reach every
    /// account of the creditor.
    pub customer: Option<Customer>,
    /// The signed-in staff member behind a clerk session; `None` for a token or a customer.
    pub staff: Option<Staff>,
}

/// A signed-in staff member, acting as clerk at the caller's creditor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staff {
    /// The person's id.
    pub person: String,
    /// The person's name.
    pub name: String,
    /// The session token's hash, to sign out.
    pub session: String,
    /// How the session signed in: `passkey` or `oidc`.
    pub method: String,
    /// The creditors where the person holds a current staff grant.
    pub creditors: Vec<CreditorId>,
}

/// A signed-in person and what they may read now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customer {
    /// The person's id.
    pub person: String,
    /// The person's name.
    pub name: String,
    /// The session token's hash, to sign out.
    pub session: String,
    /// How the session signed in: `passkey` or `oidc`.
    pub method: String,
    /// When the person last authenticated, in Unix seconds; 0 when unknown. Changes need
    /// a recent one.
    pub authenticated: i64,
    /// The grants current at this request at the caller's creditor: not revoked, end date
    /// not passed. Every scope check reads these.
    pub grants: Vec<Access>,
    /// The current grants at every creditor, for the person's own overview.
    pub all: Vec<Access>,
    /// The grants are at several creditors and the request named none.
    pub unchosen: bool,
    /// The creditors where the person holds a current staff grant, for their overview.
    pub staff: Vec<CreditorId>,
}

/// One current grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// The creditor whose account it is.
    pub creditor: CreditorId,
    /// The grant's id.
    pub id: String,
    /// The account.
    pub account: AccountId,
    /// Whether the person holds the account; else a delegate.
    pub holder: bool,
    /// A delegation's last day.
    pub ends: Option<time::Date>,
}

/// The session cookie. `__Host-` makes the browser refuse it unless Secure, host-only and
/// for path `/`.
pub const SESSION_COOKIE: &str = "__Host-konto";

impl Caller {
    /// Whether the policy lets the caller read `account`.
    #[must_use]
    pub fn reads(&self, policy: &Policy, account: &AccountId) -> bool {
        policy.allows(
            self,
            Action::AccountRead,
            Resource::Account {
                creditor: self.creditor.as_str(),
                id: account.as_str(),
            },
        )
    }

    /// Refuse an account the caller may not read: a customer gets the answer for an unknown
    /// account, so it learns nothing about others' accounts.
    ///
    /// # Errors
    ///
    /// [`Problem::NotFound`] outside a customer's scope, `role_forbidden` for a token.
    pub fn scope(&self, policy: &Policy, account: &AccountId) -> Result<(), Problem> {
        self.chosen()?;
        if self.reads(policy, account) {
            Ok(())
        } else if self.customer.is_some() {
            Err(unknown_account(account))
        } else {
            Err(self.forbidden())
        }
    }

    /// Refuse unless the policy lets the caller manage `account`'s payment and delivery: a
    /// clerk, or the account's holder. A delegate reads the account but not its settings.
    ///
    /// # Errors
    ///
    /// As [`Caller::scope`]; `role_forbidden` for a delegate.
    pub fn manages(&self, policy: &Policy, account: &AccountId) -> Result<(), Problem> {
        self.scope(policy, account)?;
        let resource = Resource::Account {
            creditor: self.creditor.as_str(),
            id: account.as_str(),
        };
        if policy.allows(self, Action::AccountManage, resource) {
            Ok(())
        } else {
            Err(Problem::Refused(Refusal::new(
                RefusalKind::RoleForbidden,
                "Zahlung und Rechnungsversand ändert nur der Kontoinhaber.",
            )))
        }
    }

    /// Refuse a session with grants at several creditors that named none.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::CreditorRequired`].
    pub fn chosen(&self) -> Result<(), Problem> {
        if self.customer.as_ref().is_some_and(|c| c.unchosen) {
            return Err(Problem::Refused(Refusal::new(
                RefusalKind::CreditorRequired,
                "Ihr Kundenkonto umfasst mehrere Unternehmen; bitte eines wählen (?creditor=).",
            )));
        }
        Ok(())
    }

    /// Refuse unless the policy lets the caller do `action` at the creditor it addresses.
    ///
    /// # Errors
    ///
    /// For another creditor than the caller's own, the answer for one that does not exist;
    /// else [`RefusalKind::RoleForbidden`], naming what the caller's role may do.
    pub fn may(&self, policy: &Policy, action: Action) -> Result<(), Problem> {
        if policy.allows(self, action, Resource::Creditor(self.creditor.as_str())) {
            Ok(())
        } else if self.customer.as_ref().is_some_and(|c| c.unchosen) {
            self.chosen()
        } else if self.creditor == self.home {
            Err(self.forbidden())
        } else {
            Err(Problem::NotFound("Kein solcher Gläubiger.".into()))
        }
    }

    /// The audience whose events the caller reads: a producer its engine's, every other
    /// caller the operator's. Refused unless the policy allows it.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::RoleForbidden`].
    pub fn feed(&self, policy: &Policy) -> Result<String, Problem> {
        let engine = (self.role == Role::Producer)
            .then_some(())
            .and(self.engine.as_deref());
        let resource = Resource::Feed {
            creditor: self.creditor.as_str(),
            engine,
        };
        if policy.allows(self, Action::FeedRead, resource) {
            Ok(engine.map_or_else(|| crate::emit::OPERATOR.to_owned(), crate::emit::engine))
        } else {
            Err(self.forbidden())
        }
    }

    /// Refuse unless the policy lets the caller pull `engine`'s orders.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::RoleForbidden`].
    pub fn pulls(&self, policy: &Policy, engine: &str) -> Result<(), Problem> {
        let resource = Resource::Engine {
            creditor: self.creditor.as_str(),
            name: engine,
        };
        if policy.allows(self, Action::OrderPull, resource) {
            Ok(())
        } else {
            Err(self.forbidden())
        }
    }

    /// Refuse unless the policy lets the caller read `engine`'s site bindings; an empty
    /// `engine` asks for every engine's.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::RoleForbidden`].
    pub fn reads_sites(&self, policy: &Policy, engine: &str) -> Result<(), Problem> {
        let resource = Resource::Engine {
            creditor: self.creditor.as_str(),
            name: engine,
        };
        if policy.allows(self, Action::SiteRead, resource) {
            Ok(())
        } else {
            Err(self.forbidden())
        }
    }

    /// The refusal for a step the caller's role may not take.
    #[must_use]
    pub fn forbidden(&self) -> Problem {
        let may = match self.role {
            Role::Clerk => "alles",
            Role::Producer => {
                "nur Positionen, Abschnitte, Rechnungen und die Aufträge seines Erzeugers"
            }
            Role::Courier => "nur Rechnungen zustellen",
            Role::Portal => "nur lesen",
            Role::Adapter => "nur Lieferstellen Vertragskonten zuordnen",
            Role::Subscriber => "nur die Ereignisse des Betreibers lesen",
            Role::Accounting => "nur Übergaben an das Hauptbuch erstellen, lesen und melden",
            Role::Bank => "nur Zahlungsdateien zur Bank bringen und Bankdateien einliefern",
            Role::Customer => "nur die eigenen Konten lesen und teilen",
        };
        Problem::Refused(Refusal::new(
            RefusalKind::RoleForbidden,
            format!("Der Zugang {} darf {may}.", self.actor),
        ))
    }
}

/// Compare two digests without leaking where they differ.
fn equal(a: &Digest, b: &Digest) -> bool {
    a.as_bytes()
        .iter()
        .zip(b.as_bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

impl AppState {
    /// The caller a token belongs to. Every configured hash is compared, always.
    #[must_use]
    pub fn caller(&self, token: &str) -> Option<Caller> {
        let presented = Digest::of(token.as_bytes());
        let mut found = None;
        for (hash, entry) in &self.tokens {
            if equal(hash, &presented) && found.is_none() {
                found = Some(Caller {
                    creditor: entry.creditor.clone(),
                    home: entry.creditor.clone(),
                    actor: entry.actor.clone(),
                    role: entry.role,
                    engine: entry.engine.clone(),
                    customer: None,
                    staff: None,
                });
            }
        }
        found
    }
}

/// The answer for an account a caller may not read, the same as for one that does not exist.
#[must_use]
pub fn unknown_account(account: &AccountId) -> Problem {
    Problem::NotFound(format!("Kein Konto {account}."))
}

/// What a request presents: its bearer token, or its session cookie with what the origin
/// check needs; and the creditor it names.
struct Presented {
    credential: Credential,
    creditor: Option<String>,
}

enum Credential {
    Token(String),
    Session {
        token: String,
        changes: bool,
        origin: Option<String>,
        site: Option<String>,
    },
    Nothing,
}

/// The `creditor` query parameter, if any.
#[derive(serde::Deserialize)]
struct Named {
    creditor: Option<String>,
}

fn presented(parts: &Parts) -> Presented {
    let creditor = axum::extract::Query::<Named>::try_from_uri(&parts.uri)
        .ok()
        .and_then(|q| q.0.creditor);
    Presented {
        credential: credential(parts),
        creditor,
    }
}

fn credential(parts: &Parts) -> Credential {
    if let Some(header) = parts.headers.get(AUTHORIZATION) {
        return header
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .map_or(Credential::Nothing, |t| {
                Credential::Token(t.trim().to_owned())
            });
    }
    let cookie = parts
        .headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.to_owned());
    match cookie {
        Some(token) => Credential::Session {
            token,
            changes: !parts.method.is_safe(),
            origin: parts
                .headers
                .get(ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
            site: parts
                .headers
                .get("sec-fetch-site")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        },
        None => Credential::Nothing,
    }
}

/// Whether a change with a session comes from the portal's own pages: `Sec-Fetch-Site`
/// `same-origin` or `none` where the browser sends it, and an `Origin` equal to the sign-in
/// origin, which a browser sends with every change; without `Origin`, Fetch Metadata alone
/// must vouch for it.
fn same_origin(site: Option<&str>, origin: Option<&str>, expected: Option<&str>) -> bool {
    let site_ok = site.is_none_or(|s| s == "same-origin" || s == "none");
    let origin_ok = match origin {
        Some(origin) => Some(origin) == expected,
        None => site.is_some(),
    };
    site_ok && origin_ok
}

impl Caller {
    async fn from_presented(presented: Presented, state: AppState) -> Result<Self, Problem> {
        let named = presented.creditor;
        match presented.credential {
            Credential::Token(token) => {
                let mut caller = state.caller(&token).ok_or(Problem::Unauthorized)?;
                // The named creditor is what the request addresses; the policy's tenant rule
                // refuses it unless it is the token's own.
                if let Some(named) = named {
                    caller.creditor = CreditorId::new(named)
                        .map_err(|_| Problem::NotFound("Kein solcher Gläubiger.".into()))?;
                }
                Ok(caller)
            }
            Credential::Session {
                token,
                changes,
                origin,
                site,
            } => {
                let caller = state.session_caller(&token, named.as_deref()).await?;
                let expected = state.signin.as_ref().map(|s| s.origin.as_str());
                // SameSite=Strict keeps the cookie off cross-site requests; Fetch Metadata and
                // the origin also refuse a same-site page of another origin.
                if changes && !same_origin(site.as_deref(), origin.as_deref(), expected) {
                    return Err(Problem::Refused(Refusal::new(
                        RefusalKind::ForeignOrigin,
                        "Diese Aktion ist nur auf der Seite des Kundenkontos möglich.",
                    )));
                }
                Ok(caller)
            }
            Credential::Nothing => Err(Problem::Unauthorized),
        }
    }
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = Problem;

    fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> impl Future<Output = Result<Self, Problem>> + Send {
        Self::from_presented(presented(parts), state.clone())
    }
}

/// A caller extracted with the policy asked before the body is read, so a caller learns
/// nothing about the body rules of a route it may not use.
macro_rules! action_extractor {
    ($(#[$doc:meta])* $name:ident: $action:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(pub Caller);

        impl FromRequestParts<AppState> for $name {
            type Rejection = Problem;

            fn from_request_parts(
                parts: &mut Parts,
                state: &AppState,
            ) -> impl Future<Output = Result<Self, Problem>> + Send {
                let state = state.clone();
                let caller = Caller::from_presented(presented(parts), state.clone());
                async move {
                    let caller = caller.await?;
                    caller.may(&state.policy, Action::$action)?;
                    Ok(Self(caller))
                }
            }
        }
    };
}

action_extractor!(
    /// Delivers charges, sections and erasure confirmations, and previews a bill request.
    Producer: ChargeDeliver
);
action_extractor!(
    /// Assembles, reviews and seals an account's bill.
    Sealer: BillSeal
);
action_extractor!(
    /// Books: payments, allocations, holders, requeued deliveries.
    Ledger: LedgerWrite
);
action_extractor!(
    /// Payments made for one contract; the route also checks whose contract it is.
    Earmarker: PaymentEarmark
);
action_extractor!(
    /// The bank channel: the outbox of runs, their transmission, and the bank's files.
    Banker: BankTransmit
);
action_extractor!(
    /// Collections: assessments, proposals and decisions on suspensions.
    Collector: CollectionsDecide
);
action_extractor!(
    /// Customer access: invitations, grants, passkeys, logins, erasure.
    Steward: AccessManage
);
action_extractor!(
    /// Sends bills: lists deliveries and reports them.
    Courier: DeliverySend
);
action_extractor!(
    /// Reads accounts and bills; an account route also asks [`Caller::scope`].
    Reader: AccountsRead
);
action_extractor!(
    /// Fetches a bill's PDF or e-invoice.
    Documents: DocumentRead
);
action_extractor!(
    /// A signed-in person, customer or staff, about their own access.
    Person: MeUse
);
action_extractor!(
    /// The Desk: search and worklist; a clerk.
    Desk: DeskUse
);
action_extractor!(
    /// Payment and delivery settings; the route also asks [`Caller::manages`].
    Settings: SettingsUse
);
action_extractor!(
    /// Binds sites to accounts and revokes them: the adapter, or a clerk.
    Binder: SiteBind
);
action_extractor!(
    /// Reads where the creditor's events are pushed and how far each got: a clerk.
    Watcher: SubscriptionRead
);
action_extractor!(
    /// Verifies payout accounts, runs payouts and records what the bank did: a clerk.
    Payer: PayoutRelease
);
action_extractor!(
    /// Cuts, reads and reports the Übergaben to the general ledger: the operator's
    /// accounting integration, or a clerk.
    Accountant: BooksHandover
);

#[cfg(test)]
mod tests {
    use super::same_origin;

    #[test]
    fn a_session_changes_only_from_its_own_pages() {
        let home = Some("https://kunden.example");
        assert!(same_origin(Some("same-origin"), home, home));
        assert!(
            same_origin(None, home, home),
            "a browser without Fetch Metadata"
        );
        assert!(same_origin(Some("same-origin"), None, home));
        for (site, origin) in [
            (Some("cross-site"), home),
            (Some("same-site"), home),
            (Some("same-origin"), Some("https://shop.kunden.example")),
            (None, Some("https://evil.example")),
            (None, None),
        ] {
            assert!(!same_origin(site, origin, home), "{site:?} {origin:?}");
        }
    }
}
