//! Which account a site belongs to. konto is the authority for the assignment; the engine
//! for the site. The operator's adapter (or a clerk) binds a site of an engine's contract to
//! an account, and revokes it; the engine looks its sites up before it acts on an order.
//!
//! A site is identified by creditor, engine and component and has at most one active
//! binding. The same binding again is a replay; any other content while it is active is
//! refused, so a site moves only by revoking it first. A revoked binding stays on record.

use axum::Json;
use axum::extract::{Path, Query, State};
use konto_core::{AccountId, ContractRef, Refusal, RefusalKind};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::access::{hex, random};
use crate::auth::{Binder, Caller};
use crate::emit::{self, Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::AppState;
use crate::store::{BindingRow, Bound};
use konto_service::outbox::Outgoing;

/// The largest sector detail of a site, in bytes of its JSON.
pub const MAX_EXTENSIONS: usize = 4_096;

fn db(error: &sqlx::Error) -> Problem {
    eprintln!("kontod: {error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

/// The body of a binding.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    account: AccountId,
    engine: String,
    contract: ContractRef,
    component: String,
    product: String,
    #[serde(default)]
    purpose: Purpose,
    #[serde(default)]
    extensions: Option<Map<String, Value>>,
}

/// Which way the money goes at a site.
#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Purpose {
    /// The creditor supplies the holder and bills them.
    #[default]
    Supply,
    /// The holder supplies the creditor (feed-in), who credits and pays them.
    FeedIn,
}

impl Purpose {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Supply => "supply",
            Self::FeedIn => "feed-in",
        }
    }
}

/// An id of 1 to 128 characters without control characters.
fn id(what: &str, value: &str) -> Result<(), Problem> {
    if value.trim().is_empty() || value.chars().count() > 128 || value.chars().any(char::is_control)
    {
        return Err(refused(
            RefusalKind::InvalidId,
            format!("{what} hat 1 bis 128 Zeichen ohne Steuerzeichen."),
        ));
    }
    Ok(())
}

/// The sector detail: an object of lower-case namespaces (`energy`), at most 4 KiB.
fn extensions(value: Option<Map<String, Value>>) -> Result<Option<String>, Problem> {
    let Some(map) = value else {
        return Ok(None);
    };
    let namespaced = map.iter().all(|(name, v)| {
        v.is_object()
            && name.split('.').all(|part| {
                part.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            && name != "de.konto"
    });
    if !namespaced {
        return Err(refused(
            RefusalKind::InvalidText,
            "Die Angaben zur Lieferstelle (extensions) sind Objekte unter kleingeschriebenen Namensräumen, nicht de.konto.",
        ));
    }
    let text = serde_json::to_string(&map).map_err(|_| Problem::Internal)?;
    if text.len() > MAX_EXTENSIONS {
        return Err(refused(
            RefusalKind::TooLarge,
            format!("Die Angaben zur Lieferstelle sind größer als {MAX_EXTENSIONS} Byte."),
        ));
    }
    Ok(Some(text))
}

/// A binding as the API shows it.
pub(crate) fn view(b: &BindingRow) -> Value {
    json!({
        "id": b.id,
        "account": b.account,
        "engine": b.engine,
        "contract": b.contract,
        "component": b.component,
        "product": b.product,
        "purpose": b.purpose,
        "extensions": b.extensions.as_deref().and_then(|e| serde_json::from_str::<Value>(e).ok()),
        "active": b.revoked_at.is_none(),
        "bound_at": b.bound_at,
        "bound_by": b.bound_by,
        "revoked_at": b.revoked_at,
        "revoked_by": b.revoked_by,
    })
}

/// `POST /v1/sites`: bind a site of an engine's contract to an account.
pub(crate) async fn bind(
    State(state): State<AppState>,
    Binder(caller): Binder,
    Body(body): Body<Binding>,
) -> Result<Json<Value>, Problem> {
    if !crate::config::plain_name(&body.engine) {
        return Err(refused(
            RefusalKind::InvalidId,
            "Der Erzeuger ist kleingeschrieben: a-z, 0-9 und Bindestrich.",
        ));
    }
    // The contract names its producer (`mako:vertrag/V-77`): it is the engine's.
    if body.contract.as_str().split(':').next() != Some(body.engine.as_str()) {
        return Err(refused(
            RefusalKind::InvalidId,
            format!(
                "Der Vertrag {} gehört nicht zum Erzeuger {}; die Form ist <erzeuger>:<art>/<id>.",
                body.contract, body.engine
            ),
        ));
    }
    id("Die Lieferstelle (component)", &body.component)?;
    id("Das Produkt (product)", &body.product)?;
    let creditor = caller.creditor.as_str();
    // An account holds sites of one purpose, so its bill is an invoice or a Gutschrift.
    if let Some(other) = state
        .store
        .bindings_of(creditor, body.account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .find(|b| b.revoked_at.is_none() && b.purpose != body.purpose.as_str())
    {
        return Err(Problem::Refused(
            Refusal::new(
                RefusalKind::SitePurposeMixed,
                format!(
                    "Das Vertragskonto {} hat bereits die Lieferstelle {} mit dem Zweck {}.",
                    body.account, other.component, other.purpose
                ),
            )
            .about(other.id),
        ));
    }
    let row = BindingRow {
        id: hex(&random::<16>()?),
        account: body.account.to_string(),
        engine: body.engine,
        contract: body.contract.to_string(),
        component: body.component,
        product: body.product,
        purpose: body.purpose.as_str().to_owned(),
        extensions: extensions(body.extensions)?,
        bound_at: state.now().unix_timestamp(),
        bound_by: caller.actor.clone(),
        revoked_at: None,
        revoked_by: None,
    };
    let fact = Fact::by(&caller, &row.id);
    let bound = fact.own(
        &state,
        &konto_events::site::Bound {
            creditor: creditor.to_owned(),
            account: row.account.clone(),
            site: row.id.clone(),
            engine: row.engine.clone(),
            contract: row.contract.clone(),
            component: row.component.clone(),
            purpose: if row.purpose == "feed-in" {
                konto_events::Purpose::FeedIn
            } else {
                konto_events::Purpose::Supply
            },
        },
        to(&[OPERATOR, &emit::engine(&row.engine)]),
    )?;
    match state
        .store
        .bind_site(creditor, &row, &[bound])
        .await
        .map_err(|e| db(&e))?
    {
        Bound::New(b) => Ok(Json(json!({ "site": view(&b), "replayed": false }))),
        Bound::Replayed(b) => Ok(Json(json!({ "site": view(&b), "replayed": true }))),
        Bound::Taken(b) => Err(Problem::Refused(
            Refusal::new(
                RefusalKind::SiteBound,
                format!(
                    "Die Lieferstelle {} ist {} zugeordnet (Zuordnung {}); zuerst diese aufheben.",
                    b.component, b.account, b.id
                ),
            )
            .about(b.id),
        )),
    }
}

/// `DELETE /v1/sites/{id}`: revoke a binding, and lift the site of an open suspension.
pub(crate) async fn revoke(
    State(state): State<AppState>,
    Binder(caller): Binder,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let unknown = || Problem::NotFound(format!("Keine Zuordnung {id}."));
    let row = state
        .store
        .binding(creditor, &id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(unknown)?;
    let revoked = state
        .store
        .revoke_site(
            creditor,
            &id,
            (&caller.actor, state.now().unix_timestamp()),
            &[revoked(&state, &caller, &row)?],
        )
        .await
        .map_err(|e| db(&e))?;
    if revoked {
        crate::suspension::lift_site(&state, &caller.creditor, &row).await?;
    }
    let row = state
        .store
        .binding(creditor, &id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(unknown)?;
    Ok(Json(json!({ "site": view(&row) })))
}

/// What a revocation writes: the site gone, for the operator and its engine.
fn revoked(state: &AppState, caller: &Caller, row: &BindingRow) -> Result<Outgoing, Problem> {
    Fact::by(caller, &row.id).own(
        state,
        &konto_events::site::Revoked {
            creditor: caller.creditor.to_string(),
            account: row.account.clone(),
            site: row.id.clone(),
            engine: row.engine.clone(),
        },
        to(&[OPERATOR, &emit::engine(&row.engine)]),
    )
}

/// Revoke every binding of `account`, as its erasure does, lifting their sites.
pub(crate) async fn revoke_all(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<(), Problem> {
    let creditor = caller.creditor.as_str();
    for row in state
        .store
        .bindings_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .filter(|b| b.revoked_at.is_none())
    {
        let at = state.now().unix_timestamp();
        if state
            .store
            .revoke_site(
                creditor,
                &row.id,
                (&caller.actor, at),
                &[revoked(state, caller, &row)?],
            )
            .await
            .map_err(|e| db(&e))?
        {
            crate::suspension::lift_site(state, &caller.creditor, &row).await?;
        }
    }
    Ok(())
}

/// What a lookup asks for.
#[derive(Deserialize)]
pub(crate) struct Lookup {
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    component: Option<String>,
    #[serde(default)]
    account: Option<AccountId>,
}

/// `GET /v1/sites?engine=&component=` the active binding of a site, or `?account=` an
/// account's bindings. A producer reads its own engine's only.
pub(crate) async fn lookup(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<Lookup>,
) -> Result<Json<Value>, Problem> {
    let engine = query
        .engine
        .or_else(|| caller.engine.clone())
        .unwrap_or_default();
    caller.reads_sites(&state.policy, &engine)?;
    let creditor = caller.creditor.as_str();
    match (query.component, query.account) {
        (Some(component), _) => {
            let row = state
                .store
                .active_binding(creditor, &engine, &component)
                .await
                .map_err(|e| db(&e))?
                .ok_or_else(|| {
                    Problem::NotFound(format!(
                        "Die Lieferstelle {component} ist keinem Vertragskonto zugeordnet."
                    ))
                })?;
            Ok(Json(json!({ "site": view(&row) })))
        }
        (None, Some(account)) => {
            let rows = state
                .store
                .bindings_of(creditor, account.as_str())
                .await
                .map_err(|e| db(&e))?;
            Ok(Json(json!({
                "sites": rows
                    .iter()
                    .filter(|b| engine.is_empty() || b.engine == engine)
                    .map(view)
                    .collect::<Vec<_>>(),
            })))
        }
        (None, None) => Err(Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Lieferstelle (component) oder Vertragskonto (account) nennen.".into(),
        )),
    }
}
