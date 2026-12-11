# konto-service

The shell [konto](https://hupe1980.github.io/konto/)'s service runs on, for a service of your
own beside it: migrations on SQLite or PostgreSQL, configuration with `_FILE` secrets,
RFC 9457 problems, Standard Webhooks, an inbox, a transactional outbox with feed and push
delivery, and `/livez`, `/readyz` and `/metrics` on their own listener.

It is not on crates.io; take it from the repository:

```toml
konto-service = { git = "https://github.com/hupe1980/konto", tag = "v0.8.0" }
```

```sh
cargo run -p konto-service --example dunning_letters
```

Guide: [Build your own service](https://hupe1980.github.io/konto/docs/build-a-service/).

Licensed under either of Apache License, Version 2.0 or MIT licence at your option.
