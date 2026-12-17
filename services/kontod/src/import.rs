//! Taking over another ledger: its accounts' open items and balances, and their mandates.
//!
//! An import is proven before anything is booked: each account's items add up to its
//! balance, the balances to the stated total, to the cent. A difference refuses the whole
//! import and names every account that differs. A proven import books each account's items
//! as opening entries against the opening balance account in one command, with the mandates
//! it brings; the same import again answers what it booked.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::State;
use konto_core::{AccountId, Canon, Refusal, RefusalKind, day, format_eur};
use konto_ledger::{MAX_IMPORT_ACCOUNTS, Opening, OpeningAccount, prove};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::Date;

use crate::auth::Ledger;
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::{AppState, Command};
use crate::store::{ImportRow, Mandate};

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn conflict(message: impl Into<String>, subject: &str) -> Problem {
    Problem::Refused(Refusal::new(RefusalKind::ImportConflict, message).about(subject))
}

/// A mandate the earlier system holds for an account.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportedMandate {
    reference: String,
    iban: String,
    account_holder: String,
    #[serde(with = "day")]
    signed: Date,
    /// Whether a debit was collected under it: then konto collects `RCUR` from the start.
    #[serde(default)]
    used: bool,
}

/// One account of an import.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportedAccount {
    account: AccountId,
    #[serde(with = "rust_decimal::serde::str")]
    balance: Decimal,
    items: Vec<Opening>,
    #[serde(default)]
    mandate: Option<ImportedMandate>,
}

impl ImportedAccount {
    fn opening(&self) -> OpeningAccount {
        OpeningAccount {
            account: self.account.clone(),
            balance: self.balance,
            items: self.items.clone(),
        }
    }
}

/// The body of `POST /v1/ledger/imports`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportBody {
    id: String,
    #[serde(with = "day")]
    on: Date,
    #[serde(with = "rust_decimal::serde::str")]
    total: Decimal,
    accounts: Vec<ImportedAccount>,
}

fn digest(body: &ImportBody) -> Result<String, Problem> {
    let mut c = Canon::new("konto/import/v1");
    c.text(&serde_json::to_string(body).map_err(|_| Problem::Internal)?);
    Ok(c.digest().to_string())
}

fn answer(row: &ImportRow, mandates: usize, replayed: bool) -> Value {
    let total: Decimal = row.total.parse().unwrap_or_default();
    json!({
        "import": row.id,
        "on": row.on_date,
        "accounts": row.accounts,
        "items": row.items,
        "total": row.total,
        "total_de": format_eur(total),
        "mandates": mandates,
        "replayed": replayed,
    })
}

/// The imported mandates as konto stores them, checked: a valid IBAN and name, and a
/// reference and account no mandate of konto holds yet.
async fn mandates(
    state: &AppState,
    creditor: &str,
    actor: &str,
    body: &ImportBody,
) -> Result<Vec<(Mandate, Option<String>)>, Problem> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for a in &body.accounts {
        let Some(m) = &a.mandate else { continue };
        let account = a.account.as_str();
        if m.reference.is_empty() || m.reference.len() > 35 || !seen.insert(m.reference.clone()) {
            return Err(Problem::Refused(
                Refusal::new(
                    RefusalKind::DuplicateId,
                    format!("Die Mandatsreferenz von {account} ist leer, zu lang oder doppelt."),
                )
                .about(account),
            ));
        }
        let store = &state.store;
        if store
            .mandate_account(creditor, &m.reference)
            .await
            .map_err(|e| db(&e))?
            .is_some()
            || store
                .mandate(creditor, account)
                .await
                .map_err(|e| db(&e))?
                .is_some()
        {
            return Err(conflict(
                format!("{account} hat in konto bereits ein Mandat."),
                account,
            ));
        }
        out.push((
            Mandate {
                reference: m.reference.clone(),
                account: account.to_owned(),
                iban: crate::settings::iban(&m.iban)?,
                account_holder: crate::access::name(&m.account_holder)?,
                signed: day::format(m.signed),
                channel: "import".into(),
                text: format!(
                    "Übernommen aus dem bisherigen System mit Übernahme {}.",
                    body.id
                ),
                issued_by: actor.to_owned(),
                issued: state.now().unix_timestamp(),
            },
            m.used.then(|| day::format(m.signed)),
        ));
    }
    Ok(out)
}

/// `POST /v1/ledger/imports`: prove and book another ledger's open items, balances and
/// mandates, all or none.
pub(crate) async fn import(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Body(body): Body<ImportBody>,
) -> Result<Json<Value>, Problem> {
    let creditor = caller.creditor.as_str();
    konto_core::ReviewId::new(body.id.clone())?;
    if body.accounts.len() > MAX_IMPORT_ACCOUNTS {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::TooLarge,
            format!("Eine Übernahme hat höchstens {MAX_IMPORT_ACCOUNTS} Konten."),
        )));
    }
    let digest = digest(&body)?;
    if let Some(stored) = state
        .store
        .import(creditor, &body.id)
        .await
        .map_err(|e| db(&e))?
    {
        return if stored.digest == digest {
            let brought = body.accounts.iter().filter(|a| a.mandate.is_some()).count();
            Ok(Json(answer(&stored, brought, true)))
        } else {
            Err(conflict(
                format!("Die Übernahme {} enthielt andere Daten.", body.id),
                &body.id,
            ))
        };
    }
    let opening: Vec<OpeningAccount> = body.accounts.iter().map(ImportedAccount::opening).collect();
    let proof = prove(&opening, body.total)?;
    let mandates = mandates(&state, creditor, &caller.actor, &body).await?;
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    let head = tenant.books.head();
    for account in &opening {
        if let Err(refusal) = tenant.books.open_account(&body.id, body.on, account) {
            if tenant.books.head() != head {
                state.rebuild(&caller.creditor, &mut tenant).await?;
            }
            return Err(refusal.into());
        }
    }
    let row = ImportRow {
        id: body.id.clone(),
        on_date: day::format(body.on),
        accounts: i64::try_from(proof.accounts).unwrap_or(i64::MAX),
        items: i64::try_from(proof.items).unwrap_or(i64::MAX),
        total: proof.total.to_string(),
        digest,
        imported_by: caller.actor.clone(),
    };
    let answered = answer(&row, mandates.len(), false);
    let command = Command::Import {
        id: body.id.clone(),
        on: body.on,
        accounts: opening,
    };
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &command,
            |w| w.import = Some((row, mandates)),
        )
        .await?;
    Ok(Json(answered))
}
