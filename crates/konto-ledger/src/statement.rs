//! Kontoauszug: one timeline per account with a running balance.

use std::cmp::Ordering;
use std::fmt::Write as _;

use doubleentry::prelude::{BalanceQuery, EUR, Side};
use konto_core::{AccountId, Refusal, format_date_de, format_eur, format_eur_signed};
use rust_decimal::Decimal;
use serde::Serialize;
use time::Date;

use crate::books::{Books, decimal, ledger};

/// What an entry on the account is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// A sealed bill.
    Bill,
    /// An invoice another system sealed and sent, or its cancellation: konto holds no document.
    Receivable,
    /// A payment received, a direct debit, or its return.
    Payment,
    /// A credit paid out by transfer, or its return.
    Payout,
    /// Any other booking.
    Booking,
}

/// One entry on the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementLine {
    /// The booking date.
    #[serde(with = "konto_core::day")]
    pub date: Date,
    /// What it is.
    pub kind: EntryKind,
    /// The bill number or payment id, so a client can open it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// What it was, in German.
    pub text_de: String,
    /// Positive raises what the customer owes, negative lowers it.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// What the customer owes after this line; negative is a Guthaben.
    #[serde(with = "rust_decimal::serde::str")]
    pub balance: Decimal,
    /// The payment received, while it can be taken back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment: Option<String>,
}

/// An account's statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Statement {
    /// Every entry, in date order.
    pub lines: Vec<StatementLine>,
    /// The balance after the last line.
    #[serde(with = "rust_decimal::serde::str")]
    pub closing: Decimal,
    /// „Offen 27,71 €“, „Guthaben 10,00 €“ or „Ausgeglichen“.
    pub closing_de: String,
}

impl Statement {
    /// The statement as German text lines, as a portal or letter shows them.
    #[must_use]
    pub fn render_de(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            let _ = writeln!(
                out,
                "{}  {}  {}  {}",
                format_date_de(line.date),
                line.text_de,
                format_eur_signed(line.amount),
                format_eur(line.balance)
            );
        }
        out.push_str(&self.closing_de);
        out
    }
}

/// „Offen 27,71 €“, „Guthaben 10,00 €“ or „Ausgeglichen“.
#[must_use]
pub fn balance_de(closing: Decimal) -> String {
    match closing.cmp(&Decimal::ZERO) {
        Ordering::Greater => format!("Offen {}", format_eur(closing)),
        Ordering::Less => format!("Guthaben {}", format_eur(-closing)),
        Ordering::Equal => "Ausgeglichen".to_owned(),
    }
}

impl Books {
    /// The statement of `account`: one line per entry, postings of an entry summed.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn statement(&self, account: &AccountId) -> Result<Statement, Refusal> {
        let path = Self::receivable_path(account);
        if self.journal().account(path.as_str()).is_none() {
            return Ok(Statement {
                lines: vec![],
                closing: Decimal::ZERO,
                closing_de: balance_de(Decimal::ZERO),
            });
        }
        let statement = self
            .journal()
            .statement(path.as_str(), EUR, &BalanceQuery::all())
            .map_err(|e| ledger(&e))?;
        let mut lines: Vec<StatementLine> = Vec::new();
        let mut last_entry = None;
        let mut balance = Decimal::ZERO;
        for line in statement.lines {
            let signed = match line.side {
                Side::Debit => decimal(line.amount),
                Side::Credit => -decimal(line.amount),
            };
            balance += signed;
            if last_entry == Some(line.entry)
                && let Some(previous) = lines.last_mut()
            {
                previous.amount += signed;
                previous.balance = balance;
                continue;
            }
            last_entry = Some(line.entry);
            let record = self.journal().entry(line.entry);
            let parts = record.as_ref().map(doubleentry::EntryRecord::parts);
            let kind = parts
                .and_then(|p| p.kind.as_ref())
                .map(|k| k.as_str().to_owned())
                .unwrap_or_default();
            let dim = |axis: &str| {
                parts
                    .and_then(|p| p.postings.get(usize::from(line.posting)))
                    .and_then(|p| {
                        p.dimensions
                            .iter()
                            .find(|(a, _)| a.as_str() == axis)
                            .map(|(_, v)| v.as_str().to_owned())
                    })
            };
            let (entry_kind, reference, text_de) = describe(&kind, dim);
            let payment = reference.clone().filter(|id| {
                kind == "payment"
                    && self
                        .journal()
                        .entry_by_key(format!("payment-return/{id}"))
                        .is_none()
            });
            let kind = entry_kind;
            lines.push(StatementLine {
                payment,
                date: line.booking_date,
                kind,
                reference,
                text_de,
                amount: signed,
                balance,
            });
        }
        Ok(Statement {
            lines,
            closing: balance,
            closing_de: balance_de(balance),
        })
    }
}

/// The kind, reference and German text of a statement line, from its entry's kind and the
/// dimensions `dim` reads from its posting.
fn describe(
    kind: &str,
    dim: impl Fn(&str) -> Option<String>,
) -> (EntryKind, Option<String>, String) {
    match kind {
        "gutschrift" => {
            let bill = dim("bill");
            let text = format!("Gutschrift {}", bill.as_deref().unwrap_or_default());
            (EntryKind::Bill, bill, text)
        }
        "bill" | "statement" => {
            let bill = dim("bill");
            let title = if kind == "bill" {
                "Rechnung"
            } else {
                "Aufstellung"
            };
            let text = format!("{title} {}", bill.as_deref().unwrap_or_default());
            (EntryKind::Bill, bill, text)
        }
        "receivable" => {
            let bill = dim("bill");
            let text = format!(
                "Rechnung {}, gesondert zugestellt",
                bill.as_deref().unwrap_or_default()
            );
            (EntryKind::Receivable, bill, text)
        }
        "cancellation" => {
            let bill = dim("bill");
            let text = format!(
                "Storno {} zur Rechnung {}, gesondert zugestellt",
                bill.as_deref().unwrap_or_default(),
                dim("cancels").unwrap_or_default()
            );
            (EntryKind::Receivable, bill, text)
        }
        "payment" => {
            let payment = dim("payment");
            let text = dim("text").map_or_else(
                || format!("Zahlung {}", payment.as_deref().unwrap_or_default()),
                |t| format!("Zahlung: {t}"),
            );
            (EntryKind::Payment, payment, text)
        }
        "payout" => {
            let id = dim("payout");
            let text = format!("Auszahlung {}", id.as_deref().unwrap_or_default());
            (EntryKind::Payout, id, text)
        }
        "payout-return" => {
            let id = dim("payout-return");
            let text = format!(
                "Auszahlung {} zurückgekommen",
                id.as_deref().unwrap_or_default()
            );
            (EntryKind::Payout, id, text)
        }
        "debit" => {
            let id = dim("debit");
            let text = format!("Lastschrift {}", id.as_deref().unwrap_or_default());
            (EntryKind::Payment, id, text)
        }
        "debit-return" => {
            let id = dim("returned");
            let reason = dim("reason").map(|c| konto_core::reason_label(&c));
            let text = format!(
                "Rücklastschrift {}{}",
                id.as_deref().unwrap_or_default(),
                reason.map(|r| format!(": {r}")).unwrap_or_default()
            );
            (EntryKind::Payment, id, text)
        }
        "payment-return" => {
            let id = dim("payment-return");
            let why = dim("text").or_else(|| dim("reason").map(|c| konto_core::reason_label(&c)));
            let text = format!(
                "Zahlung {} zurückgebucht{}",
                id.as_deref().unwrap_or_default(),
                why.map(|r| format!(": {r}")).unwrap_or_default()
            );
            (EntryKind::Payment, id, text)
        }
        "import" => (
            EntryKind::Booking,
            dim("import"),
            "Übernommene offene Posten".to_owned(),
        ),
        _ => (EntryKind::Booking, None, "Buchung".to_owned()),
    }
}
