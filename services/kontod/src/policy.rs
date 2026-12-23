//! Who may do what: the Cedar policies in `policy/konto.cedar`, checked against
//! `policy/konto.cedarschema` at start and asked on every request. Everything the policies do
//! not permit is denied, and their `forbid` keeps every caller inside its creditor.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityId, EntityTypeName, EntityUid,
    PolicySet, Request, RestrictedExpression, Schema, ValidationMode, Validator,
};

use crate::auth::Caller;
use crate::config::Role;

/// The policies kontod ships.
pub const POLICIES: &str = include_str!("../policy/konto.cedar");
/// What the policies reason about.
pub const SCHEMA: &str = include_str!("../policy/konto.cedarschema");

/// What a route does, as the policy names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Deliver charges, sections, erasure confirmations; preview a bill request.
    ChargeDeliver,
    /// Assemble, review and seal an account's bill; read its inbox.
    BillSeal,
    /// Read accounts and their bills.
    AccountsRead,
    /// Fetch a bill's PDF or e-invoice.
    DocumentRead,
    /// List and report deliveries.
    DeliverySend,
    /// Payments, allocations, holder, requeue, erasure.
    LedgerWrite,
    /// Payments made for one contract: its reference, their state, their release.
    PaymentEarmark,
    /// Collections: assessments and suspensions.
    CollectionsDecide,
    /// Invitations, access, passkeys and logins of customers.
    AccessManage,
    /// The payment and delivery settings pages.
    SettingsUse,
    /// A signed-in person's own pages.
    MeUse,
    /// The Desk: search and worklist.
    DeskUse,
    /// Read one account.
    AccountRead,
    /// Change one account's payment and delivery.
    AccountManage,
    /// Pull an engine's orders.
    OrderPull,
    /// Bind a site to an account, or revoke the binding.
    SiteBind,
    /// Read the bindings of an engine's sites.
    SiteRead,
    /// Verify payout accounts, run payouts and record their outcome.
    PayoutRelease,
    /// Read the state of the push subscriptions.
    SubscriptionRead,
    /// Read one audience's events.
    FeedRead,
    /// Cut, read and report the Übergaben to the general ledger.
    BooksHandover,
    /// Take runs to the bank, report their transmission, deliver the bank's files.
    BankTransmit,
}

impl Action {
    /// Every action.
    pub const ALL: [Self; 22] = [
        Self::ChargeDeliver,
        Self::BillSeal,
        Self::AccountsRead,
        Self::DocumentRead,
        Self::DeliverySend,
        Self::LedgerWrite,
        Self::PaymentEarmark,
        Self::CollectionsDecide,
        Self::AccessManage,
        Self::SettingsUse,
        Self::MeUse,
        Self::DeskUse,
        Self::AccountRead,
        Self::AccountManage,
        Self::OrderPull,
        Self::SiteBind,
        Self::SiteRead,
        Self::PayoutRelease,
        Self::SubscriptionRead,
        Self::FeedRead,
        Self::BooksHandover,
        Self::BankTransmit,
    ];

    /// The action's name in the policy.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ChargeDeliver => "charge.deliver",
            Self::BillSeal => "bill.seal",
            Self::AccountsRead => "accounts.read",
            Self::DocumentRead => "document.read",
            Self::DeliverySend => "delivery.send",
            Self::LedgerWrite => "ledger.write",
            Self::PaymentEarmark => "payment.earmark",
            Self::CollectionsDecide => "collections.decide",
            Self::AccessManage => "access.manage",
            Self::SettingsUse => "settings.use",
            Self::MeUse => "me.use",
            Self::DeskUse => "desk.use",
            Self::AccountRead => "account.read",
            Self::AccountManage => "account.manage",
            Self::OrderPull => "order.pull",
            Self::SiteBind => "site.bind",
            Self::SiteRead => "site.read",
            Self::PayoutRelease => "payout.release",
            Self::SubscriptionRead => "subscription.read",
            Self::FeedRead => "feed.read",
            Self::BooksHandover => "books.handover",
            Self::BankTransmit => "bank.transmit",
        }
    }
}

/// What a request addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource<'a> {
    /// A creditor's data as a whole.
    Creditor(&'a str),
    /// One contract account of a creditor.
    Account {
        /// The creditor.
        creditor: &'a str,
        /// The account.
        id: &'a str,
    },
    /// One audience's events at a creditor.
    Feed {
        /// The creditor.
        creditor: &'a str,
        /// The engine whose events they are; the operator's when `None`.
        engine: Option<&'a str>,
    },
    /// One engine's orders at a creditor.
    Engine {
        /// The creditor.
        creditor: &'a str,
        /// The engine.
        name: &'a str,
    },
}

/// The checked policies.
pub struct Policy {
    policies: PolicySet,
    schema: Schema,
    authorizer: Authorizer,
}

impl std::fmt::Debug for Policy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Policy").finish_non_exhaustive()
    }
}

fn uid(kind: &str, id: &str) -> EntityUid {
    EntityUid::from_type_name_and_id(
        EntityTypeName::from_str(kind).expect("a type the schema declares"),
        EntityId::new(id),
    )
}

fn text(value: &str) -> RestrictedExpression {
    RestrictedExpression::new_string(value.to_owned())
}

fn set<'a>(values: impl IntoIterator<Item = &'a str>) -> RestrictedExpression {
    RestrictedExpression::new_set(values.into_iter().map(text))
}

/// The policy's name for a role.
#[must_use]
pub const fn role(role: Role) -> &'static str {
    match role {
        Role::Clerk => "clerk",
        Role::Producer => "producer",
        Role::Courier => "courier",
        Role::Portal => "portal",
        Role::Adapter => "adapter",
        Role::Subscriber => "subscriber",
        Role::Accounting => "accounting",
        Role::Bank => "bank",
        Role::Customer => "customer",
    }
}

impl Policy {
    /// Parse `policies` and validate them strictly against the schema.
    ///
    /// # Errors
    ///
    /// Why the policies do not parse or do not fit the schema.
    pub fn new(policies: &str) -> Result<Self, String> {
        let (schema, _) = Schema::from_cedarschema_str(SCHEMA).map_err(|e| e.to_string())?;
        let policies = PolicySet::from_str(policies).map_err(|e| e.to_string())?;
        let result = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
        if !result.validation_passed() {
            let errors: Vec<String> = result
                .validation_errors()
                .map(ToString::to_string)
                .collect();
            return Err(errors.join("; "));
        }
        Ok(Self {
            policies,
            schema,
            authorizer: Authorizer::new(),
        })
    }

    /// The policies kontod ships.
    ///
    /// # Panics
    ///
    /// Never: a test checks the shipped policies.
    #[must_use]
    pub fn shipped() -> Self {
        Self::new(POLICIES).expect("the shipped policies are valid")
    }

    /// Whether `caller` may do `action` on `resource`. A caller or resource the schema
    /// refuses is denied.
    #[must_use]
    pub fn allows(&self, caller: &Caller, action: Action, resource: Resource<'_>) -> bool {
        let (accounts, holds): (Vec<&str>, Vec<&str>) =
            caller.customer.as_ref().map_or_else(Default::default, |c| {
                (
                    c.grants.iter().map(|g| g.account.as_str()).collect(),
                    c.grants
                        .iter()
                        .filter(|g| g.holder)
                        .map(|g| g.account.as_str())
                        .collect(),
                )
            });
        let principal = uid("Konto::Caller", "caller");
        let caller_entity = Entity::new(
            principal.clone(),
            HashMap::from([
                ("role".to_owned(), text(role(caller.role))),
                ("creditor".to_owned(), text(caller.home.as_str())),
                (
                    "engine".to_owned(),
                    text(caller.engine.as_deref().unwrap_or_default()),
                ),
                ("accounts".to_owned(), set(accounts)),
                ("holds".to_owned(), set(holds)),
                (
                    "signed".to_owned(),
                    RestrictedExpression::new_bool(
                        caller.customer.is_some() || caller.staff.is_some(),
                    ),
                ),
            ]),
            HashSet::new(),
        );
        let (resource_uid, attrs) = match resource {
            Resource::Creditor(creditor) => (
                uid("Konto::Creditor", creditor),
                HashMap::from([("creditor".to_owned(), text(creditor))]),
            ),
            Resource::Account { creditor, id } => (
                uid("Konto::Account", id),
                HashMap::from([
                    ("creditor".to_owned(), text(creditor)),
                    ("id".to_owned(), text(id)),
                ]),
            ),
            Resource::Feed { creditor, engine } => (
                uid("Konto::Feed", engine.unwrap_or("operator")),
                HashMap::from([
                    ("creditor".to_owned(), text(creditor)),
                    ("engine".to_owned(), text(engine.unwrap_or_default())),
                ]),
            ),
            Resource::Engine { creditor, name } => (
                uid("Konto::Engine", name),
                HashMap::from([
                    ("creditor".to_owned(), text(creditor)),
                    ("name".to_owned(), text(name)),
                ]),
            ),
        };
        let Ok(caller_entity) = caller_entity else {
            return false;
        };
        let Ok(resource_entity) = Entity::new(resource_uid.clone(), attrs, HashSet::new()) else {
            return false;
        };
        let Ok(entities) =
            Entities::from_entities([caller_entity, resource_entity], Some(&self.schema))
        else {
            return false;
        };
        let Ok(request) = Request::new(
            principal,
            uid("Konto::Action", action.name()),
            resource_uid,
            Context::empty(),
            Some(&self.schema),
        ) else {
            return false;
        };
        self.authorizer
            .is_authorized(&request, &self.policies, &entities)
            .decision()
            == Decision::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_policies_fit_the_schema() {
        Policy::new(POLICIES).unwrap();
    }

    #[test]
    fn a_policy_naming_an_unknown_attribute_is_refused() {
        let wrong = POLICIES.replace("principal.engine != \"\"", "principal.motor != \"\"");
        assert!(Policy::new(&wrong).is_err());
    }
}
