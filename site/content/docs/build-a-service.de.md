+++
title = "Eigenen Service bauen"
description = "Schreiben Sie mit konto-service und konto-events einen Rust-Service neben kontod: signierte Webhooks, Inbox, transaktionale Outbox, Migrationen, Probes."
weight = 101

[extra]
seo_title = "Eigenen Abrechnungsservice in Rust bauen"
topic = "Embed and integrate"
+++

kontod ist die Referenzimplementierung. Ein Drucker für Mahnschreiben, der Connector eines
Inkassobüros oder eine ERP-Brücke ist ein kleiner Service daneben, und zwei Crates sorgen
dafür, dass er sich auf der Leitung und im Betrieb wie kontod verhält.

```toml
[dependencies]
konto-events = { version = "0.17", features = ["envelope"] }
konto-service = "0.17"
```

| Crate | Liefert |
|---|---|
| `konto-events` | eine Konstante je Event-Typ, die typisierten Payloads, CloudEvents-Envelopes und ihre JSON-Schemas; `no_std` ohne Features |
| `konto-service` | `migrate`, `config` (jede Variable auch als `NAME_FILE`), `problem` (RFC 9457), `webhook` (Standard Webhooks mit Schlüsselrotation), `inbox`, `outbox`, `delivery` und `ops` (`/livez`, `/readyz`, `/metrics` auf eigenem Listener) |

## Ein Event empfangen {#receive-an-event}

```rust
use konto_events::{Decision, envelope::open_as, suspension};
use konto_service::inbox::{self, Seen};

async fn receive(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Result<StatusCode, Problem> {
    if !app.keys.verify(&headers, &body, now()) {          // the raw bytes, before parsing
        return Err(Problem::Unauthorized);
    }
    let event = cloudevents_kit::json::from_slice(&body)?;
    let Ok(decided) = open_as::<suspension::Decided>(&event) else {
        return Ok(StatusCode::NO_CONTENT);                   // not ours: acknowledged
    };
    if let Seen::Replay(_) = inbox::seen(&app.pool, "kontod", event.source(), event.id(), &digest).await? {
        return Ok(StatusCode::NO_CONTENT);                   // applied before
    }
    // … write the letter and inbox::record in one go …
}
```

`open_as` lehnt einen anderen Typ oder eine andere Schemaversion ab, ebenso ein Event ohne `time`,
`partitionkey` oder `dataclassification`. Der ganze Service, mit Migrationen, dem
Betriebs-Listener und einem Rundlauf, ist
[`examples/dunning_letters.rs`](https://github.com/hupe1980/konto/blob/main/crates/konto-service/examples/dunning_letters.rs):

```sh
cargo run -p konto-service --example dunning_letters
```

## Eigene Events senden {#emit-your-own}

Schreiben Sie das Event in der Transaktion seines Fakts und halten Sie die Schreibsperre bis
zum Commit:

```rust
let writer = outbox.writer().await;
let mut tx = pool.begin().await?;
// … the fact …
konto_service::outbox::append(&mut tx, &[Outgoing { tenant, audience, event, written: now }]).await?;
tx.commit().await?;
drop(writer);
outbox.written();                     // wakes delivery
```

`written` ist die reale Zeit Ihres Service; `outbox::prune` zählt ab ihr.
`outbox::page` liefert einen Feed nach Cursor und Zielgruppe; `delivery::Delivery` pusht an
Abonnenten, signiert und in Reihenfolge; `ops::router` liefert die Probes und Ihre Metriken.
Benennen Sie Metriken mit dem Präfix Ihres Service und versehen Sie sie nie mit dem Label
eines Kunden, eines Kontos oder einer Person.
