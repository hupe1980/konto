//! The general ledger: Übergaben cut, read and reported, and the month they add up to.
//!
//! The operator's accounting integration (or a clerk) cuts the next Übergabe when it is
//! ready to post; one is open at a time. It reports posted (with the general ledger's
//! document id, and optionally its turnover, which konto compares) or rejected (the next
//! cut covers the same bookings again). A cut first proves that the books extend the head
//! of the last Übergabe, so nothing is handed over from books that changed under it.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use konto_core::{Refusal, RefusalKind, day, format_eur};
use konto_ledger::extf::{self, Lines};
use konto_ledger::handover::{
    Comparison, Handover, Issued, Mapping, Status, Turnover, compare, month,
};
use serde::Deserialize;
use serde_json::{Value, json};
use time::Month;
use time::format_description::well_known::Rfc3339;

use crate::auth::{Accountant, Caller};
use crate::problem::Problem;
use crate::routes::{Body, db};
use crate::state::AppState;
use crate::store::{HandoverRow, Report};

/// The longest document id a general ledger reports.
const MAX_REFERENCE: usize = 64;
/// The longest rejection message kept.
const MAX_MESSAGE: usize = 1_000;
/// The most Übergaben one list answer holds.
const MAX_LIMIT: u32 = 100;

fn refused(kind: RefusalKind, message: impl Into<String>) -> Problem {
    Problem::Refused(Refusal::new(kind, message))
}

fn mapping<'a>(state: &'a AppState, caller: &Caller) -> Result<&'a Mapping, Problem> {
    state.ledgers.get(&caller.creditor).ok_or_else(|| {
        refused(
            RefusalKind::LedgerOff,
            format!(
                "{} übergibt keine Bücher an ein Hauptbuch.",
                caller.creditor
            ),
        )
    })
}

fn integrity(number: i64) -> Problem {
    refused(
        RefusalKind::IntegrityFailure,
        format!("Die gespeicherte Übergabe {number} passt nicht mehr zu ihrer Prüfsumme."),
    )
}

/// Text a clerk will read later: no control and no bidirectional characters, which could
/// make a message say something other than it does.
fn plain(what: &str, text: &str, max: usize) -> Result<(), Problem> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(hidden) {
        return Err(refused(
            RefusalKind::InvalidText,
            format!("{what}: 1 bis {max} Zeichen ohne Steuer- und Richtungszeichen."),
        ));
    }
    Ok(())
}

fn status_of(row: &HandoverRow) -> Result<Status, Problem> {
    Status::parse(&row.status).ok_or_else(|| integrity(row.number))
}

/// The stored Übergabe, checked against its digest.
fn body_of(row: &HandoverRow) -> Result<Handover, Problem> {
    let handover: Handover = serde_json::from_str(&row.body).map_err(|_| integrity(row.number))?;
    if handover.content_digest() != handover.digest
        || handover.digest.to_string() != row.digest
        || i64::try_from(handover.number).ok() != Some(row.number)
    {
        return Err(integrity(row.number));
    }
    Ok(handover)
}

/// How an Übergabe is answered: its state, and with `handover` its content.
fn view(row: &HandoverRow, handover: Option<&Handover>, datev: bool) -> Result<Value, Problem> {
    let status = status_of(row)?;
    let parse = |text: &Option<String>| -> Value {
        text.as_deref()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or(Value::Null)
    };
    let outcome = (row.reference.is_some() || row.message.is_some()).then(|| {
        json!({
            "reference": row.reference,
            "message": row.message,
            "reported_by": row.reported_by,
            "reported_at": row.reported_at,
            "turnover": parse(&row.turnover),
        })
    });
    let total: rust_decimal::Decimal = row.total.parse().unwrap_or_default();
    let mut answer = json!({
        "number": row.number,
        "status": status.code(),
        "status_de": status.de(),
        "from": row.start,
        "to": row.end,
        "cut_by": row.cut_by,
        "cut_at": row.cut_at,
        "postings": row.postings,
        "documents": row.documents,
        "total": row.total,
        "total_de": format_eur(total),
        "outcome": outcome,
        "comparison": parse(&row.comparison),
        "superseded_by": row.superseded_by,
    });
    if datev {
        // The months its DATEV batches cover, from the stored booking dates.
        let mut months: Vec<&str> = row.days.split(',').filter_map(|d| d.get(..7)).collect();
        months.dedup();
        answer["datev"] = json!(months);
    }
    if let Some(handover) = handover {
        answer["handover"] = serde_json::to_value(handover).map_err(|_| Problem::Internal)?;
    }
    Ok(answer)
}

/// The clock's time to the second, as stored and answered.
fn now(state: &AppState) -> Result<String, Problem> {
    let now = state.clock.now();
    now.replace_nanosecond(0)
        .unwrap_or(now)
        .format(&Rfc3339)
        .map_err(|_| Problem::Internal)
}

fn number(n: u64) -> Result<i64, Problem> {
    i64::try_from(n).map_err(|_| Problem::NotFound(format!("Übergabe {n}")))
}

async fn row_of(state: &AppState, caller: &Caller, n: i64) -> Result<HandoverRow, Problem> {
    state
        .store
        .handover(caller.creditor.as_str(), n)
        .await
        .map_err(|e| db(&e))?
        .ok_or_else(|| Problem::NotFound(format!("Übergabe {n}")))
}

/// `POST /v1/ledger/handovers`: the open Übergabe (200), a new one (201), or nothing to
/// hand over (204).
pub(crate) async fn cut(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
) -> Result<Response, Problem> {
    let mapping = mapping(&state, &caller)?;
    let creditor = caller.creditor.as_str();
    let tenant = state.tenant(&caller.creditor).await?;
    let tenant = tenant.lock().await;
    let latest = state
        .store
        .latest_handover(creditor)
        .await
        .map_err(|e| db(&e))?;
    let (start, next, supersedes) = match &latest {
        Some(open) if open.status == Status::Open.code() => {
            let handover = body_of(open)?;
            return Ok((
                StatusCode::OK,
                Json(view(open, Some(&handover), mapping.datev.is_some())?),
            )
                .into_response());
        }
        Some(rejected) if rejected.status == Status::Rejected.code() => {
            (rejected.start, rejected.number + 1, Some(rejected.number))
        }
        Some(last) => (last.end, last.number + 1, None),
        None => (0, 1, None),
    };
    if let Some(last) = &latest {
        let size = u64::try_from(last.end).map_err(|_| integrity(last.number))?;
        tenant.books.extends(size, &last.root)?;
    }
    let cut_at = now(&state)?;
    let from = u64::try_from(start).map_err(|_| Problem::Internal)?;
    let index = u64::try_from(next).map_err(|_| Problem::Internal)?;
    let Some(handover) = tenant.books.handover(index, from, &cut_at, mapping)? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let days: Vec<String> = handover.dates().into_iter().map(day::format).collect();
    let row = HandoverRow {
        number: next,
        start,
        end: i64::try_from(handover.to).map_err(|_| Problem::Internal)?,
        root: handover.root.clone(),
        body: serde_json::to_string(&handover).map_err(|_| Problem::Internal)?,
        digest: handover.digest.to_string(),
        days: days.join(","),
        postings: i64::try_from(handover.postings.len()).map_err(|_| Problem::Internal)?,
        documents: i64::try_from(handover.documents.len()).map_err(|_| Problem::Internal)?,
        total: handover.total().to_string(),
        status: Status::Open.code().to_owned(),
        reference: None,
        message: None,
        turnover: None,
        comparison: None,
        cut_by: caller.actor.clone(),
        cut_at,
        reported_by: None,
        reported_at: None,
        superseded_by: None,
    };
    if let Err(error) = state
        .store
        .insert_handover(creditor, &row, supersedes)
        .await
    {
        // Another kontod cut first: the database kept one open Übergabe, which is the answer.
        if let Some(open) = state
            .store
            .latest_handover(creditor)
            .await
            .map_err(|e| db(&e))?
            .filter(|l| l.status == Status::Open.code())
        {
            let handover = body_of(&open)?;
            return Ok((
                StatusCode::OK,
                Json(view(&open, Some(&handover), mapping.datev.is_some())?),
            )
                .into_response());
        }
        return Err(db(&error));
    }
    drop(tenant);
    Ok((
        StatusCode::CREATED,
        Json(view(&row, Some(&handover), mapping.datev.is_some())?),
    )
        .into_response())
}

/// The query of `GET /v1/ledger/handovers`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListQuery {
    before: Option<u64>,
    limit: Option<u32>,
}

/// `GET /v1/ledger/handovers?before=&limit=`: the Übergaben, newest first, without content.
pub(crate) async fn list(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, Problem> {
    let datev = mapping(&state, &caller)?.datev.is_some();
    let limit = query.limit.unwrap_or(50);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(refused(
            RefusalKind::InvalidText,
            format!("limit ist 1 bis {MAX_LIMIT}."),
        ));
    }
    let before = query.before.map(number).transpose()?;
    let rows = state
        .store
        .handovers(caller.creditor.as_str(), before, i64::from(limit))
        .await
        .map_err(|e| db(&e))?;
    let next = (rows.len() == usize::try_from(limit).unwrap_or(usize::MAX))
        .then(|| rows.last().map(|r| r.number))
        .flatten();
    Ok(Json(json!({
        "handovers": rows.iter().map(|r| view(r, None, datev)).collect::<Result<Vec<_>, _>>()?,
        "next": next,
    })))
}

/// `GET /v1/ledger/handovers/{number}`: one Übergabe with its content.
pub(crate) async fn read(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
    Path(n): Path<u64>,
) -> Result<Json<Value>, Problem> {
    let datev = mapping(&state, &caller)?.datev.is_some();
    let row = row_of(&state, &caller, number(n)?).await?;
    let handover = body_of(&row)?;
    Ok(Json(view(&row, Some(&handover), datev)?))
}

/// What the general ledger did.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    /// Posted, under the general ledger's document id.
    Posted,
    /// Refused; the next cut covers the bookings again.
    Rejected,
}

/// The body of `POST /v1/ledger/handovers/{number}/outcome`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutcomeBody {
    outcome: Outcome,
    #[serde(default)]
    reference: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    turnover: Option<Vec<Turnover>>,
}

fn settled(n: i64, status: Status) -> Problem {
    refused(
        RefusalKind::HandoverSettled,
        format!("Übergabe {n} ist {}.", status.de()),
    )
}

/// `POST /v1/ledger/handovers/{number}/outcome`: posted (a document id, optionally the
/// general ledger's turnover, compared at once) or rejected. The same report again changes
/// nothing; turnover may be reported again after the general ledger was corrected.
pub(crate) async fn outcome(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
    Path(n): Path<u64>,
    Body(body): Body<OutcomeBody>,
) -> Result<Response, Problem> {
    let datev = mapping(&state, &caller)?.datev.is_some();
    let n = number(n)?;
    let creditor = caller.creditor.as_str();
    let tenant = state.tenant(&caller.creditor).await?;
    let _serialised = tenant.lock().await;
    let row = row_of(&state, &caller, n).await?;
    let status = status_of(&row)?;
    let handover = body_of(&row)?;
    let at = now(&state)?;
    let report = match body.outcome {
        Outcome::Posted => posted(&row, status, &handover, body, &caller.actor, at)?,
        Outcome::Rejected => rejected(&row, status, body, &caller.actor, at)?,
    };
    let Some(report) = report else {
        // The same report again: the Übergabe already holds it.
        return Ok(crate::idempotency::marked(
            Json(view(&row, Some(&handover), datev)?),
            true,
        ));
    };
    if !state
        .store
        .report_handover(creditor, n, &row.status, &report)
        .await
        .map_err(|e| db(&e))?
    {
        return Err(settled(n, status));
    }
    let row = row_of(&state, &caller, n).await?;
    Ok(Json(view(&row, Some(&handover), datev)?).into_response())
}

/// The report of a posting, or `None` when it changes nothing. A posted Übergabe keeps its
/// reference; its turnover may come again after the general ledger was corrected.
fn posted(
    row: &HandoverRow,
    status: Status,
    handover: &Handover,
    body: OutcomeBody,
    by: &str,
    at: String,
) -> Result<Option<Report>, Problem> {
    if body.message.is_some() {
        return Err(refused(
            RefusalKind::InvalidText,
            "Eine gebuchte Übergabe hat keine Ablehnung.",
        ));
    }
    let reference = body.reference.ok_or_else(|| {
        refused(
            RefusalKind::InvalidText,
            "Die Belegnummer des Hauptbuchs fehlt.",
        )
    })?;
    plain("Die Belegnummer", &reference, MAX_REFERENCE)?;
    let was_posted = matches!(
        status,
        Status::Posted | Status::Reconciled | Status::Difference
    );
    if status == Status::Superseded
        || (was_posted && row.reference.as_deref() != Some(reference.as_str()))
    {
        return Err(settled(row.number, status));
    }
    let comparison: Option<Comparison> = body
        .turnover
        .as_deref()
        .map(|t| compare(handover, t))
        .transpose()?;
    if was_posted && comparison.is_none() {
        return Ok(None);
    }
    let next = match &comparison {
        None => Status::Posted,
        Some(c) if c.matches => Status::Reconciled,
        Some(_) => Status::Difference,
    };
    Ok(Some(Report {
        status: next.code().to_owned(),
        reference: Some(reference),
        message: None,
        turnover: body
            .turnover
            .as_ref()
            .map(|t| serde_json::to_string(t).map_err(|_| Problem::Internal))
            .transpose()?,
        comparison: comparison
            .as_ref()
            .map(|c| serde_json::to_string(c).map_err(|_| Problem::Internal))
            .transpose()?,
        by: by.to_owned(),
        at,
    }))
}

/// The report of a rejection, or `None` when the same rejection came again. Only an open
/// Übergabe, or one rejected before, may be rejected.
fn rejected(
    row: &HandoverRow,
    status: Status,
    body: OutcomeBody,
    by: &str,
    at: String,
) -> Result<Option<Report>, Problem> {
    if body.reference.is_some() || body.turnover.is_some() {
        return Err(refused(
            RefusalKind::InvalidText,
            "Eine abgelehnte Übergabe hat keine Belegnummer und keine Salden.",
        ));
    }
    let message = body.message.ok_or_else(|| {
        refused(
            RefusalKind::InvalidText,
            "Die Ablehnung des Hauptbuchs fehlt.",
        )
    })?;
    plain("Die Ablehnung", &message, MAX_MESSAGE)?;
    if status == Status::Rejected && row.message.as_deref() == Some(message.as_str()) {
        return Ok(None);
    }
    if !matches!(status, Status::Open | Status::Rejected) {
        return Err(settled(row.number, status));
    }
    Ok(Some(Report {
        status: Status::Rejected.code().to_owned(),
        reference: None,
        message: Some(message),
        turnover: None,
        comparison: None,
        by: by.to_owned(),
        at,
    }))
}

/// A month as `2026-11`.
fn parse_month(text: &str) -> Result<(i32, Month), Problem> {
    let invalid = || {
        refused(
            RefusalKind::InvalidPeriod,
            "Der Monat hat die Form 2026-11.",
        )
    };
    let (year, m) = text.split_once('-').ok_or_else(invalid)?;
    if year.len() != 4 || m.len() != 2 {
        return Err(invalid());
    }
    let year: i32 = year.parse().map_err(|_| invalid())?;
    let m = Month::try_from(m.parse::<u8>().map_err(|_| invalid())?).map_err(|_| invalid())?;
    Ok((year, m))
}

/// The query of `GET /v1/ledger/handovers/{number}/datev/{month}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatevQuery {
    #[serde(default)]
    lines: Lines,
}

/// `GET /v1/ledger/handovers/{number}/datev/{yyyy-mm}?lines=postings|documents`: one month
/// of an Übergabe as a DATEV booking batch. Rendered from the stored Übergabe after its
/// digest is checked, so the same request answers the same bytes.
pub(crate) async fn datev(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
    Path((n, month)): Path<(u64, String)>,
    Query(query): Query<DatevQuery>,
) -> Result<Response, Problem> {
    let settings = mapping(&state, &caller)?.datev.as_ref().ok_or_else(|| {
        refused(
            RefusalKind::LedgerOff,
            format!(
                "{} hat keine DATEV-Angaben in KONTO_LEDGER.",
                caller.creditor
            ),
        )
    })?;
    let (year, m) = parse_month(&month)?;
    let row = row_of(&state, &caller, number(n)?).await?;
    let handover = body_of(&row)?;
    let bytes = extf::render(&handover, settings, year, m, query.lines)?
        .ok_or_else(|| Problem::NotFound(format!("Übergabe {n} im Monat {month}")))?;
    let name = format!(
        "attachment; filename=\"{}\"",
        extf::file_name(&handover, year, m)
    );
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/csv; charset=windows-1252".to_owned(),
            ),
            (header::CONTENT_DISPOSITION, name),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

/// `GET /v1/ledger/months/{yyyy-mm}`: each day's status, whether the month can close, and why.
pub(crate) async fn read_month(
    State(state): State<AppState>,
    Accountant(caller): Accountant,
    Path(text): Path<String>,
) -> Result<Json<Value>, Problem> {
    mapping(&state, &caller)?;
    let (year, m) = parse_month(&text)?;
    let rows = state
        .store
        .current_handovers(caller.creditor.as_str())
        .await
        .map_err(|e| db(&e))?;
    let issued: Vec<Issued> = rows
        .iter()
        .map(|r| {
            Ok(Issued {
                number: u64::try_from(r.number).map_err(|_| integrity(r.number))?,
                status: status_of(r)?,
                dates: r
                    .days
                    .split(',')
                    .filter(|d| !d.is_empty())
                    .map(|d| day::parse(d).ok_or_else(|| integrity(r.number)))
                    .collect::<Result<BTreeSet<_>, _>>()?,
            })
        })
        .collect::<Result<_, Problem>>()?;
    let after = rows.last().map_or(Ok(0), |r| {
        u64::try_from(r.end).map_err(|_| integrity(r.number))
    })?;
    let pending = {
        let tenant = state.tenant(&caller.creditor).await?;
        let tenant = tenant.lock().await;
        tenant.books.pending(after)?
    };
    let view = month(year, m, &issued, &pending)?;
    Ok(Json(
        serde_json::to_value(view).map_err(|_| Problem::Internal)?,
    ))
}
