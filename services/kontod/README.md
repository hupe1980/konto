# kontod

konto as an HTTP service: the bill, its documents and delivery, the ledger and its handover
to the general ledger, payouts, direct debits and bank statements, collections and
suspensions, the account screen, signed events in and out, customer and staff sign-in, the
clerks' search and worklist, one tenant per creditor, every route decided by a Cedar policy
(`policy/konto.cedar`).

```sh
just portal   # the sandbox: in memory, two household bills, passkey sign-in on localhost
```

To run it with your own configuration:

```sh
export KONTO_DATABASE_URL='sqlite://konto.db?mode=rwc'     # postgres://… in production
export KONTO_REVIEW_KEY="$(openssl rand -hex 32)"
TOKEN="$(openssl rand -hex 24)"
hash() { printf %s "$1" | shasum -a 256 | cut -d' ' -f1; }
export KONTO_TOKENS="[{\"sha256\":\"$(hash "$TOKEN")\",\"creditor\":\"stadtwerke-musterstadt\",\"actor\":\"clerk:anna\"}]"
export KONTO_CREDITORS="{\"stadtwerke-musterstadt\":$(jq -c .request.seller crates/konto-bill/tests/fixtures/household.json)}"
cargo run -p kontod                       # the API on 127.0.0.1:8080, probes and metrics on :9090
```

Every variable is in [Run kontod](https://hupe1980.github.io/konto/docs/kontod/#configure).

`GET /openapi.json` (also [`openapi.json`](openapi.json)) is the contract; a test keeps it
equal to the router. `/.well-known/api-catalog` names it. The operator's signed security.txt
(`kontod security-txt` drafts it) and legal texts come from `KONTO_SECURITY_TXT` and
`KONTO_LEGAL`; `/readyz` warns when either needs attention.

## Guides

- [Run kontod](https://hupe1980.github.io/konto/docs/kontod/): configuration, roles,
  tenancy, persistence
- [Deliver charges](https://hupe1980.github.io/konto/docs/charge-inbox/): producers, the
  inbox, preview, review, confirm
- [Deliver bills](https://hupe1980.github.io/konto/docs/delivery/): the holder from the
  contract system, delivery channels, the courier
- [Send events](https://hupe1980.github.io/konto/docs/events/): signed CloudEvents from the
  engines
- [Receive konto's events](https://hupe1980.github.io/konto/docs/subscribe/): the feed, push
  delivery, the catalogue
- [Invoices from elsewhere](https://hupe1980.github.io/konto/docs/receivables/): another
  system's invoices, owed and collected here
- [Collections](https://hupe1980.github.io/konto/docs/collections/): assessment, and a
  suspension from proposal to the engine's outcome
- [To the general ledger](https://hupe1980.github.io/konto/docs/general-ledger/): the
  mapping, the Übergabe, DATEV batches, reconciliation, the month
- [Feed-in and payouts](https://hupe1980.github.io/konto/docs/payouts/): Gutschrift, payout
  accounts, runs, returns
- [The bank side](https://hupe1980.github.io/konto/docs/bank/): direct debit runs, bank
  statements, returns, taking over another ledger
- [Deliver bills](https://hupe1980.github.io/konto/docs/delivery/): consent, the outbox, the
  courier
- [Customer sign-in](https://hupe1980.github.io/konto/docs/sign-in/): passkeys, sharing,
  locking a lost device out
- [Payment and delivery](https://hupe1980.github.io/konto/docs/self-service/): the SEPA
  mandate, e-mail or post
- [The clerk's Desk](https://hupe1980.github.io/konto/docs/desk/): staff sign-in, search,
  the worklist
- [Security](https://hupe1980.github.io/konto/docs/security/): who may do what, events, the
  header baseline, security.txt, limits
- [HTTP API](https://hupe1980.github.io/konto/docs/api/) and [refusal
  codes](https://hupe1980.github.io/konto/docs/refusals/)
