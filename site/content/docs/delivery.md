+++
title = "Deliver bills"
description = "Who a bill goes to and how it gets there: the holder from the contract system, e-mail with consent or post, and a courier that sends and reports back."
weight = 80

[extra]
seo_title = "Deliver bills: recipient, consent, e-mail and post"
topic = "Run kontod"
+++

A sealed bill that never reaches the customer is a missed payment and a complaint. kontod
queues every bill's delivery in the same transaction that seals it, and a courier, your
mail, print or portal adapter, sends it.

## How a holder receives bills

The engine that signed the customer states who bills are addressed to, with its own token:

```json
POST /v1/accounts/VK-1000123/holder
{
  "profile": "account-holder@1",
  "client_reference": "holder-H-4711-2027-01-01",
  "producer": "mako",
  "holder": "mako:holder/H-4711",
  "party": { "kind": "individual", "given_name": "Erika", "family_name": "Mustermann" },
  "contracts": ["mako:vertrag/V-77"],
  "postal_address": { "street": "Musterstraße", "house_number": "4",
                      "postal_code": "12345", "city": "Musterstadt", "country": "DE" },
  "contact": { "email": "erika@example.org" },
  "delivery": { "channel": "email", "consented_on": "2026-11-28" },
  "language": "de",
  "valid_from": "2027-01-01"
}
# {"account":"VK-1000123","holder":"mako:holder/H-4711","use":"now","valid_from":"2027-01-01","delivery":"email"}
```

A person is named in parts (`title`, `given_name`, `family_name`) or whole as `full_name`,
for a system that keeps one name field; the bill carries a whole name as given, never split.
A member the profile does not know, or a missing one, is refused `422 document_invalid`, and
the detail names its path, such as `party: unknown field nickname`.

A move or a new name is a new statement with a new `client_reference` and the day it holds
from; `use` says what konto made of it:

| `use` | Meaning |
|---|---|
| `now` | bills sealed from today on go to this holder |
| `later` | kept, and used from `valid_from` on |
| `outdated` | a later statement is already in use |
| `other_holder` | the account is led by another holder id, the one stated first; kept, not used |

The first statement about an account is used at once, whatever its day, so a first bill
always finds a recipient. The same document again is a replay; other content under its
reference is `422 duplicate_id`. Bills go to `billing_address` where there is one, else to
`postal_address`. konto keeps neither the phone number nor the language.

konto delivers by e-mail, over PEPPOL or by post, and takes the four channels of a statement
like this:

| `channel` | konto |
|---|---|
| `email` | by e-mail; `consented_on`, else the day the statement arrived, is recorded as the consent [UStG § 14 Abs. 1 Satz 5]; a future day is refused |
| `post` | by post |
| `portal` | by e-mail to `contact.email`, by post without one; the bill is in the portal either way |
| `peppol` | over PEPPOL to `peppol_id`, as XRechnung in UBL; the scheme must be a live EAS code, and a participant `0204:…` is also the Leitweg-ID on the bill |

An organization is a business: in Germany it receives an e-invoice, never paper alone
[UStG § 14 Abs. 2 Satz 2 Nr. 1], and needs no consent to it [UStG § 14 Abs. 1 Satz 5].
Stated with `post`, its bills go by e-mail to `contact.email`; without an address or PEPPOL
participant the statement is refused `422 einvoice_route_missing`, and so is a switch to post
or a failed delivery requeued to paper.

Once the holder or a clerk has chosen the delivery in konto, that choice stands and later
statements no longer change it. The engine whose statement leads the account learns of the
choice in the same transaction: `de.konto.holder.changed` carries its own `account-holder@1`
back, with `producer` `konto`, the new `delivery` and `contact.email`, and the day of the
change as `valid_from` and, for e-mail, as `consented_on`.

Without an engine that states holders, a clerk records the buyer, and may correct one:

```json
PUT /v1/accounts/VK-1000123/holder
{
  "buyer": {
    "name": "Erika Mustermann",
    "address": { "lines": ["Musterstraße 4"], "post_code": "12345", "city": "Musterstadt", "country": "DE" }
  }
}
```

A clerk's correction holds until the engine states something newer. `GET` answers the holder
in use, its delivery, who stated it (`stated_by`) and a change ahead (`next`).

A holder a clerk entered receives bills by post; the holder or a clerk switches to e-mail
with consent ([Payment and delivery](@/docs/self-service.md)). Sending an invoice
electronically needs the recipient's consent, unless the B2B e-invoice obligation applies
[UStG § 14 Abs. 1 Satz 5]. Energy suppliers must offer free electronic transmission and
paper at least once a year [EnWG § 40b Abs. 1 Satz 2 Nr. 2, 3].

## What a delivery carries

| Field | Value |
|---|---|
| `number`, `account` | the bill |
| `channel` | `email`, `peppol` or `post` |
| `address` | the e-mail address, the PEPPOL participant, or the postal address as lines |
| `document` | `pdf`; `xrechnung` for a public buyer (with Leitweg-ID) by e-mail; `xrechnung-ubl` over PEPPOL |
| `subject`, `text` | the German message: „Ihre Rechnung R-2027-000001“, amount, due date and how it is paid |
| `status` | `pending`, `sent` or `failed`, with the courier's `reference` or `reason` |

The PDF always carries the e-invoice inside, so one attachment serves people and
accounting software.

## The courier

A token with the role `courier` sees only deliveries, the bills' PDF and XRechnung, and
its reports.

```sh
K=(-H "Authorization: Bearer $COURIER" -H 'Content-Type: application/json')
curl -s "${K[@]}" localhost:8080/v1/deliveries          # pending, oldest first, at most 500
curl -s "${K[@]}" localhost:8080/v1/bills/R-2027-000001/pdf > R-2027-000001.pdf
curl -s "${K[@]}" -d '{"reference":"<message-id>"}' localhost:8080/v1/deliveries/R-2027-000001/sent
curl -s "${K[@]}" -d '{"reason":"Postfach existiert nicht"}' localhost:8080/v1/deliveries/R-2027-000001/failed
```

Reports are idempotent: the same report again answers the delivery unchanged; a
different report on a settled delivery answers `409 delivery_settled`. References are at
most 200 and reasons at most 500 characters, without control characters.

## When a delivery fails

A clerk sees failed deliveries with `GET /v1/deliveries?status=failed` and sends one
again, by post if the e-mail address no longer works:

```sh
C=(-H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json')   # a clerk's token
curl -s "${C[@]}" -d '{"channel":"post"}' localhost:8080/v1/deliveries/R-2027-000001/requeue
```

konto never retries on its own; the courier decides how often to try a channel.

## Transport

konto does no network I/O. The courier's channel carries the bill: use TLS for SMTP and
sign your mail (DKIM). A forged PDF would still recompute: see
[what a digest proves](@/docs/bill.md#the-digest).
