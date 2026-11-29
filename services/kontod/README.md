# kontod

konto as an HTTP service: the bill, its documents and delivery, the ledger, collections,
the account screen and customer sign-in with passkeys, one tenant per creditor.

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
export KONTO_CREDITORS="{\"stadtwerke-musterstadt\":$(jq -c .seller crates/konto-bill/tests/fixtures/household.json)}"
cargo run -p kontod                                         # listens on 127.0.0.1:8080
```

Every variable is in [Run kontod](https://hupe1980.github.io/konto/docs/kontod/#configure).

`GET /openapi.json` (also [`openapi.json`](openapi.json)) is the contract; a test keeps it
equal to the router.

## Guides

- [Run kontod](https://hupe1980.github.io/konto/docs/kontod/): configuration, roles, tenancy, persistence
- [Deliver charges](https://hupe1980.github.io/konto/docs/charge-inbox/): producers, the inbox, preview, review, confirm
- [Deliver bills](https://hupe1980.github.io/konto/docs/delivery/): consent, the outbox, the courier
- [Customer sign-in](https://hupe1980.github.io/konto/docs/sign-in/): passkeys, sharing, locking a lost device out
- [Payment and delivery](https://hupe1980.github.io/konto/docs/self-service/): the SEPA mandate, e-mail or post
- [HTTP API](https://hupe1980.github.io/konto/docs/api/) and [refusal codes](https://hupe1980.github.io/konto/docs/refusals/)
