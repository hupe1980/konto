+++
title = "Build your own service"
description = "Write a Rust service beside kontod with konto-service and konto-events: signed webhooks, inbox, transactional outbox, migrations and probes."
weight = 101

[extra]
topic = "Embed and integrate"
+++

kontod is the reference implementation. A dunning-letter printer, a collection agency's
connector or an ERP bridge is a small service beside it, and two crates make it behave like
kontod on the wire and in operations. Take both from the repository at a release tag; they
are not on crates.io.

```toml
[dependencies]
konto-events = { git = "https://github.com/hupe1980/konto", tag = "v0.8.0", features = ["envelope"] }
konto-service = { git = "https://github.com/hupe1980/konto", tag = "v0.8.0" }
```

| Crate | Gives |
|---|---|
| `konto-events` | one constant per event type, the typed payloads, CloudEvents envelopes and their JSON Schemas; `no_std` without features |
| `konto-service` | `migrate`, `config` (every variable also as `NAME_FILE`), `problem` (RFC 9457), `webhook` (Standard Webhooks with key rotation), `inbox`, `outbox`, `delivery` and `ops` (`/livez`, `/readyz`, `/metrics` on their own listener) |

## Receive an event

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

`open_as` refuses another type or schema version and an event without `time`,
`partitionkey` or `dataclassification`. The whole service, with migrations, the
operations listener and a round trip, is
[`examples/dunning_letters.rs`](https://github.com/hupe1980/konto/blob/main/crates/konto-service/examples/dunning_letters.rs):

```sh
cargo run -p konto-service --example dunning_letters
```

## Emit your own

Write the event in the transaction of its fact, holding the writer lock until the commit:

```rust
let writer = outbox.writer().await;
let mut tx = pool.begin().await?;
// … the fact …
konto_service::outbox::append(&mut tx, &[Outgoing { tenant, audience, event, written: now }]).await?;
tx.commit().await?;
drop(writer);
outbox.written();                     // wakes delivery
```

`written` is your service's real time; `outbox::prune` counts from it.
`outbox::page` serves a feed by cursor and audience; `delivery::Delivery` pushes to
subscribers, signed and in order; `ops::router` serves the probes and your metrics. Name
metrics with your service's prefix and never label them with a customer, an account or a
person.
