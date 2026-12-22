//! Payment and delivery, kept by konto: the SEPA direct debit mandate and how bills reach
//! the holder.
//!
//! A mandate is issued with the text the debtor agreed to and a reference `{account}-{nn}`,
//! and later ended, never edited; a bill takes the one current at sealing. A customer's
//! change needs a sign-in within the last 15 minutes, so an unattended or stolen session
//! cannot point the debits at another account. Every change is logged.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use konto_bill::Buyer;
use konto_core::{AccountId, Refusal, RefusalKind, day, format_date_de};
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;

use crate::access::{name, stamp};
use crate::auth::{Caller, Settings};
use crate::conditional::{check, etag, tagged};
use crate::emit::{Fact, OPERATOR, to};
use crate::problem::Problem;
use crate::routes::{Body, Channel, postal};
use crate::state::AppState;
use crate::store::Mandate;
use konto_events::MandateState;
use konto_service::outbox::Outgoing;

/// How long after signing in a customer may change payment or delivery.
pub const STEP_UP_SECONDS: i64 = 15 * 60;

/// Changes the clerk sees.
const HISTORY: i64 = 50;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

/// The German credit industry's SEPA-Basislastschrift wording. The eight-week refund it
/// names is the payer's right [BGB § 675x Abs. 2, 4].
fn mandate_text(creditor: &str, creditor_id: &str, reference: &str) -> String {
    format!(
        "SEPA-Lastschriftmandat\n\
         Zahlungsempfänger: {creditor}, Gläubiger-Identifikationsnummer {creditor_id}\n\
         Mandatsreferenz: {reference}\n\n\
         Ich ermächtige {creditor}, Zahlungen von meinem Konto mittels Lastschrift einzuziehen. \
         Zugleich weise ich mein Kreditinstitut an, die von {creditor} auf mein Konto gezogenen \
         Lastschriften einzulösen.\n\n\
         Hinweis: Ich kann innerhalb von acht Wochen, beginnend mit dem Belastungsdatum, die \
         Erstattung des belasteten Betrages verlangen. Es gelten dabei die mit meinem \
         Kreditinstitut vereinbarten Bedingungen."
    )
}

/// The next mandate reference; `None` when the account id cannot be one (a SEPA mandate
/// reference has at most 35 characters of a restricted set).
fn reference(account: &AccountId, issued: i64) -> Option<String> {
    let reference = format!("{account}-{:02}", issued + 1);
    let allowed = |c: char| c.is_ascii_alphanumeric() || "+?/-:().,' ".contains(c);
    (reference.len() <= 35 && reference.chars().all(allowed)).then_some(reference)
}

/// `DE89370400440532013000` → `DE89 … 3000`.
pub(crate) fn masked(iban: &str) -> String {
    let tail = iban.get(iban.len().saturating_sub(4)..).unwrap_or_default();
    format!("{} … {tail}", iban.get(..4).unwrap_or_default())
}

/// A typed IBAN, normalised and checked as a SEPA IBAN.
pub(crate) fn iban(text: &str) -> Result<String, Problem> {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    match compact.parse::<sepa::Iban>() {
        Ok(iban) if iban.is_sepa() => Ok(iban.as_str().to_owned()),
        _ => Err(refused(
            RefusalKind::InvalidId,
            "Die IBAN ist keine gültige SEPA-IBAN; bitte Ziffern und Prüfziffer prüfen.",
        )),
    }
}

/// A plausible e-mail address, trimmed.
pub(crate) fn email(text: &str) -> Result<String, Refusal> {
    let text = text.trim();
    let plausible = text.len() <= 254
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && text.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.contains('@')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if plausible {
        Ok(text.to_owned())
    } else {
        Err(Refusal::new(
            RefusalKind::InvalidText,
            "Bitte eine gültige E-Mail-Adresse angeben.",
        ))
    }
}

/// A customer's change needs a recent sign-in.
pub(crate) fn recent(state: &AppState, caller: &Caller) -> Result<(), Problem> {
    match &caller.customer {
        Some(c) if state.now().unix_timestamp() - c.authenticated > STEP_UP_SECONDS => {
            Err(refused(
                RefusalKind::ReauthRequired,
                if c.method == "oidc" {
                    "Bitte bestätigen Sie die Änderung mit einer erneuten Anmeldung."
                } else {
                    "Bitte bestätigen Sie die Änderung erneut mit Ihrem Passkey."
                },
            ))
        }
        _ => Ok(()),
    }
}

async fn holder(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<(Buyer, Channel), Problem> {
    let (buyer, channel) = crate::holders::current(state, caller.creditor.as_str(), account)
        .await?
        .ok_or_else(|| {
            refused(
                RefusalKind::HolderMissing,
                format!("Für {account} ist kein Rechnungsempfänger hinterlegt."),
            )
        })?;
    Ok((
        serde_json::from_str(&buyer).map_err(|_| Problem::Internal)?,
        serde_json::from_str(&channel).map_err(|_| Problem::Internal)?,
    ))
}

/// The mandate a bank return ended, while no mandate replaced it: when, and why.
async fn ended(state: &AppState, creditor: &str, account: &AccountId) -> Result<Value, Problem> {
    let ended = state
        .store
        .ended_by_return(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    Ok(ended.map_or(Value::Null, |(reference, at, reason)| {
        let on = konto_core::local::german_date(at);
        let reason_de = konto_core::reason_label(&reason);
        let text = format!(
            "Ihr Lastschriftmandat endete am {}, weil Ihre Bank „{}“ meldete. Bis Sie ein neues Mandat erteilen, zahlen Sie per Überweisung.",
            format_date_de(on),
            konto_core::reason_de(&reason).unwrap_or(&reason_de),
        );
        json!({
            "mandate": reference,
            "on": day::format(on),
            "on_de": format_date_de(on),
            "reason": reason,
            "reason_de": reason_de,
            "text_de": text,
        })
    }))
}

/// The settings as the caller may see them.
pub(crate) async fn view(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
) -> Result<Value, Problem> {
    let creditor = caller.creditor.as_str();
    let (buyer, channel) = holder(state, caller, account).await?;
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?;
    let mandate = state
        .store
        .mandate(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let clerk = caller.customer.is_none();
    let payment = if let Some(m) = &mandate {
        json!({
            "method": "direct_debit",
            "mandate": m.reference,
            "iban": if clerk { m.iban.clone() } else { masked(&m.iban) },
            "account_holder": m.account_holder,
            "signed": m.signed,
            "signed_de": day::parse(&m.signed).map(format_date_de),
            "channel": m.channel,
        })
    } else {
        json!({ "method": "transfer", "ended": ended(state, creditor, account).await? })
    };
    let mut delivery = match channel {
        Channel::Email { consent } => json!({
            "channel": "email",
            "address": buyer.electronic_address,
            "consent": day::format(consent),
            "consent_de": format_date_de(consent),
        }),
        Channel::Post => json!({ "channel": "post", "address": postal(&buyer) }),
        Channel::Peppol => json!({ "channel": "peppol", "address": buyer.peppol_id }),
    };
    // A business in Germany receives an e-invoice: no post, and no consent to ask for.
    delivery["electronic_only"] = json!(buyer.business && buyer.address.country == "DE");
    let issued = state
        .store
        .mandates_issued(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let next = reference(account, issued);
    let text = match (&seller.creditor_id, &next) {
        (Some(id), Some(next)) => Some(mandate_text(&seller.name, id, next)),
        _ => None,
    };
    let payout = state
        .store
        .payout_account(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let mut out = json!({
        "account": account,
        "holder": buyer.name,
        "payment": payment,
        "payout_account": crate::payouts::view(payout.as_ref(), clerk),
        "delivery": delivery,
        "creditor": { "name": seller.name, "creditor_id": seller.creditor_id },
        "direct_debit_offered": text.is_some(),
        "next_mandate": next.filter(|_| text.is_some()),
        "mandate_text": text,
    });
    if clerk {
        let changes: Vec<Value> = state
            .store
            .changes(creditor, account.as_str(), HISTORY)
            .await
            .map_err(|e| db(&e))?
            .into_iter()
            .map(|c| {
                json!({
                    "at": stamp(c.at),
                    "actor": c.actor,
                    "kind": c.kind,
                    "body": serde_json::from_str::<Value>(&c.body).unwrap_or(Value::Null),
                })
            })
            .collect();
        out["changes"] = json!(changes);
    }
    Ok(out)
}

/// `GET /v1/accounts/{account}/settings`: payment and delivery.
pub(crate) async fn settings(
    State(state): State<AppState>,
    Settings(caller): Settings,
    Path(account): Path<AccountId>,
) -> Result<Response, Problem> {
    caller.manages(&state.policy, &account)?;
    Ok(tagged(view(&state, &caller, &account).await?))
}

/// Hold the tenant while a change of `account`'s settings runs, after checking that it names
/// the settings as they are now; one change cannot overwrite another unseen.
pub(crate) async fn unchanged(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    headers: &HeaderMap,
) -> Result<tokio::sync::OwnedMutexGuard<crate::state::Tenant>, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let guard = tenant.lock_owned().await;
    let current = etag(&view(state, caller, account).await?);
    check(headers, Some(&current))?;
    Ok(guard)
}

/// How the holder pays.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum PaymentChoice {
    /// By transfer: ends the current mandate.
    Transfer,
    /// By SEPA direct debit.
    DirectDebit {
        iban: String,
        account_holder: String,
        /// The customer agrees to the shown mandate text.
        #[serde(default)]
        agree: bool,
        /// A paper mandate's signing date; a clerk's only.
        #[serde(default, with = "konto_core::day_option")]
        signed: Option<Date>,
    },
}

/// `PUT /v1/accounts/{account}/payment`: grant a mandate, or switch to transfer.
pub(crate) async fn payment(
    State(state): State<AppState>,
    Settings(caller): Settings,
    Path(account): Path<AccountId>,
    headers: HeaderMap,
    Body(choice): Body<PaymentChoice>,
) -> Result<Response, Problem> {
    caller.manages(&state.policy, &account)?;
    recent(&state, &caller)?;
    let _unchanged = unchanged(&state, &caller, &account, &headers).await?;
    let creditor = caller.creditor.as_str();
    holder(&state, &caller, &account).await?;
    let now = state.now();
    let current = state
        .store
        .mandate(creditor, account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let at = (caller.actor.as_str(), now.unix_timestamp());
    match choice {
        PaymentChoice::Transfer => {
            if let Some(ended) = &current {
                state
                    .store
                    .replace_mandate(
                        creditor,
                        account.as_str(),
                        None,
                        at,
                        r#"{"method":"transfer"}"#,
                        &[changed(
                            &state,
                            (&caller, &account),
                            &ended.reference,
                            MandateState::Ended,
                        )?],
                    )
                    .await
                    .map_err(|e| db(&e))?;
            }
        }
        PaymentChoice::DirectDebit {
            iban: typed,
            account_holder,
            agree,
            signed,
        } => {
            let typed = Typed {
                iban: &typed,
                account_holder: &account_holder,
                agree,
                signed,
            };
            if let Some(mandate) =
                issue(&state, &caller, &account, current.as_ref(), &typed).await?
            {
                let change = json!({
                    "method": "direct_debit",
                    "mandate": mandate.reference,
                    "iban": mandate.iban,
                    "account_holder": mandate.account_holder,
                    "signed": mandate.signed,
                    "channel": mandate.channel,
                });
                let mut events = Vec::new();
                if let Some(ended) = &current {
                    events.push(changed(
                        &state,
                        (&caller, &account),
                        &ended.reference,
                        MandateState::Ended,
                    )?);
                }
                events.push(changed(
                    &state,
                    (&caller, &account),
                    &mandate.reference,
                    MandateState::Active,
                )?);
                state
                    .store
                    .replace_mandate(
                        creditor,
                        account.as_str(),
                        Some(&mandate),
                        at,
                        &change.to_string(),
                        &events,
                    )
                    .await
                    .map_err(|e| db(&e))?;
            }
        }
    }
    Ok(tagged(view(&state, &caller, &account).await?))
}

/// A mandate granted or ended, for the operator.
pub(crate) fn changed(
    state: &AppState,
    (caller, account): (&Caller, &AccountId),
    reference: &str,
    to_state: MandateState,
) -> Result<Outgoing, Problem> {
    Fact::by(caller, reference).own(
        state,
        &konto_events::mandate::Changed {
            creditor: caller.creditor.to_string(),
            account: account.to_string(),
            mandate: reference.to_owned(),
            state: to_state,
        },
        to(&[OPERATOR]),
    )
}

/// A direct debit as the caller entered it.
struct Typed<'a> {
    iban: &'a str,
    account_holder: &'a str,
    agree: bool,
    signed: Option<Date>,
}

/// The mandate to issue, checked; `None` when the current one already says the same.
async fn issue(
    state: &AppState,
    caller: &Caller,
    account: &AccountId,
    current: Option<&Mandate>,
    typed: &Typed<'_>,
) -> Result<Option<Mandate>, Problem> {
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?;
    let creditor_id = seller.creditor_id.as_ref().ok_or_else(|| {
        refused(
            RefusalKind::DirectDebitUnavailable,
            "Lastschrift ist hier nicht möglich; bitte per Überweisung zahlen.",
        )
    })?;
    let iban = iban(typed.iban)?;
    let account_holder = name(typed.account_holder)?;
    let customer = caller.customer.is_some();
    let today = state.now().date();
    let signed = match (customer, typed.signed) {
        (true, Some(_)) => {
            return Err(refused(
                RefusalKind::RoleForbidden,
                "Das Datum eines Papiermandats erfasst nur der Kundenservice.",
            ));
        }
        (true, None) if !typed.agree => {
            return Err(refused(
                RefusalKind::ConsentMissing,
                "Bitte dem SEPA-Lastschriftmandat zustimmen.",
            ));
        }
        (_, Some(d)) if d > today => {
            return Err(refused(
                RefusalKind::InvalidPeriod,
                "Ein Mandat kann nicht in der Zukunft unterschrieben sein.",
            ));
        }
        (_, Some(d)) => d,
        (_, None) => today,
    };
    if current.is_some_and(|m| m.iban == iban && m.account_holder == account_holder) {
        return Ok(None);
    }
    let issued = state
        .store
        .mandates_issued(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?;
    let reference = reference(account, issued).ok_or_else(|| {
        refused(
            RefusalKind::InvalidId,
            "Für dieses Vertragskonto kann keine Mandatsreferenz gebildet werden; bitte den Kundenservice kontaktieren.",
        )
    })?;
    Ok(Some(Mandate {
        text: mandate_text(&seller.name, creditor_id, &reference),
        reference,
        account: account.to_string(),
        iban,
        account_holder,
        signed: day::format(signed),
        channel: if customer { "online" } else { "paper" }.to_owned(),
        issued_by: caller.actor.clone(),
        issued: state.now().unix_timestamp(),
    }))
}

/// How the holder receives bills.
#[derive(Debug, Deserialize)]
#[serde(tag = "channel", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum DeliveryChoice {
    /// On paper.
    Post,
    /// By e-mail, with the holder's consent.
    Email {
        address: String,
        #[serde(default)]
        consent: bool,
    },
}

/// `PUT /v1/accounts/{account}/delivery`: bills by e-mail with consent
/// [UStG § 14 Abs. 1 Satz 5], or by post.
pub(crate) async fn delivery(
    State(state): State<AppState>,
    Settings(caller): Settings,
    Path(account): Path<AccountId>,
    headers: HeaderMap,
    Body(choice): Body<DeliveryChoice>,
) -> Result<Response, Problem> {
    caller.manages(&state.policy, &account)?;
    recent(&state, &caller)?;
    let _unchanged = unchanged(&state, &caller, &account, &headers).await?;
    let (mut buyer, _) = holder(&state, &caller, &account).await?;
    let now = state.now();
    // A business in Germany receives an e-invoice, never paper alone, and needs no consent to
    // it [UStG § 14 Abs. 2 Satz 2 Nr. 1, Abs. 1 Satz 5].
    let business = buyer.business && buyer.address.country == "DE";
    let channel = match choice {
        DeliveryChoice::Post if business => {
            return Err(refused(
                RefusalKind::EinvoiceRouteMissing,
                "Als Unternehmen erhalten Sie Rechnungen elektronisch: bitte eine E-Mail-Adresse angeben.",
            ));
        }
        DeliveryChoice::Post => Channel::Post,
        DeliveryChoice::Email { address, consent } => {
            if !consent && !business {
                return Err(refused(
                    RefusalKind::ConsentMissing,
                    "Bitte zustimmen, Rechnungen per E-Mail zu erhalten.",
                ));
            }
            buyer.electronic_address = Some(email(&address)?);
            buyer.validate()?;
            Channel::Email {
                consent: now.date(),
            }
        }
    };
    // The engine whose statement leads the account learns of the change, in its transaction.
    let reference = format!("{account}:delivery:{}", now.unix_timestamp());
    let mut events = Vec::new();
    if let Some((engine, stated)) = state
        .store
        .leading_statement(caller.creditor.as_str(), account.as_str())
        .await
        .map_err(|e| db(&e))?
    {
        let email = match channel {
            Channel::Email { .. } => buyer.electronic_address.as_deref(),
            _ => None,
        };
        let document = crate::profiles::holder::changed(&stated, email, now.date(), &reference)?;
        events.push(Fact::by(&caller, &reference).role(
            &state,
            &crate::profiles::holder::HOLDER_CHANGED,
            &document,
            (account.as_str(), Some(account.as_str())),
            vec![crate::emit::engine(&engine)],
        )?);
    }
    let body = serde_json::to_string(&buyer).map_err(|_| Problem::Internal)?;
    let channel = serde_json::to_string(&channel).map_err(|_| Problem::Internal)?;
    state
        .store
        .put_delivery(
            caller.creditor.as_str(),
            account.as_str(),
            (&body, &channel),
            (&caller.actor, now.unix_timestamp()),
            &events,
        )
        .await
        .map_err(|e| db(&e))?;
    Ok(tagged(view(&state, &caller, &account).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_sepa_and_ibans_masked() {
        let account = AccountId::new("VK-1000123").unwrap();
        assert_eq!(reference(&account, 0).as_deref(), Some("VK-1000123-01"));
        assert_eq!(reference(&AccountId::new("Konto_1").unwrap(), 0), None);
        assert_eq!(reference(&AccountId::new("A".repeat(33)).unwrap(), 0), None);
        assert_eq!(masked("DE89370400440532013000"), "DE89 … 3000");
        assert_eq!(
            iban("de89 3704 0044 0532 0130 00").ok().as_deref(),
            Some("DE89370400440532013000")
        );
        assert!(iban("DE89370400440532013001").is_err());
        assert!(email("erika@example.de").is_ok());
        for bad in [
            "erika",
            "erika@",
            "@example.de",
            "erika@example",
            "e rika@example.de",
            "a@b@c.de",
        ] {
            assert!(email(bad).is_err(), "{bad}");
        }
    }
}
