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

> **Experimental.** These are pre-1.0 releases. APIs can change. Test with your counterparties before production use.
> [CHANGELOG.md](CHANGELOG.md) says what changed.

## Why konto

- **Accounts, not contracts.** The sector engines rate electricity, gas, telecom and
  charging under their own law and send konto priced charges and their bill section, each
  only under its own contracts, so several engines share one bill. konto keeps the party,
  contract account, mandate, ledger, bill and dunning, and never learns a sector's law.
- **A bill that proves itself.** A SHA-256 digest over a published canonical encoding;
  `recompute` names the first line that differs; a measured quantity can be followed to its
  quarter hours; „Was hat sich geändert?“ splits every change into effects that add up to
  the cent.
- **Legal documents.** Seller and buyer per § 14 UStG; XRechnung 3.0 (EN 16931 for
  households by post) in CII or UBL, validated before it is written, every line naming its
  period, contract and product; a correction names the bill it corrects, a new price comes as
  „Storno“ and „Neu berechnet“, and fees outside the scope of VAT get their own statement;
  one PDF that is PDF/A-3b, PDF/UA-1 and ZUGFeRD, with a GiroCode for transfers.
- **Exact money, both ways.** Decimals, never floats; VAT derived once per group; a line
  corrected again and again bills each quantity once and never past zero; payments
  allocated in the order of § 366 BGB; review, then confirm for every booking. A
  generator's feed-in is billed as a Gutschrift, and credit is paid out in reviewed runs as
  one SEPA pain.001 file, to an account a second person verified.
- **The bank side.** Direct debit runs as one pain.008 file, FRST or RCUR from the mandate's
  use, on a TARGET2 business day, the bill as pre-notification; camt.053/054 statements
  matched by end-to-end id, mandate, reference and IBAN, the rest queued for a person;
  a return reverses its collection, books the bank's fee as its own line, reaches dunning
  with the reason in German, ends the mandate when the reason says so, and shows the
  customer how to pay. Another ledger's open items, balances and mandates come over
  in one import that proves its sums or is refused whole.
- **A sub-ledger your general ledger trusts.** A numbered Übergabe of summed postings for
  SAP or any ERP, and DATEV booking batches for the tax adviser; drillable to every
  document, checkable offline, reconciled to the cent, and a month that says if it can close.
- **A Kundenportal.** React and Tailwind on the Open Utility Stack's design, every component in a
  gallery checked with axe at WCAG 2.2 AA in light, dark and more contrast, with „Rechnung nachrechnen“ running konto's own Rust code as WebAssembly.
- **The engines' account system.** Engines send rated charges, sections, dunning terms,
  products and order outcomes as signed CloudEvents; konto knows which account each site
  belongs to, hands engines suspensions that name each site, decided by a person, with
  the claims behind them traced to the engine's own lines, and lifts them once the
  customer has paid. Every write takes an `Idempotency-Key`, and one Cedar
  policy decides who may do what.
- **Events you can build on.** Every payment, bill, suspension and payout writes a
  CloudEvent with its fact: read by cursor or pushed signed with Standard Webhooks, in order,
  to the operator or the engine it concerns, never with a name, an IBAN or an amount.
- **Passkeys or your own login.** Customers sign in with one tap, or with the login your
  OpenID Connect provider already gives them; share an account read-only with a partner or
  a Betreuer until a date, grant their SEPA mandate and choose e-mail.
- **A Desk for clerks.** Staff sign in the same way and act in their own name: find an
  account by name, number, bill or mandate, and work through what waits for a person.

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
| `crates/konto` | the `konto` command line: check, render and compare bills, check an Übergabe and its DATEV batches (`cargo install konto`) |
| `web/` | the Kundenportal and the clerks' Arbeitsplatz (React, Tailwind), and the recompute module for the browser |
| `Dockerfile`, `deploy/demo/` | kontod's image with the Kundenportal, and the demo |
| `site/` | the website and documentation in English and German (Zola) |

The domain crates are pure: no clock, network, files, randomness or floats; `konto` and
`konto-service` are the shells around them. konto depends on the
money layer (`doubleentry`, `billing`, `en16931`, `sepa`, `rutmf`) and never on an engine.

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
(`bill@1`, `bill-section@1`, `rated-charge@1`, `order@1`, `collection-terms@1`), so any
system that speaks them can work beside it or take its place. See the
[platforms](https://hupe1980.github.io/open-utility-stack/docs/platforms/) and the
[contracts](https://hupe1980.github.io/open-utility-stack/docs/contracts/).

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT licence](LICENSE-MIT) at your option.

Contributions are licensed under the [Platform Contributor License Agreement](CLA.md);
see [CONTRIBUTING.md](CONTRIBUTING.md).
