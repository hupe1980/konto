//! A suspension: proposed on the engine's stored terms, decided by a person naming the
//! sites, handed to the engine as `order@1`, and followed by its outcome events.
//!
//! konto never infers a contract's sites: the reviewer picks among the sites bound to the
//! account at the terms' engine and contract. The reviewer's reason stays in konto; the order
//! carries the reviewer, the decision date and the evidence digest only.
//!
//! Once a payment or an allocation leaves no due claim of the contract open, konto lifts the
//! suspension with a `resume` order for each of its sites: the engine withdraws a suspension
//! it has not carried out, and restores the supply where it has. Revoking a site lifts it.

use std::collections::{BTreeMap, BTreeSet};

use crate::profiles::event::Event;
use crate::profiles::order::{
    ItemOutcome, Site, components, finished, item_ids, items_at, outcome, reason_de, request,
    resume, state_de,
};
use crate::profiles::terms::TermsDocument;
use axum::Json;
use axum::extract::{Path, Query, State};
use konto_collect::{
    AccountCase, ClaimState, CollectionTerms, ContractCase, Decision, Letters, Outcome, Proposal,
    assess, decide, propose,
};
use konto_core::{
    AccountId, ContractRef, Digest, Refusal, RefusalKind, ReviewerId, SiteId, day, day_list,
    format_date_de, format_eur,
};
use konto_ledger::bill_posting;
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;

use crate::auth::{Caller, Collector};
use crate::config::Sender;
use crate::emit::{self, Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::profiles::catalogue::ORDER_REQUESTED;
use crate::profiles::own_reference;
use crate::routes::Body;
use crate::state::AppState;
use crate::store::{BindingRow, OrderRow, SuspensionRow};
use konto_service::outbox::Outgoing;

/// At most this many orders per pull; the engine asks again after taking them.
const ORDER_PAGE: u64 = 500;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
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
    sites: Vec<SiteId>,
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

/// The sites a suspension may name: active bindings of the account at the terms' engine
/// and contract whose product, where konto knows its state, is active.
async fn eligible(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    terms: &CollectionTerms,
) -> Result<Vec<BindingRow>, Problem> {
    let creditor = caller.creditor.as_str();
    let products = state
        .store
        .products_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    Ok(state
        .store
        .bindings_of(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .filter(|b| {
            b.revoked_at.is_none()
                && b.engine == terms.producer
                && b.contract == terms.contract.as_str()
                && products
                    .iter()
                    .find(|p| p.engine == b.engine && p.product == b.product)
                    .is_none_or(|p| p.state == "active")
        })
        .collect())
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
    let sites = eligible(&state, &caller, &account, &case.contracts[0].terms).await?;
    Ok(Json(json!({
        "proposal": proposal,
        "engine": engine,
        "sites": sites.iter().map(crate::sites::view).collect::<Vec<_>>(),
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
    let claims = snapshot(&state, &caller, &case, &engine).await?;
    let sites = eligible(&state, &caller, &account, &case.contracts[0].terms).await?;
    let ids: Vec<SiteId> = sites
        .iter()
        .filter_map(|b| SiteId::new(b.id.as_str()).ok())
        .collect();
    let reviewer = ReviewerId::new(caller.actor.as_str())?;
    let decision = match choice {
        Choice::Approve => Decision::Approve {
            reviewer,
            reason: body.reason.clone().unwrap_or_default(),
            sites: body.sites.clone(),
        },
        Choice::Decline => Decision::Decline {
            reviewer,
            reason: body.reason.clone(),
        },
    };
    let on = body.on;
    let decided = decide(&case, &proposal, decision, on, &ids)?;
    let id = suspension_id(&state, &caller, &account, &contract, on).await?;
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
        lifted: None,
        claims: Some(claims),
    };
    let order = match decided {
        Outcome::Declined(_) => {
            "declined".clone_into(&mut row.decision);
            None
        }
        Outcome::Approved { order } => {
            let zone = zone_of(&state, &caller, &account).await?;
            let (order_row, client_reference) =
                order_row(&order, &id, &sites, (&account, &engine), &zone)?;
            "approved".clone_into(&mut row.decision);
            row.earliest = Some(day::format(order.earliest()));
            row.client_reference = Some(client_reference);
            Some(order_row)
        }
    };
    let events = decision_events(&state, &caller, &row, order.as_ref(), on)?;
    let stored = state
        .store
        .decide(
            caller.creditor.as_str(),
            &row,
            order.as_ref(),
            state.now().unix_timestamp(),
            &events,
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
        "suspension": view(&row, order.as_slice()),
        "order": order.as_ref().and_then(|o| serde_json::from_str::<Value>(&o.body).ok()),
    })))
}

/// A decision's id: its day and a digest of the account, contract and the day's count.
async fn suspension_id(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    contract: &ContractRef,
    on: Date,
) -> Result<String, Problem> {
    let n = state
        .store
        .suspensions_on(caller.creditor.as_str(), account.as_str(), &day::format(on))
        .await
        .map_err(|e| db(&e))?
        + 1;
    let tag =
        Digest::of(format!("{}\u{0}{account}\u{0}{contract}\u{0}{n}", caller.creditor).as_bytes())
            .to_string();
    Ok(format!("{}/{}", day::format(on), &tag[..16]))
}

/// The zone the account's business dates are in, from its products; the German default
/// where konto knows none.
async fn zone_of(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<String, Problem> {
    Ok(state
        .store
        .products_of(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?
        .into_iter()
        .next()
        .map_or_else(|| "Europe/Berlin".to_owned(), |p| p.zone))
}

/// The claims a decision assessed, every one of them, as the engine is shown them: each with
/// its bill, its posting and the charges of that posting the engine itself delivered; a claim
/// konto cannot trace to a sealed bill says so instead of being left out. A case holds at
/// most [`konto_collect::MAX_CLAIMS`], and each bill and its charges' engines are read once.
async fn snapshot(
    state: &AppState,
    caller: &Caller,
    case: &AccountCase,
    engine: &str,
) -> Result<String, Problem> {
    let mut bills: BTreeMap<&str, Option<Traced>> = BTreeMap::new();
    let mut elsewhere: BTreeSet<&str> = BTreeSet::new();
    for claim in &case.claims {
        let Some((number, _)) = bill_posting(claim.id.as_str()) else {
            continue;
        };
        if bills.contains_key(number) {
            continue;
        }
        let creditor = caller.creditor.as_str();
        let bill = state
            .store
            .bill(creditor, number)
            .await
            .map_err(|e| db(&e))?
            .and_then(|body| serde_json::from_str::<konto_bill::Bill>(&body).ok());
        let traced = if let Some(bill) = bill {
            Some(Traced {
                engines: state
                    .store
                    .charge_engines(creditor, number)
                    .await
                    .map_err(|e| db(&e))?,
                bill,
            })
        } else {
            if state
                .store
                .is_receivable(creditor, number)
                .await
                .map_err(|e| db(&e))?
            {
                elsewhere.insert(number);
            }
            None
        };
        bills.insert(number, traced);
    }
    serde_json::to_string(&listed(&case.claims, &bills, &elsewhere, engine))
        .map_err(|_| Problem::Internal)
}

/// A sealed bill with the engine that delivered each of its charges.
struct Traced {
    bill: konto_bill::Bill,
    engines: BTreeMap<String, Option<String>>,
}

/// Every claim with what `bills` tells of it, for `engine`: its own charges named, any other
/// engine's withheld and counted.
fn listed(
    claims: &[konto_collect::Claim],
    bills: &BTreeMap<&str, Option<Traced>>,
    elsewhere: &BTreeSet<&str>,
    engine: &str,
) -> Vec<Value> {
    claims
        .iter()
        .map(|claim| {
            let origin = bill_posting(claim.id.as_str());
            let traced = origin
                .and_then(|(number, _)| bills.get(number))
                .and_then(Option::as_ref);
            let foreign = origin.is_some_and(|(number, _)| elsewhere.contains(number));
            let on_posting: Vec<&konto_bill::Charge> = traced
                .map(|t| {
                    t.bill
                        .request
                        .charges
                        .iter()
                        .filter(|c| c.contract == claim.contract)
                        .collect()
                })
                .unwrap_or_default();
            let (mut own, mut withheld) = (Vec::new(), 0_usize);
            for charge in &on_posting {
                let delivered_by = traced
                    .and_then(|t| t.engines.get(charge.id.as_str()))
                    .and_then(Option::as_deref);
                if delivered_by == Some(engine) {
                    own.push(*charge);
                } else {
                    withheld += 1;
                }
            }
            own.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
            let trace = if foreign {
                "elsewhere"
            } else if on_posting.is_empty() {
                "untraced"
            } else if withheld > 0 {
                "incomplete"
            } else {
                "traced"
            };
            let charges: Vec<Value> = own
                .iter()
                .map(|c| {
                    let mut entry = json!({
                        "charge": own_reference(engine, c.id.as_str()),
                        "evidence": format!("sha256:{}", c.evidence),
                    });
                    if let (Some(corrects), Some(kind)) = (
                        &c.corrects,
                        traced.and_then(|t| t.bill.request.correction_kind(c)),
                    ) {
                        entry["corrects"] = json!(own_reference(engine, corrects.as_str()));
                        entry["kind"] = json!(kind);
                    }
                    entry
                })
                .collect();
            let named = traced.is_some() || foreign;
            json!({
                "claim": claim.id.as_str(),
                "bill": origin.filter(|_| named).map(|(number, _)| number),
                "posting": origin.filter(|_| named).map(|(_, posting)| posting),
                "due": day::format(claim.due),
                "open": claim.amount.to_string(),
                "sentence": sentence(origin.map(|(number, _)| number), claim),
                "trace": trace,
                "withheld": withheld,
                "charges": charges,
            })
        })
        .collect()
}

/// What an engine's clerk reads of a claim: its bill, due date and open amount, nothing of
/// the customer or the reviewer.
fn sentence(bill: Option<&str>, claim: &konto_collect::Claim) -> String {
    let of = bill.map_or_else(|| "Forderung".to_owned(), |n| format!("Rechnung {n}"));
    if claim.amount < rust_decimal::Decimal::ZERO {
        format!("{of}: Guthaben {}.", format_eur(-claim.amount))
    } else {
        format!(
            "{of}, fällig am {}: offen {}.",
            format_date_de(claim.due),
            format_eur(claim.amount)
        )
    }
}

/// The whole list's trace: the least any claim has. `elsewhere` means the rest
/// is traced and some invoices were sealed by another system, which holds their charges.
fn trace_of(claims: &[Value]) -> &'static str {
    let state = |s: &str| claims.iter().any(|c| c["trace"] == s);
    if state("untraced") {
        "untraced"
    } else if state("incomplete") {
        "incomplete"
    } else if state("elsewhere") {
        "elsewhere"
    } else {
        "traced"
    }
}

fn site(b: &BindingRow) -> Site {
    Site {
        product: b.product.clone(),
        component: b.component.clone(),
        contract: b.contract.clone(),
        extensions: b.extensions.clone(),
    }
}

/// The items' first state: one per item of `document`, `issued`.
fn first_items(document: &Value) -> Result<String, Problem> {
    let items: Vec<ItemOutcome> = document["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| ItemOutcome {
            id: item["id"].as_str().unwrap_or_default().to_owned(),
            state: "issued".to_owned(),
            product: item["product"]["id"].as_str().map(str::to_owned),
            reason_code: None,
        })
        .collect();
    serde_json::to_string(&items).map_err(|_| Problem::Internal)
}

/// The order an approval hands the engine: one `suspend` item per approved site.
fn order_row(
    order: &konto_collect::SuspendOrder,
    id: &str,
    sites: &[BindingRow],
    (account, engine): (&AccountId, &str),
    zone: &str,
) -> Result<(OrderRow, String), Problem> {
    let client_reference = format!("konto:suspend/{id}");
    let named: Vec<Site> = order
        .sites()
        .iter()
        .filter_map(|s| sites.iter().find(|b| b.id == s.as_str()))
        .map(site)
        .collect();
    let document = request(order, &client_reference, &named, zone)?;
    Ok((
        OrderRow {
            client_reference: client_reference.clone(),
            suspension: id.to_owned(),
            account: account.to_string(),
            engine: engine.to_owned(),
            items: first_items(&document)?,
            body: document.to_string(),
            state: "issued".to_owned(),
            finished: false,
            reason_code: None,
            last_event: None,
        },
        client_reference,
    ))
}

/// A resume order for `suspension` lifting `items` of its suspend order.
fn resume_row(
    s: &SuspensionRow,
    suspend: &OrderRow,
    client_reference: &str,
    items: &[String],
) -> Result<OrderRow, Problem> {
    let body: Value = serde_json::from_str(&suspend.body).map_err(|_| Problem::Internal)?;
    let document = resume(&body, client_reference, items)?;
    Ok(OrderRow {
        client_reference: client_reference.to_owned(),
        suspension: s.id.clone(),
        account: s.account.clone(),
        engine: s.engine.clone(),
        items: first_items(&document)?,
        body: document.to_string(),
        state: "issued".to_owned(),
        finished: false,
        reason_code: None,
        last_event: None,
    })
}

/// The suspend order of a suspension, unless the engine refused it: then nothing is
/// suspended and nothing needs lifting.
async fn liftable(
    state: &AppState,
    creditor: &str,
    s: &SuspensionRow,
) -> Result<Option<OrderRow>, Problem> {
    let Some(reference) = &s.client_reference else {
        return Ok(None);
    };
    let suspend = state
        .store
        .order(creditor, reference)
        .await
        .map_err(|e| db(&e))?;
    Ok(suspend.filter(|o| !matches!(o.state.as_str(), "rejected" | "failed" | "cancelled")))
}

/// Lift every open suspension of `account` whose contract has no due claim open on `on`.
/// Called after a payment is booked and after an allocation is confirmed.
///
/// # Errors
///
/// The books' or the database's error.
pub(crate) async fn lift(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    account: &AccountId,
    on: Date,
) -> Result<(), Problem> {
    let open = state
        .store
        .open_suspensions(creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?;
    if open.is_empty() {
        return Ok(());
    }
    let items = {
        let tenant = state.tenant(creditor).await?;
        let tenant = tenant.lock().await;
        tenant.books.items(account)?
    };
    for s in open {
        let due_open = items.iter().any(|i| {
            i.side == konto_ledger::Side::Debit
                && i.open > rust_decimal::Decimal::ZERO
                && i.due <= on
                && i.contract
                    .as_ref()
                    .is_some_and(|c| c.as_str() == s.contract)
        });
        if due_open {
            continue;
        }
        let Some(suspend) = liftable(state, creditor.as_str(), &s).await? else {
            continue;
        };
        let body: Value = serde_json::from_str(&suspend.body).map_err(|_| Problem::Internal)?;
        let done = state
            .store
            .lifted_items(creditor.as_str(), &suspend.client_reference)
            .await
            .map_err(|e| db(&e))?;
        let rest: Vec<String> = item_ids(&body)
            .into_iter()
            .filter(|i| !done.contains(i))
            .collect();
        let order = resume_row(&s, &suspend, &format!("konto:resume/{}", s.id), &rest)?;
        // Each item once, and the suspension closed in the same transaction: a second payment
        // lifts nothing, and a site its revocation lifted is not lifted again.
        let events = lifted(
            state,
            creditor,
            (&s, &order),
            (&body, &rest),
            konto_events::Lift::Paid,
        )?;
        state
            .store
            .add_resume(
                creditor.as_str(),
                &order,
                (&suspend.client_reference, &rest),
                true,
                state.now().unix_timestamp(),
                &events,
            )
            .await
            .map_err(|e| db(&e))?;
    }
    Ok(())
}

/// What a decision writes: the decision, for the operator and its engine, and an approved
/// suspension's order, for the engine alone.
fn decision_events(
    state: &AppState,
    caller: &Caller,
    row: &SuspensionRow,
    order: Option<&OrderRow>,
    on: Date,
) -> Result<Vec<Outgoing>, Problem> {
    let fact = Fact::by(caller, &row.id);
    let mut events = vec![fact.own(
        state,
        &konto_events::suspension::Decided {
            creditor: caller.creditor.to_string(),
            account: row.account.clone(),
            suspension: row.id.clone(),
            engine: row.engine.clone(),
            contract: row.contract.clone(),
            decision: if order.is_some() {
                konto_events::Decision::Approved
            } else {
                konto_events::Decision::Declined
            },
            on,
        },
        to(&[OPERATOR, &emit::engine(&row.engine)]),
    )?];
    if let Some(o) = order {
        let body: Value = serde_json::from_str(&o.body).map_err(|_| Problem::Internal)?;
        events.push(fact.role(
            state,
            &ORDER_REQUESTED,
            &body,
            (&o.client_reference, Some(&row.account)),
            vec![emit::engine(&row.engine)],
        )?);
    }
    Ok(events)
}

/// What a lift writes: the suspension lifted, for the operator and its engine, and the resume
/// order, for the engine alone.
fn lifted(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    (s, order): (&SuspensionRow, &OrderRow),
    (suspend, items): (&Value, &[String]),
    reason: konto_events::Lift,
) -> Result<Vec<Outgoing>, Problem> {
    let fact = Fact {
        creditor,
        actor: "konto:lift",
        correlation: &s.id,
        cause: None,
    };
    let body: Value = serde_json::from_str(&order.body).map_err(|_| Problem::Internal)?;
    Ok(vec![
        fact.own(
            state,
            &konto_events::suspension::Lifted {
                creditor: creditor.to_string(),
                account: s.account.clone(),
                suspension: s.id.clone(),
                engine: s.engine.clone(),
                reason,
                sites: components(suspend, items),
                on: state.now().date(),
            },
            to(&[OPERATOR, &emit::engine(&s.engine)]),
        )?,
        fact.role(
            state,
            &ORDER_REQUESTED,
            &body,
            (&order.client_reference, Some(&s.account)),
            vec![emit::engine(&s.engine)],
        )?,
    ])
}

/// Lift one revoked site of every open suspension that names it.
///
/// # Errors
///
/// The database's error.
pub(crate) async fn lift_site(
    state: &AppState,
    creditor: &konto_core::CreditorId,
    binding: &BindingRow,
) -> Result<(), Problem> {
    for s in state
        .store
        .open_suspensions(creditor.as_str(), &binding.account)
        .await
        .map_err(|e| db(&e))?
    {
        let Some(suspend) = liftable(state, creditor.as_str(), &s).await? else {
            continue;
        };
        let reference = format!("konto:resume/{}/{}", s.id, binding.id);
        let body: Value = serde_json::from_str(&suspend.body).map_err(|_| Problem::Internal)?;
        let done = state
            .store
            .lifted_items(creditor.as_str(), &suspend.client_reference)
            .await
            .map_err(|e| db(&e))?;
        let items: Vec<String> = items_at(&body, &binding.component)
            .into_iter()
            .filter(|i| !done.contains(i))
            .collect();
        if items.is_empty() {
            continue;
        }
        let order = resume_row(&s, &suspend, &reference, &items)?;
        let events = lifted(
            state,
            creditor,
            (&s, &order),
            (&body, &items),
            konto_events::Lift::Revoked,
        )?;
        state
            .store
            .add_resume(
                creditor.as_str(),
                &order,
                (&suspend.client_reference, &items),
                false,
                state.now().unix_timestamp(),
                &events,
            )
            .await
            .map_err(|e| db(&e))?;
    }
    Ok(())
}

fn order_view(o: &OrderRow) -> Value {
    let items: Vec<ItemOutcome> = serde_json::from_str(&o.items).unwrap_or_default();
    let action = if o.client_reference.starts_with("konto:resume/") {
        "resume"
    } else {
        "suspend"
    };
    json!({
        "client_reference": o.client_reference,
        "action": action,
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
}

fn view(s: &SuspensionRow, orders: &[OrderRow]) -> Value {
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
        "lifted": s.lifted,
        "order": orders.iter().find(|o| s.client_reference.as_ref() == Some(&o.client_reference)).map(order_view),
        "orders": orders.iter().map(order_view).collect::<Vec<_>>(),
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
        "suspensions": rows.iter().map(|(s, o)| view(s, o)).collect::<Vec<_>>(),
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

/// Which order's claims.
#[derive(Deserialize)]
pub(crate) struct ClaimsQuery {
    #[serde(default)]
    client_reference: Option<String>,
}

/// `GET /v1/orders/claims?client_reference=`: the claims the reviewer decided on, for the
/// engine the order went to. No reviewer, reason or letters; an order of another engine or
/// creditor answers like one that does not exist.
pub(crate) async fn claims(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ClaimsQuery>,
) -> Result<Json<Value>, Problem> {
    // The role first: a caller that pulls no orders learns nothing about the query.
    caller.pulls(&state.policy, caller.engine.as_deref().unwrap_or_default())?;
    let reference = query.client_reference.ok_or_else(|| {
        Problem::Rejected(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "Der Auftrag (client_reference) fehlt.".into(),
        )
    })?;
    let unknown = || Problem::NotFound(format!("Kein Auftrag {reference}."));
    let creditor = caller.creditor.as_str();
    let order = state
        .store
        .order(creditor, &reference)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(unknown)?;
    caller
        .pulls(&state.policy, &order.engine)
        .map_err(|_| unknown())?;
    let s = state
        .store
        .suspension(creditor, &order.suspension)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(unknown)?;
    let claims: Vec<Value> = s
        .claims
        .as_deref()
        .and_then(|c| serde_json::from_str(c).ok())
        .unwrap_or_default();
    // The whole set: `total` lets the engine see it has every claim, not a page of them.
    Ok(Json(json!({
        "client_reference": order.client_reference,
        "account": s.account,
        "contract": s.contract,
        "evidence": format!("sha256:{}", s.evidence),
        "decided_on": s.decided_on,
        "trace": trace_of(&claims),
        "total": claims.len(),
        "claims": claims,
    })))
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

#[cfg(test)]
mod tests {
    use super::*;
    use konto_collect::{Claim, ClaimState};
    use konto_core::{AccountId, ClaimId, ContractRef, CreditorId};

    fn claim(id: &str, amount: &str) -> Claim {
        Claim {
            id: ClaimId::new(id).unwrap(),
            account: AccountId::new("VK-1").unwrap(),
            creditor: CreditorId::new("sw").unwrap(),
            contract: ContractRef::new("mako:vertrag/V-77").unwrap(),
            amount: amount.parse().unwrap(),
            due: day::parse("2027-02-01").unwrap(),
            state: ClaimState::Open,
            returned: None,
        }
    }

    /// An engine matching a suspension to its claims must get every one, not the first 500;
    /// a claim whose bill konto cannot read says so and names no charge.
    #[test]
    fn every_claim_the_decision_assessed_is_listed() {
        let claims: Vec<Claim> = (0..501)
            .map(|n| claim(&format!("R-2027-{n:06}#0"), "1"))
            .collect();
        let listed = listed(&claims, &BTreeMap::new(), &BTreeSet::new(), "mako");
        assert_eq!(listed.len(), 501);
        let last = &listed[500];
        assert_eq!(last["claim"], "R-2027-000500#0");
        assert_eq!(last["trace"], "untraced", "an untraced claim says so");
        assert_eq!(last["bill"], Value::Null);
        assert_eq!(last["posting"], Value::Null);
        assert_eq!(last["charges"], json!([]));
        assert_eq!(trace_of(&listed), "untraced");
    }

    #[test]
    fn the_sentence_names_bill_due_date_and_amount_only() {
        let owed = claim("R-2027-000042#1", "1234.5");
        assert_eq!(
            sentence(Some("R-2027-000042"), &owed),
            "Rechnung R-2027-000042, fällig am 01.02.2027: offen 1.234,50 €."
        );
        let credit = claim("R-2027-000042#2", "-53.5");
        assert_eq!(
            sentence(Some("R-2027-000042"), &credit),
            "Rechnung R-2027-000042: Guthaben 53,50 €."
        );
    }

    #[test]
    fn the_list_is_traced_only_when_every_claim_is() {
        let of = |states: &[&str]| {
            let claims: Vec<Value> = states.iter().map(|s| json!({ "trace": s })).collect();
            trace_of(&claims)
        };
        assert_eq!(of(&[]), "traced");
        assert_eq!(of(&["traced", "traced"]), "traced");
        assert_eq!(of(&["traced", "incomplete"]), "incomplete");
        assert_eq!(of(&["incomplete", "untraced"]), "untraced");
        assert_eq!(of(&["traced", "elsewhere"]), "elsewhere");
        assert_eq!(of(&["elsewhere", "incomplete"]), "incomplete");
    }
}
