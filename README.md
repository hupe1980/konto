# konto

The customer account for German multi-utilities. One customer gets one account, one bill,
one ledger and one SEPA mandate, whether they buy electricity, gas, water, broadband, charging
or all of them, and every bill recomputes to the cent from its own inputs, in the
customer's browser too.

`kontod` is the reference implementation: run it as it is, from source or as a container, or
build your own service on the crates.

[Documentation](https://hupe1980.github.io/konto/docs/) ·
[Live bill](https://hupe1980.github.io/konto/#demo) ·
[Get started](https://hupe1980.github.io/konto/docs/getting-started/) ·
[HTTP API](https://hupe1980.github.io/konto/docs/api/) ·
[Deutsch](https://hupe1980.github.io/konto/de/)

> **Experimental.** These are pre-1.0 releases. APIs can change. Test with your
> counterparties before production use.
> [CHANGELOG.md](CHANGELOG.md) says what changed.

## Why konto

- **Accounts, not contracts.** Sector engines rate electricity, gas, telecom and charging
  under their own law and send priced charges, their bill section and the customer's name and
  address. konto keeps the account, mandate, ledger, bill and dunning.
- **A bill that proves itself.** Anyone recomputes it to the cent, in the browser too, and
  follows a measured quantity to its quarter hours. „Was hat sich geändert?“ explains every
  change in euros.
- **Legal documents.** XRechnung 3.0 and EN 16931 in CII or UBL, validated before they are
  written, and one PDF that is PDF/A-3b, PDF/UA-1 and ZUGFeRD. A business gets its e-invoice
  by e-mail or PEPPOL, never paper alone. Feed-in is billed as a Gutschrift.
- **Exact money.** Decimals, never floats: a consumer price of 39,99 € is billed as 39,99 €.
  Payments are allocated by § 366 BGB, a prepaid top-up pays its own contract only, and a
  credit settles only what its contract's terms allow. Every booking is reviewed, then
  confirmed; payouts go to an account a second person verified.
- **The bank side.** SEPA direct debit (pain.008), statements (camt.053, camt.054) matched to
  accounts, returned debits and transfers and rejections (pain.002) with their reason, and
  invoices other systems sealed collected on the same account. `ebicsd` carries the files
  over EBICS 3.0 and never sends a run twice.
- **A sub-ledger for SAP or DATEV.** A numbered Übergabe, reconciled to the cent, and a month
  that says whether it can close.
- **A Kundenportal and a Desk.** Customers sign in with a passkey or your own login,
  recompute bills, grant a mandate and share the account; clerks find an account and work
  through what waits for a person. WCAG 2.2 AA.
- **Open at every edge.** Signed CloudEvents in and out, each engine told per charge what
  became of its money, an OpenAPI contract, an `Idempotency-Key` on every write, and one
  Cedar policy that decides who may do what.

## Try it

```sh
git clone https://github.com/hupe1980/konto && cd konto
just portal     # kontod in memory with household and community bills; open a printed link
just demo       # or with Docker: an energy community's two months on PostgreSQL
```

Or check and render a bill without a server:

```sh
cargo install konto
konto example > rechnung.json && konto check rechnung.json   # Stimmt auf den Cent.
konto render rechnung.json -o rechnung.pdf                   # PDF/A-3b, e-invoice inside
```

## Layout

| Path | Holds |
|---|---|
| `crates/konto-core` | identifiers, periods, German money, quantities and local time, refusals, the canonical digests, review-then-confirm |
| `crates/konto-bill` | composition, sealing, recompute, variance and the evidence behind a line |
| `crates/konto-ledger` | the books on `doubleentry`: open items, allocation, payouts, Kontoauszug, claims, the Übergabe to the general ledger and its DATEV batches |
| `crates/konto-collect` | collection terms, assessment, decisions, payment plans |
| `crates/konto-render` | XRechnung, the PDF, the HTML bill, the delivery notice |
| `crates/konto-events` | the `de.konto.*` event types, payloads, envelopes and JSON Schemas |
| `crates/konto-service` | the service shell: migrations, problems, webhooks, inbox, outbox, delivery, probes |
| `services/kontod` | the HTTP service: tenancy and its Cedar policy, customer and staff sign-in, the Desk's search and worklist, persistence, the event feed, suspensions, payouts, delivery, account screen, and the umbrella's profiles mapped onto konto's types |
| `services/ebicsd` | the bank channel: confirmed runs to the bank over EBICS, statements and status reports back |
| `crates/konto` | the `konto` command line: check, render and compare bills, check an Übergabe and its DATEV batches (`cargo install konto`) |
| `web/` | the Kundenportal and the clerks' Arbeitsplatz (React, Tailwind), and the recompute module for the browser |
| `Dockerfile`, `deploy/demo/` | the images of kontod with the Kundenportal and of ebicsd, and the demo |
| `site/` | the website and documentation in English and German (Zola) |

The domain crates are pure: no clock, network, files, randomness or floats; `konto` and
`konto-service` are the shells around them. konto depends on the
money layer (`doubleentry`, `billing`, `en16931`, `sepa`, `datev`) and never on an engine.

## Develop

```sh
just ci            # the gate: format, lint, purity, boundaries, tests, time budgets, WebAssembly, Kundenportal, site, licences, docs
just dev           # the sandbox: kontod in memory with the Kundenportal
eval "$(just db-up)"  # a local PostgreSQL for kontod, `just db-down` removes it
just test-db       # kontod on PostgreSQL in Docker
just test-idp      # customer sign-in against Keycloak in Docker
just portal-check  # the Kundenportal in Chromium against the sandbox, with axe
just site-serve    # the website with live reload
```

Nothing is done until `just ci` passes. Report vulnerabilities privately as described in
[SECURITY.md](SECURITY.md).

## Part of the Open Utility Stack

konto is the platform for the customer account: ledger, payments, dunning and one bill in
the [Open Utility Stack](https://hupe1980.github.io/open-utility-stack/), open source for
energy, e-mobility and telco. It speaks the umbrella's role contracts
(`bill@1`, `bill-section@1`, `rated-charge@1`, `account-holder@1`, `collection-terms@1`,
`payment-outcome@1`, `order@1`, `product-lifecycle@1`, `erasure@1`), so any system that speaks them can work beside it or take its place.
See the
[platforms](https://hupe1980.github.io/open-utility-stack/docs/platforms/) and the
[contracts](https://hupe1980.github.io/open-utility-stack/docs/contracts/).

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT licence](LICENSE-MIT) at your option.

Contributions are licensed under the [Platform Contributor License Agreement](CLA.md);
see [CONTRIBUTING.md](CONTRIBUTING.md).
