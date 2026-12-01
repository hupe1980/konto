//! The message that carries a bill: a German subject and a short plain text.

use konto_bill::Bill;
use konto_core::format_date_de;
use serde::Serialize;

use crate::view::view;

/// Subject and text of the message that carries the bill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    /// „Ihre Rechnung R-2027-000001“, or the title of a statement.
    pub subject: String,
    /// The body, plain text.
    pub text: String,
}

/// The notice for a bill, drawn from the same view as the bill itself.
#[must_use]
pub fn notice(bill: &Bill) -> Notice {
    let r = &bill.request;
    let v = view(bill, None);
    let last = r.period.end().previous_day().unwrap_or(r.period.end());
    let due = match &v.due.amount {
        Some(amount) => format!("{}: {amount}", v.due.label),
        None => v.due.label.clone(),
    };
    let text = format!(
        "Guten Tag {},\n\nanbei erhalten Sie Ihre {} {} vom {} für den Zeitraum {} bis {}.\n\n{due}\n{}\n\nDas PDF im Anhang enthält die elektronische Fassung zum automatischen Einlesen und lässt sich auf den Cent nachrechnen.\n\n{}\n\nFreundliche Grüße\n{}\n",
        r.buyer.name,
        v.title,
        v.number,
        format_date_de(r.issue_date),
        format_date_de(r.period.start()),
        format_date_de(last),
        v.due.lines.join("\n"),
        v.contact,
        r.seller.name,
    );
    Notice {
        subject: format!("Ihre {} {}", v.title, v.number),
        text,
    }
}
