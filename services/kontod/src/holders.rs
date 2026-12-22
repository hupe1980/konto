//! Who an account's bills go to: stated by the contract engine that signed the customer, or
//! entered by a clerk.
//!
//! An engine's statements are kept, and the one due is in use. It becomes due on its day and
//! is put in use when the holder is next read, so a bill and the Desk never disagree. The
//! holder id stated first leads the account: another engine's copy cannot redirect its bills.

use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use konto_bill::Buyer;
use konto_core::{AccountId, Refusal, RefusalKind, day, format_date_de};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Caller, Ledger, Producer};
use crate::problem::Problem;
use crate::routes::{Agreement, Body, Channel, db};
use crate::state::AppState;
use crate::store::{Kept, StatementRow, Use};

/// The body of `PUT /v1/accounts/{account}/holder`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Holder {
    buyer: Buyer,
    /// A generator's agreement that the creditor self-bills its supply (Gutschrift).
    #[serde(default)]
    self_billing: Option<Agreement>,
}

/// The holder in use today and its delivery channel, both as JSON; a statement whose day has
/// come is put in use first.
pub(crate) async fn current(
    state: &AppState,
    creditor: &str,
    account: &AccountId,
) -> Result<Option<(String, String)>, Problem> {
    state
        .store
        .settle_holder(
            creditor,
            account.as_str(),
            (&day::format(state.today()), state.now().unix_timestamp()),
        )
        .await
        .map_err(|e| db(&e))?;
    state
        .store
        .holder(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))
}

/// `POST /v1/accounts/{account}/holder`: an engine's `account-holder@1` for its contracts.
pub(crate) async fn state_holder(
    State(state): State<AppState>,
    Producer(caller): Producer,
    Path(account): Path<AccountId>,
    Body(document): Body<Value>,
) -> Result<Response, Problem> {
    let Some(engine) = caller.engine.as_deref() else {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::RoleForbidden,
            format!(
                "Diese Angabe macht ein Vertragssystem; von Hand geht es mit PUT /v1/accounts/{account}/holder."
            ),
        )));
    };
    let stated = crate::profiles::holder::receive(&document, engine)?;
    let today = state.today();
    if stated.consented_on.is_some_and(|day| day > today) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::DocumentInvalid,
            "delivery.consented_on: Eine Zustimmung liegt nicht in der Zukunft.",
        )));
    }
    let channel = if stated.buyer.peppol_id.is_some() {
        Channel::Peppol
    } else if stated.buyer.electronic_address.is_some() {
        // Without the engine's day of consent, the day the document arrived is the one konto
        // can prove [UStG § 14 Abs. 1 Satz 5].
        Channel::Email {
            consent: stated.consented_on.unwrap_or(today),
        }
    } else {
        Channel::Post
    };
    let json = |v: Result<String, serde_json::Error>| v.map_err(|_| Problem::Internal);
    let row = StatementRow {
        engine: engine.to_owned(),
        reference: stated.reference.clone(),
        account: account.to_string(),
        holder: stated.holder.clone(),
        valid_from: day::format(stated.valid_from),
        digest: stated.digest,
        body: json(serde_json::to_string(&stated.buyer))?,
        delivery: json(serde_json::to_string(&channel))?,
        contracts: json(serde_json::to_string(&stated.contracts))?,
        document: document.to_string(),
    };
    let now = (day::format(today), state.now().unix_timestamp());
    let kept = state
        .store
        .keep_statement(caller.creditor.as_str(), &row, (&now.0, now.1))
        .await
        .map_err(|e| db(&e))?;
    let (means, replayed) = match kept {
        Kept::Stored { means, replayed } => (means, replayed),
        Kept::Changed => {
            return Err(Problem::Refused(
                Refusal::new(
                    RefusalKind::DuplicateId,
                    format!(
                        "Die Angabe {} ist bereits mit anderem Inhalt geliefert; eine neue Angabe hat eine neue Referenz.",
                        row.reference
                    ),
                )
                .about(row.reference),
            ));
        }
        Kept::Erased => {
            return Err(Problem::NotFound(format!(
                "Das Vertragskonto {account} ist gelöscht; ein Inhaber wird nicht mehr angenommen."
            )));
        }
    };
    let delivery = current(&state, caller.creditor.as_str(), &account)
        .await?
        .map(|(_, channel)| serde_json::from_str::<Value>(&channel))
        .transpose()
        .map_err(|_| Problem::Internal)?
        .map(|c| c["channel"].clone());
    Ok(crate::idempotency::marked(
        Json(json!({
                "account": account,
                "holder": row.holder,
                "use": match means {
                    Use::Now => "now",
                    Use::Later => "later",
                    Use::Outdated => "outdated",
                    Use::OtherHolder => "other_holder",
                },
                "valid_from": row.valid_from,
                "delivery": delivery,
        })),
        replayed,
    ))
}

/// `PUT /v1/accounts/{account}/holder`: who the account's bills are addressed to. The
/// delivery channel and its e-mail address stay (by post for a new holder) and change through
/// `…/delivery`; the mandate through `…/payment`. A sealed bill keeps its holder.
pub(crate) async fn put(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(account): Path<AccountId>,
    headers: axum::http::HeaderMap,
    Body(holder): Body<Holder>,
) -> Result<Response, Problem> {
    holder.buyer.validate()?;
    let tenant = state.tenant(&caller.creditor).await?;
    let _unchanged = tenant.lock().await;
    let before = view(&state, &caller, &account).await?;
    crate::conditional::check(
        &headers,
        before.as_ref().map(crate::conditional::etag).as_deref(),
    )?;
    let agreement = match &holder.self_billing {
        Some(a) => {
            // The payee IBAN joins at sealing; any placeholder lets the rest be checked now.
            a.clone().with_payee("-".into()).validate()?;
            Some(serde_json::to_string(a).map_err(|_| Problem::Internal)?)
        }
        None => None,
    };
    if holder.buyer.mandate.is_some() || holder.buyer.iban.is_some() {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            format!(
                "Das Lastschriftmandat wird mit PUT /v1/accounts/{account}/payment erteilt, nicht mit dem Rechnungsempfänger."
            ),
        )));
    }
    if holder.buyer.electronic_address.is_some() {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::InvalidText,
            format!(
                "Die E-Mail-Adresse für Rechnungen wird mit PUT /v1/accounts/{account}/delivery gewählt, nicht mit dem Rechnungsempfänger."
            ),
        )));
    }
    // The address bills are e-mailed to belongs to the delivery choice and stays with it.
    let mut buyer = holder.buyer;
    if let Some((stored, _)) = current(&state, caller.creditor.as_str(), &account).await? {
        let stored: Buyer = serde_json::from_str(&stored).map_err(|_| Problem::Internal)?;
        buyer.electronic_address = stored.electronic_address;
    }
    let body = serde_json::to_string(&buyer).map_err(|_| Problem::Internal)?;
    let at = state.now().unix_timestamp();
    state
        .store
        .put_holder(
            caller.creditor.as_str(),
            account.as_str(),
            (&body, agreement.as_deref()),
            (&caller.actor, at),
        )
        .await
        .map_err(|e| db(&e))?;
    let stored = view(&state, &caller, &account)
        .await?
        .ok_or(Problem::Internal)?;
    Ok(crate::conditional::tagged(stored))
}

/// The account's holder as stored, what an engine stated about it and the change ahead; `None`
/// before the first.
async fn view(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<Option<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    let Some((buyer, channel)) = current(state, creditor, account).await? else {
        return Ok(None);
    };
    let agreement = state
        .store
        .self_billing(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let (used, next) = state
        .store
        .stated(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let parse = |text: &str| serde_json::from_str::<Value>(text).map_err(|_| Problem::Internal);
    let from =
        |on: &str| json!({ "valid_from": on, "valid_from_de": day::parse(on).map(format_date_de) });
    let stated_by = used.map(|(holder, on)| {
        let mut said = from(&on);
        said["holder"] = json!(holder);
        said
    });
    let next = next
        .map(|(on, body)| {
            let mut ahead = from(&on);
            ahead["buyer"] = parse(&body)?;
            Ok::<_, Problem>(ahead)
        })
        .transpose()?;
    Ok(Some(json!({
        "account": account,
        "buyer": parse(&buyer)?,
        "self_billing": agreement.as_deref().map(parse).transpose()?,
        "delivery": parse(&channel)?["channel"],
        "stated_by": stated_by,
        "next": next,
    })))
}

/// `GET /v1/accounts/{account}/holder`: who the bills are addressed to, with its `ETag`.
pub(crate) async fn read(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(account): Path<AccountId>,
) -> Result<Response, Problem> {
    view(&state, &caller, &account)
        .await?
        .map(crate::conditional::tagged)
        .ok_or_else(|| Problem::NotFound(format!("Rechnungsempfänger von {account}")))
}
