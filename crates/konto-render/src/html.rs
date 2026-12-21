//! The bill a person reads: German, accessible, print-ready, without script.
//!
//! Reading order follows what a customer asks first: how much, by when, how it is paid;
//! then what it is for, section by section; then VAT and totals; then how to check it.

use std::fmt::Write as _;

use konto_bill::{Bill, Variance};

use crate::view::{Party, View, view};

/// Escape a text for HTML content and attribute values.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

const STYLE: &str = r"
:root { color-scheme: light dark; --ink: #1b1f24; --muted: #57606a; --line: #d0d7de; --accent: #0b5cad; --paper: #fff; }
@media (prefers-color-scheme: dark) { :root { --ink: #e6edf3; --muted: #9da7b3; --line: #30363d; --accent: #58a6ff; --paper: #0d1117; } }
* { box-sizing: border-box; }
body { margin: 0; background: var(--paper); color: var(--ink); font: 16px/1.5 system-ui, -apple-system, 'Segoe UI', sans-serif; }
main { max-width: 48rem; margin: 0 auto; padding: 2rem 1.25rem 3rem; }
.parties { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 1.5rem; color: var(--muted); font-size: .9rem; }
.parties address { font-style: normal; }
.recipient { color: var(--ink); font-size: 1rem; }
h1 { font-size: 1.6rem; margin: 2rem 0 .25rem; }
h2 { font-size: 1.15rem; margin: 2rem 0 .5rem; }
.meta { color: var(--muted); margin: 0 0 1.5rem; }
.due { border: 2px solid var(--accent); border-radius: .5rem; padding: 1rem 1.25rem; }
.due .amount { font-size: 1.6rem; margin: 0; }
.due p { margin: .25rem 0; }
.block { color: var(--muted); font-size: .9rem; margin: .25rem 0; }
.facts { display: grid; grid-template-columns: max-content 1fr; gap: .15rem 1rem; margin: .5rem 0; font-size: .9rem; }
.facts div { display: contents; }
.facts dt { color: var(--muted); }
.facts dd { margin: 0; }
table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; }
th, td { text-align: left; padding: .4rem .5rem; border-bottom: 1px solid var(--line); vertical-align: top; }
thead th { font-size: .8rem; color: var(--muted); font-weight: 600; }
.num { text-align: right; white-space: nowrap; }
tbody th { font-weight: 400; }
tfoot th, tfoot td { font-weight: 600; border-bottom: none; }
.period { white-space: nowrap; }
main, td, th, address { overflow-wrap: anywhere; }
.total th, .total td { font-size: 1.1rem; border-top: 2px solid var(--ink); }
.tag { font-size: .75rem; border: 1px solid var(--line); border-radius: .25rem; padding: 0 .3rem; margin-left: .4rem; }
.note { display: block; font-size: .85rem; color: var(--muted); }
footer { margin-top: 2.5rem; color: var(--muted); font-size: .85rem; }
code { word-break: break-all; }
.gross { display: block; color: var(--muted); font-size: .85rem; }
.visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
@media (max-width: 36rem) {
  .lines, .lines tbody, .lines tfoot { display: block; width: 100%; }
  .lines tfoot tr { display: grid; grid-template-columns: 1fr auto; padding: .5rem 0; }
  .lines tfoot th, .lines tfoot td { padding: 0; }
  .lines thead { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
  .lines tbody tr { display: grid; grid-template-columns: 1fr auto; column-gap: .75rem; padding: .5rem 0; border-bottom: 1px solid var(--line); }
  .lines tbody td { border: 0; padding: 0; }
  .lines td.desc { grid-column: 1; }
  .lines td.net { grid-column: 2; grid-row: 1; }
  .lines td.period, .lines td.qty, .lines td.price { grid-column: 1; color: var(--muted); font-size: .85rem; text-align: left; }
  .lines td.qty:empty, .lines td.price:empty { display: none; }
  .parties { flex-direction: column-reverse; }
  table:not(.lines) th, table:not(.lines) td { padding-left: 0; padding-right: 0; }
}
@media print { :root { --ink: #000; --muted: #444; --line: #bbb; --accent: #000; --paper: #fff; } body { font-size: 10.5pt; } main { max-width: none; padding: 0; } .due { border-width: 1px; } h2 { break-after: avoid; } section { break-inside: avoid; } tfoot { display: table-row-group; } tr { break-inside: avoid; } @page { size: A4; margin: 18mm 16mm; } }
";

fn address(p: &Party) -> String {
    let mut out = format!("{}<br>", escape(&p.name));
    let lines: Vec<String> = p.lines.iter().map(|l| escape(l)).collect();
    out.push_str(&lines.join("<br>"));
    out
}

fn due_block(v: &View) -> String {
    let mut out = String::from(
        r#"<section class="due" aria-labelledby="due-h"><h2 id="due-h" class="visually-hidden">Zahlung</h2>"#,
    );
    match &v.due.amount {
        Some(amount) => {
            let _ = write!(
                out,
                r#"<p class="amount">{}: <strong>{}</strong></p>"#,
                escape(&v.due.label),
                escape(amount)
            );
        }
        None => {
            let _ = write!(out, r#"<p class="amount">{}</p>"#, escape(&v.due.label));
        }
    }
    for line in &v.due.lines {
        let _ = write!(out, "<p>{}</p>", escape(line));
    }
    out.push_str("</section>");
    out
}

fn sections_html(v: &View) -> String {
    let mut out = String::new();
    for section in &v.sections {
        let title = escape(&section.title);
        let _ = write!(
            out,
            r#"<section aria-labelledby="s-{key}"><h2 id="s-{key}">{title}</h2>"#,
            key = escape(&section.key)
        );
        if !section.facts.is_empty() {
            out.push_str(r#"<dl class="facts">"#);
            for (label, value) in &section.facts {
                let _ = write!(
                    out,
                    "<div><dt>{}</dt><dd>{}</dd></div>",
                    escape(label),
                    escape(value)
                );
            }
            out.push_str("</dl>");
        }
        for block in &section.blocks {
            let _ = write!(out, r#"<p class="block">{}</p>"#, escape(block));
        }
        let _ = write!(
            out,
            r#"<table class="lines"><caption class="visually-hidden">Positionen {title}</caption><thead><tr><th scope="col">Position</th><th scope="col">Zeitraum</th><th scope="col" class="num">Menge</th><th scope="col" class="num">Preis</th><th scope="col" class="num">Netto</th></tr></thead><tbody>"#
        );
        for line in &section.lines {
            let tag = line
                .tag
                .as_deref()
                .map(|t| format!(r#"<span class="tag">{}</span>"#, escape(t)))
                .unwrap_or_default();
            let tag = match &line.note {
                Some(note) => format!(r#"{tag}<span class="note">{}</span>"#, escape(note)),
                None => tag,
            };
            let gross = line
                .gross
                .as_deref()
                .map(|g| format!(r#"<span class="gross">{}</span>"#, escape(g)))
                .unwrap_or_default();
            let _ = write!(
                out,
                r#"<tr><td class="desc">{}{tag}</td><td class="period">{}</td><td class="num qty">{}</td><td class="num price">{}</td><td class="num net">{}{gross}</td></tr>"#,
                escape(&line.description),
                escape(&line.period),
                escape(&line.quantity),
                escape(&line.price),
                escape(&line.net)
            );
        }
        let _ = write!(
            out,
            r#"</tbody><tfoot><tr><th scope="row" colspan="4">{}</th><td class="num">{}</td></tr></tfoot></table></section>"#,
            escape(&section.total_label),
            escape(&section.total)
        );
    }
    out
}

fn totals_html(v: &View) -> String {
    let mut out = String::from(
        r#"<section aria-labelledby="t-h"><h2 id="t-h">Umsatzsteuer und Summen</h2><table><caption class="visually-hidden">Umsatzsteuer und Summen</caption><tbody>"#,
    );
    for row in v.vat.iter().chain(&v.totals) {
        let _ = write!(
            out,
            r#"<tr><th scope="row">{}</th><td class="num">{}</td></tr>"#,
            escape(&row.label),
            escape(&row.amount)
        );
    }
    let _ = write!(
        out,
        r#"</tbody><tfoot><tr class="total"><th scope="row">{}</th><td class="num">{}</td></tr></tfoot></table></section>"#,
        escape(&v.total.label),
        escape(&v.total.amount)
    );
    out
}

/// The bill as a German HTML document. `change` is the variance against the previous bill,
/// shown as „Was hat sich geändert?“ when given.
#[must_use]
pub fn html(bill: &Bill, change: Option<&Variance>) -> String {
    let v = view(bill, change);
    let heading = escape(&v.heading);
    let mut out = String::with_capacity(16 * 1024);
    let _ = write!(
        out,
        r#"<!doctype html><html lang="de"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{heading} – {}</title><style>{STYLE}</style></head><body><main>"#,
        escape(&v.seller.name)
    );
    let _ = write!(
        out,
        r#"<div class="parties"><address class="recipient" aria-label="Empfänger">{}</address><address aria-label="Absender">{}</address></div>"#,
        address(&v.buyer),
        address(&v.seller)
    );
    let _ = write!(
        out,
        r#"<h1>{heading}</h1><p class="meta">{}</p>"#,
        escape(&v.meta)
    );
    for note in &v.notes {
        let _ = write!(out, r#"<p class="meta">{}</p>"#, escape(note));
    }
    out.push_str(&due_block(&v));
    if let Some(change) = &v.change {
        let _ = write!(
            out,
            r#"<section aria-labelledby="v-h"><h2 id="v-h">Was hat sich geändert?</h2><p>{}</p></section>"#,
            escape(change)
        );
    }
    out.push_str(&sections_html(&v));
    out.push_str(&totals_html(&v));
    let _ = write!(
        out,
        "<footer><p><strong>Nachrechnen:</strong> Dieser Beleg lässt sich aus seinen Positionen auf den Cent nachrechnen. Prüfsumme <code>{}</code> (SHA-256).</p>{}<p>{}</p><p>{}</p></footer></main></body></html>",
        escape(&v.digest),
        v.einvoice
            .as_deref()
            .map(|e| format!("<p>{}</p>", escape(e)))
            .unwrap_or_default(),
        escape(&v.contact),
        escape(&v.legal)
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_quotes() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }
}
