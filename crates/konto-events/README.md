# konto-events

The events [konto](https://hupe1980.github.io/konto/) emits, as a contract to build on: one
constant per `de.konto.*` type with its schema URI and data classification, `no_std` and
without dependencies. Features add the typed payloads (`serde`), CloudEvents envelopes
(`envelope`) and JSON Schemas (`schema`).

It is not on crates.io; take it from the repository:

```toml
konto-events = { git = "https://github.com/hupe1980/konto", tag = "v0.8.0" }
```

Guide: [Receive konto's events](https://hupe1980.github.io/konto/docs/subscribe/).

Licensed under either of Apache License, Version 2.0 or MIT licence at your option.
