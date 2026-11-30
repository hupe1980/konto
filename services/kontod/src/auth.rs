//! Who is calling: a bearer token (one creditor and one actor each), or a customer's
//! session cookie (one person and the accounts of their current grants, at every creditor
//! of the sign-in). A request names its creditor with `?creditor=`; a session whose grants
//! are at one creditor may leave it out.

use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN};
use axum::http::request::Parts;
use konto_core::{AccountId, CreditorId, Digest, Refusal, RefusalKind};

use crate::config::Role;

use crate::problem::Problem;
use crate::state::AppState;

/// Who is calling: the tenant and the actor, from the token only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The creditor whose books the caller may use.
    pub creditor: CreditorId,
    /// Who acts, recorded with every confirmed review.
    pub actor: String,
    /// What the caller may do.
    pub role: Role,
    /// A signed-in customer's scope; `None` for a token, which reaches every account.
    pub customer: Option<Customer>,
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
    /// Whether the caller may read `account`: any account for a token, a granted one for
    /// a customer.
    #[must_use]
    pub fn reads(&self, account: &AccountId) -> bool {
        self.customer
            .as_ref()
            .is_none_or(|c| c.grants.iter().any(|g| &g.account == account))
    }

    /// Refuse an account the caller may not read exactly as an unknown one.
    ///
    /// # Errors
    ///
    /// [`Problem::NotFound`] outside the caller's scope.
    pub fn scope(&self, account: &AccountId) -> Result<(), Problem> {
        self.chosen()?;
        if self.reads(account) {
            Ok(())
        } else {
            Err(unknown_account(account))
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

    /// Refuse unless the caller is a clerk.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::RoleForbidden`] for a producer or courier.
    pub fn clerk(&self) -> Result<(), Problem> {
        self.one_of(&[Role::Clerk])
    }

    /// Refuse unless the caller has one of `roles`.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::RoleForbidden`], naming what the caller's role may do.
    pub fn one_of(&self, roles: &[Role]) -> Result<(), Problem> {
        if roles.contains(&self.role) {
            return Ok(());
        }
        let may = match self.role {
            Role::Clerk => "alles",
            Role::Producer => "nur Positionen und Abschnitte liefern",
            Role::Courier => "nur Rechnungen zustellen",
            Role::Portal => "nur lesen",
            Role::Customer => "nur die eigenen Konten lesen und teilen",
        };
        Err(Problem::Refused(Refusal::new(
            RefusalKind::RoleForbidden,
            format!("Der Zugang {} darf {may}.", self.actor),
        )))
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
                    actor: entry.actor.clone(),
                    role: entry.role,
                    customer: None,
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
        },
        None => Credential::Nothing,
    }
}

impl Caller {
    async fn from_presented(presented: Presented, state: AppState) -> Result<Self, Problem> {
        let named = presented.creditor;
        match presented.credential {
            Credential::Token(token) => {
                let caller = state.caller(&token).ok_or(Problem::Unauthorized)?;
                // A token acts for its creditor only; naming another reaches nothing.
                if named.is_some_and(|n| n != caller.creditor.as_str()) {
                    return Err(Problem::NotFound("Kein solcher Gläubiger.".into()));
                }
                Ok(caller)
            }
            Credential::Session {
                token,
                changes,
                origin,
            } => {
                let caller = state.session_caller(&token, named.as_deref()).await?;
                let expected = state.signin.as_ref().map(|s| s.origin.as_str());
                // SameSite=Strict keeps the cookie off cross-site requests; the origin check
                // also refuses a same-site page of another origin.
                if changes && origin.as_deref() != expected {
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

/// A caller extracted with its role checked before the body is read, so a caller learns
/// nothing about the body rules of a route its role may not use.
macro_rules! role_extractor {
    ($(#[$doc:meta])* $name:ident: $($role:ident),+) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(pub Caller);

        impl FromRequestParts<AppState> for $name {
            type Rejection = Problem;

            fn from_request_parts(
                parts: &mut Parts,
                state: &AppState,
            ) -> impl Future<Output = Result<Self, Problem>> + Send {
                let caller = Caller::from_presented(presented(parts), state.clone());
                async move {
                    let caller = caller.await?;
                    caller.one_of(&[$(Role::$role),+])?;
                    Ok(Self(caller))
                }
            }
        }
    };
}

role_extractor!(
    /// A clerk: everything for its creditor.
    Clerk: Clerk
);
role_extractor!(
    /// Delivers charges and sections: a producer, or a clerk.
    Producer: Producer, Clerk
);
role_extractor!(
    /// Sends bills: a courier, or a clerk.
    Courier: Courier, Clerk
);
role_extractor!(
    /// Reads an account and its bills: the portal, a clerk, or a customer in scope.
    Reader: Portal, Clerk, Customer
);
role_extractor!(
    /// Fetches a bill's documents: a clerk, a courier, the portal, or a customer in scope.
    Documents: Clerk, Courier, Portal, Customer
);
role_extractor!(
    /// A signed-in customer, about their own access.
    Person: Customer
);
role_extractor!(
    /// Payment and delivery settings: a clerk, or a customer (who must hold the account).
    Settings: Clerk, Customer
);
