+++
title = "Die Rust-Crates nutzen"
description = "Versiegeln, prüfen und rendern Sie Rechnungen, führen Sie Bücher und bewerten Sie Mahnungen in Rust, mit reinen Crates ohne I/O, Uhr und Fließkomma."
weight = 100

[extra]
seo_title = "Rust-Crates für Rechnung, Nebenbuch, Mahnwesen"
topic = "Embed and integrate"
+++

Die Crates sind der Service ohne den Service: reine Funktionen über einfachen Werten. Sie
lesen keine Uhr, öffnen keine Datei und keinen Socket, ziehen keinen Zufall und verwenden
keine Fließkommazahlen. Datumsangaben, Schlüssel und Kennungen sind Argumente, sodass ein
Ergebnis nur von seinen Eingaben abhängt.

## Crates einbinden {#add-the-crates}

```toml
[dependencies]
konto-core = "0.17"
konto-bill = "0.17"
konto-render = "0.17"    # documents
konto-ledger = "0.17"    # books
konto-collect = "0.17"   # collections
```

Die minimal unterstützte Rust-Version ist 1.96. `konto-core`, `konto-bill` und
`konto-collect` bauen auch für `wasm32-unknown-unknown`.

## Eine Rechnung besiegeln und nachrechnen {#seal-and-recompute-a-bill}

```rust
use konto_bill::{BillRequest, InvoiceNumber, Verdict, preview, recompute, seal, variance};

let request: BillRequest = serde_json::from_str(&json)?;     // money as decimal strings
let next = preview(&request)?;                                // „Was kommt auf die nächste Rechnung?“
let bill = seal(&request, InvoiceNumber { series: "R-2027".into(), sequence: 42 }, Some(&previous))?;
assert_eq!(recompute(&bill), Verdict::Matches);
println!("{}", recompute(&bill).message_de());                // Stimmt auf den Cent.
println!("{}", variance(&last_month, &bill)?.summary_de());   // Der Rechnungsbetrag ist um …
```

`explain_line(&bill, &charge, &evidence)` verfolgt eine Zeile bis zu ihren Messintervallen
([Nachweis](@/docs/evidence.de.md)), und `bill.as_read()` gibt einer Gutschrift die
Vorzeichen, die ihr Leser erwartet.

`seal` lehnt eine Nummer ab, die in ihrer Reihe nicht auf `previous` folgt. Um das Besiegeln
hinter Prüfen-dann-Bestätigen zu stellen, verwenden Sie `review_seal` und `confirm_seal` mit
einem `ReviewKey`; `assemble` baut die Anfrage aus gehaltenen Positionen, Abschnitten und
offenen Zahlungen, wie kontod es tut.

## Rendern {#render-it}

```rust
use konto_render::{Syntax, girocode, html, notice, pdf, xrechnung};

let xml = xrechnung(&bill, Syntax::Ubl)?;   // validated against XRechnung 3.0 first
let file = pdf(&bill, None)?;               // PDF/A-3b + PDF/UA-1 with the e-invoice inside
let page = html(&bill, None);               // the German bill, no script
let qr = girocode(&bill);                   // Some(EPC payload) for a transfer
let mail = notice(&bill);                   // subject and text of the message
```

## Bücher führen {#keep-the-books}

`konto-ledger` bucht Rechnungen, nimmt Zahlungen an und ordnet sie mit Prüfen, dann
Bestätigen zu; siehe [Nebenbuch](@/docs/ledger.de.md).

## Fehler {#errors}

Jede fehlbare Funktion liefert `konto_core::Refusal`: eine stabile `kind`, eine deutsche
`message` und optional das betroffene `subject`. `kind.code()` ist der stabile Code und
`kind.hint_de()`, was zu tun ist ([Ablehnungscodes](@/docs/refusals.de.md)).

## Einen Service bauen {#build-a-service}

`konto-events` benennt jedes Event, das konto sendet, mit typisierten Payloads und CloudEvents-Envelopes;
`konto-service` ist die Hülle, auf der kontod läuft: signierte Webhooks, Inbox, Outbox, Migrationen und
der Betriebs-Listener. Siehe [Eigenen Service bauen](@/docs/build-a-service.de.md).

## API-Dokumentation {#api-documentation}

```sh
cargo doc --workspace --no-deps --open
```
