// The bill, typeset from the view in /view.json.
//
// Every value arrives as data: the harness calls `bill(json(..))`, and a string placed with
// `#` is text, never markup. The reading order is the HTML bill's: how much and by when,
// what changed, the sections, VAT and totals, how to check it.

#let ink = rgb("#1b1f24")
#let muted = rgb("#57606a")
#let rule = rgb("#d0d7de")
#let accent = rgb("#0b5cad")
#let soft = rgb("#f3f6f9")

#let address(p) = [#p.name \ #p.lines.join(linebreak())]

#let bill(d) = {
  set document(title: d.heading + " – " + d.seller.name, author: d.seller.name)
  set text(lang: "de", region: "DE", font: "Libertinus Serif", size: 10pt, fill: ink)
  set par(justify: false)
  set page(
    paper: "a4",
    margin: (top: 1.5cm, bottom: 2.4cm, left: 2.5cm, right: 2cm),
    footer: context {
      set text(size: 7.5pt, fill: muted)
      line(length: 100%, stroke: 0.5pt + rule)
      grid(
        columns: (1fr, auto),
        column-gutter: 12pt,
        [#d.contact \ #d.legal],
        align(right + bottom)[#d.number · Seite #counter(page).display("1 von 1", both: true)],
      )
    },
  )
  show heading.where(level: 1): set text(size: 17pt)
  show heading.where(level: 2): it => block(above: 1.1em, below: 0.5em, text(size: 11.5pt, it.body))

  // Window envelope: the sender line above the recipient (DIN 5008), sender block right.
  grid(
    columns: (1fr, auto),
    gutter: 1cm,
    [#text(size: 7pt, fill: muted)[#d.seller.name · #d.seller.lines.join(" · ")] \ #address(d.buyer)],
    text(size: 8.5pt, fill: muted, address(d.seller)),
  )
  v(0.7cm)
  heading(level: 1, d.heading)
  text(fill: muted, d.meta)
  for c in d.notes { par(text(fill: muted, c)) }
  v(0.4cm)

  let due = block(width: 100%, inset: 12pt, radius: 4pt, stroke: 1.5pt + accent, {
    if d.due.amount != none {
      text(size: 15pt)[#d.due.label: #text(weight: "bold", d.due.amount)]
    } else {
      text(size: 15pt, d.due.label)
    }
    for l in d.due.lines { par(l) }
  })
  if d.girocode != none {
    grid(
      columns: (1fr, 3cm),
      gutter: 12pt,
      due,
      [#image("/girocode.svg", width: 3cm, alt: d.girocode_alt) #align(center, text(size: 7pt, fill: muted)[GiroCode: mit der Banking-App scannen])],
    )
  } else { due }

  if d.change != none {
    heading(level: 2)[Was hat sich geändert?]
    block(fill: soft, inset: 8pt, radius: 3pt, width: 100%, stroke: (left: 2pt + accent), d.change)
  }

  for s in d.sections {
    heading(level: 2, s.title)
    if s.facts.len() > 0 {
      grid(columns: (auto, 1fr), column-gutter: 1em, row-gutter: 0.3em,
        ..s.facts.map(f => (text(size: 8.5pt, fill: muted, f.at(0)), text(size: 8.5pt, f.at(1)))).flatten())
    }
    for b in s.blocks { block(above: 0.35em, below: 0.35em, text(size: 8.5pt, fill: muted, b)) }
    table(
      // The same widths in every section, so amounts line up from table to table.
      columns: (1fr, 3.9cm, 2.2cm, 2.2cm, 1.9cm),
      stroke: (x, y) => (bottom: 0.5pt + rule),
      inset: (x: 4pt, y: 3.8pt),
      align: (x, y) => if x >= 2 { right } else { left },
      table.header(
        text(size: 8pt, fill: muted)[*Position*],
        text(size: 8pt, fill: muted)[*Zeitraum*],
        text(size: 8pt, fill: muted)[*Menge*],
        text(size: 8pt, fill: muted)[*Preis*],
        text(size: 8pt, fill: muted)[*Netto*],
      ),
      ..s.lines.map(l => (
        [#l.description #if l.tag != none { box(stroke: 0.5pt + rule, inset: (x: 2pt, y: 1pt), radius: 2pt, text(size: 7pt, l.tag)) } #if l.note != none { linebreak(); text(size: 7.5pt, fill: muted, l.note) }],
        l.period,
        l.quantity,
        l.price,
        [#l.net #if l.gross != none { linebreak(); text(size: 7.5pt, fill: muted, l.gross) }],
      )).flatten(),
      table.cell(colspan: 4, stroke: none)[*#s.total_label*],
      table.cell(stroke: none)[*#s.total*],
    )
  }

  heading(level: 2)[Umsatzsteuer und Summen]
  table(
    columns: (1fr, auto),
    stroke: (x, y) => (bottom: 0.5pt + rule),
    inset: (x: 4pt, y: 3.8pt),
    align: (left, right),
    table.header(
      text(size: 8pt, fill: muted)[*Posten*],
      text(size: 8pt, fill: muted)[*Betrag*],
    ),
    ..d.vat.map(r => (r.label, r.amount)).flatten(),
    ..d.totals.map(r => (r.label, r.amount)).flatten(),
    table.hline(stroke: 1pt + ink),
    table.cell(stroke: none, text(size: 12pt)[*#d.total.label*]),
    table.cell(stroke: none, text(size: 12pt)[*#d.total.amount*]),
  )

  v(0.3cm)
  block(breakable: false, text(size: 8pt, fill: muted)[
    *Nachrechnen:* Dieser Beleg lässt sich aus seinen Positionen auf den Cent nachrechnen. Prüfsumme (SHA-256): #text(font: "DejaVu Sans Mono", size: 7pt, d.digest) #if d.einvoice != none { linebreak(); d.einvoice }
  ])
}
