//! # konto-render
//!
//! A sealed bill, rendered from one computation and one view:
//!
//! - [`xrechnung`] writes the EN 16931 e-invoice under XRechnung 3.0, in CII or UBL, and only
//!   after the invoice passed every rule of the profile; [`invoice`] is the model behind it.
//! - [`pdf`] typesets the bill as one file that is PDF/A-3b (archivable) and PDF/UA-1
//!   (tagged, accessible), with the same validated XRechnung embedded as ZUGFeRD and, for a
//!   transfer, a [`girocode`] a banking app reads.
//! - [`html`] renders the German bill a person reads: amount, due date and payment first,
//!   then what changed, the sections, VAT and totals, and how to recompute it; accessible,
//!   responsive, print-ready, without script, every foreign text escaped.
//! - [`notice`] is the German subject and text of the message that carries the bill.
//!
//! [`view`] is what all of them say, so the forms cannot disagree. Pure: a bill in, bytes
//! out; the typesetter sees only its template and the view as data.

#![forbid(unsafe_code)]

mod einvoice;
mod html;
mod notice;
mod pdf;
mod qr;
mod view;

pub use einvoice::{
    EinvoiceProfile, MAX_LINE_NOTE, Syntax, einvoice_profile, invoice, is_xrechnung, peppol,
    xrechnung,
};
pub use html::{escape, html};
pub use notice::{Notice, notice};
pub use pdf::{pdf, pdf_text};
pub use qr::girocode;
pub use view::{Due, Line, LineLabel, Party, Row, Section, View, label, labels, title, view};
