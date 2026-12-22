+++
title = "Receive konto's events"
description = "konto writes a CloudEvent with every fact it books. Read them by cursor from GET /v1/feed, or have kontod push them signed and in order."
weight = 77

[extra]
seo_title = "Receive billing events by feed or signed webhook"
topic = "Embed and integrate"
+++

Every fact konto books, a payment, a sealed bill, a suspension, a payout, writes a
[CloudEvent](https://cloudevents.io) in the same transaction: no event without its fact,
no fact without its event. Your systems read them by cursor, or kontod pushes them.

## What konto emits

| `type` | For | When |
|---|---|---|
| `de.konto.payment.booked` | operator | a payment was booked to an account |
| `de.konto.payment.released` | operator | what is left of a payment for one contract now counts for the whole account |
| `de.konto.payment.returned` | operator | a payment was taken back: what it settled is open again |
| `de.konto.payment.outcome` | engine | what became of money for the engine's contract or charges; `data` is its `payment-outcome@1` document |
| `de.konto.holder.changed` | engine | the holder changed in the portal how bills reach them; `data` is the engine's `account-holder@1` with konto as producer |
| `de.konto.bill.sealed` | operator | a bill was sealed; `data` is its `bill@1` document |
| `de.konto.bill.delivered` | operator | a sealed bill went out by e-mail or post |
| `de.konto.mandate.changed` | operator | a SEPA mandate was granted or ended |
| `de.konto.suspension.decided` | operator, engine | a person approved or declined a suspension |
| `de.konto.order.requested` | engine | konto asks the engine to suspend or resume sites; `data` is the `order@1` request |
| `de.konto.suspension.lifted` | operator, engine | a suspension was lifted, by payment or because its site left the account |
| `de.konto.site.bound`, `de.konto.site.revoked` | operator, engine | a site of the engine's contract joined or left an account |
| `de.konto.payout.confirmed`, `.executed`, `.returned` | operator | a payout run was confirmed; the bank executed or returned a transfer |
| `de.konto.debit.confirmed`, `.returned` | operator | a direct debit run was confirmed; the bank rejected or returned a debit, with its reason code |
| `de.konto.account.erased` | operator, every engine that held a site | an account's personal data was erased; `data` is the `erasure@1` document |

`GET /v1/event-types` lists them with their `dataschema`. konto's own types carry ids,
states and dates, never a name, an address, an IBAN or an amount; their JSON Schemas are
published under [`/schemas/events/v1/`](https://hupe1980.github.io/konto/schemas/events/v1/de.konto.payment.booked.json).
A subscriber that needs more reads it through the [API](@/docs/api.md) with its own
authorization. An engine receives only events about its own contracts; nothing reaches
another creditor.

Every event carries `id` (a UUIDv7), `source` (`{KONTO_PUBLIC_URL}/tenants/{creditor}/kontod`),
`time`, `subject`, `dataschema`, `dataclassification` `confidential` with `dataregulation`
`GDPR`, `correlationid`, and who acted as `authtype` and `authid`. Events of one account
share its `partitionkey`.

## What an engine learns about money

An engine reads what became of money for its contracts from one profile, `payment-outcome@1`,
one document per engine and movement, never a name or an IBAN:

| `state` | When | Names |
|---|---|---|
| `booked` | a payment with the contract's RF reference is on the account | `contract`, `rf_reference`, `direction` `in` |
| `released` | what is left of it counts for the whole account | `contract` |
| `returned` | the bank or a clerk took a payment back, or a payout came back | `reason` (ISO 20022, `NARR` for a clerk's words), the charges owed again |
| `set_off` | a payout or debit run settled a debit with a credit | `settled`: the engine's charges on either side, with the part |
| `paid_out` | the bank executed a payout | `settled`: the engine's credit charges it paid, `direction` `out` |

`settled[].charge` is the engine's own `client_reference`; the parts of one movement add up to
what it moved. A credit from payments alone names no charge and tells no engine. An invoice
handed in from elsewhere names no charge either: settling it tells nobody.

Which debits a credit settles is the contract's `set_off` in
[`collection-terms@1`](@/docs/collections.md): `none`, `own_contract` (the default) or
`any`. A credit that may settle nothing open is paid out in full beside it.

## Read the feed

```sh
curl -H "Authorization: Bearer $TOKEN" "https://konto.example/v1/feed?after=0&limit=100"
```

```json
{"events": [{"specversion": "1.0", "type": "de.konto.payment.booked", "id": "0193…", …}], "next": 41}
```

Read again with `after=41`. Events come in the order konto wrote them, and a page never
skips one. `filter` takes a [Subscriptions API](https://github.com/cloudevents/spec/blob/main/subscriptions/spec.md)
filter list, such as `[{"prefix":{"type":"de.konto.payout."}}]` or, for an engine,
`[{"exact":{"dataschema":"urn:open-utility-stack:payment-outcome:1"}}]`; `next` then still
moves past what did not match.

A `subscriber` token reads the operator's events, a `producer` token its engine's:

```sh
export KONTO_TOKENS='[…, {"sha256":"…","creditor":"stadtwerke-musterstadt","actor":"subscriber:erp","role":"subscriber"}]'
```

Events are kept 30 days after every push subscriber received them. A cursor older than
that answers `410` gone, its `next` the cursor to continue from; reconcile the gap through the
API.

## Have them pushed

```sh
export KONTO_PUBLIC_URL=https://konto.example
export KONTO_SUBSCRIBERS='[{"name":"erp","creditor":"stadtwerke-musterstadt",
  "url":"https://erp.example/konto/events","keys":["whsec_…"],
  "filter":[{"prefix":{"type":"de.konto.bill."}}]}]'
```

kontod posts each event as `application/cloudevents+json`, signed as
[Standard Webhooks](https://www.standardwebhooks.com) with the subscriber's key, one at a
time and in order. A `2xx` answer moves on; anything else, or no answer within 10 seconds,
is retried after 2, 4, 8 … seconds, at most an hour apart, and holds the events behind
it. A new subscriber starts with the events written after it was added. Name `engine`
to push an engine's events instead of the operator's; `keys` takes a second key while you
rotate.

Deduplicate by `source` and `id`: a delivery may arrive twice when your answer was lost.
`GET /v1/subscriptions` shows a clerk how far each subscriber got and its last error;
`konto_subscriber_lag` on the [operations listener](@/docs/kontod.md#probes-and-metrics)
alerts before anyone asks.

To receive them in Rust, [build your own service](@/docs/build-a-service.md).
