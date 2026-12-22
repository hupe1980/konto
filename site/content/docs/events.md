+++
title = "Send events"
description = "Engines send rated charges, sections, collection terms, products and order outcomes to one webhook, signed with Standard Webhooks and applied once."
weight = 76

[extra]
seo_title = "Send billing events: CloudEvents, Standard Webhooks"
topic = "Run kontod"
+++

An engine that emits the umbrella's events sends them to `POST /v1/events` instead of calling
a route per document. konto reads five profiles:

| `dataschema` | konto |
|---|---|
| `urn:open-utility-stack:rated-charge:1` | puts the charge into the account's inbox, as [`POST /v1/charges`](@/docs/charge-inbox.md); `data.account` names the account |
| `urn:open-utility-stack:bill-section:1` | keeps the contract's section, as `POST /v1/sections` |
| `urn:open-utility-stack:collection-terms:1` | keeps the contract's [dunning terms](@/docs/collections.md); a later document replaces the earlier |
| `urn:open-utility-stack:product-lifecycle:1` | keeps the product: its account, contract, state, sector and `energy` extension, the latest by `time` |
| `urn:open-utility-stack:order:1` | follows a [suspension](@/docs/collections.md#a-suspension-from-proposal-to-the-engine-s-outcome) konto handed out; an order that is not konto's is ignored |

Any other `dataschema` is refused (`profile_not_consumed`). `flex-settlement@1` is not
read: its money reaches konto as `rated-charge@1`.

## Configure the sender

The operator gives each engine a signing key and tells kontod who it is:

```sh
KEY="whsec_$(openssl rand -base64 32)"
export KONTO_SENDERS="[{\"name\":\"mako\",\"creditor\":\"stadtwerke-musterstadt\",\"engine\":\"mako\",
  \"source\":\"https://estate.example/tenants/stadtwerke-musterstadt/mako\",\"keys\":[\"$KEY\"]}]"
```

- `creditor` is the tenant whose data the sender's events are; an event never reaches
  another.
- `engine` is the producer the sender is: it delivers sections, terms and charges only
  under its own contracts ([who may deliver what](@/docs/charge-inbox.md#who-may-deliver-what)),
  and its products and orders are its own.
- `source` is the prefix of every event's `source`, naming the tenant: an `https` URL, or
  a URN (`urn:de:mako:tenant:swm`). An event's source matches when the prefix is followed
  by nothing, `/` or `:`, so `…:swm` never matches `…:swmx`; anything else is refused.
- `keys` holds one key, or two while you rotate: the sender signs with the new one, kontod
  accepts both, then the old one goes.

## Send

Events travel in CloudEvents structured mode, one per request
(`application/cloudevents+json`) or up to 1,000 in a JSON list
(`application/cloudevents-batch+json`), signed as Standard Webhooks:

```text
POST /v1/events
Content-Type: application/cloudevents-batch+json
webhook-id: msg_2Zq1…
webhook-timestamp: 1803891600
webhook-signature: v1,K5oZ…

[{"specversion":"1.0","id":"e-4711","source":"https://estate.example/tenants/stadtwerke-musterstadt/mako",
  "type":"de.mako.product.changed","dataschema":"urn:open-utility-stack:product-lifecycle:1",
  "dataclassification":"confidential","dataregulation":"GDPR","datacategory":"standard",
  "time":"2027-03-01T08:00:00Z","partitionkey":"p-77","data":{"profile":"product-lifecycle@1", …}}]
```

The signature is `v1,` and the base64 HMAC-SHA-256 of `{webhook-id}.{webhook-timestamp}.{body}`
under the key decoded from `whsec_`. Every Standard Webhooks library signs this way.

```json
{"events":[{"id":"e-4711","source":"https://estate.example/…/mako","outcome":"applied"}]}
```

## What konto checks

- **The signature, first.** Before it reads the body, kontod checks the signature against
  every configured key, in constant time, and the timestamp against its clock: at most 5
  minutes apart. Anything else is `401 event_signature`, and nothing is read or stored.
- **The envelope.** `specversion` `1.0`; `id` of 1 to 256 characters without control
  characters; `source` within the sender's prefix; `type`; `dataschema` exactly as above;
  `time` in UTC; `partitionkey`, which orders the events of one entity; `dataclassification`
  one of `public`, `internal`, `confidential`, `restricted`, and `datacategory` whenever
  `dataregulation` is set; `datacontenttype`, if given, JSON; `data` an object. A refusal
  (`event_invalid`) names the event's position and id.
- **The data.** Each document must fit its profile, as the umbrella's invalid cases do
  not; a refusal (`document_invalid`) names the member's path. A charge is checked as on
  `POST /v1/charges`. A field konto does not know is
  ignored, never stored or passed on, so an additive change to a profile breaks nothing.
  An `O` line needs no `tax_rate`.

## Once, and in order

konto keeps every event it applied by sender, `source` and `id`. The same event again is
a replay (`"outcome": "replayed"`); the same id with other content is refused `422
event_conflict`, so a changed document needs a new id. A batch is applied in order: when
one event is refused, those before it stay applied and the problem says how many; send the
batch again and they come back as replays. Every envelope of a batch is checked before
the first is applied, so a malformed batch changes nothing.

A product event older than the state konto keeps (by `time`) is `ignored`, so late
deliveries cannot undo a newer state.
