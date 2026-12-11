//! `konto`: check, render and compare konto bills from the command line.
//!
//! Every command reads a sealed bill as JSON from a file or from `-` (stdin): the bill
//! itself, or kontod's answer to `GET /v1/bills/{number}`. Exit codes: 0 when a bill holds,
//! 1 when it differs, 2 when the input cannot be read or the command cannot run.

#![forbid(unsafe_code)]

use std::io::{IsTerminal as _, Read as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use konto_bill::{
    Bill, BillRequest, Evidence, Explanation, InvoiceNumber, Verdict, explain_line, recompute,
    seal, variance,
};
use konto_core::{Refusal, RefusalKind, jcs};
use konto_render::Syntax;

/// Check, render and compare konto bills.
#[derive(Parser)]
#[command(name = "konto", version, about, long_about = None, propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Recompute a bill from its own inputs: „Stimmt auf den Cent.“ or the first difference.
    Check {
        /// The bill as JSON, or `-` for stdin.
        bill: PathBuf,
        /// Also follow a line through its evidence: kontod's answer to
        /// `GET /v1/bills/{number}/evidence/{charge}`. Give it once per line.
        #[arg(long, value_name = "FILE")]
        evidence: Vec<PathBuf>,
        /// Print the verdict as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Write a bill as PDF (with the XRechnung embedded), XRechnung or HTML.
    Render {
        /// The bill as JSON, or `-` for stdin.
        bill: PathBuf,
        /// The document to write.
        #[arg(long, short, value_enum, default_value_t = Format::Pdf)]
        format: Format,
        /// Write to this file instead of stdout.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Explain what changed between two bills of the same account: „Was hat sich geändert?“.
    Diff {
        /// The older bill.
        older: PathBuf,
        /// The newer bill.
        newer: PathBuf,
        /// Print the full variance as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print a sealed example bill (a household with electricity, broadband and water).
    Example {
        /// Without the SEPA mandate, so the customer pays by transfer and the PDF carries a
        /// GiroCode.
        #[arg(long)]
        transfer: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    /// PDF/A-3b and PDF/UA-1 with the XRechnung embedded (ZUGFeRD).
    Pdf,
    /// XRechnung 3.0, UN/CEFACT CII.
    Cii,
    /// XRechnung 3.0, OASIS UBL.
    Ubl,
    /// The German bill as HTML.
    Html,
}

/// What a command could not do, said once on stderr.
struct Failure(String);

impl<E: std::fmt::Display> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "a command-line tool reads the files it is given"
)]
fn read(path: &PathBuf) -> Result<Vec<u8>, Failure> {
    if path.as_os_str() == "-" {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes)?;
        return Ok(bytes);
    }
    std::fs::read(path).map_err(|e| Failure(format!("{}: {e}", path.display())))
}

/// A bill from JSON: the bill itself, or kontod's `{bill, verdict, …}`.
fn bill(path: &PathBuf) -> Result<Bill, Failure> {
    let mut value: serde_json::Value = serde_json::from_slice(&read(path)?)
        .map_err(|e| Failure(format!("{}: not JSON: {e}", path.display())))?;
    if let Some(inner) = value.get_mut("bill") {
        value = inner.take();
    }
    serde_json::from_value(value)
        .map_err(|e| Failure(format!("{}: not a konto bill: {e}", path.display())))
}

/// The line of `bill` that `file` is the evidence of, followed down to its intervals. The
/// digest says which line that is, so the file needs no name.
fn follow(bill: &Bill, file: &PathBuf) -> Result<Result<Explanation, Refusal>, Failure> {
    let evidence: Evidence = serde_json::from_slice(&read(file)?)
        .map_err(|e| Failure(format!("{}: not evidence: {e}", file.display())))?;
    let line = jcs::digest(&evidence.document).and_then(|digest| {
        bill.request
            .charges
            .iter()
            .find(|c| c.evidence == digest)
            .ok_or_else(|| {
                Refusal::new(
                    RefusalKind::EvidenceForeign,
                    format!(
                        "{} gehört zu keiner Position dieser Rechnung.",
                        file.display()
                    ),
                )
            })
    });
    Ok(line.and_then(|charge| explain_line(bill, &charge.id, &evidence)))
}

#[expect(
    clippy::disallowed_methods,
    reason = "a command-line tool writes where it is told"
)]
fn write(output: Option<&PathBuf>, bytes: &[u8], binary: bool) -> Result<(), Failure> {
    match output {
        Some(path) => {
            std::fs::write(path, bytes).map_err(|e| Failure(format!("{}: {e}", path.display())))
        }
        None if binary && std::io::stdout().is_terminal() => Err(Failure(
            "a PDF is binary: redirect it (> rechnung.pdf) or use --output".into(),
        )),
        None => Ok(std::io::stdout().write_all(bytes)?),
    }
}

fn example(transfer: bool) -> Result<Bill, Failure> {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../data/household.json"))?;
    let mut request: BillRequest = serde_json::from_value(fixture["request"].clone())?;
    if transfer {
        request.buyer.mandate = None;
    }
    let number = |sequence| InvoiceNumber {
        series: "R-2027".into(),
        sequence,
    };
    seal(&request, number(42), Some(&number(41))).map_err(|r| Failure(r.message))
}

fn run(cli: Cli) -> Result<ExitCode, Failure> {
    match cli.command {
        Command::Check {
            bill: path,
            evidence,
            json,
        } => {
            let bill = bill(&path)?;
            let verdict = recompute(&bill);
            let lines = evidence
                .iter()
                .map(|file| follow(&bill, file))
                .collect::<Result<Vec<_>, _>>()?;
            let matches = verdict == Verdict::Matches && lines.iter().all(Result::is_ok);
            if json {
                let lines: Vec<_> = lines
                    .iter()
                    .map(|line| match line {
                        Ok(e) => serde_json::json!({ "matches": true, "message": e.message, "explanation": e }),
                        Err(r) => serde_json::json!({ "matches": false, "message": r.message, "refusal": r }),
                    })
                    .collect();
                let mut out = serde_json::json!({ "matches": matches, "message": verdict.message_de(), "verdict": verdict });
                if !lines.is_empty() {
                    out["evidence"] = lines.into();
                }
                println!("{out}");
            } else {
                println!("{}", verdict.message_de());
                for line in &lines {
                    match line {
                        Ok(e) => println!("{}: {}", e.charge, e.message),
                        Err(r) => println!("{}", r.message),
                    }
                }
            }
            Ok(if matches {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Command::Render {
            bill: path,
            format,
            output,
        } => {
            let bill = bill(&path)?;
            let refused = |r: konto_core::Refusal| Failure(r.message);
            let bytes = match format {
                Format::Pdf => konto_render::pdf(&bill, None).map_err(refused)?,
                Format::Cii => konto_render::xrechnung(&bill, Syntax::Cii)
                    .map_err(refused)?
                    .into_bytes(),
                Format::Ubl => konto_render::xrechnung(&bill, Syntax::Ubl)
                    .map_err(refused)?
                    .into_bytes(),
                Format::Html => konto_render::html(&bill, None).into_bytes(),
            };
            write(output.as_ref(), &bytes, matches!(format, Format::Pdf))?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Diff { older, newer, json } => {
            let change =
                variance(&bill(&older)?, &bill(&newer)?).map_err(|r| Failure(r.message))?;
            if json {
                println!("{}", serde_json::to_string(&change)?);
            } else {
                println!("{}", change.summary_de());
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Example { transfer } => {
            println!("{}", serde_json::to_string(&example(transfer)?)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(Failure(message)) => {
            eprintln!("konto: {message}");
            ExitCode::from(2)
        }
    }
}
