//! `bill@1`: a sealed bill as the umbrella reads it, and its digest.
//!
//! Every amount is konto's own: a line's net rounded once, the VAT groups, the totals. The
//! half-open billing period becomes inclusive dates with the zone the charges were rated
//! in; a percentage rate becomes a fraction (`19` → `"0.19"`).

use std::collections::BTreeMap;

use konto_bill::{Bill, BillStatus, ChargeAmount, InvoiceNumber, VatTreatment};
use konto_core::{ChargeId, Refusal, RefusalKind, day};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};

/// The profile name.
pub const BILL: &str = "bill@1";

/// What `bill@1` needs beyond the bill itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Context {
    /// The IANA zone of the billing period's dates, as the charges were rated.
    pub zone: String,
    /// Each section's `bill-section@1` digest, by section key, where konto received one.
    pub section_digests: BTreeMap<String, String>,
}

fn money2(currency: &str, value: Decimal) -> Value {
    let mut v = value.round_dp(2);
    v.rescale(2);
    json!({ "currency": currency, "value": v.to_string(), "scale": 2 })
}

fn number(n: &InvoiceNumber) -> Value {
    json!({ "series": n.series, "sequence": n.sequence })
}

/// A rate in percent as the fraction the profiles write: `19` → `"0.19"`, `0` → `"0"`.
fn fraction(percent: Decimal) -> String {
    (percent / Decimal::ONE_HUNDRED).normalize().to_string()
}

/// The UNTDID 5305 category and the fractional rate of a line; an `O` line states no rate
/// (EN 16931 BR-O-05).
fn tax(vat: &VatTreatment) -> (&'static str, Option<String>) {
    match vat {
        VatTreatment::Standard { rate } => ("S", Some(fraction(*rate))),
        VatTreatment::ZeroRated => ("Z", Some("0".into())),
        VatTreatment::Exempt { .. } => ("E", Some("0".into())),
        VatTreatment::ReverseCharge { .. } => ("AE", Some("0".into())),
        VatTreatment::OutOfScope { .. } => ("O", None),
    }
}

/// The `bill@1` document of a sealed bill.
///
/// # Errors
///
/// A refusal for a preview, or for a line whose charge is not in the request.
pub fn document(bill: &Bill, context: &Context) -> Result<Value, Refusal> {
    let BillStatus::Sealed { number: n } = &bill.status else {
        return Err(Refusal::new(
            RefusalKind::NotSealed,
            "Eine Vorschau ist keine Rechnung.",
        ));
    };
    let r = &bill.request;
    let c = &bill.computed;
    let cur = r.currency.as_str();
    let last = r
        .period
        .end()
        .previous_day()
        .ok_or_else(Refusal::overflow)?;
    let sections = sections(bill, context)?;
    let vat_groups = vat_groups(bill);
    let payments = payments(bill);
    let mut doc = Map::new();
    doc.insert("profile".into(), json!(BILL));
    doc.insert(
        "kind".into(),
        json!(if bill.self_billed() {
            "self-billed"
        } else if bill.out_of_scope() {
            "statement"
        } else {
            "invoice"
        }),
    );
    doc.insert("number".into(), number(n));
    if n.sequence > 1 {
        // A series is gap-free, so the previous bill is the one before.
        doc.insert(
            "previous".into(),
            json!({ "series": n.series, "sequence": n.sequence - 1 }),
        );
    }
    doc.insert("account".into(), json!(r.account.as_str()));
    doc.insert("creditor".into(), json!(r.creditor.as_str()));
    doc.insert("currency".into(), json!(cur));
    doc.insert(
        "period".into(),
        json!({ "from": day::format(r.period.start()), "to": day::format(last), "zone": context.zone }),
    );
    doc.insert("issue_date".into(), json!(day::format(r.issue_date)));
    doc.insert("due_date".into(), json!(day::format(r.due_date)));
    if !r.preceding.is_empty() {
        doc.insert(
            "preceding".into(),
            Value::Array(
                r.preceding
                    .iter()
                    .map(|p| {
                        json!({ "number": number(&p.number), "issue_date": day::format(p.issue_date) })
                    })
                    .collect(),
            ),
        );
    }
    doc.insert("sections".into(), Value::Array(sections));
    doc.insert("vat_groups".into(), Value::Array(vat_groups));
    if !payments.is_empty() {
        doc.insert("payments".into(), Value::Array(payments));
    }
    doc.insert(
        "totals".into(),
        json!({
            "net": money2(cur, c.net_total),
            "vat": money2(cur, c.vat_total),
            "gross": money2(cur, c.gross_total),
            "prepaid": money2(cur, c.prepaid),
            "payable": money2(cur, c.payable),
        }),
    );
    let end_prices = end_prices(bill);
    if !end_prices.is_empty() {
        doc.insert(
            "extensions".into(),
            json!({ END_PRICES: { "lines": end_prices } }),
        );
    }
    Ok(Value::Object(doc))
}

/// The extension that names the end prices of a bill: the document's own lines are net.
const END_PRICES: &str = "de.konto.end-prices";

/// What the customer pays for each end-priced line, VAT included. The VAT of its rate is taken
/// out of the sum of these, which a reader needs to recompute the group's tax.
fn end_prices(bill: &Bill) -> Vec<Value> {
    let r = &bill.request;
    let cur = r.currency.as_str();
    let mut out = Vec::new();
    for section in &bill.computed.sections {
        let producer = r
            .sections
            .iter()
            .find(|s| s.key == section.key)
            .map_or("", |s| s.producer.as_str());
        for line in &section.lines {
            if let Some(gross) = line.gross {
                out.push(json!({
                    "section": section.key.as_str(),
                    "charge": super::own_reference(producer, line.charge.as_str()),
                    "gross": money2(cur, gross),
                }));
            }
        }
    }
    out
}

/// The sections in bill order, each line in section order.
fn sections(bill: &Bill, context: &Context) -> Result<Vec<Value>, Refusal> {
    let r = &bill.request;
    let c = &bill.computed;
    let cur = r.currency.as_str();
    let mut sections = Vec::with_capacity(c.sections.len());
    for total in &c.sections {
        let section = r.sections.iter().find(|s| s.key == total.key);
        // The document names a line as its producer does.
        let own = |id: &ChargeId| {
            section
                .map_or(id.as_str(), |s| {
                    super::own_reference(&s.producer, id.as_str())
                })
                .to_owned()
        };
        let mut lines = Vec::with_capacity(total.lines.len());
        for line in &total.lines {
            let charge = r
                .charges
                .iter()
                .find(|ch| ch.id == line.charge)
                .ok_or_else(|| {
                    Refusal::new(RefusalKind::InvalidAmount, "Eine Zeile ohne Position.")
                        .about(line.charge.as_str())
                })?;
            let (category, rate) = tax(&charge.vat);
            let mut l = Map::new();
            l.insert("charge".into(), json!(own(&charge.id)));
            l.insert("description".into(), json!(charge.description));
            l.insert("net".into(), money2(cur, line.net));
            l.insert("tax_category".into(), json!(category));
            if let Some(rate) = rate {
                l.insert("tax_rate".into(), json!(rate));
            }
            if let ChargeAmount::Metered {
                quantity,
                unit,
                unit_price,
            } = &charge.amount
            {
                l.insert(
                    "quantity".into(),
                    json!({ "value": quantity.to_string(), "unit": unit }),
                );
                // The document's unit price is net; an end price is stated in the extension.
                if !charge.tax_included {
                    l.insert(
                        "unit_price".into(),
                        json!({ "currency": cur, "value": unit_price.to_string(), "scale": unit_price.scale() }),
                    );
                }
            }
            if let Some(corrects) = &charge.corrects {
                l.insert("corrects".into(), json!(own(corrects)));
            }
            lines.push(Value::Object(l));
        }
        let mut s = Map::new();
        s.insert("key".into(), json!(total.key.as_str()));
        s.insert(
            "producer".into(),
            json!(section.map_or("", |s| s.producer.as_str())),
        );
        s.insert(
            "title".into(),
            json!(section.map_or(total.key.as_str(), |s| s.title.as_str())),
        );
        if let Some(digest) = context.section_digests.get(total.key.as_str()) {
            s.insert("section_digest".into(), json!(digest));
        }
        s.insert("net".into(), money2(cur, total.net));
        s.insert("lines".into(), Value::Array(lines));
        sections.push(Value::Object(s));
    }
    Ok(sections)
}

/// The VAT groups in the order the bill's lines first use them.
fn vat_groups(bill: &Bill) -> Vec<Value> {
    let r = &bill.request;
    let c = &bill.computed;
    let cur = r.currency.as_str();
    // In the order the bill's lines first use them, as the umbrella's example lists them.
    let first_use = |category: &str, rate: Decimal| {
        c.sections
            .iter()
            .flat_map(|s| &s.lines)
            .position(|line| {
                r.charges.iter().any(|ch| {
                    ch.id == line.charge && {
                        let (cat, fraction_rate) = tax(&ch.vat);
                        cat == category && fraction_rate.is_none_or(|f| f == fraction(rate))
                    }
                })
            })
            .unwrap_or(usize::MAX)
    };
    let mut groups: Vec<_> = c.vat_groups.iter().collect();
    groups.sort_by_key(|g| first_use(&g.category, g.rate));
    groups
        .into_iter()
        .map(|g| {
            let mut v = Map::new();
            v.insert("category".into(), json!(g.category));
            // A not-subject group states no rate (EN 16931 BR-O-10).
            if g.category != "O" {
                v.insert("rate".into(), json!(fraction(g.rate)));
            }
            v.insert("base".into(), money2(cur, g.base));
            v.insert("tax".into(), money2(cur, g.tax));
            if let Some(exemption) = exemption(bill, &g.category) {
                v.insert("exemption".into(), exemption);
            }
            Value::Object(v)
        })
        .collect()
}

/// The payments as applied.
fn payments(bill: &Bill) -> Vec<Value> {
    let r = &bill.request;
    let cur = r.currency.as_str();
    r.payments
        .iter()
        .map(|p| {
            json!({
                "id": p.id.as_str(),
                "date": day::format(p.date),
                "description": p.description,
                "amount": money2(cur, p.amount),
            })
        })
        .collect()
}

/// The exemption of a VAT group without tax: its reason (BT-120) and code (BT-121), from
/// the first charge of that category.
fn exemption(bill: &Bill, category: &str) -> Option<Value> {
    bill.request
        .charges
        .iter()
        .find_map(|charge| match (&charge.vat, category) {
            (VatTreatment::Exempt { exemption: e }, "E")
            | (VatTreatment::ReverseCharge { exemption: e }, "AE")
            | (VatTreatment::OutOfScope { exemption: e }, "O") => {
                let mut v = Map::new();
                if let Some(text) = &e.text {
                    v.insert("text".into(), json!(text));
                }
                if let Some(code) = &e.code {
                    v.insert("code".into(), json!(code));
                }
                Some(Value::Object(v))
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};

    use super::END_PRICES;
    use crate::profiles::common;

    #[test]
    fn the_extension_has_a_namespace_the_profiles_allow() {
        let doc = Map::from_iter([(END_PRICES.to_owned(), json!({}))]);
        common::extensions(Some(&doc)).unwrap();
    }
}
