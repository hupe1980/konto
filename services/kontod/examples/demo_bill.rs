//! The start page's bill: `cargo run -p kontod --example demo_bill -- <directory>` writes the
//! household's January as kontod would answer it, the quarter hours behind its electricity,
//! the PDF and the XRechnung. `just site-assets` runs it.

use std::path::Path;

use konto_bill::{BillRequest, ChargeAmount, Evidence, InvoiceNumber, Verdict, recompute, seal};
use konto_core::{Digest, jcs, local};
use konto_render::{Syntax, pdf, title, xrechnung};
use rust_decimal::Decimal;
use serde_json::{Value, json};

/// The line whose quarter hours are shown.
const LINE: &str = "strom-2027-01-arbeit";

/// Invented readings in watt hours for a household's `quarters` from local midnight, which
/// add up to `total`.
fn readings(quarters: usize, total: i64) -> Vec<i64> {
    let raw: Vec<i64> = (0..quarters)
        .map(|i| {
            let hour = i / 4 % 24;
            let weekend = matches!(i / 96 % 7, 1 | 2);
            let level = match hour {
                6..=8 => 130,
                11..=13 if weekend => 190,
                9..=16 => 85,
                17..=21 => 210,
                22 => 120,
                _ => 45,
            };
            let noise = Digest::of(format!("demo/{i}").as_bytes()).as_bytes()[0];
            level * (70 + i64::from(noise) * 60 / 255)
        })
        .collect();
    let sum: i64 = raw.iter().sum();
    // Scaled on the running sum, so the rounding never loses a watt hour.
    let (mut seen, mut given) = (0, 0);
    raw.iter()
        .map(|r| {
            seen += r;
            let value = seen * total / sum - given;
            given += value;
            value
        })
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    reason = "a command-line tool reads its argument"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args().nth(1).ok_or("the directory is missing")?;
    let directory = Path::new(&directory);
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../crates/konto-bill/tests/fixtures/household.json"
    ))?;
    let mut request: BillRequest = serde_json::from_value(fixture["request"].clone())?;
    let charge = request
        .charges
        .iter_mut()
        .find(|c| c.id.as_str() == LINE)
        .ok_or("the electricity line is missing")?;
    let ChargeAmount::Metered { quantity, unit, .. } = &charge.amount else {
        return Err("the electricity line has no quantity".into());
    };
    let start = local::day_start(charge.period.start());
    let quarters = usize::try_from((local::day_start(charge.period.end()) - start) / 900)?;
    let values: Vec<String> = readings(quarters, i64::try_from(quantity * Decimal::ONE_THOUSAND)?)
        .into_iter()
        .map(|wh| Decimal::new(wh, 3).to_string())
        .collect();
    let document = json!({
        "trace": {
            "from": local::utc_text(start), "step_minutes": 15, "unit": unit, "values": values,
            "rule": "Der Verbrauch jeder Viertelstunde, wie Ihr Zähler ihn gemessen hat.",
        },
    });
    charge.evidence = jcs::digest(&document)?;

    let number = |sequence| InvoiceNumber {
        series: "R-2027".into(),
        sequence,
    };
    let bill = seal(&request, number(42), Some(&number(41)))?;
    let verdict = recompute(&bill);
    let evidence = Evidence {
        document,
        corrected: None,
    };
    let line = konto_core::ChargeId::new(LINE)?;
    konto_bill::explain_line(&bill, &line, &evidence)?;
    let context = kontod::profiles::Context {
        zone: "Europe/Berlin".into(),
        ..kontod::profiles::Context::default()
    };
    let answer = json!({
        "title": title(&bill),
        "digest": kontod::profiles::digest(&kontod::profiles::document(&bill, &context)?)?,
        "evidence": [LINE],
        "matches": verdict == Verdict::Matches,
        "message": verdict.message_de(),
        "einvoice": kontod::routes::einvoice(&bill),
        "labels": konto_render::labels(&bill),
        "bill": bill,
    });
    std::fs::create_dir_all(directory.join("evidence"))?;
    std::fs::write(directory.join("bill.json"), answer.to_string())?;
    std::fs::write(
        directory.join(format!("evidence/{LINE}.json")),
        serde_json::to_string(&evidence)?,
    )?;
    std::fs::write(directory.join("rechnung.pdf"), pdf(&bill, None)?)?;
    std::fs::write(
        directory.join("rechnung.xml"),
        xrechnung(&bill, Syntax::Cii)?,
    )?;
    Ok(())
}
