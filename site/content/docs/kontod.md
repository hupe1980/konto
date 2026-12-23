+++
title = "Run kontod"
description = "Configure and run the kontod service: database, review key, tokens and roles, the creditor's invoicing profile, tenancy and how bookings are persisted."
weight = 70

[extra]
seo_title = "Run kontod: configuration, tokens and roles"
topic = "Run kontod"
+++

kontod is konto as an HTTP service: the bill, its documents and delivery, the ledger,
collections and the account screen, for one or more creditors.

## Configure

kontod reads its configuration from the environment and refuses to start, in German, when
something is missing or invalid.

| Variable | Meaning |
|---|---|
| `KONTO_DATABASE_URL` | `sqlite://konto.db?mode=rwc` for development, `postgres://…` in production |
| `KONTO_REVIEW_KEY` | 32 bytes as 64 hex characters; signs every review |
| `KONTO_TOKENS` | JSON list of `{sha256, creditor, actor, role?, engine?}`; only the SHA-256 of each token is configured; a producer's `engine` (`mako`) lets it pull that engine's orders |
| `KONTO_CREDITORS` | JSON map from creditor to its invoicing profile, as invoices show it |
| `KONTO_BIND` | listen address, default `127.0.0.1:8080` |
| `KONTO_YEARS` | the years new books cover, default `2026-2030` |
| `KONTO_PRENOTIFICATION_DAYS` | how many days before the collection day a bill must have been issued for a [direct debit run](@/docs/bank.md#direct-debit-runs) to collect it, 1 to 60, default 14 |
| `KONTO_SIGNIN_ORIGIN` | the origin customers sign in at, `https://…` (`http://localhost` for development); customer sign-in is off without it |
| `KONTO_SIGNIN_NAME` | the name the passkey dialog shows, default „Kundenkonto“ |
| `KONTO_SIGNIN_CREDITORS` | the creditors whose customers sign in there, comma-separated; required with several creditors (see [several companies](@/docs/several-creditors.md)) |
| `KONTO_SIGNIN_OIDC_ISSUER` | the operator's OpenID Connect provider, `https://…`; customers [sign in with their customer login](@/docs/sign-in.md#sign-in-with-your-customer-login) |
| `KONTO_SIGNIN_OIDC_CLIENT_ID`, `KONTO_SIGNIN_OIDC_CLIENT_SECRET` | konto's confidential client at the provider; required with the issuer |
| `KONTO_SIGNIN_OIDC_NAME` | what the portal calls the login, default „Kunden-Login“ |
| `KONTO_PUBLIC_URL` | where kontod is reached, such as `https://konto.example`: the `source` of its [events](@/docs/subscribe.md), and where engines confirm an erasure; required with subscribers |
| `KONTO_SECURITY_TXT` | the operator's signed [security.txt](@/docs/security.md#security-txt), served byte for byte at `/.well-known/security.txt` |
| `KONTO_LEGAL` | a directory with `impressum.txt`, `datenschutz.txt` and `barrierefreiheit.txt`, the [legal texts](@/docs/portal.md#legal-texts) the Kundenportal shows |
| `KONTO_HSTS` | what `Strict-Transport-Security` adds to its year: `includeSubDomains`, or `includeSubDomains, preload`; sent only with an `https://` public URL |
| `KONTO_SENDERS` | JSON list of the engines whose [signed events](@/docs/events.md) kontod accepts: `{name, creditor, engine, source, keys}`, `source` an https URL or a URN, `keys` one or two `whsec_` keys of 24 to 64 bytes |
| `KONTO_SUBSCRIBERS` | JSON list of where kontod [pushes its events](@/docs/subscribe.md#have-them-pushed): `{name, creditor, engine?, url, keys, filter?}`, `url` https (http only to this machine) |
| `KONTO_LEDGER` | JSON map from creditor to where its bookings land in the [general ledger](@/docs/general-ledger.md#map-the-accounts): `{receivables, transit, revenue, expense, vat, accounts_compute_no_tax, datev?}`, `datev` turning on the [DATEV batches](@/docs/general-ledger.md#datev); the general ledger is off without it |
| `KONTO_OPS_BIND` | the operations listener, default `127.0.0.1:9090` |
| `RUST_LOG` | which logs are written to stderr, default `info` (e.g. `kontod=debug,warn`) |
| `LOG_FORMAT` | `text` (default) or `json`, one object per line for a log collector |
| `KONTO_PORTAL` | the directory of the built [Kundenportal](@/docs/portal.md#serve-it); kontod then serves it at `/portal/` |
| `KONTO_ENVIRONMENT`, `KONTO_CLOCK` | [development mode and its clock](@/docs/demo.md#the-clock); leave both unset in production |

```sh
export KONTO_DATABASE_URL='sqlite://konto.db?mode=rwc'
export KONTO_REVIEW_KEY="$(openssl rand -hex 32)"
TOKEN="$(openssl rand -hex 24)"
hash() { printf %s "$1" | shasum -a 256 | cut -d' ' -f1; }
export KONTO_TOKENS="[{\"sha256\":\"$(hash "$TOKEN")\",\"creditor\":\"stadtwerke-musterstadt\",\"actor\":\"clerk:anna\"}]"
V=crates/konto-bill/tests/fixtures/household.json
export KONTO_CREDITORS="{\"stadtwerke-musterstadt\":$(jq -c .request.seller $V)}"
cargo run -p kontod
```

Every variable can come from a file instead: `KONTO_TOKENS_FILE=/run/secrets/tokens`
reads `KONTO_TOKENS` from it, for Docker and Kubernetes secrets. Setting both is refused.

## Probes and metrics

The operations listener (`KONTO_OPS_BIND`) is apart from the API, so probes and metrics
are never public. `GET /livez` answers while the process runs; `GET /readyz` answers 200
while the database answers and 503 with `Retry-After` otherwise, with no detail (the
reason goes to the log). A ready kontod adds one `Warnung:` line for what an operator must
fix but that does not stop it: a security.txt missing, failing, expired or expiring within
30 days, or a legal text missing while the portal is served. `GET /metrics` is OpenMetrics text:

| Metric | |
|---|---|
| `konto_outbox_head` | the position of the newest event written |
| `konto_events_delivered_total` | events pushed to subscribers |
| `konto_delivery_failures_total` | failed push attempts |
| `konto_subscriber_lag{subscriber}` | events a subscriber has not received yet |

No label names a customer, an account or a person. `kontod healthcheck` asks `/readyz` and
exits with 0 when it is ready, for a container without a shell. `GET /health` on the API
answers while the process runs, for a load balancer.

`GET /.well-known/security.txt` serves the operator's own signed file; see
[security.txt](@/docs/security.md#security-txt) for drafting and signing it.

## Tokens and roles

A bearer token names exactly one creditor, one actor and one role. The
[authorization policy](@/docs/security.md#who-may-do-what) decides every request before
its body is read, so a caller learns nothing about the rules of a route it may not use.

| Role | May |
|---|---|
| `clerk` (default) | everything for its creditor; verifying a payout account takes a second clerk |
| `producer` | deliver charges with their [evidence](@/docs/evidence.md) and sections, state the [holder](@/docs/delivery.md#how-a-holder-receives-bills) of its contracts, preview an explicit bill request, pull its engine's orders and the claims behind them, read its sites' bindings and its engine's [events](@/docs/subscribe.md) |
| `courier` | list deliveries, fetch a bill's PDF and XRechnung, report sent or failed |
| `portal` | read the overview, statement, items and a bill's JSON, evidence, HTML, PDF and XRechnung |
| `adapter` | bind [sites](@/docs/collections.md#sites) to accounts and revoke them, nothing else |
| `subscriber` | read the operator's [events](@/docs/subscribe.md), nothing else |
| `accounting` | cut, read and report [Übergaben](@/docs/general-ledger.md) to the general ledger, fetch their DATEV batches, and read the month, nothing else |
| `bank` | the [bank channel](@/docs/ebicsd.md): take runs from the outbox to the bank, report their transmission, deliver the bank's files, nothing else |

A customer who [signs in with a passkey](@/docs/sign-in.md) gets a session instead of a
token, with the role `customer`: the same reads, limited to the accounts of their current
grants, and their own sharing. No token can have this role. A colleague invited to the
[Desk](@/docs/desk.md) signs in the same way and acts as `clerk`, in their own name.

The [HTTP API](@/docs/api.md) lists the roles of every route. An engine may also send its
documents as [signed events](@/docs/events.md) instead of calling these routes.

## The invoicing profile

`KONTO_CREDITORS` holds, per creditor, what its invoices state: name, address, tax number
or VAT ID, contact, electronic address, IBAN, SEPA creditor identifier and the register
entry (`register`, such as `HRB 12345, Amtsgericht Musterstadt`). A statement of charges
not subject to VAT carries no VAT ID, so it names the seller by the register entry; it is
refused without one. The IBAN and
creditor identifier are checked when the service starts, and every token's creditor needs
a profile. No route can change it, so a stolen token cannot redirect payments.

## Tenancy

Each creditor is a tenant with its own books, series, inbox and deliveries. A request may
name the creditor it addresses with `?creditor=`; the policy's tenant rule refuses every
creditor but the caller's own, and the handlers read and write only the creditor the policy
allowed. An account of another creditor answers exactly like one that does not exist.

## Persistence

kontod uses portable SQL through `sqlx`: SQLite for development and tests, PostgreSQL in
production. Every booking (seal, receive, allocate) is stored as a command together with
the journal head after it, and committed in one transaction with everything it causes:
the bill, the series advance, the used review, the charges it takes from the inbox and
the bill's delivery. If the commit fails, the books in memory are rebuilt from the
database.

On first use, a creditor's books are rebuilt by replaying its commands through the same
pure functions; every journal head must equal the stored one, or the creditor answers
`503 integrity_failure`. This finds a changed or lost command. The heads are plain
digests, so a writer who rewrites a head with its command is not caught; restrict write
access to the database accordingly.

Several instances can share one database: a command's position is its primary key, so an
instance whose books are behind gets a conflict, rebuilds and can retry.

## Upgrades

At start kontod brings the database to its schema, each migration in one transaction with
its record in `schema_migrations`; instances starting together are safe. A database whose
schema this kontod does not continue (one from before the current baseline, or one a newer
kontod has migrated) is refused untouched, with a German message; there is no downgrade.
Back up the database before you start a new kontod.

## Erasure

`POST /v1/accounts/{account}/erasure` with `{"basis":"request","client_reference":"…"}`
erases an account's personal data that no law requires konto to keep: the holder, what
engines stated about it and the delivery choice, mandates, the change log, unbilled charges, the
[evidence](@/docs/evidence.md) of every charge, invitations and grants, and
the sign-in of every person left without a grant. The sealed bills, their deliveries,
the numbers and amounts of [invoices from elsewhere](@/docs/receivables.md), the payments and
the books stay. Treating an issued invoice as a Buchungsbeleg, bills are
kept eight years [AO § 147 Abs. 3 Satz 1, Abs. 1 Nr. 4] [HGB § 257 Abs. 4 Satz 1, Abs. 1
Nr. 4] and the books ten [AO § 147 Abs. 3 Satz 1, Abs. 1 Nr. 1] [HGB § 257 Abs. 4 Satz 1,
Abs. 1 Nr. 1], counted from the end of the year of the last bill or booking [AO § 147
Abs. 4] [HGB § 257 Abs. 5].

The answer is the `erasure@1` document, and konto emits it as `de.konto.account.erased` to
the operator and to every engine that held a site of the account or stated its holder: it
names every engine contract the account had, what konto keeps and until when, and with
`KONTO_PUBLIC_URL` where to confirm. Engines confirm with `POST
/v1/erasures/{id}/confirmations`; a clerk reads them at `GET /v1/erasures/{id}`.

## One clock, for the customer's own actions

Bookings read no clock. Every date they need, issue and due dates, the day of an
allocation or assessment, comes with the request. Around midnight in Germany a server's
"today" is often wrong; a date in the request is never ambiguous and always testable.

Customers act in their own time: invitations, ceremonies, sessions and delegations expire,
a mandate given online is dated today, consent to e-mail too, and every change to access,
payment and delivery is logged with its time. kontod reads one clock for that, and for
nothing else. In development it can be [simulated](@/docs/demo.md#the-clock).

## Limits

| Limit | Value |
|---|---|
| request body | 16 MiB, an evidence document 4 MiB |
| charges per delivery | 1,000 |
| charges per bill | 10,000 |
| deliveries per list | 500 |
