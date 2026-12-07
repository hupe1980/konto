//! Assembling a bill request from what konto holds: the account's charges, the producers'
//! sections and the payments with an open amount.

use konto_core::{AccountId, CreditorId, Period, Refusal, RefusalKind, day};
use time::Date;

use crate::charge::{Charge, PaymentReceived, Section};
use crate::party::{Buyer, Seller};
use crate::request::{BillRequest, PrecedingInvoice, Scope};

/// The bill request of `account` for `period`, of one [`Scope`].
///
/// - Charges: those of the account and scope that a bill for `period` takes
///   ([`Charge::billable_in`]); the others wait for a later document.
/// - Sections: those the taken charges name, as the producers last delivered them.
/// - Payments: those of the account dated before the period's end, each with the amount
///   still open (the caller passes them with that amount).
/// - Parties: the creditor's seller profile and the account holder, copied in.
/// - Preceding: the earlier bills the taken corrections correct, as the caller resolved them.
///
/// # Errors
///
/// [`RefusalKind::EmptySection`] when no charge falls into the period;
/// [`RefusalKind::UnknownSection`] when a taken charge names a section no producer delivered.
#[expect(
    clippy::too_many_arguments,
    reason = "a bill request has exactly these parts"
)]
pub fn assemble(
    account: &AccountId,
    creditor: &CreditorId,
    period: Period,
    issue_date: Date,
    due_date: Date,
    parties: (&Seller, &Buyer),
    charges: &[Charge],
    sections: &[Section],
    payments: &[PaymentReceived],
    (scope, preceding): (Scope, &[PrecedingInvoice]),
) -> Result<BillRequest, Refusal> {
    let mut taken: Vec<Charge> = charges
        .iter()
        .filter(|c| {
            &c.account == account
                && &c.creditor == creditor
                && c.billable_in(period)
                && Scope::of(&c.vat) == scope
        })
        .cloned()
        .collect();
    if taken.is_empty() {
        return Err(Refusal::new(
            RefusalKind::EmptySection,
            format!(
                "Für {account} liegen zwischen {} und {} keine Positionen vor.",
                day::format(period.start()),
                day::format(period.end())
            ),
        ));
    }
    taken.sort_by(|a, b| a.id.cmp(&b.id));
    let mut used = Vec::new();
    for charge in &taken {
        if used.iter().any(|s: &Section| s.key == charge.section) {
            continue;
        }
        let section = sections
            .iter()
            .find(|s| s.key == charge.section)
            .ok_or_else(|| {
                Refusal::new(
                    RefusalKind::UnknownSection,
                    format!(
                        "Der Abschnitt {} der Position {} wurde von keinem Erzeuger geliefert.",
                        charge.section, charge.id
                    ),
                )
                .about(charge.section.as_str())
            })?;
        used.push(section.clone());
    }
    let mut prepaid: Vec<PaymentReceived> = payments
        .iter()
        .filter(|p| &p.account == account && &p.creditor == creditor && p.date < period.end())
        .cloned()
        .collect();
    prepaid.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(BillRequest {
        account: account.clone(),
        creditor: creditor.clone(),
        currency: "EUR".to_owned(),
        period,
        issue_date,
        due_date,
        seller: parties.0.clone(),
        buyer: parties.1.clone(),
        sections: used,
        charges: taken,
        payments: prepaid,
        preceding: preceding.to_vec(),
        self_billing: None,
    })
}
