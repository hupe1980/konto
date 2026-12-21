//! # konto-bill
//!
//! The bill that proves itself.
//!
//! - [`preview`] and [`seal`] compose one bill per contract account and creditor from rated
//!   charges, producer sections and payments received. VAT is derived once per group and
//!   every amount rounded once, by the `billing` crate. Sealing takes the next number of a
//!   gapless series.
//! - [`recompute`] (Nachrechnen) recomputes a bill from its own inputs anywhere, also in a
//!   browser, and names the first line, group or total that differs.
//! - [`variance`] explains the change between two bills as effects (quantity, price,
//!   period, new, ended, correction) that sum exactly, with a German summary.
//! - [`review_seal`] and [`confirm_seal`] put sealing behind review-then-confirm.
//! - [`assemble`] builds the bill request of an account and period from held charges,
//!   sections and open payments; [`Charge::validate`] checks a charge on its own.
//! - [`Line`] follows a charge through its corrections: their positions, the Storno, and
//!   the refusal of one that crosses zero or changes the price while the line stands.
//!
//! konto places the producers' sections and never edits them; it learns no sector law.
//! The crate is sans I/O: dates, numbers and keys are inputs.
//!
//! ```
//! # use konto_bill::*;
//! # fn request() -> BillRequest { serde_json::from_str(include_str!("../tests/fixtures/household.json"))
//! #     .map(|f: serde_json::Value| serde_json::from_value(f["request"].clone()).unwrap()).unwrap() }
//! let bill = preview(&request())?;
//! assert_eq!(recompute(&bill), Verdict::Matches);
//! assert_eq!(recompute(&bill).message_de(), "Stimmt auf den Cent.");
//! # Ok::<(), konto_core::Refusal>(())
//! ```

#![forbid(unsafe_code)]

mod assemble;
mod bill;
mod charge;
mod compose;
mod evidence;
mod line;
mod party;
mod request;
mod variance;
mod verify;

pub use assemble::{assemble, nothing_to_bill};
pub use bill::{Bill, BillStatus, InvoiceNumber, SEAL, confirm_seal, preview, review_seal, seal};
pub use charge::{
    Charge, ChargeAmount, CorrectionKind, Exemption, Fact, PaymentReceived, Place, Section,
    VatTreatment,
};
pub use compose::{Computed, ComputedLine, SectionTotal, VatGroupTotal, compose, document};
pub use evidence::{
    DayTrace, Evidence, Explanation, Factor, FactorHead, Interval, MAX_FACTORS, MAX_INTERVALS,
    MAX_RULE, Previous, Prices, Trace, explain, explain_line,
};
pub use konto_core::TextBlock;
pub use line::{Line, MAX_CORRECTIONS, Step};
pub use party::{Address, Buyer, Contact, SelfBilling, Seller};
pub use request::{
    BillRequest, MAX_CHARGES, MAX_PAYMENTS, MAX_PRECEDING, MAX_SECTIONS, MAX_TEXT,
    PrecedingInvoice, Scope,
};
pub use variance::{Effect, EffectKind, SectionVariance, Variance, variance};
pub use verify::{Difference, Verdict, recompute};
