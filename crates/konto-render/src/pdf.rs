//! The PDF: PDF/A-3b and PDF/UA-1 in one file, typeset by Typst, with the bill's
//! XRechnung embedded as a ZUGFeRD hybrid invoice.
//!
//! The typesetting world serves exactly four in-memory files — the harness, the template,
//! the view as JSON and the GiroCode SVG — plus the fonts bundled with Typst. Packages,
//! the network and the file system do not exist for it. Values reach the template as JSON
//! data and are never spliced into Typst source.
//!
//! The same bill renders to the same bytes: the PDF id is the bill number and the
//! timestamp is the issue date.

use std::sync::LazyLock;

use en16931_formats::zugferd::{self, EmbedOptions};
use konto_bill::{Bill, Variance};
use konto_core::{Refusal, RefusalKind};
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration, Smart};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards, Timestamp};

use crate::einvoice::{Proof, validated};
use crate::qr::{girocode, svg};
use crate::view::view;

const TEMPLATE: &str = include_str!("../templates/bill.typ");
const HARNESS: &str = "#import \"/template.typ\": bill\n#bill(json(\"/view.json\"))\n";

struct Fonts {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut fonts = Vec::new();
    for data in typst_assets::fonts() {
        fonts.extend(Font::iter(Bytes::new(data)));
    }
    Fonts {
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::default()));

fn refuse(what: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        RefusalKind::InvalidText,
        format!("Die PDF-Rechnung ist nicht erstellbar: {what}."),
    )
}

fn id(path: &str) -> Result<FileId, Refusal> {
    let vpath = VirtualPath::new(path).map_err(|_| refuse(path))?;
    Ok(FileId::new(RootedPath::new(VirtualRoot::Project, vpath)))
}

enum Entry {
    Source(Source),
    Data(Bytes),
}

struct Sandbox {
    main: FileId,
    files: Vec<(FileId, Entry)>,
    today: Datetime,
}

impl Sandbox {
    fn new(view: String, girocode: Option<String>, today: Datetime) -> Result<Self, Refusal> {
        let main = id("/main.typ")?;
        let template = id("/template.typ")?;
        let mut files = vec![
            (main, Entry::Source(Source::new(main, HARNESS.to_owned()))),
            (
                template,
                Entry::Source(Source::new(template, TEMPLATE.to_owned())),
            ),
            (id("/view.json")?, Entry::Data(Bytes::from_string(view))),
        ];
        if let Some(svg) = girocode {
            files.push((id("/girocode.svg")?, Entry::Data(Bytes::from_string(svg))));
        }
        Ok(Self { main, files, today })
    }

    fn get(&self, file: FileId) -> Option<&Entry> {
        self.files
            .iter()
            .find(|(id, _)| *id == file)
            .map(|(_, e)| e)
    }
}

impl World for Sandbox {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &FONTS.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, file: FileId) -> FileResult<Source> {
        match self.get(file) {
            Some(Entry::Source(s)) => Ok(s.clone()),
            Some(Entry::Data(_)) => Err(FileError::NotSource),
            None => Err(missing(file)),
        }
    }
    fn file(&self, file: FileId) -> FileResult<Bytes> {
        match self.get(file) {
            Some(Entry::Source(s)) => Ok(Bytes::from_string(s.text().to_owned())),
            Some(Entry::Data(b)) => Ok(b.clone()),
            None => Err(missing(file)),
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        FONTS.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Some(self.today)
    }
}

fn missing(file: FileId) -> FileError {
    if let VirtualRoot::Package(_) = file.root() {
        return FileError::Other(Some("a bill renders without packages".into()));
    }
    FileError::NotFound(file.vpath().get_with_slash().into())
}

fn messages(diags: &[SourceDiagnostic]) -> String {
    diags
        .iter()
        .map(|d| d.message.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Typst breaks lines only where the language allows, so an unbroken run (a long
/// reference, a URL) would run off the page. Zero-width spaces give it break points. The
/// digest and the full-width footer (contact, tax ids, IBAN) stay whole, as they are meant
/// to be copied.
fn breakable(value: &mut serde_json::Value) {
    const RUN: usize = 24;
    match value {
        serde_json::Value::String(text) => {
            let mut out = String::with_capacity(text.len());
            let mut run = 0;
            for c in text.chars() {
                run = if c.is_whitespace() { 0 } else { run + 1 };
                if run > RUN {
                    out.push('\u{200b}');
                    run = 1;
                }
                out.push(c);
            }
            *text = out;
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(breakable),
        serde_json::Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if !["digest", "contact", "legal"].contains(&key.as_str()) {
                    breakable(item);
                }
            }
        }
        _ => {}
    }
}

fn compile(bill: &Bill, change: Option<&Variance>) -> Result<(PagedDocument, Datetime), Refusal> {
    let date = bill.request.issue_date;
    let today = Datetime::from_ymd(date.year(), u8::from(date.month()), date.day())
        .ok_or_else(|| refuse("Rechnungsdatum außerhalb des Bereichs"))?;
    let payload = girocode(bill);
    let qr = match &payload {
        Some(p) => Some(svg(p).ok_or_else(|| refuse("GiroCode zu lang"))?),
        None => None,
    };
    let mut shown = serde_json::to_value(view(bill, change)).map_err(refuse)?;
    breakable(&mut shown);
    shown["girocode"] = serde_json::json!(payload.is_some().then_some(true));
    shown["girocode_alt"] = serde_json::json!(
        "GiroCode: Überweisung mit Empfänger, IBAN, Betrag und Rechnungsnummer für die Banking-App"
    );
    let world = Sandbox::new(shown.to_string(), qr, today)?;
    let document = typst::compile::<PagedDocument>(&world)
        .output
        .map_err(|e| refuse(messages(&e)))?;
    Ok((document, today))
}

/// The sealed bill as a PDF that is PDF/A-3b and PDF/UA-1, with its e-invoice embedded
/// (ZUGFeRD, profile XRECHNUNG, or EN 16931 for a consumer by post). `change` adds „Was hat sich geändert?“.
///
/// # Errors
///
/// A refusal for a preview, an invoice its profile rejects (naming the rules), or a bill that
/// cannot be typeset.
pub fn pdf(bill: &Bill, change: Option<&Variance>) -> Result<Vec<u8>, Refusal> {
    let proof = validated(bill)?;
    let (document, today) = compile(bill, change)?;
    let standards = PdfStandards::new(&[PdfStandard::Ua_1, PdfStandard::A_3b])
        .map_err(|e| refuse(e.message()))?;
    let typeset = PdfOptions {
        ident: Smart::Custom(crate::view::number(bill)),
        creator: Smart::Custom(Some("konto".to_owned())),
        timestamp: Some(Timestamp::new_utc(today)),
        page_ranges: None,
        standards,
        tagged: true,
        pretty: false,
    };
    let rendered = typst_pdf::pdf(&document, &typeset).map_err(|e| refuse(messages(&e)))?;
    // The embedded file's /ModDate is the issue date (BT-2): reproducible, and no clock.
    let options = EmbedOptions::default();
    match &proof {
        Proof::XRechnung(proof) => zugferd::embed(&rendered, proof, &options),
        Proof::En16931(proof) => zugferd::embed(&rendered, proof, &options),
    }
    .map_err(|e| refuse(format!("E-Rechnung nicht einbettbar: {e}")))
}

/// The text the PDF's pages show, glyph runs joined by spaces and pages by form feeds:
/// what a reader of the PDF sees, for tests that compare it with the HTML.
///
/// # Errors
///
/// As [`pdf`], without the e-invoice check.
pub fn pdf_text(bill: &Bill) -> Result<String, Refusal> {
    let (document, _) = compile(bill, None)?;
    let mut out = String::new();
    for page in document.pages() {
        collect(&page.frame, &mut out);
        out.push('\u{c}');
    }
    Ok(out)
}

fn collect(frame: &typst::layout::Frame, out: &mut String) {
    use typst::layout::FrameItem;
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(g) => collect(&g.frame, out),
            FrameItem::Text(t) => {
                out.push_str(t.text.as_str());
                out.push(' ');
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use typst::layout::{Abs, Frame, FrameItem, Point};

    use super::*;

    /// The rightmost point any text reaches, in page coordinates.
    fn right_edge(frame: &Frame, origin: Point) -> Abs {
        frame
            .items()
            .map(|(pos, item)| match item {
                FrameItem::Group(g) => right_edge(&g.frame, origin + *pos),
                FrameItem::Text(t) => origin.x + pos.x + t.width(),
                _ => Abs::zero(),
            })
            .fold(Abs::zero(), Abs::max)
    }

    #[test]
    fn long_unbroken_texts_stay_on_the_page() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../konto-bill/tests/fixtures/household.json"
        ))
        .unwrap();
        let mut r: konto_bill::BillRequest =
            serde_json::from_value(fixture["request"].clone()).unwrap();
        r.charges[0].description = "X".repeat(200);
        r.buyer.name = "N".repeat(256);
        r.sections[0].blocks[0].text = "https://example.de/".to_owned() + &"a".repeat(180);
        let bill = konto_bill::seal(
            &r,
            konto_bill::InvoiceNumber {
                series: "R".into(),
                sequence: 1,
            },
            None,
        )
        .unwrap();
        let (document, _) = compile(&bill, None).unwrap();
        for page in document.pages() {
            let width = page.frame.width();
            // The right margin is 2 cm; nothing may reach into it.
            let limit = width - Abs::cm(2.0) + Abs::pt(0.5);
            assert!(right_edge(&page.frame, Point::zero()) <= limit);
        }
        assert!(pdf(&bill, None).is_ok());
    }

    #[test]
    fn addresses_meant_to_be_copied_stay_whole() {
        let mut shown = serde_json::json!({
            "contact": "Fragen: service@stadtwerke-musterstadt.example",
            "digest": "d".repeat(64),
            "sections": [{ "title": "Y".repeat(30) }],
        });
        breakable(&mut shown);
        assert!(!shown["contact"].as_str().unwrap().contains('\u{200b}'));
        assert!(!shown["digest"].as_str().unwrap().contains('\u{200b}'));
        assert!(
            shown["sections"][0]["title"]
                .as_str()
                .unwrap()
                .contains('\u{200b}')
        );
    }
}
