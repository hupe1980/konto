//! The GiroCode: an EPC QR code a banking app reads to fill in a SEPA credit transfer.
//!
//! The payload follows the EPC guideline, version 002 (BIC optional), UTF-8, with the bill
//! number as unstructured remittance. Error correction level M, as the guideline asks, and
//! the four-module quiet zone of ISO/IEC 18004.

use std::fmt::Write as _;

use konto_bill::Bill;
use qrcodegen::{QrCode, QrCodeEcc};
use rust_decimal::Decimal;

use crate::view::{number, pays_by_transfer};

const QUIET_ZONE: i32 = 4;

/// The GiroCode payload of a sealed bill paid by transfer with an amount payable; `None`
/// for a direct debit, a Guthaben, a settled bill or a preview.
#[must_use]
pub fn girocode(bill: &Bill) -> Option<String> {
    let r = &bill.request;
    let payable = bill.computed.payable;
    if bill.number().is_none() || !pays_by_transfer(bill) || payable <= Decimal::ZERO {
        return None;
    }
    let name: String = r.seller.name.chars().take(70).collect();
    let iban: String = r
        .seller
        .iban
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let amount = payable.round_dp(2);
    Some(format!(
        "BCD\n002\n1\nSCT\n\n{name}\n{iban}\nEUR{amount:.2}\n\n\n{}",
        number(bill)
    ))
}

/// The SVG of a QR code encoding `text`, or `None` if it does not fit a symbol.
pub(crate) fn svg(text: &str) -> Option<String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let dim = size + 2 * QUIET_ZONE;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if code.get_module(x, y) {
                let _ = write!(path, "M{},{}h1v1h-1z", x + QUIET_ZONE, y + QUIET_ZONE);
            }
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {dim} {dim}\" shape-rendering=\"crispEdges\"><rect width=\"{dim}\" height=\"{dim}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}
