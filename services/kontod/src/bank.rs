//! The bank's files: statements (camt.053), notifications (camt.054) and payment status
//! reports (pain.002).
//!
//! Each line is matched by the first rule that names a candidate: konto's own end-to-end id
//! (a debit or a payout), a run's message id, a payment reference registered for a contract,
//! the mandate reference, a bill number or account in the Verwendungszweck, then the
//! counterparty's IBAN. One candidate books, any other outcome leaves the line open for a
//! clerk, who assigns or dismisses it. A line is known by the bank's reference, so a
//! notification and the statement that repeats it book once, and the same file again books
//! nothing.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use konto_bill::PaymentReceived;
use konto_core::{
    AccountId, Canon, ContractRef, Digest, PaymentId, Refusal, RefusalKind, day, format_date_de,
    format_eur, format_eur_signed, reason_label,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use time::Date;

use crate::auth::{Banker, Caller, Ledger};
use crate::debits::{Outcome, block_id, book_return, reason_code};
use crate::emit::Fact;
use crate::problem::Problem;
use crate::routes::Body;
use crate::state::{AppState, Command};
use crate::store::{BankFile, DebitRow, LineRow, PayoutRow};

/// The most lines one file may hold.
pub const MAX_LINES: usize = 10_000;

/// How many lines `GET /v1/bank/lines` answers at most.
const MAX_LISTED: i64 = 500;

/// The shortest and the longest RF reference (ISO 11649).
const RF_LENGTH: (usize, usize) = (5, 25);

/// The most words of a Verwendungszweck looked up as a bill or account.
const MAX_WORDS: usize = 30;

fn db(error: &sqlx::Error) -> Problem {
    tracing::error!("{error}");
    Problem::Internal
}

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

fn unreadable(why: impl std::fmt::Display) -> Problem {
    refused(
        RefusalKind::StatementUnbalanced,
        format!("Die Bankdatei ist nicht lesbar: {why}."),
    )
}

fn cents(ct: i64) -> Decimal {
    Decimal::new(ct, 2)
}

fn iban_text(iban: &str) -> String {
    iban.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase()
}

/// One line as read, before it is matched.
struct Read {
    line: LineRow,
    /// The message id of the batch it was booked in.
    batch: Option<String>,
    /// The bank's charges on it.
    charges: Option<Decimal>,
}

fn line_id(parts: &[&str]) -> String {
    let mut c = Canon::new("konto/bank-line/v1");
    c.len(parts.len());
    for p in parts {
        c.text(p);
    }
    c.digest().to_string()[..24].to_owned()
}

fn date(raw: Option<sepa::IsoDate>) -> Result<String, Problem> {
    let d = raw.ok_or_else(|| unreadable("eine Buchung ohne Buchungstag"))?;
    day::parse(&d.to_string())
        .map(day::format)
        .ok_or_else(|| unreadable("ein ungültiger Buchungstag"))
}

/// The booked lines of camt entries: one per transaction detail, or the entry itself when
/// it has none. Pending and informational entries are not lines yet.
fn camt_lines(
    file: &str,
    entries: &[sepa::CashEntry],
    out: &mut Vec<Read>,
) -> Result<usize, Problem> {
    let mut pending = 0;
    for entry in entries {
        if entry.status != sepa::EntryStatus::Booked {
            pending += 1;
            continue;
        }
        if !entry.details_reconcile() {
            return Err(unreadable(
                "die Einzelumsätze einer Buchung ergeben nicht ihren Betrag",
            ));
        }
        let booked = date(entry.booking_date().or(entry.value_date()))?;
        let reference = entry.account_servicer_ref.clone().unwrap_or_default();
        let batch = entry.batch.as_ref().and_then(|b| b.message_id.clone());
        let entry_amount = entry
            .signed_ct()
            .ok_or_else(|| unreadable("ein Betrag ohne Richtung"))?;
        let single = entry.details.len() <= 1;
        let entry_charges = entry
            .charges
            .as_ref()
            .and_then(sepa::Charges::total_signed_ct)
            .map(|ct| cents(ct.abs()));
        if entry.details.is_empty() {
            let id = line_id(&[&reference, &booked, &entry_amount.to_string(), "0"]);
            out.push(Read {
                line: line(file, id, &booked, entry_amount, None),
                batch,
                charges: entry_charges,
            });
            continue;
        }
        for (n, detail) in entry.details.iter().enumerate() {
            let amount = detail
                .signed_ct()
                .ok_or_else(|| unreadable("ein Einzelumsatz ohne Betrag"))?;
            let e2e = detail
                .refs
                .end_to_end_id
                .clone()
                .filter(|e| e != "NOTPROVIDED");
            let id = if reference.is_empty() {
                line_id(&[
                    &booked,
                    &amount.to_string(),
                    e2e.as_deref().unwrap_or_default(),
                    remittance(detail).as_deref().unwrap_or_default(),
                    &n.to_string(),
                ])
            } else {
                line_id(&[&reference, &n.to_string()])
            };
            let mut row = line(file, id, &booked, amount, Some(detail));
            row.end_to_end = e2e;
            let charges = detail
                .charges
                .as_ref()
                .and_then(sepa::Charges::total_signed_ct)
                .map(|ct| cents(ct.abs()))
                .or(if single { entry_charges } else { None });
            out.push(Read {
                line: row,
                batch: batch.clone(),
                charges,
            });
        }
    }
    Ok(pending)
}

/// What the payer wrote: the structured references, which a bank keeps apart, then the text.
fn remittance(detail: &sepa::EntryDetail) -> Option<String> {
    let text = detail.remittance.text();
    let parts: Vec<&str> = detail
        .remittance
        .structured
        .iter()
        .map(|r| r.reference.trim())
        .filter(|r| !r.is_empty() && !text.as_deref().is_some_and(|t| t.contains(r)))
        .chain(text.as_deref())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn line(
    file: &str,
    id: String,
    booked: &str,
    amount: i64,
    detail: Option<&sepa::EntryDetail>,
) -> LineRow {
    let text = |t: &str| t.chars().take(140).collect::<String>();
    LineRow {
        id,
        file: file.to_owned(),
        booked: booked.to_owned(),
        amount: cents(amount).to_string(),
        iban: detail.and_then(|d| d.counterparty_iban.as_ref().map(|i| iban_text(i.as_str()))),
        name: detail.and_then(|d| d.counterparty_name.as_deref().map(text)),
        remittance: detail.and_then(remittance).map(|t| text(&t)),
        end_to_end: None,
        mandate: detail.and_then(|d| d.refs.mandate_id.clone()),
        reason: detail.and_then(|d| d.return_reason.as_ref().map(|r| r.as_code().to_owned())),
        fee: None,
        state: "open".into(),
        target: None,
        account: None,
        rule: None,
        note: None,
        decided_by: None,
    }
}

/// A statement or notification belongs to the creditor's own account.
fn own(seller: &konto_bill::Seller, account: &sepa::camt::AccountRef) -> Result<(), Problem> {
    let theirs = account.iban.as_ref().map(|i| iban_text(i.as_str()));
    if theirs.as_deref() == Some(iban_text(&seller.iban).as_str()) {
        Ok(())
    } else {
        Err(refused(
            RefusalKind::StatementForeign,
            format!(
                "Die Datei gehört zu einem anderen Konto ({}).",
                theirs.unwrap_or_else(|| "ohne IBAN".into())
            ),
        ))
    }
}

fn diagnostics(found: &[sepa::camt::FinancialDiagnostic]) -> Result<(), Problem> {
    found.first().map_or(Ok(()), |d| {
        Err(unreadable(format!("{:?} bei {}", d.issue, d.path)))
    })
}

/// A file as read: its kind, message id and lines.
struct Parsed {
    kind: &'static str,
    message: String,
    lines: Vec<Read>,
    pending: usize,
    /// For a status report: the run it reports on and its rejections.
    status: Option<Status>,
}

struct Status {
    run: String,
    /// The most specific first, so a transaction's own reason wins over its block's.
    rejected: Vec<Rejection>,
}

/// What the bank rejected, and why.
#[derive(Debug, PartialEq, Eq)]
struct Rejection {
    scope: Scope,
    code: String,
}

#[derive(Debug, PartialEq, Eq)]
enum Scope {
    /// One transaction, by its end-to-end id.
    Transaction(String),
    /// A payment information block, by its id.
    Block(String),
    /// The whole file.
    File,
    /// Something the report does not name: never widened to its block or file.
    Unnamed,
}

fn kind(xml: &str) -> Option<&'static str> {
    let head = xml.get(..xml.len().min(4096)).unwrap_or(xml);
    ["camt.053", "camt.054", "pain.002"]
        .into_iter()
        .find(|k| head.contains(&format!("xsd:{k}")))
}

/// The rejections of a status report, at whichever level the bank explains them. A
/// transaction without a status of its own has its block's, else the file's.
fn rejections(doc: &sepa::Pain002Document) -> Vec<Rejection> {
    let rejected =
        |s: &Option<sepa::PaymentStatus>| s.as_ref().is_some_and(sepa::PaymentStatus::is_rejected);
    let code = |levels: &[&[sepa::ReasonCode]]| {
        levels
            .iter()
            .find_map(|codes| codes.first())
            .map_or_else(|| "NARR".to_owned(), |c| c.as_code().to_owned())
    };
    let file = rejected(&doc.group_status);
    let (mut transactions, mut blocks) = (Vec::new(), Vec::new());
    for block in &doc.payment_info_statuses {
        let whole = rejected(&block.status);
        let above = whole || (block.status.is_none() && file);
        for tx in &block.transactions {
            if !(tx.is_rejected() || (tx.status.is_none() && above)) {
                continue;
            }
            let scope = match &tx.refs.end_to_end_id {
                Some(id) => Scope::Transaction(id.clone()),
                // Its block or the file is rejected as a whole and covers it.
                None if whole || file => continue,
                None => Scope::Unnamed,
            };
            transactions.push(Rejection {
                scope,
                code: code(&[
                    &tx.reason_codes,
                    &block.reason_codes,
                    &doc.group_reason_codes,
                ]),
            });
        }
        if whole {
            let scope = match &block.original_payment_info_id {
                Some(id) => Scope::Block(id.clone()),
                None if file => continue,
                None => Scope::Unnamed,
            };
            blocks.push(Rejection {
                scope,
                code: code(&[&block.reason_codes, &doc.group_reason_codes]),
            });
        }
    }
    transactions.append(&mut blocks);
    if file {
        transactions.push(Rejection {
            scope: Scope::File,
            code: code(&[&doc.group_reason_codes]),
        });
    }
    transactions
}

fn parse(seller: &konto_bill::Seller, xml: &str) -> Result<Parsed, Problem> {
    let limits = sepa::ParseLimits::default();
    let mut lines = Vec::new();
    match kind(xml) {
        Some("camt.053") => {
            let doc = sepa::parse_camt053_with_limits(xml, limits).map_err(unreadable)?;
            diagnostics(&doc.financial_diagnostics())?;
            let mut pending = 0;
            for s in &doc.statements {
                own(seller, &s.account)?;
                if let (Some(open), Some(close), Some(net)) = (
                    s.opening_balance()
                        .and_then(sepa::camt::StatementBalance::signed_ct),
                    s.closing_balance()
                        .and_then(sepa::camt::StatementBalance::signed_ct),
                    s.net_movement_ct(),
                ) && open + net != close
                {
                    return Err(refused(
                        RefusalKind::StatementUnbalanced,
                        format!(
                            "Der Auszug {} geht nicht auf: Anfangssaldo {} und Umsätze {} ergeben nicht den Endsaldo {}.",
                            s.stmt_id,
                            format_eur_signed(cents(open)),
                            format_eur_signed(cents(net)),
                            format_eur_signed(cents(close))
                        ),
                    ));
                }
                pending += camt_lines(&doc.msg_id, &s.entries, &mut lines)?;
            }
            Ok(Parsed {
                kind: "camt.053",
                message: doc.msg_id,
                lines,
                pending,
                status: None,
            })
        }
        Some("camt.054") => {
            let doc = sepa::parse_camt054_with_limits(xml, limits).map_err(unreadable)?;
            diagnostics(&doc.financial_diagnostics())?;
            let mut pending = 0;
            for n in &doc.notifications {
                own(seller, &n.account)?;
                pending += camt_lines(&doc.msg_id, &n.entries, &mut lines)?;
            }
            Ok(Parsed {
                kind: "camt.054",
                message: doc.msg_id,
                lines,
                pending,
                status: None,
            })
        }
        Some("pain.002") => {
            let doc = sepa::parse_pain002_with_limits(xml, limits).map_err(unreadable)?;
            diagnostics(&doc.financial_diagnostics())?;
            let rejected = rejections(&doc);
            Ok(Parsed {
                kind: "pain.002",
                message: doc.msg_id,
                lines,
                pending: 0,
                status: Some(Status {
                    rejected,
                    run: doc.original_msg_id,
                }),
            })
        }
        _ => Err(unreadable(
            "erwartet wird camt.053, camt.054 oder pain.002 im ISO-20022-Format",
        )),
    }
}

/// What a line becomes.
enum Decision {
    /// Already booked by konto: a collected debit, an executed run, a known return.
    Known { target: String, rule: &'static str },
    /// A payment received for an account.
    Payment {
        account: AccountId,
        contract: Option<ContractRef>,
        rule: &'static str,
    },
    /// A transfer booked as a payment that the bank returned, with its reason code.
    PaymentReturn { payment: PaymentId, code: String },
    /// A debit the bank rejected or returned.
    DebitReturn {
        debit: DebitRow,
        fee: Decimal,
        code: String,
    },
    /// A transfer the bank executed.
    PayoutExecuted(PayoutRow),
    /// A transfer the bank returned.
    PayoutReturn(PayoutRow),
    /// For a clerk.
    Open(String),
}

/// The words of a Verwendungszweck that may be a bill number or an account.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || ",;:/()+".contains(c))
        .map(|w| w.trim_matches(|c: char| ".'\"".contains(c)))
        .filter(|w| (3..=64).contains(&w.len()))
        .take(MAX_WORDS)
}

/// Every RF reference `text` may hold, whatever a payer or bank put between its digits: the
/// check digits decide where one ends.
fn rf_references(text: &str) -> BTreeSet<String> {
    let compact: Vec<char> = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (0..compact.len())
        .filter(|at| compact[*at..].starts_with(&['R', 'F']))
        .flat_map(|at| {
            let rest = &compact[at..];
            (RF_LENGTH.0..=RF_LENGTH.1.min(rest.len()))
                .map(|n| rest[..n].iter().collect::<String>())
        })
        .filter_map(|r| r.parse::<sepa::RfReference>().ok())
        .map(|r| r.as_str().to_owned())
        .collect()
}

/// The registered reference the line carries for `contract`.
async fn rf_of(
    state: &AppState,
    caller: &Caller,
    line: &LineRow,
    contract: &ContractRef,
) -> Result<Option<String>, Problem> {
    for reference in rf_references(line.remittance.as_deref().unwrap_or_default()) {
        if state
            .store
            .payment_reference(caller.creditor.as_str(), &reference)
            .await
            .map_err(|e| db(&e))?
            .is_some_and(|row| row.contract == contract.as_str())
        {
            return Ok(Some(reference));
        }
    }
    Ok(None)
}

/// The contracts whose registered reference the line carries.
async fn referenced(
    state: &AppState,
    caller: &Caller,
    line: &LineRow,
) -> Result<BTreeSet<(String, String)>, Problem> {
    let mut found = BTreeSet::new();
    for reference in rf_references(line.remittance.as_deref().unwrap_or_default()) {
        if let Some(row) = state
            .store
            .payment_reference(caller.creditor.as_str(), &reference)
            .await
            .map_err(|e| db(&e))?
        {
            found.insert((row.account, row.contract));
        }
    }
    Ok(found)
}

/// Whether `account` is known: it has a holder, a bill or bookings.
pub(crate) async fn known(
    state: &AppState,
    caller: &Caller,
    account: &str,
) -> Result<bool, Problem> {
    if state
        .store
        .account_known(caller.creditor.as_str(), account)
        .await
        .map_err(|e| db(&e))?
    {
        return Ok(true);
    }
    let Ok(id) = AccountId::new(account) else {
        return Ok(false);
    };
    let tenant = state.tenant(&caller.creditor).await?;
    let known = tenant.lock().await.books.knows(&id);
    Ok(known)
}

async fn candidates(
    state: &AppState,
    caller: &Caller,
    line: &LineRow,
) -> Result<Option<(&'static str, BTreeSet<String>)>, Problem> {
    let creditor = caller.creditor.as_str();
    let store = &state.store;
    if let Some(mandate) = &line.mandate
        && let Some(account) = store
            .mandate_account(creditor, mandate)
            .await
            .map_err(|e| db(&e))?
    {
        return Ok(Some(("mandate", BTreeSet::from([account]))));
    }
    let mut named = BTreeSet::new();
    for word in line.remittance.as_deref().map(words).into_iter().flatten() {
        if let Some(account) = store
            .bill_account(creditor, word)
            .await
            .map_err(|e| db(&e))?
        {
            named.insert(account);
        } else if known(state, caller, word).await? {
            named.insert(word.to_owned());
        }
    }
    if !named.is_empty() {
        return Ok(Some(("remittance", named)));
    }
    if let Some(iban) = &line.iban {
        let found: BTreeSet<String> = store
            .accounts_of_iban(creditor, iban)
            .await
            .map_err(|e| db(&e))?
            .into_iter()
            .collect();
        if !found.is_empty() {
            return Ok(Some(("iban", found)));
        }
    }
    Ok(None)
}

async fn decide(state: &AppState, caller: &Caller, read: &Read) -> Result<Decision, Problem> {
    let creditor = caller.creditor.as_str();
    let line = &read.line;
    let amount: Decimal = line.amount.parse().map_err(|_| Problem::Internal)?;
    let store = &state.store;
    if let Some(e2e) = &line.end_to_end {
        if let Some(debit) = store.debit(creditor, e2e).await.map_err(|e| db(&e))? {
            let collected: Decimal = debit.amount.parse().map_err(|_| Problem::Internal)?;
            if amount > Decimal::ZERO && line.reason.is_none() {
                return Ok(Decision::Known {
                    target: format!("debit:{}", debit.id),
                    rule: "end_to_end",
                });
            }
            if debit.state != "booked" {
                return Ok(Decision::Known {
                    target: format!("debit-return:{}", debit.id),
                    rule: "end_to_end",
                });
            }
            // The bank debits the collection and its charges; what exceeds the collection
            // is the fee, else the charges it reports.
            let over = -amount - collected;
            let fee = if over > Decimal::ZERO {
                over
            } else {
                read.charges.unwrap_or_default()
            };
            let code = line.reason.clone().unwrap_or_else(|| "NARR".into());
            return Ok(Decision::DebitReturn { debit, fee, code });
        }
        if let Some(payout) = store.payout(creditor, e2e).await.map_err(|e| db(&e))? {
            return Ok(match (amount < Decimal::ZERO, payout.state.as_str()) {
                (true, "booked") => Decision::PayoutExecuted(payout),
                (true, _) => Decision::Known {
                    target: format!("payout:{}", payout.id),
                    rule: "end_to_end",
                },
                (false, "returned") => Decision::Known {
                    target: format!("payout-return:{}", payout.id),
                    rule: "end_to_end",
                },
                (false, _) => Decision::PayoutReturn(payout),
            });
        }
    }
    if line.end_to_end.is_none()
        && let Some(batch) = &read.batch
        && (store
            .debit_run(creditor, batch)
            .await
            .map_err(|e| db(&e))?
            .is_some()
            || store
                .is_payout_run(creditor, batch)
                .await
                .map_err(|e| db(&e))?)
    {
        return Ok(Decision::Known {
            target: format!("run:{batch}"),
            rule: "batch",
        });
    }
    if amount <= Decimal::ZERO {
        return outgoing(state, caller, line).await;
    }
    let referenced = referenced(state, caller, line).await?;
    match referenced.len() {
        0 => {}
        1 => {
            let (account, contract) = referenced.into_iter().next().unwrap_or_default();
            return Ok(Decision::Payment {
                account: AccountId::new(account)?,
                contract: Some(ContractRef::new(contract)?),
                rule: "reference",
            });
        }
        _ => {
            let contracts: Vec<String> = referenced.into_iter().map(|(_, c)| c).collect();
            return Ok(Decision::Open(format!(
                "Die Zahlung nennt die Referenzen mehrerer Verträge: {}.",
                contracts.join(", ")
            )));
        }
    }
    Ok(match candidates(state, caller, line).await? {
        None => Decision::Open("Kein Vertragskonto erkannt.".into()),
        Some((rule, found)) if found.len() == 1 => Decision::Payment {
            account: AccountId::new(found.into_iter().next().unwrap_or_default())?,
            contract: None,
            rule,
        },
        Some((rule, found)) => Decision::Open(format!(
            "Mehrere Vertragskonten passen ({}): {}.",
            rule_de(rule),
            found.into_iter().collect::<Vec<_>>().join(", ")
        )),
    })
}

/// A transfer comes back under its own end-to-end id; a recurring amount from the same IBAN
/// alone names no single transfer, so a clerk decides that.
async fn outgoing(state: &AppState, caller: &Caller, line: &LineRow) -> Result<Decision, Problem> {
    if let Some(code) = &line.reason
        && let [(payment, _)] = crate::returns::candidates(state, caller, line, false)
            .await?
            .as_slice()
    {
        return Ok(Decision::PaymentReturn {
            payment: payment.clone(),
            code: code.clone(),
        });
    }
    Ok(Decision::Open(
        "Abbuchung ohne Bezug zu einer Lastschrift, Auszahlung oder Zahlung.".into(),
    ))
}

fn rule_de(rule: &str) -> &'static str {
    match rule {
        "end_to_end" => "Ende-zu-Ende-Referenz",
        "batch" => "Sammelbuchung",
        "reference" => "Zahlungsreferenz",
        "payment" => "Zahlung",
        "mandate" => "Mandatsreferenz",
        "remittance" => "Verwendungszweck",
        "iban" => "IBAN",
        "clerk" => "von Hand",
        _ => "unbekannt",
    }
}

/// Book a payment received for a line, decided by a rule or a clerk.
async fn book_payment(
    state: &AppState,
    caller: &Caller,
    (account, contract): (&AccountId, Option<ContractRef>),
    line: LineRow,
) -> Result<(), Problem> {
    let date = day::parse(&line.booked).ok_or(Problem::Internal)?;
    let id = line
        .target
        .as_deref()
        .and_then(|t| t.strip_prefix("payment:"))
        .ok_or(Problem::Internal)?;
    let payment = PaymentReceived {
        id: PaymentId::new(id)?,
        account: account.clone(),
        creditor: caller.creditor.clone(),
        date,
        description: "Überweisung".into(),
        amount: line.amount.parse().map_err(|_| Problem::Internal)?,
        tax: None,
        contract,
    };
    let rf = match &payment.contract {
        Some(contract) => rf_of(state, caller, &line, contract).await?,
        None => None,
    };
    let tenant = state.tenant(&caller.creditor).await?;
    let mut tenant = tenant.lock().await;
    tenant.books.receive(&payment)?;
    let body = serde_json::to_string(&payment).map_err(|_| Problem::Internal)?;
    let fact = Fact::by(caller, payment.id.as_str());
    let mut events = vec![fact.own(
        state,
        &konto_events::payment::Booked {
            creditor: caller.creditor.to_string(),
            account: account.to_string(),
            payment: payment.id.to_string(),
            value_date: date,
            contract: payment.contract.as_ref().map(ToString::to_string),
        },
        crate::emit::to(&[crate::emit::OPERATOR]),
    )?];
    events.extend(crate::earmarks::booked(
        state,
        &fact,
        &payment,
        rf.as_deref(),
    )?);
    state
        .commit(
            &caller.creditor,
            &caller.actor,
            &mut tenant,
            &Command::Receive {
                payment: payment.clone(),
            },
            |w| {
                w.payment = Some((payment.id.to_string(), account.to_string(), body));
                w.bank_line = Some(line);
                w.events = events;
            },
        )
        .await?;
    drop(tenant);
    crate::suspension::lift(state, &caller.creditor, account, date).await
}

/// The id of the payment an incoming line books: `bank-<line>`, and after a clerk took that
/// back, the next free `bank-<line>-2`, `-3`, …
async fn fresh_payment(
    state: &AppState,
    caller: &Caller,
    line: &LineRow,
) -> Result<String, Problem> {
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let mut n = 1;
    loop {
        let id = if n == 1 {
            format!("bank-{}", line.id)
        } else {
            format!("bank-{}-{n}", line.id)
        };
        if tenant
            .books
            .payment(&PaymentId::new(id.as_str())?)?
            .is_none()
        {
            return Ok(id);
        }
        n += 1;
    }
}

/// Store a line that books nothing.
async fn keep(state: &AppState, caller: &Caller, line: &LineRow) -> Result<(), Problem> {
    state
        .store
        .put_bank_line(caller.creditor.as_str(), line, state.now().unix_timestamp())
        .await
        .map_err(|e| db(&e))?;
    Ok(())
}

/// Match and book one camt line.
async fn take(state: &AppState, caller: &Caller, read: Read) -> Result<LineRow, Problem> {
    let decision = decide(state, caller, &read).await?;
    let mut line = read.line;
    line.state = "booked".into();
    let on = day::parse(&line.booked).ok_or(Problem::Internal)?;
    match decision {
        Decision::Known { target, rule } => {
            line.target = Some(target);
            line.rule = Some(rule.into());
            keep(state, caller, &line).await?;
        }
        Decision::Payment {
            account,
            contract,
            rule,
        } => {
            line.target = Some(format!("payment:bank-{}", line.id));
            line.account = Some(account.to_string());
            line.rule = Some(rule.into());
            book_payment(state, caller, (&account, contract), line.clone()).await?;
        }
        Decision::PaymentReturn { payment, code } => {
            let code = reason_code(&code).unwrap_or_else(|_| "NARR".into());
            line.target = Some(format!("payment-return:{payment}"));
            line.rule = Some("end_to_end".into());
            let tenant = state.tenant(&caller.creditor).await?;
            line.account = tenant
                .lock()
                .await
                .books
                .payment(&payment)?
                .map(|p| p.account.to_string());
            crate::returns::book(
                state,
                caller,
                &payment,
                (&code, None, on),
                Some(line.clone()),
            )
            .await?;
        }
        Decision::DebitReturn { debit, fee, code } => {
            let code = reason_code(&code).unwrap_or_else(|_| "NARR".into());
            line.target = Some(format!("debit-return:{}", debit.id));
            line.account = Some(debit.account.clone());
            line.rule = Some("end_to_end".into());
            line.fee = (fee > Decimal::ZERO).then(|| fee.to_string());
            let outcome = Outcome {
                state: "returned",
                on,
                code: &code,
                fee,
            };
            book_return(state, caller, &debit, &outcome, Some(line.clone())).await?;
        }
        Decision::PayoutExecuted(payout) => {
            line.target = Some(format!("payout:{}", payout.id));
            line.account = Some(payout.account.clone());
            line.rule = Some("end_to_end".into());
            crate::payouts::executed(state, caller, &payout, on).await?;
            keep(state, caller, &line).await?;
        }
        Decision::PayoutReturn(payout) => {
            line.target = Some(format!("payout-return:{}", payout.id));
            line.account = Some(payout.account.clone());
            line.rule = Some("end_to_end".into());
            let reason = line.reason.clone();
            crate::payouts::book_return(state, caller, &payout, on, reason, Some(line.clone()))
                .await?;
        }
        Decision::Open(note) => {
            line.state = "open".into();
            line.note = Some(note);
            keep(state, caller, &line).await?;
        }
    }
    Ok(line)
}

/// Book a status report's rejections within the run it names: a debit is reopened, a
/// transfer booked back, each once. A rejection the run does not contain stays open for a
/// clerk.
async fn take_status(
    state: &AppState,
    caller: &Caller,
    message: &str,
    on: Date,
    status: Status,
) -> Result<Vec<LineRow>, Problem> {
    let creditor = caller.creditor.as_str();
    let store = &state.store;
    let debits = store
        .debits(creditor, (Some(&status.run), None))
        .await
        .map_err(|e| db(&e))?;
    let payouts = store
        .payouts(creditor, (Some(&status.run), None))
        .await
        .map_err(|e| db(&e))?;
    if debits.is_empty() && payouts.is_empty() {
        return Err(refused(
            RefusalKind::StatementForeign,
            format!(
                "Der Statusbericht nennt keinen Lauf von konto ({}).",
                status.run
            ),
        ));
    }
    let mut out = Vec::new();
    let mut done = BTreeSet::new();
    for (n, Rejection { scope, code }) in status.rejected.into_iter().enumerate() {
        let code = reason_code(&code).unwrap_or_else(|_| "NARR".into());
        // A direct debit file has one block per sequence type, a transfer file one named
        // like its run.
        let hit = |id: &str, block: &str| match &scope {
            Scope::Transaction(e2e) => id == e2e,
            Scope::Block(named) => named == block,
            Scope::File => true,
            Scope::Unnamed => false,
        };
        let debits: Vec<&DebitRow> = debits
            .iter()
            .filter(|d| hit(&d.id, &block_id(&d.run, &d.sequence)))
            .collect();
        let payouts: Vec<&PayoutRow> = payouts.iter().filter(|p| hit(&p.id, &p.run)).collect();
        if debits.is_empty() && payouts.is_empty() {
            out.push(
                unmatched(
                    state,
                    caller,
                    (message, n),
                    &status.run,
                    (&scope, &code),
                    on,
                )
                .await?,
            );
            continue;
        }
        for debit in debits {
            if !done.insert(debit.id.clone()) {
                continue;
            }
            let mut line = status_line(message, &debit.id, &code, on);
            line.account = Some(debit.account.clone());
            line.target = Some(format!("debit-return:{}", debit.id));
            if debit.state == "booked" {
                let outcome = Outcome {
                    state: "rejected",
                    on,
                    code: &code,
                    fee: Decimal::ZERO,
                };
                book_return(state, caller, debit, &outcome, Some(line.clone())).await?;
            } else {
                keep(state, caller, &line).await?;
            }
            out.push(line);
        }
        for payout in payouts {
            if !done.insert(payout.id.clone()) {
                continue;
            }
            let mut line = status_line(message, &payout.id, &code, on);
            line.account = Some(payout.account.clone());
            line.target = Some(format!("payout-return:{}", payout.id));
            if payout.state == "returned" {
                keep(state, caller, &line).await?;
            } else {
                crate::payouts::book_return(
                    state,
                    caller,
                    payout,
                    on,
                    Some(code.clone()),
                    Some(line.clone()),
                )
                .await?;
            }
            out.push(line);
        }
    }
    Ok(out)
}

/// Keep the report's `n`th rejection, which names nothing in `run`, open for a clerk; as it
/// stands when the same report was read before.
async fn unmatched(
    state: &AppState,
    caller: &Caller,
    (message, n): (&str, usize),
    run: &str,
    (scope, code): (&Scope, &str),
    on: Date,
) -> Result<LineRow, Problem> {
    let id = line_id(&[message, "unmatched", &n.to_string()]);
    if let Some(known) = state
        .store
        .bank_line(caller.creditor.as_str(), &id)
        .await
        .map_err(|e| db(&e))?
    {
        return Ok(known);
    }
    let short = |t: &str| t.chars().take(35).collect::<String>();
    let mut line = status_line(message, "", code, on);
    line.id = id;
    line.state = "open".into();
    line.rule = None;
    line.end_to_end = None;
    let why = reason_label(code);
    line.note = Some(match scope {
        Scope::Transaction(e2e) => {
            line.end_to_end = Some(short(e2e));
            format!(
                "Die Bank lehnt die Zahlung {} ab ({why}), der Lauf {run} enthält sie nicht.",
                short(e2e)
            )
        }
        Scope::Block(block) => format!(
            "Die Bank lehnt den Zahlungsblock {} ab ({why}), der Lauf {run} enthält ihn nicht.",
            short(block)
        ),
        Scope::File | Scope::Unnamed => format!(
            "Die Bank lehnt eine Zahlung aus dem Lauf {run} ab ({why}), nennt aber nicht, welche."
        ),
    });
    keep(state, caller, &line).await?;
    Ok(line)
}

fn status_line(message: &str, id: &str, code: &str, on: Date) -> LineRow {
    LineRow {
        id: line_id(&[message, id]),
        file: message.to_owned(),
        booked: day::format(on),
        amount: "0.00".into(),
        iban: None,
        name: None,
        remittance: None,
        end_to_end: Some(id.to_owned()),
        mandate: None,
        reason: Some(code.to_owned()),
        fee: None,
        state: "booked".into(),
        target: None,
        account: None,
        rule: Some("end_to_end".into()),
        note: None,
        decided_by: None,
    }
}

pub(crate) fn line_json(l: &LineRow) -> Value {
    let amount: Decimal = l.amount.parse().unwrap_or_default();
    let mut out = serde_json::to_value(l).unwrap_or(Value::Null);
    out["amount_de"] = json!(format_eur_signed(amount));
    if let Some(d) = day::parse(&l.booked) {
        out["booked_de"] = json!(format_date_de(d));
    }
    if let Some(code) = &l.reason {
        out["reason_de"] = json!(reason_label(code));
    }
    if let Some(fee) = l.fee.as_deref().and_then(|f| f.parse::<Decimal>().ok()) {
        out["fee_de"] = json!(format_eur(fee));
    }
    if let Some(rule) = &l.rule {
        out["rule_de"] = json!(rule_de(rule));
    }
    out
}

/// `POST /v1/bank/files`: read a camt.053, camt.054 or pain.002 file and book what it
/// reports. The same file again answers what it booked.
pub(crate) async fn upload(
    State(state): State<AppState>,
    Banker(caller): Banker,
    xml: String,
) -> Result<Json<Value>, Problem> {
    let seller = state
        .sellers
        .get(&caller.creditor)
        .ok_or(Problem::Internal)?
        .clone();
    let creditor = caller.creditor.as_str();
    let parsed = parse(&seller, &xml)?;
    if parsed.lines.len() > MAX_LINES {
        return Err(refused(
            RefusalKind::TooLarge,
            format!("Eine Bankdatei hat höchstens {MAX_LINES} Umsätze."),
        ));
    }
    let digest = Digest::of(xml.as_bytes()).to_string();
    if let Some(stored) = state
        .store
        .bank_file(creditor, &parsed.message)
        .await
        .map_err(|e| db(&e))?
        && stored.digest != digest
    {
        return Err(Problem::Refused(
            Refusal::new(
                RefusalKind::BankFileChanged,
                format!(
                    "Unter der Nachrichten-ID {} wurde eine andere Datei gelesen.",
                    parsed.message
                ),
            )
            .about(parsed.message),
        ));
    }
    let (mut taken, mut replayed) = (Vec::new(), 0_usize);
    let count = parsed.lines.len();
    for read in parsed.lines {
        if let Some(known) = state
            .store
            .bank_line(creditor, &read.line.id)
            .await
            .map_err(|e| db(&e))?
        {
            replayed += 1;
            taken.push(known);
            continue;
        }
        taken.push(take(&state, &caller, read).await?);
    }
    if let Some(status) = parsed.status {
        for line in
            take_status(&state, &caller, &parsed.message, state.now().date(), status).await?
        {
            taken.push(line);
        }
    }
    state
        .store
        .put_bank_file(
            creditor,
            &BankFile {
                message: parsed.message.clone(),
                kind: parsed.kind.into(),
                digest,
                lines: i64::try_from(count).unwrap_or(i64::MAX),
            },
            (&caller.actor, state.now().unix_timestamp()),
        )
        .await
        .map_err(|e| db(&e))?;
    let by = |s: &str| taken.iter().filter(|l| l.state == s).count();
    Ok(Json(json!({
        "file": { "message": parsed.message, "kind": parsed.kind },
        "booked": by("booked"),
        "open": by("open"),
        "replayed": replayed,
        "pending": parsed.pending,
        "lines": taken.iter().map(line_json).collect::<Vec<_>>(),
    })))
}

/// The query of `GET /v1/bank/lines`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LineQuery {
    state: Option<String>,
}

/// `GET /v1/bank/lines?state=open`: the lines, newest first.
pub(crate) async fn lines(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Query(query): Query<LineQuery>,
) -> Result<Json<Value>, Problem> {
    let wanted = match query.state.as_deref() {
        None => None,
        Some(s @ ("open" | "booked" | "dismissed")) => Some(s),
        Some(_) => {
            return Err(Problem::Rejected(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                "state ist open, booked oder dismissed.".into(),
            ));
        }
    };
    let lines = state
        .store
        .bank_lines(caller.creditor.as_str(), wanted, MAX_LISTED)
        .await
        .map_err(|e| db(&e))?;
    Ok(Json(json!({
        "lines": lines.iter().map(line_json).collect::<Vec<_>>()
    })))
}

async fn open_line(state: &AppState, caller: &Caller, id: &str) -> Result<LineRow, Problem> {
    let line = state
        .store
        .bank_line(caller.creditor.as_str(), id)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Bankumsatz {id}")))?;
    if line.state != "open" {
        return Err(refused(
            RefusalKind::StaleEvidence,
            format!("Der Bankumsatz {id} ist bereits erledigt."),
        ));
    }
    Ok(line)
}

/// The body of `POST /v1/bank/lines/{id}/assign`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Assign {
    /// For money in: the account the payment is for.
    #[serde(default)]
    account: Option<AccountId>,
    /// The contract the payment is for, when it is to settle that contract only.
    #[serde(default)]
    contract: Option<ContractRef>,
    /// For money out: the payment the bank took back.
    #[serde(default)]
    payment: Option<PaymentId>,
}

/// `POST /v1/bank/lines/{id}/assign`: book an open incoming line as a payment for the
/// account a clerk names.
pub(crate) async fn assign(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(id): Path<String>,
    Body(body): Body<Assign>,
) -> Result<Json<Value>, Problem> {
    let mut line = open_line(&state, &caller, &id).await?;
    let amount: Decimal = line.amount.parse().map_err(|_| Problem::Internal)?;
    line.state = "booked".into();
    line.rule = Some("clerk".into());
    line.decided_by = Some(caller.actor.clone());
    match (amount > Decimal::ZERO, body) {
        (
            true,
            Assign {
                account: Some(account),
                contract,
                payment: None,
            },
        ) => {
            if !known(&state, &caller, account.as_str()).await? {
                return Err(Problem::NotFound(format!("Vertragskonto {account}")));
            }
            line.target = Some(format!(
                "payment:{}",
                fresh_payment(&state, &caller, &line).await?
            ));
            line.account = Some(account.to_string());
            book_payment(&state, &caller, (&account, contract), line.clone()).await?;
        }
        (
            false,
            Assign {
                account: None,
                contract: None,
                payment: Some(payment),
            },
        ) => {
            let paid = {
                let tenant = state.tenant(&caller.creditor).await?;
                let tenant = tenant.lock().await;
                tenant.books.payment(&payment)?
            }
            .filter(|p| p.returned.is_none())
            .ok_or_else(|| {
                Problem::NotFound(format!(
                    "Keine Zahlung {payment}, die zurückgebucht werden kann."
                ))
            })?;
            if paid.amount != -amount {
                return Err(refused(
                    RefusalKind::InvalidAmount,
                    format!(
                        "Die Abbuchung über {} ist nicht die Zahlung {payment} über {}.",
                        format_eur(-amount),
                        format_eur(paid.amount)
                    ),
                ));
            }
            let on = day::parse(&line.booked).ok_or(Problem::Internal)?;
            let code = line
                .reason
                .as_deref()
                .and_then(|c| reason_code(c).ok())
                .unwrap_or_else(|| "NARR".into());
            let text = (code == "NARR").then_some("Von der Bank zurückgebucht");
            line.target = Some(format!("payment-return:{payment}"));
            line.account = Some(paid.account.to_string());
            crate::returns::book(
                &state,
                &caller,
                &payment,
                (&code, text, on),
                Some(line.clone()),
            )
            .await?;
        }
        _ => {
            return Err(refused(
                RefusalKind::InvalidAmount,
                "Einen Zahlungseingang ordnen Sie mit account einem Konto zu, eine Abbuchung mit payment der Zahlung, die die Bank zurückgebucht hat.",
            ));
        }
    }
    Ok(Json(line_json(&line)))
}

/// The body of `POST /v1/bank/lines/{id}/dismiss`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dismiss {
    reason: String,
}

/// `POST /v1/bank/lines/{id}/dismiss`: an open line konto does not book, with the clerk's
/// reason.
pub(crate) async fn dismiss(
    State(state): State<AppState>,
    Ledger(caller): Ledger,
    Path(id): Path<String>,
    Body(body): Body<Dismiss>,
) -> Result<Json<Value>, Problem> {
    let reason = body.reason.trim();
    if reason.is_empty() || reason.chars().count() > 200 || reason.chars().any(char::is_control) {
        return Err(refused(
            RefusalKind::ReasonMissing,
            "Der Grund (reason) hat 1 bis 200 Zeichen.",
        ));
    }
    let mut line = open_line(&state, &caller, &id).await?;
    if !state
        .store
        .dismiss_bank_line(
            caller.creditor.as_str(),
            &id,
            reason,
            (&caller.actor, state.now().unix_timestamp()),
        )
        .await
        .map_err(|e| db(&e))?
    {
        return Err(refused(
            RefusalKind::StaleEvidence,
            format!("Der Bankumsatz {id} ist bereits erledigt."),
        ));
    }
    line.state = "dismissed".into();
    line.note = Some(reason.to_owned());
    line.decided_by = Some(caller.actor.clone());
    Ok(Json(line_json(&line)))
}
