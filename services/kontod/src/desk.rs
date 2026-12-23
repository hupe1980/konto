//! The clerk's Desk: find an account by what a customer says on the phone, and list what
//! waits for a person. Both read the caller's creditor only; the worklist is computed from
//! each source's own state on every read, so a settled item leaves it at once.

use axum::Json;
use axum::extract::{Query, State};
use konto_core::{
    AccountId, Refusal, RefusalKind, day, format_date_de, format_eur, format_eur_signed,
    local::german_date, reason_label,
};
use konto_ledger::Side;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::auth::{Caller, Desk};
use crate::problem::Problem;
use crate::routes::db;
use crate::state::AppState;

/// The most accounts one search answers.
const MAX_RESULTS: usize = 20;
/// The shortest and longest query, in characters.
const QUERY: std::ops::RangeInclusive<usize> = 2..=100;

/// `Müller`, `MUELLER` and `muller` alike: lower case, `ß` as `ss`, accents and umlaut dots
/// removed, and the umlaut spellings `ae`, `oe`, `ue` as their vowel. Both the stored key and
/// the query are folded, so the rule only has to be the same on both sides.
#[must_use]
pub fn fold(text: &str) -> String {
    let plain: String = text
        .to_lowercase()
        .replace('ß', "ss")
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .collect();
    plain
        .replace("ae", "a")
        .replace("oe", "o")
        .replace("ue", "u")
}

/// The search key of a holder: the folded name and account number.
#[must_use]
pub fn search_key(account: &str, body: &str) -> String {
    format!(
        "{} {}",
        fold(&name_of(body).unwrap_or_default()),
        fold(account)
    )
}

/// The holder's name in a stored holder body.
fn name_of(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body)
        .ok()?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

/// A `LIKE` pattern that matches `text` anywhere, its wildcards taken as text.
fn contains(text: &str) -> String {
    let mut pattern = String::from("%");
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('%');
    pattern
}

/// The query of `GET /v1/search`.
#[derive(Debug, Deserialize)]
pub(crate) struct Find {
    #[serde(default)]
    q: String,
}

/// `GET /v1/search?q=`: accounts by bill number or mandate reference (exact, case ignored),
/// then by holder name or account number (anywhere in it, case and diacritics ignored).
pub(crate) async fn search(
    State(state): State<AppState>,
    Desk(caller): Desk,
    Query(find): Query<Find>,
) -> Result<Json<Value>, Problem> {
    let q = find.q.trim();
    if !QUERY.contains(&q.chars().count()) {
        return Err(Problem::Refused(Refusal::new(
            RefusalKind::QueryTooShort,
            "Bitte mindestens 2 und höchstens 100 Zeichen eingeben.",
        )));
    }
    let creditor = caller.creditor.as_str();
    let store = &state.store;
    let mut found: Vec<(String, &str, Option<String>)> = Vec::new();
    for (account, matched) in store.account_named(creditor, q).await.map_err(|e| db(&e))? {
        if found.iter().all(|(a, ..)| *a != account) {
            found.push((account, matched, None));
        }
    }
    let folded = fold(q);
    if !folded.trim().is_empty() {
        let limit = i64::try_from(MAX_RESULTS + 1).unwrap_or(i64::MAX);
        for (account, body) in store
            .holders_like(creditor, &contains(&folded), limit)
            .await
            .map_err(|e| db(&e))?
        {
            if found.iter().any(|(a, ..)| *a == account) {
                continue;
            }
            let matched = if fold(&account).contains(&folded) {
                "account"
            } else {
                "name"
            };
            found.push((account, matched, Some(body)));
        }
    }
    let more = found.len() > MAX_RESULTS;
    found.truncate(MAX_RESULTS);
    let mut named = Vec::with_capacity(found.len());
    for (account, matched, body) in found {
        let body = match body {
            Some(body) => Some(body),
            None => store
                .holder_body(creditor, &account)
                .await
                .map_err(|e| db(&e))?,
        };
        named.push((account, matched, body.as_deref().and_then(name_of)));
    }
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let mut results = Vec::with_capacity(named.len());
    for (account, matched, name) in named {
        let id = AccountId::new(account.as_str())?;
        let closing = tenant.books.standing(&id)?.balance();
        let due = (closing > Decimal::ZERO)
            .then(|| {
                tenant.books.items(&id).map(|items| {
                    items
                        .into_iter()
                        .filter(|i| i.side == Side::Debit && i.open > Decimal::ZERO)
                        .map(|i| i.due)
                        .min()
                })
            })
            .transpose()?
            .flatten();
        results.push(json!({
            "account": account,
            "name": name,
            "matched": matched,
            "open": closing.to_string(),
            "open_de": open_de(closing),
            "due": due.map(day::format),
            "due_de": due.map(format_date_de),
        }));
    }
    Ok(Json(json!({ "results": results, "more": more })))
}

pub(crate) fn open_de(closing: Decimal) -> String {
    match closing.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Greater => format!("offen {}", format_eur(closing)),
        std::cmp::Ordering::Less => format!("Guthaben {}", format_eur(-closing)),
        std::cmp::Ordering::Equal => "ausgeglichen".to_owned(),
    }
}

/// One thing that waits for a person.
fn item(kind: &str, id: &str, account: Option<&str>, since: Date, sentence: &str) -> Value {
    json!({
        "kind": kind,
        "id": id,
        "account": account,
        "since": day::format(since),
        "since_de": format_date_de(since),
        "sentence": sentence,
    })
}

/// Who an actor is, as a colleague reads it: a person's name, or a token's actor as
/// „Anna (Schnittstelle)“ for `clerk:anna`.
pub(crate) async fn who(state: &AppState, actor: &str) -> Result<String, Problem> {
    if let Some(person) = actor.strip_prefix("person:") {
        return Ok(state
            .store
            .person(person)
            .await
            .map_err(|e| db(&e))?
            .unwrap_or_else(|| actor.to_owned()));
    }
    Ok(token_actor(actor))
}

fn token_actor(actor: &str) -> String {
    let name = actor.split_once(':').map_or(actor, |(_, n)| n);
    let mut chars = name.chars();
    chars.next().map_or_else(
        || actor.to_owned(),
        |first| format!("{}{} (Schnittstelle)", first.to_uppercase(), chars.as_str()),
    )
}

/// `GET /v1/worklist`: returned debits still open, bank lines no rule placed, payout accounts
/// waiting for a second person, and bills that could not be delivered; in that order, the
/// oldest first within each.
pub(crate) async fn worklist(
    State(state): State<AppState>,
    Desk(caller): Desk,
) -> Result<Json<Value>, Problem> {
    let mut items = returns(&state, &caller).await?;
    items.extend(bank_lines(&state, &caller).await?);
    items.extend(payout_accounts(&state, &caller).await?);
    items.extend(deliveries(&state, &caller).await?);
    items.extend(transmissions(&state, &caller).await?);
    // How long each has waited, by the business clock.
    let today = state.today();
    for entry in &mut items {
        let since = entry["since"]
            .as_str()
            .and_then(day::parse)
            .unwrap_or(today);
        entry["days"] = json!((today - since).whole_days().max(0));
    }
    Ok(Json(json!({ "items": items })))
}

/// Returned debits whose items are still open.
async fn returns(state: &AppState, caller: &Caller) -> Result<Vec<Value>, Problem> {
    let mut items = Vec::new();
    let returned = state
        .store
        .returned_debits(caller.creditor.as_str())
        .await
        .map_err(|e| db(&e))?;
    let mut still_open = Vec::new();
    {
        let tenant = state.tenant(&caller.creditor).await?;
        let tenant = tenant.lock().await;
        for (id, account, amount, on, reason, _) in returned {
            let open: Decimal = tenant
                .books
                .items(&AccountId::new(account.as_str())?)?
                .iter()
                .filter(|i| i.returned.as_ref().is_some_and(|r| r.debit == id))
                .map(|i| i.open)
                .sum();
            if open > Decimal::ZERO {
                still_open.push((id, account, amount, on, reason, open));
            }
        }
    }
    for (id, account, amount, on, reason, open) in still_open {
        let on = day::parse(&on).unwrap_or_else(|| state.today());
        let amount: Decimal = amount.parse().unwrap_or_default();
        let mut entry = item(
            "return",
            &id,
            Some(&account),
            on,
            &format!(
                "Die Lastschrift über {} kam am {} zurück: {}. Noch offen: {}.",
                format_eur(amount),
                format_date_de(on),
                reason
                    .as_deref()
                    .map_or_else(|| "ohne Grund".to_owned(), reason_label),
                format_eur(open),
            ),
        );
        entry["amount"] = json!(open.to_string());
        entry["action"] = json!("settle");
        items.push(entry);
    }
    Ok(items)
}

/// Bank lines no rule placed.
async fn bank_lines(state: &AppState, caller: &Caller) -> Result<Vec<Value>, Problem> {
    let mut items = Vec::new();
    let mut lines = state
        .store
        .bank_lines(caller.creditor.as_str(), Some("open"), 1000)
        .await
        .map_err(|e| db(&e))?;
    lines.sort_by(|a, b| a.booked.cmp(&b.booked).then_with(|| a.id.cmp(&b.id)));
    for line in lines {
        let booked = day::parse(&line.booked).unwrap_or_else(|| state.today());
        let amount: Decimal = line.amount.parse().unwrap_or_default();
        let from = line.name.as_deref().unwrap_or("unbekannt");
        let text = line
            .remittance
            .as_deref()
            .map_or_else(String::new, |r| format!(", „{r}“"));
        // A rejection from a status report moves no money; its note says what is unclear.
        let sentence = match &line.note {
            Some(note) if amount.is_zero() => note.clone(),
            _ => format!(
                "{} {} am {} von {from}{text}: keine Regel hat ihn zugeordnet.",
                if amount < Decimal::ZERO {
                    "Ausgang"
                } else {
                    "Eingang"
                },
                format_eur_signed(amount),
                format_date_de(booked),
            ),
        };
        let mut entry = item(
            "bank_line",
            &line.id,
            line.account.as_deref(),
            booked,
            &sentence,
        );
        // Money in goes to an account; money out may take back a payment it matches.
        if amount > Decimal::ZERO {
            entry["action"] = json!("assign_or_dismiss");
        } else {
            let returns: Vec<Value> = crate::returns::candidates(state, caller, &line, true)
                .await?
                .into_iter()
                .map(|(id, paid)| {
                    json!({
                        "payment": id,
                        "account": paid.account,
                        "date_de": format_date_de(paid.date),
                    })
                })
                .collect();
            entry["action"] = json!(if returns.is_empty() {
                "dismiss"
            } else {
                "return_or_dismiss"
            });
            if !returns.is_empty() {
                entry["returns"] = json!(returns);
            }
        }
        if !amount.is_zero() {
            entry["amount"] = json!(line.amount);
        }
        // What the payer wrote, so the search for the account starts from it.
        entry["name"] = json!(line.name);
        entry["remittance"] = json!(line.remittance);
        items.push(entry);
    }
    Ok(items)
}

/// Payout accounts waiting for a second person.
async fn payout_accounts(state: &AppState, caller: &Caller) -> Result<Vec<Value>, Problem> {
    let mut items = Vec::new();
    for (account, seq, name, entered_by, entered) in state
        .store
        .unverified_payout_accounts(caller.creditor.as_str())
        .await
        .map_err(|e| db(&e))?
    {
        let on = german_date(entered);
        let own = entered_by == caller.actor;
        let mut entry = item(
            "payout_account",
            &account,
            Some(&account),
            on,
            &format!(
                "Auszahlungskonto für {name}, am {} von {} erfasst: {}.",
                format_date_de(on),
                who(state, &entered_by).await?,
                if own {
                    "eine Kollegin oder ein Kollege prüft es"
                } else {
                    "bitte mit dem Nachweis abgleichen und freigeben"
                },
            ),
        );
        entry["revision"] = json!(seq);
        entry["action"] = json!(if own { "wait" } else { "verify" });
        items.push(entry);
    }
    Ok(items)
}

/// Bills that could not be delivered.
async fn deliveries(state: &AppState, caller: &Caller) -> Result<Vec<Value>, Problem> {
    let mut items = Vec::new();
    for (number, account, reason, updated) in state
        .store
        .failed_deliveries(caller.creditor.as_str())
        .await
        .map_err(|e| db(&e))?
    {
        let on = german_date(updated);
        let mut entry = item(
            "delivery",
            &number,
            Some(&account),
            on,
            &format!(
                "Rechnung {number} wurde am {} nicht zugestellt{}.",
                format_date_de(on),
                reason.map_or_else(String::new, |r| format!(": {r}")),
            ),
        );
        entry["action"] = json!("requeue");
        items.push(entry);
    }
    Ok(items)
}

/// Runs whose way to the bank needs a person: uncertain, refused, or stuck in sending.
async fn transmissions(state: &AppState, caller: &Caller) -> Result<Vec<Value>, Problem> {
    let mut items = Vec::new();
    for t in crate::transmissions::worklist(state, caller).await? {
        let what = if t.kind == "pain.008" {
            "Lastschriftlauf"
        } else {
            "Auszahlungslauf"
        };
        let mut entry = item(
            "transmission",
            &t.run,
            None,
            german_date(t.updated),
            &format!("{what} {}: {}.", t.run, crate::transmissions::sentence(&t)),
        );
        entry["amount"] = json!(t.total);
        entry["order_id"] = json!(t.order_id);
        entry["action"] = json!(if t.state == "refused" {
            "resend"
        } else {
            "resolve"
        });
        items.push(entry);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::{contains, fold};

    #[test]
    fn names_fold_alike() {
        for spelling in ["Müller", "MUELLER", "muller", "Mu\u{308}ller"] {
            assert_eq!(fold(spelling), "muller", "{spelling}");
        }
        assert_eq!(fold("Straße"), fold("STRASSE"));
        assert_eq!(fold("Renée Ångström"), "renee angstrom");
    }

    #[test]
    fn a_token_reads_as_its_name() {
        assert_eq!(super::token_actor("clerk:anna"), "Anna (Schnittstelle)");
        assert_eq!(super::token_actor("portal"), "Portal (Schnittstelle)");
    }

    #[test]
    fn wildcards_are_text() {
        assert_eq!(contains("50%_a\\"), "%50\\%\\_a\\\\%");
    }
}
