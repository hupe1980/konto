//! Sealing and previewing, the bill digest, and review-then-confirm for sealing.

use core::fmt;
use std::borrow::Cow;

use konto_core::{
    Canon, Confirmation, Current, Digest, Read, Refusal, RefusalKind, Review, ReviewId, ReviewKey,
    confirm,
};
use serde::{Deserialize, Serialize};

use crate::charge::ChargeAmount;
use crate::compose::{Computed, compose};
use crate::request::BillRequest;

/// An invoice number: a series prefix and a sequence, shown as `R-2027-000042`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvoiceNumber {
    /// The series prefix, such as `R-2027`.
    pub series: String,
    /// The sequence within the series, from 1.
    pub sequence: u64,
}

impl fmt::Display for InvoiceNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{:06}", self.series, self.sequence)
    }
}

impl InvoiceNumber {
    /// The number that follows this one in its series.
    #[must_use]
    pub fn next(&self) -> Option<Self> {
        Some(Self {
            series: self.series.clone(),
            sequence: self.sequence.checked_add(1)?,
        })
    }
}

/// Whether a bill is issued or only previewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BillStatus {
    /// Issued under a number.
    Sealed {
        /// Its invoice number.
        number: InvoiceNumber,
    },
    /// Computed exactly like a sealed bill, but not issued.
    Preview,
}

/// A bill: its inputs, everything derived from them, and the digest over both.
///
/// Built only by [`seal`] and [`preview`]. Anyone holding one can [`crate::recompute`] it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bill {
    /// Sealed or preview.
    pub status: BillStatus,
    /// The inputs.
    pub request: BillRequest,
    /// What konto derived.
    pub computed: Computed,
    /// SHA-256 over the canonical encoding of status, inputs and results.
    pub digest: Digest,
}

impl Bill {
    /// Its number, if sealed.
    #[must_use]
    pub fn number(&self) -> Option<&InvoiceNumber> {
        match &self.status {
            BillStatus::Sealed { number } => Some(number),
            BillStatus::Preview => None,
        }
    }

    /// Whether it states charges not subject to VAT only: then it is no invoice of a supply
    /// but a statement of those charges, without VAT identifiers.
    #[must_use]
    pub fn out_of_scope(&self) -> bool {
        self.request
            .charges
            .iter()
            .all(|c| matches!(c.vat, crate::VatTreatment::OutOfScope { .. }))
    }

    /// Whether the bill is a Gutschrift: the creditor self-bills the holder's supply.
    #[must_use]
    pub const fn self_billed(&self) -> bool {
        self.request.self_billing.is_some()
    }

    /// The bill with the signs its reader expects. A Gutschrift is booked as what the creditor
    /// owes, so its amounts are negative; its reader, the generator, sees what they receive.
    /// The digest stays the sealed bill's, so only the original recomputes.
    #[must_use]
    pub fn as_read(&self) -> Cow<'_, Self> {
        if !self.self_billed() {
            return Cow::Borrowed(self);
        }
        let mut request = self.request.clone();
        for charge in &mut request.charges {
            match &mut charge.amount {
                ChargeAmount::Metered { quantity, .. } => *quantity = turned(*quantity),
                ChargeAmount::Fixed { amount } => *amount = turned(*amount),
            }
        }
        compose(&request).map_or(Cow::Borrowed(self), |computed| {
            Cow::Owned(Self {
                request,
                computed,
                ..self.clone()
            })
        })
    }
}

/// The value with its sign turned; zero has none, so it never reads „−0“.
pub(crate) fn turned(value: rust_decimal::Decimal) -> rust_decimal::Decimal {
    if value.is_zero() { value.abs() } else { -value }
}

fn encode_request(c: &mut Canon, request: &BillRequest) {
    c.text(request.account.as_str())
        .text(request.creditor.as_str())
        .text(&request.currency)
        .period(&request.period)
        .date(request.issue_date)
        .date(request.due_date);
    request.seller.encode(c);
    request.buyer.encode(c);
    let mut sections: Vec<_> = request.sections.iter().collect();
    sections.sort_by(|a, b| a.key.cmp(&b.key));
    c.len(sections.len());
    for section in sections {
        section.encode(c);
    }
    let mut charges: Vec<_> = request.charges.iter().collect();
    charges.sort_by(|a, b| a.id.cmp(&b.id));
    c.len(charges.len());
    for charge in &charges {
        charge.encode(c);
    }
    let mut payments: Vec<_> = request.payments.iter().collect();
    payments.sort_by(|a, b| a.id.cmp(&b.id));
    c.len(payments.len());
    for payment in payments {
        payment.encode(c);
    }
    c.len(request.preceding.len());
    for p in &request.preceding {
        c.text(&p.number.to_string()).date(p.issue_date);
        c.len(p.charges.len());
        for id in &p.charges {
            c.text(id.as_str());
        }
    }
    // Appended only when present, each under its own label, so every bill without them
    // keeps its digest.
    if let Some(agreement) = &request.self_billing {
        agreement.encode(c);
    }
    // konto's word on each correction: its place in its line and whether it is the Storno.
    let corrections: Vec<_> = charges.iter().filter(|c| c.is_correction()).collect();
    if !corrections.is_empty() {
        c.text("corrections").len(corrections.len());
        for charge in corrections {
            c.text(charge.id.as_str())
                .u32(charge.position.unwrap_or_default())
                .tag(u8::from(charge.reversal));
        }
    }
    encode_charges_end(c, request);
}

/// Appended last and only when present, so every bill without it keeps its digest.
fn encode_charges_end(c: &mut Canon, request: &BillRequest) {
    if let Some(end) = request.charges_end {
        c.text("charges_end").date(end);
    }
}

fn encode_computed(c: &mut Canon, computed: &Computed) {
    c.len(computed.sections.len());
    for section in &computed.sections {
        c.text(section.key.as_str()).decimal(section.net);
        c.len(section.lines.len());
        for line in &section.lines {
            c.text(line.charge.as_str())
                .digest_value(&line.revision)
                .decimal(line.net)
                .tag(u8::from(line.correction));
            // Appended only when present, as is a group's: a bill without end prices keeps its
            // digest. The next line starts with a length, whose first byte is always zero.
            if let Some(gross) = line.gross {
                c.tag(1).decimal(gross);
            }
        }
    }
    c.len(computed.vat_groups.len());
    for group in &computed.vat_groups {
        c.text(&group.category)
            .decimal(group.rate)
            .decimal(group.base)
            .decimal(group.tax);
        if let Some(gross) = group.gross {
            c.tag(1).decimal(gross);
        }
    }
    c.decimal(computed.net_total)
        .decimal(computed.vat_total)
        .decimal(computed.gross_total)
        .decimal(computed.prepaid)
        .decimal(computed.payable);
}

/// The digest of a bill's status, inputs and results.
#[must_use]
pub(crate) fn digest(status: &BillStatus, request: &BillRequest, computed: &Computed) -> Digest {
    let mut c = match status {
        BillStatus::Sealed { number } => {
            let mut c = Canon::new("konto/bill/v1");
            c.text(&number.series).u64(number.sequence);
            c
        }
        BillStatus::Preview => Canon::new("konto/preview/v1"),
    };
    encode_request(&mut c, request);
    encode_computed(&mut c, computed);
    c.digest()
}

/// Compute the bill without issuing it: same function, no number, its own digest domain.
///
/// # Errors
///
/// The first rule the request breaks.
pub fn preview(request: &BillRequest) -> Result<Bill, Refusal> {
    let computed = compose(request)?;
    let status = BillStatus::Preview;
    let digest = digest(&status, request, &computed);
    Ok(Bill {
        status,
        request: request.clone(),
        computed,
        digest,
    })
}

fn check_number(number: &InvoiceNumber, previous: Option<&InvoiceNumber>) -> Result<(), Refusal> {
    let series_ok = !number.series.is_empty()
        && number.series.len() <= 32
        && !number.series.chars().any(char::is_control);
    let expected = match previous {
        None => InvoiceNumber {
            series: number.series.clone(),
            sequence: 1,
        },
        Some(p) => p.next().ok_or_else(Refusal::overflow)?,
    };
    if series_ok && *number == expected {
        return Ok(());
    }
    Err(Refusal::new(
        RefusalKind::NumberNotNext,
        format!("Die Rechnungsnummer muss {expected} sein, nicht {number}."),
    )
    .about(number.to_string()))
}

/// Issue the bill under `number`, which must directly follow `previous` in its series (the
/// first of a series is sequence 1).
///
/// # Errors
///
/// [`RefusalKind::NumberNotNext`] for a gap, a repeat or another series; otherwise the first
/// rule the request breaks.
pub fn seal(
    request: &BillRequest,
    number: InvoiceNumber,
    previous: Option<&InvoiceNumber>,
) -> Result<Bill, Refusal> {
    check_number(&number, previous)?;
    let computed = compose(request)?;
    let status = BillStatus::Sealed { number };
    let digest = digest(&status, request, &computed);
    Ok(Bill {
        status,
        request: request.clone(),
        computed,
        digest,
    })
}

/// The review action name for sealing.
pub const SEAL: &str = "seal";

fn seal_request(
    request: &BillRequest,
    number: &InvoiceNumber,
    previous: Option<&InvoiceNumber>,
) -> Digest {
    let mut c = Canon::new("konto/request/v1");
    c.text(SEAL)
        .text(request.account.as_str())
        .text(request.creditor.as_str())
        .text(&request.currency)
        .period(&request.period)
        .date(request.issue_date)
        .date(request.due_date)
        .text(&number.series)
        .u64(number.sequence);
    request.seller.encode(&mut c);
    request.buyer.encode(&mut c);
    c.option(previous, |c, p| {
        c.text(&p.series).u64(p.sequence);
    });
    let mut sections: Vec<_> = request.sections.iter().collect();
    sections.sort_by(|a, b| a.key.cmp(&b.key));
    c.len(sections.len());
    for section in sections {
        section.encode(&mut c);
    }
    if let Some(agreement) = &request.self_billing {
        agreement.encode(&mut c);
    }
    encode_charges_end(&mut c, request);
    c.digest()
}

fn reads(request: &BillRequest) -> Vec<Read> {
    request
        .charges
        .iter()
        .map(|c| Read {
            id: format!("charge:{}", c.id),
            revision: c.revision(),
        })
        .chain(request.payments.iter().map(|p| Read {
            id: format!("payment:{}", p.id),
            revision: p.revision(),
        }))
        .collect()
}

/// Review sealing: compute the bill it would issue and bind it to `actor` and every
/// charge and payment read.
///
/// # Errors
///
/// As [`seal`].
pub fn review_seal(
    key: &ReviewKey,
    id: ReviewId,
    actor: &str,
    request: &BillRequest,
    number: InvoiceNumber,
    previous: Option<&InvoiceNumber>,
) -> Result<(Review, Bill), Refusal> {
    let request_digest = seal_request(request, &number, previous);
    let bill = seal(request, number, previous)?;
    let review = Review::issue(
        key,
        id,
        actor,
        SEAL,
        request_digest,
        &reads(request),
        bill.digest,
    );
    Ok((review, bill))
}

/// Confirm a sealing review against the current inputs; on acceptance return the sealed
/// bill. `already_used` is the caller's record of this review id.
///
/// # Errors
///
/// [`Confirmation::Stale`] when an input changed or no longer composes; a refusal when
/// the review was altered, foreign, used or for another request.
pub fn confirm_seal(
    key: &ReviewKey,
    review: &Review,
    actor: &str,
    request: &BillRequest,
    number: InvoiceNumber,
    previous: Option<&InvoiceNumber>,
    already_used: bool,
) -> Result<Bill, Confirmation> {
    if !review.verify(key) {
        return Err(Confirmation::Refused(RefusalKind::ReviewNotIssuedHere));
    }
    let request_digest = seal_request(request, &number, previous);
    let reads = reads(request);
    let bill = seal(request, number, previous);
    let result = bill
        .as_ref()
        .map_or(Digest::from_bytes([0; 32]), |b| b.digest);
    let current = Current {
        actor,
        action: SEAL,
        request: request_digest,
        reads: &reads,
        result,
    };
    match confirm(key, review, &current, already_used) {
        Confirmation::Accepted => bill.map_err(|_| Confirmation::Stale),
        other => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::turned;

    #[test]
    fn a_turned_zero_has_no_sign() {
        let shown = |v: &str| turned(v.parse().unwrap()).to_string();
        assert_eq!(
            [shown("0.000"), shown("-0.000"), shown("-0.125")],
            ["0.000", "0.000", "0.125"]
        );
    }
}
