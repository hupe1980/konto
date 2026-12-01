//! A suspension: proposed on the engine's stored terms, decided by a person naming the
//! sites, handed to the engine as `order@1`, and followed by its outcome events.
//!
//! konto never infers a contract's sites: the reviewer picks active products of the account
//! at the terms' engine. The reviewer's reason stays in konto; the order carries the
//! reviewer, the decision date and the evidence digest only.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use konto_collect::{
    AccountCase, ClaimState, CollectionTerms, ContractCase, Decision, Letters, Outcome, Proposal,
    assess, decide, propose,
};
use konto_core::{
    AccountId, ContractRef, Digest, ProductId, Refusal, RefusalKind, ReviewerId, day, day_list,
};
use konto_stack::event::Event;
use konto_stack::order::{ItemOutcome, Site, finished, outcome, reason_de, request, state_de};
use konto_stack::terms::TermsDocument;
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;

use crate::auth::{Caller, Collector};
use crate::config::Sender;
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::AppState;
use crate::store::{OrderRow, ProductRow, SuspensionRow};

/// At most this many orders per pull; the engine asks again after taking them.
const ORDER_PAGE: u64 = 500;

fn db(error: &sqlx::Error) -> Problem {
    eprintln!("kontod: {error}");
    Problem::Internal
}

/// A contract's stored terms.
///
/// # Errors
///
/// [`RefusalKind::TermsMissing`] when the engine sent none.
pub(crate) async fn stored_terms(
    state: &AppState,
    creditor: &str,
    contract: &ContractRef,
) -> Result<CollectionTerms, Problem> {
    let (_, body) = state
        .store
        .terms(creditor, contract.as_str())
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| {
            Problem::Refused(
                Refusal::new(
                    RefusalKind::TermsMissing,
                    format!("Für {contract} liegen keine Inkassobedingungen vor."),
                )
                .about(contract.as_str()),
            )
        })?;
    let document: TermsDocument = serde_json::from_str(&body).map_err(|_| Problem::Internal)?;
    Ok(document.to_terms()?)
}

/// The body of a proposal (`contract`) or a decision (`proposal`, `decision`, `reason`,
/// `products`), and what both are assessed on besides the stored terms and the books.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SuspensionBody {
    #[serde(default)]
    contract: Option<ContractRef>,
    #[serde(default)]
    proposal: Option<Proposal>,
    #[serde(default)]
    decision: Option<Choice>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    products: Vec<ProductId>,
    #[serde(with = "day")]
    on: Date,
    #[serde(default)]
    letters: Letters,
    #[serde(default, with = "day_list")]
    holidays: Vec<Date>,
    #[serde(default)]
    disputes: BTreeMap<String, ClaimState>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    monthly_instalment: Option<rust_decimal::Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    expected_annual: Option<rust_decimal::Decimal>,
}

fn required<T>(value: Option<T>, what: &str) -> Result<T, Problem> {
    value.ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!("{what} fehlt."),
        )
    })
}

/// The case of one contract: its stored terms and its claims from the books.
async fn case(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    contract: &ContractRef,
    facts: &SuspensionBody,
) -> Result<AccountCase, Problem> {
    let terms = stored_terms(state, caller.creditor.as_str(), contract).await?;
    let claims = {
        let tenant = state.tenant(&caller.creditor).await?;
        let tenant = tenant.lock().await;
        tenant.books.claims(account, &facts.disputes)?
    };
    Ok(AccountCase {
        account: account.clone(),
        creditor: caller.creditor.clone(),
        contracts: vec![ContractCase {
            terms,
            letters: facts.letters,
            monthly_instalment: facts.monthly_instalment,
            expected_annual: facts.expected_annual,
        }],
        claims: claims
            .into_iter()
            .filter(|c| &c.contract == contract)
            .collect(),
        holidays: facts.holidays.clone(),
    })
}

/// The account's active products at `engine`: the sites a suspension may name.
async fn eligible(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    engine: &str,
) -> Result<Vec<ProductRow>, Problem> {
    Ok(state
        .store
        .products_of(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .filter(|p| p.engine == engine && p.state == "active")
        .collect())
}

fn product_json(p: &ProductRow) -> Value {
    json!({
        "id": p.product,
        "number": p.number,
        "sector": p.sector,
        "state": p.state,
        "energy": p.energy.as_deref().and_then(|e| serde_json::from_str::<Value>(e).ok()),
    })
}

/// `POST /v1/accounts/{account}/suspensions/proposal`.
pub(crate) async fn proposal(
    State(state): State<AppState>,
    Collector(caller): Collector,
    Path(account): Path<AccountId>,
    Body(body): Body<SuspensionBody>,
) -> Result<Json<Value>, Problem> {
    let contract = required(body.contract.clone(), "Der Vertrag (contract)")?;
    let case = case(&state, &caller, &account, &contract, &body).await?;
    let engine = case.contracts[0].terms.producer.clone();
    let assessment = assess(&case, body.on)?;
    let summary = assessment
        .contract(&contract)
        .map(|a| a.summary_de.clone())
        .unwrap_or_default();
    let proposal = propose(&assessment, &contract)?;
    let products = eligible(&state, &caller, &account, &engine).await?;
    Ok(Json(json!({
        "proposal": proposal,
        "engine": engine,
        "products": products.iter().map(product_json).collect::<Vec<_>>(),
        "summary_de": summary,
    })))
}

/// What the reviewer decides.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Choice {
    Approve,
    Decline,
}

/// `POST /v1/accounts/{account}/suspensions/decision`: the caller decides, as the reviewer.
pub(crate) async fn decision(
    State(state): State<AppState>,
    Collector(caller): Collector,
    Path(account): Path<AccountId>,
    Body(body): Body<SuspensionBody>,
) -> Result<Json<Value>, Problem> {
    let proposal = required(body.proposal.clone(), "Der Vorschlag (proposal)")?;
    let choice = required(body.decision.as_ref(), "Die Entscheidung (decision)")?;
    if proposal.account != account || proposal.creditor != caller.creditor {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::ForeignInput,
            "Der Vorschlag gehört zu einem anderen Vertragskonto.",
        )));
    }
    if body.reason.as_ref().is_some_and(|r| {
        r.chars().count() > 2_000 || r.chars().any(|c| c.is_control() && c != '\n')
    }) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            "Die Begründung hat höchstens 2.000 Zeichen ohne Steuerzeichen.",
        )));
    }
    let contract = proposal.contract.clone();
    let case = case(&state, &caller, &account, &contract, &body).await?;
    let engine = case.contracts[0].terms.producer.clone();
    let products = eligible(&state, &caller, &account, &engine).await?;
    let ids: Vec<ProductId> = products
        .iter()
        .filter_map(|p| ProductId::new(p.product.as_str()).ok())
        .collect();
    let reviewer = ReviewerId::new(caller.actor.as_str())?;
    let decision = match choice {
        Choice::Approve => Decision::Approve {
            reviewer,
            reason: body.reason.clone().unwrap_or_default(),
            products: body.products.clone(),
        },
        Choice::Decline => Decision::Decline {
            reviewer,
            reason: body.reason.clone(),
        },
    };
    let on = body.on;
    let decided = decide(&case, &proposal, decision, on, &ids)?;
    let n = state
        .store
        .suspensions_on(caller.creditor.as_str(), account.as_str(), &day::format(on))
        .await
        .map_err(|e| db(&e))?
        + 1;
    let tag =
        Digest::of(format!("{}\u{0}{account}\u{0}{contract}\u{0}{n}", caller.creditor).as_bytes())
            .to_string();
    let id = format!("{}/{}", day::format(on), &tag[..16]);
    let mut row = SuspensionRow {
        id: id.clone(),
        account: account.to_string(),
        contract: contract.to_string(),
        engine: engine.clone(),
        decision: String::new(),
        reviewer: caller.actor.clone(),
        reason: body.reason.clone(),
        decided_on: day::format(on),
        evidence: proposal.evidence.to_string(),
        earliest: None,
        client_reference: None,
    };
    let order = match decided {
        Outcome::Declined(_) => {
            "declined".clone_into(&mut row.decision);
            None
        }
        Outcome::Approved { order } => {
            let (order_row, client_reference) =
                order_row(&order, &id, &products, &account, &engine)?;
            "approved".clone_into(&mut row.decision);
            row.earliest = Some(day::format(order.earliest()));
            row.client_reference = Some(client_reference);
            Some(order_row)
        }
    };
    let stored = state
        .store
        .decide(
            caller.creditor.as_str(),
            &row,
            order.as_ref(),
            state.now().unix_timestamp(),
        )
        .await
        .map_err(|e| db(&e))?;
    if !stored {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::StaleEvidence,
            "Eine andere Entscheidung war schneller; bitte neu prüfen.",
        )));
    }
    Ok(Json(json!({
        "suspension": view(&row, order.as_ref()),
        "order": order.as_ref().and_then(|o| serde_json::from_str::<Value>(&o.body).ok()),
    })))
}

/// The order an approval hands the engine: one `suspend` item per approved product, each
/// with its stored extension, and the items' first state.
fn order_row(
    order: &konto_collect::SuspendOrder,
    id: &str,
    products: &[ProductRow],
    account: &AccountId,
    engine: &str,
) -> Result<(OrderRow, String), Problem> {
    let client_reference = format!("konto:suspend/{id}");
    let sites: Vec<&ProductRow> = order
        .products()
        .iter()
        .filter_map(|id| products.iter().find(|p| p.product == id.as_str()))
        .collect();
    let zone = sites.first().map_or("Europe/Berlin", |p| p.zone.as_str());
    let document = request(
        order,
        &client_reference,
        &sites
            .iter()
            .map(|p| Site {
                product: p.product.clone(),
                energy: p.energy.clone(),
            })
            .collect::<Vec<_>>(),
        zone,
    )?;
    let items: Vec<ItemOutcome> = sites
        .iter()
        .enumerate()
        .map(|(i, p)| ItemOutcome {
            id: (i + 1).to_string(),
            state: "issued".to_owned(),
            product: Some(p.product.clone()),
            reason_code: None,
        })
        .collect();
    Ok((
        OrderRow {
            client_reference: client_reference.clone(),
            account: account.to_string(),
            engine: engine.to_owned(),
            body: document.to_string(),
            state: "issued".to_owned(),
            finished: false,
            reason_code: None,
            items: serde_json::to_string(&items).map_err(|_| Problem::Internal)?,
            last_event: None,
        },
        client_reference,
    ))
}

fn view(s: &SuspensionRow, order: Option<&OrderRow>) -> Value {
    let order = order.map(|o| {
        let items: Vec<ItemOutcome> = serde_json::from_str(&o.items).unwrap_or_default();
        json!({
            "client_reference": o.client_reference,
            "state": o.state,
            "state_de": state_de(&o.state),
            "finished": o.finished,
            "reason_code": o.reason_code,
            "reason_de": o.reason_code.as_deref().map(reason_de),
            "last_event": o.last_event,
            "items": items.iter().map(|i| json!({
                "id": i.id,
                "product": i.product,
                "state": i.state,
                "state_de": state_de(&i.state),
                "reason_code": i.reason_code,
                "reason_de": i.reason_code.as_deref().map(reason_de),
            })).collect::<Vec<_>>(),
        })
    });
    json!({
        "id": s.id,
        "contract": s.contract,
        "engine": s.engine,
        "decision": s.decision,
        "reviewer": s.reviewer,
        "reason": s.reason,
        "decided_on": s.decided_on,
        "earliest": s.earliest,
        "evidence": s.evidence,
        "order": order,
    })
}

/// `GET /v1/accounts/{account}/suspensions`: newest first, each with its order's state per
/// site.
pub(crate) async fn list(
    State(state): State<AppState>,
    Collector(caller): Collector,
    Path(account): Path<AccountId>,
) -> Result<Json<Value>, Problem> {
    let rows = state
        .store
        .suspensions_of(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({
        "suspensions": rows.iter().map(|(s, o)| view(s, o.as_ref())).collect::<Vec<_>>(),
    })))
}

/// The engine a pull asks for.
#[derive(Deserialize)]
pub(crate) struct OrdersQuery {
    #[serde(default)]
    engine: Option<String>,
}

/// `GET /v1/orders`: the open orders of the caller's engine (a clerk names one), oldest first.
/// An order stays here until its first outcome event.
pub(crate) async fn orders(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<OrdersQuery>,
) -> Result<Json<Value>, Problem> {
    let engine = query
        .engine
        .or_else(|| caller.engine.clone())
        .unwrap_or_default();
    caller.pulls(&state.policy, &engine)?;
    let open = state
        .store
        .open_orders(caller.creditor.as_str(), &engine, ORDER_PAGE)
        .await
        .map_err(|e| db(&e))?;
    let orders: Vec<Value> = open
        .iter()
        .filter_map(|o| serde_json::from_str(&o.body).ok())
        .collect();
    Ok(Json(json!({ "orders": orders })))
}

/// An `order@1` event from `sender`: correlated on `data.client_reference` with konto's own
/// orders to that sender's engine; anything else is not konto's and `ignored`.
pub(crate) async fn report(
    state: &AppState,
    sender: &Sender,
    e: &Event,
) -> Result<&'static str, Problem> {
    let reported = outcome(&e.data).map_err(|r| Problem::Refused(r.about(e.id.clone())))?;
    let Some(mut row) = state
        .store
        .order(sender.creditor.as_str(), &reported.client_reference)
        .await
        .map_err(|err| db(&err))?
    else {
        return Ok("ignored");
    };
    if row.engine != sender.engine || row.finished {
        return Ok("ignored");
    }
    let mut items: Vec<ItemOutcome> = serde_json::from_str(&row.items).unwrap_or_default();
    for item in reported.items {
        match items.iter_mut().find(|i| i.id == item.id) {
            Some(known) => {
                known.state = item.state;
                known.reason_code = item.reason_code;
                if item.product.is_some() {
                    known.product = item.product;
                }
            }
            None => items.push(item),
        }
    }
    row.finished = finished(&reported.state);
    row.state = reported.state;
    row.reason_code = reported.reason_code;
    row.items = serde_json::to_string(&items).map_err(|_| Problem::Internal)?;
    row.last_event = Some(format!("{}#{}", e.source, e.id));
    let changed = state
        .store
        .report_order(sender.creditor.as_str(), &row, state.now().unix_timestamp())
        .await
        .map_err(|err| db(&err))?;
    Ok(if changed { "applied" } else { "ignored" })
}
