//! One pass: every open run to the bank, every new bank file to kontod.
//!
//! A run is claimed in kontod before its first byte goes to the bank and reported after,
//! so a crash in between leaves it `sending`, which [`recover`] turns into `uncertain` at
//! the next start. An upload whose outcome ebics-kit cannot tell is `uncertain` too: only a
//! clerk sends it again. [`settle`] reads the bank's customer protocol for such a run: held
//! makes it `sent`, refused `refused`; one the protocol does not list stays for a clerk. A
//! download is acknowledged only after kontod answered every file in it; a file kontod
//! refuses is kept in the quarantine.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use ebics_kit::hac::{Order, Protocol, Status};
use ebics_kit::{Btf, Client, DateRange, OrderId, Transport, btf};
use serde_json::json;
use sha2::Digest as _;

use crate::files::quarantine;
use crate::konto::{Answer, Konto, Unavailable, Waiting, summary};

/// The most downloads of one order type in one pass.
const MAX_DOWNLOADS: usize = 100;

/// How far back the customer protocol is read for an uncertain run.
const SETTLE_DAYS: u16 = 14;

/// The longest reason kontod keeps.
const MAX_REASON: usize = 500;

/// What a pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Runs the bank holds now: `(run, order id)`.
    pub sent: Vec<(String, String)>,
    /// Runs the bank refused.
    pub refused: Vec<String>,
    /// Runs the bank may hold.
    pub uncertain: Vec<String>,
    /// Runs back in the outbox because the bank was not reached.
    pub unsent: Vec<String>,
    /// Files kontod took.
    pub delivered: usize,
    /// Files kontod refused, kept in the quarantine.
    pub quarantined: usize,
    /// Downloads acknowledged to the bank.
    pub acknowledged: usize,
    /// What went wrong, one line each.
    pub problems: Vec<String>,
}

/// The order type a run's file is uploaded as.
#[must_use]
pub fn order_type(kind: &str) -> Option<Btf> {
    match kind {
        "pain.008" => Some(btf::de::SDD_CORE),
        "pain.001" => Some(btf::de::SCT),
        _ => None,
    }
}

fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// A reason a clerk reads: German, one line, at most [`MAX_REASON`] characters.
fn reason(lead: &str, error: &impl std::fmt::Display) -> String {
    format!("{lead}: {error}")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON)
        .collect()
}

/// Report a step to kontod, asking again for a while: the bank's answer must not be lost.
fn report(
    konto: &Konto,
    step: impl Fn(&Konto) -> Result<Answer, Unavailable>,
) -> Result<Answer, Unavailable> {
    let mut wait = Duration::from_secs(1);
    let mut last = None;
    for _ in 0..5 {
        match step(konto) {
            Ok(answer) => return Ok(answer),
            Err(e) => last = Some(e),
        }
        sleep(wait);
        wait *= 2;
    }
    Err(last.unwrap_or_else(|| Unavailable("no answer".into())))
}

/// Report every run left `sending` as `uncertain`: an earlier ebicsd stopped between
/// claiming it and the bank's answer.
///
/// # Errors
///
/// kontod unavailable.
pub fn recover(konto: &Konto) -> Result<Vec<String>, Unavailable> {
    let mut runs = Vec::new();
    for w in konto.outbox("sending")? {
        let why =
            "ebicsd wurde während der Übermittlung beendet; ob die Bank den Auftrag hat, ist offen";
        if let Answer::Done(_) = konto.failed(&w.run, "uncertain", None, why)? {
            tracing::warn!(run = %w.run, "left sending by an earlier ebicsd: reported uncertain");
            runs.push(w.run);
        }
    }
    Ok(runs)
}

/// Take every open run to the bank.
///
/// # Errors
///
/// kontod unavailable before a run was claimed; after a claim, the outcome is reported or
/// the run stays `sending`, and the error names it.
pub fn uploads<T: Transport>(
    bank: &mut Client<T>,
    konto: &Konto,
    out: &mut Report,
) -> Result<(), Unavailable> {
    for w in konto.outbox("open")? {
        let Some(btf) = order_type(&w.kind) else {
            out.problems
                .push(format!("{}: ebicsd cannot send a {}", w.run, w.kind));
            continue;
        };
        let file = konto.file(&w.run)?;
        if !sha256(&file).eq_ignore_ascii_case(&w.digest) {
            out.problems.push(format!(
                "{}: the file fetched is not the file the outbox names",
                w.run
            ));
            continue;
        }
        if let Answer::Refused { problem, .. } = konto.claim(&w.run, &w.digest)? {
            tracing::info!(run = %w.run, "not claimed: {}", summary(&problem));
            continue;
        }
        let (outcome, order, why) = match bank.upload(&btf, &file) {
            Ok(order) => {
                let order = order.as_str().to_owned();
                match report(konto, |k| k.sent(&w.run, &order, None)) {
                    Ok(_) => {
                        tracing::info!(run = %w.run, order = %order, "the bank holds the run");
                        out.sent.push((w.run, order));
                    }
                    Err(e) => {
                        // The bank holds it, kontod does not know: the run stays sending, and
                        // the next start reports it uncertain for a clerk.
                        tracing::error!(run = %w.run, order = %order, "the bank holds the run, kontod was not told: {e}");
                        out.problems.push(format!(
                            "{}: sent as order {order}, not reported: {e}",
                            w.run
                        ));
                    }
                }
                continue;
            }
            Err(e) if e.outcome_unknown() => (
                "uncertain",
                e.order_id().map(|o| o.as_str().to_owned()),
                reason("Die Antwort der Bank blieb aus", &e),
            ),
            Err(e) if e.is_retryable() => {
                ("unsent", None, reason("Die Bank war nicht erreichbar", &e))
            }
            Err(e) => (
                "refused",
                e.order_id().map(|o| o.as_str().to_owned()),
                reason("Die Bank hat den Auftrag abgelehnt", &e),
            ),
        };
        tracing::warn!(run = %w.run, outcome, "{why}");
        if let Err(e) = report(konto, |k| k.failed(&w.run, outcome, order.as_deref(), &why)) {
            out.problems
                .push(format!("{}: {outcome}, not reported: {e}", w.run));
            continue;
        }
        match outcome {
            "uncertain" => out.uncertain.push(w.run),
            "unsent" => {
                out.unsent.push(w.run);
                // The bank is not reached: the other runs wait for the next pass.
                break;
            }
            _ => out.refused.push(w.run),
        }
    }
    Ok(())
}

/// Settle every `uncertain` run the bank's customer protocol lists: one the bank holds is
/// `sent`, one it does not carry out `refused`. A run the protocol does not list stays
/// `uncertain` for a clerk.
///
/// # Errors
///
/// kontod unavailable. A protocol the bank does not give is a problem of the pass.
pub fn settle<T: Transport>(
    bank: &mut Client<T>,
    konto: &Konto,
    out: &mut Report,
) -> Result<(), Unavailable> {
    let waiting = konto.outbox("uncertain")?;
    if waiting.is_empty() {
        return Ok(());
    }
    let protocol = match bank.hac(DateRange::last_days(SETTLE_DAYS)) {
        Ok(protocol) => protocol,
        Err(e) => {
            out.problems.push(format!("customer protocol: {e}"));
            return Ok(());
        }
    };
    for w in waiting {
        let Some(order) = lookup(&protocol, &w) else {
            continue;
        };
        let id = order.id().as_str().to_owned();
        let status = order.status();
        let code = order
            .reason()
            .map(|r| format!(" ({})", r.code()))
            .unwrap_or_default();
        let answer = if status.is_held() {
            let note = format!("laut Kundenprotokoll der Bank{code}");
            report(konto, |k| k.sent(&w.run, &id, Some(&note)))
        } else {
            let what = if status == Status::Cancelled {
                "storniert"
            } else {
                "abgelehnt"
            };
            let why = format!("Laut Kundenprotokoll hat die Bank den Auftrag {id} {what}{code}");
            report(konto, |k| k.failed(&w.run, "refused", Some(&id), &why))
        };
        match answer {
            Ok(Answer::Done(_)) if status.is_held() => {
                tracing::info!(run = %w.run, order = %id, %status, "settled by the customer protocol: the bank holds the run");
                out.sent.push((w.run, id));
            }
            Ok(Answer::Done(_)) => {
                tracing::warn!(run = %w.run, order = %id, %status, "settled by the customer protocol: the bank does not carry the run out");
                out.refused.push(w.run);
            }
            // A clerk settled it first.
            Ok(Answer::Refused { problem, .. }) => {
                tracing::info!(run = %w.run, "not settled: {}", summary(&problem));
            }
            Err(e) => out.problems.push(format!(
                "{}: {status} at the bank, not reported: {e}",
                w.run
            )),
        }
    }
    Ok(())
}

/// The order that carried `w`'s file: by its SHA-256, or by the order id the lost answer
/// named when the bank reports no digest for it.
fn lookup<'p>(protocol: &'p Protocol, w: &Waiting) -> Option<Order<'p>> {
    let digest = hex32(&w.digest);
    digest.and_then(|d| protocol.find_digest(&d)).or_else(|| {
        let id: OrderId = w.order_id.as_deref()?.parse().ok()?;
        protocol
            .order(&id)
            .filter(|o| o.digest().is_none() && o.btf() == order_type(&w.kind))
    })
}

fn hex32(hex: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if hex.len() != 64 {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Bring every new file of each order type in `downloads` to kontod.
///
/// # Errors
///
/// kontod unavailable: the download in hand is not acknowledged, and the bank delivers it
/// again.
pub fn downloads<T: Transport>(
    bank: &mut Client<T>,
    konto: &Konto,
    (downloads, dir, stamp): (&[(String, Btf)], &Path, &str),
    out: &mut Report,
) -> Result<(), Unavailable> {
    for (name, btf) in downloads {
        for _ in 0..MAX_DOWNLOADS {
            let got = match bank.download(btf) {
                Ok(Some(got)) => got,
                Ok(None) => break,
                Err(e) => {
                    out.problems.push(format!("download {name}: {e}"));
                    break;
                }
            };
            let files = got
                .files()
                .map(|f| {
                    f.into_iter()
                        .map(|f| f.data.into_owned())
                        .collect::<Vec<_>>()
                })
                .map_err(|e| e.to_string());
            let files = match files {
                Ok(files) => files,
                Err(why) => {
                    tracing::error!(order_type = %name, "kept whole in the quarantine: {why}");
                    match quarantine(
                        dir,
                        (stamp, name, out.quarantined),
                        &got.data,
                        &json!({ "detail": why }),
                    ) {
                        Ok(_) => out.quarantined += 1,
                        Err(e) => {
                            out.problems
                                .push(format!("download {name}: the quarantine: {e}"));
                            let _ = got.reject();
                            return Ok(());
                        }
                    }
                    acknowledge(got, name, out);
                    continue;
                }
            };
            for xml in files {
                match konto.deliver(&xml) {
                    Ok(Answer::Done(_)) => out.delivered += 1,
                    Ok(Answer::Refused { status, problem }) => {
                        tracing::error!(order_type = %name, status, "kontod refused a file: {}", summary(&problem));
                        if let Err(e) =
                            quarantine(dir, (stamp, name, out.quarantined), &xml, &problem)
                        {
                            out.problems
                                .push(format!("download {name}: the quarantine: {e}"));
                            let _ = got.reject();
                            return Ok(());
                        }
                        out.quarantined += 1;
                    }
                    Err(e) => {
                        let _ = got.reject();
                        return Err(e);
                    }
                }
            }
            acknowledge(got, name, out);
        }
    }
    Ok(())
}

fn acknowledge<T: Transport>(got: ebics_kit::Downloaded<'_, T>, name: &str, out: &mut Report) {
    match got.acknowledge() {
        Ok(()) => out.acknowledged += 1,
        // kontod has every file; the bank delivers them again, which books nothing twice.
        Err(e) => out.problems.push(format!("acknowledge {name}: {e}")),
    }
}

/// One pass: uploads first, since a cut-off may be near, then the uncertain runs, then
/// downloads. `stamp` names the pass's quarantined files.
pub fn once<T: Transport>(
    bank: &mut Client<T>,
    konto: &Konto,
    (downloads_of, dir, stamp): (&[(String, Btf)], &Path, &str),
) -> Report {
    let mut out = Report::default();
    if let Err(e) = uploads(bank, konto, &mut out) {
        out.problems.push(e.to_string());
    }
    if let Err(e) = settle(bank, konto, &mut out) {
        out.problems.push(e.to_string());
    }
    if let Err(e) = downloads(bank, konto, (downloads_of, dir, stamp), &mut out) {
        out.problems.push(e.to_string());
    }
    out
}

/// One line per check of `ebicsd check`: what holds, and whether it does.
pub fn check<T: Transport>(
    bank: &mut Client<T>,
    konto: &Konto,
    downloads_of: &[(String, Btf)],
) -> Vec<(bool, String)> {
    let mut lines = Vec::new();
    match bank.refresh_rights() {
        Ok(rights) => {
            let rights = rights.clone();
            for (what, order, b) in [
                ("upload", "BTU", btf::de::SDD_CORE),
                ("upload", "BTU", btf::de::SCT),
            ] {
                lines.push((rights.permits(order, &b), format!("bank: {what} {b}")));
            }
            for (name, b) in downloads_of {
                lines.push((
                    rights.permits("BTD", b),
                    format!("bank: download {name} ({b})"),
                ));
            }
        }
        Err(e) => lines.push((false, format!("bank: {e}"))),
    }
    match konto.outbox("open") {
        Ok(open) => lines.push((
            true,
            format!("kontod: the outbox answers ({} open)", open.len()),
        )),
        Err(e) => lines.push((false, e.to_string())),
    }
    lines
}
