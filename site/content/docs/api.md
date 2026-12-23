+++
title = "HTTP API"
description = "Every kontod route with the roles that may call it, the problem format of errors, status codes and the OpenAPI document."
weight = 105

[extra]
seo_title = "kontod HTTP API: routes, roles and OpenAPI"
topic = "Reference"
+++

kontod speaks JSON over HTTP. Every `/v1` route acts for the creditor of the bearer token,
or of the signed-in customer's session, and admits only the roles listed: the [authorization
policy](@/docs/security.md#who-may-do-what) decides every request. The machine-readable
contract is [openapi.json](https://hupe1980.github.io/konto/openapi.json), also served by
kontod at `GET /openapi.json`; a test keeps it, and this page, equal to the router.

## Routes

| Route | Roles | Does |
|---|---|---|
| `GET /health` | none | liveness |
| `GET /.well-known/security.txt` | none | the operator's signed security.txt (RFC 9116), byte for byte; 404 without one ([security](@/docs/security.md#security-txt)) |
| `GET /security.txt` | none | `308` to `/.well-known/security.txt` |
| `GET /.well-known/api-catalog` | none | the API catalog (RFC 9727): this API, its OpenAPI document, this guide and the event types |
| `GET /openapi.json` | none | the OpenAPI document |
| `GET /v1/legal` | none | the operator's imprint, privacy notice and accessibility statement for the Kundenportal |
| `POST /v1/charges` | producer, clerk | deliver `rated-charge@1` documents for an account; a correction names the original line of the account with the same VAT and takes the next position of that line; it never takes the line past zero; a new price comes as Storno and new rating in one delivery |
| `PUT /v1/charges/{charge}/evidence` | producer, clerk | deliver the [evidence](@/docs/evidence.md) of a charge: accepted only under the digest the charge carries, when its intervals add up |
| `POST /v1/events` | a configured sender (signature) | the umbrella's [events](@/docs/events.md): one CloudEvent or a batch, signed |
| `POST /v1/sections` | producer, clerk | deliver bill sections |
| `POST /v1/bills/preview` | producer, clerk | preview an explicit bill request |
| `GET /v1/bills/{number}` | clerk, portal, customer | a sealed bill with konto's verdict, its title, the charges that have evidence, the e-invoice it carries and how each correction line reads |
| `GET /v1/bills/{number}/evidence/{charge}` | clerk, portal, customer | what the check of one line down to its intervals needs |
| `GET /v1/bills/{number}/document` | clerk, portal, customer | the sealed bill as the umbrella's `bill@1` document |
| `POST /v1/accounts/{account}/erasure` | clerk | erase the account's personal data that no law requires konto to keep; answers the `erasure@1` document and emits it to the operator and the engines |
| `GET /v1/erasures/{id}` | clerk | an erasure and the engines' confirmations |
| `POST /v1/erasures/{id}/confirmations` | producer, clerk | an engine confirms it erased its copies |
| `GET /v1/bills/{number}/xrechnung` | clerk, courier, portal, customer | the XRechnung, `?syntax=cii` (default) or `ubl` |
| `GET /v1/bills/{number}/html` | clerk, portal, customer | the German HTML bill |
| `GET /v1/bills/{number}/pdf` | clerk, courier, portal, customer | the PDF with the e-invoice embedded |
| `GET /v1/deliveries` | clerk, courier | deliveries by `?status=pending` (default), `sent` or `failed` |
| `POST /v1/deliveries/{number}/sent` | clerk, courier | report a delivery sent, with the courier's reference |
| `POST /v1/deliveries/{number}/failed` | clerk, courier | report a delivery failed, with a reason |
| `POST /v1/deliveries/{number}/requeue` | clerk | send a failed delivery again, by post if asked |
| `POST /v1/payments` | clerk | book a received payment; with `contract` it pays that contract only |
| `GET /v1/payments/{id}` | producer (its contracts), clerk | a [payment made for one contract](@/docs/bank.md#payments-for-one-contract): received, still open, still kept |
| `POST /v1/payments/{id}/release` | producer (its contracts), clerk | what is left of it settles the whole account |
| `POST /v1/payments/{id}/return` | clerk | take back a payment booked by mistake, `{reason}`: what it settled is owed again |
| `PUT /v1/payment-references/{reference}` | producer (its contracts), clerk | register the RF reference a contract is paid under |
| `DELETE /v1/payment-references/{reference}` | producer (its contracts), clerk | end it for later payments |
| `POST /v1/receivables` | producer, clerk | book an [invoice another system sealed](@/docs/receivables.md), or its cancellation, by number and digest |
| `GET /v1/accounts/{account}/charges` | clerk | the account's open charges (the inbox): each line, then its corrections in the order of its history; and as `lines` to read, the earliest end first, with their net |
| `GET /v1/accounts/{account}/holder` | clerk | the buyer, its delivery, who stated it, a change ahead and the self-billing agreement, with its `ETag` |
| `POST /v1/accounts/{account}/holder` | producer (its engine) | [state the holder](@/docs/delivery.md#how-a-holder-receives-bills) of the engine's contracts, with an address and a delivery channel, from a day on (`account-holder@1`) |
| `PUT /v1/accounts/{account}/holder` | clerk | the buyer bills are addressed to, and a generator's self-billing agreement; e-mail address, channel and mandate stay |
| `GET /v1/accounts/{account}/overview` | clerk, portal, customer | the account screen: open, last bill with change, Verlauf |
| `GET /v1/accounts/{account}/statement` | clerk, portal, customer | the Kontoauszug |
| `GET /v1/accounts/{account}/items` | clerk, portal, customer | the open items |
| `POST /v1/accounts/{account}/bills/preview` | clerk | preview the next document from the inbox, and what waits for another |
| `POST /v1/accounts/{account}/bills/review` | clerk | review the next document: its number and the review |
| `POST /v1/accounts/{account}/bills/confirm` | clerk | seal, book, take the charges and queue the delivery |
| `POST /v1/accounts/{account}/allocations/review` | clerk | review a payment's allocation |
| `POST /v1/accounts/{account}/allocations/confirm` | clerk | confirm it |
| `POST /v1/accounts/{account}/collections/assess` | clerk | assess the account's claims against the contracts' terms, sent or stored |
| `POST /v1/accounts/{account}/suspensions/proposal` | clerk | propose suspending a contract, with the bound sites a decision may name |
| `POST /v1/accounts/{account}/suspensions/decision` | clerk | decide it; an approval hands the engine an `order@1` |
| `GET /v1/accounts/{account}/suspensions` | clerk | the decisions and their orders (suspend, resume) per site |
| `GET /v1/orders` | producer (its engine), clerk | the open `order@1` requests an engine pulls |
| `GET /v1/orders/claims` | producer (its engine), clerk | the claims the reviewer decided on behind an order (`?client_reference=`), each with the engine's own charge references and evidence digests |
| `POST /v1/sites` | adapter, clerk | bind a site of an engine's contract to an account |
| `GET /v1/sites` | producer (its engine), adapter, clerk | a site's binding (`?component=`) or an account's (`?account=`) |
| `DELETE /v1/sites/{id}` | adapter, clerk | revoke a binding; lifts the site of an open suspension |
| `POST /v1/accounts/{account}/invitations` | clerk | invite the account's holder; the code is shown once |
| `GET /v1/accounts/{account}/access` | clerk | who may read the account, with their passkeys, provider logins and pending invitations |
| `DELETE /v1/accounts/{account}/access/{id}` | clerk | revoke a grant or end a pending invitation |
| `DELETE /v1/passkeys/{id}` | clerk | remove a passkey (a lost device) and end its sessions |
| `DELETE /v1/identities/{id}` | clerk | remove a provider login's link and end its sessions |
| `GET /v1/accounts/{account}/settings` | clerk, customer (holder) | how the holder pays and receives bills; the mandate text; the changes (clerk) |
| `PUT /v1/accounts/{account}/payment` | clerk, customer (holder) | grant a SEPA direct debit mandate, or switch to transfer |
| `PUT /v1/accounts/{account}/delivery` | clerk, customer (holder) | bills by e-mail with consent, or by post |
| `PUT /v1/accounts/{account}/payout-account` | clerk, customer (holder) | where credit is paid out; unverified until a second clerk checks it |
| `DELETE /v1/accounts/{account}/payout-account` | clerk, customer (holder) | end the payout account |
| `POST /v1/accounts/{account}/payout-account/verification` | clerk (not the one who entered it) | verify the payout account |
| `POST /v1/payouts/review` | clerk | review a payout run: who is paid, who is skipped and why |
| `POST /v1/payouts` | clerk | confirm it: book the transfers, keep the pain.001 file |
| `GET /v1/payouts` | clerk | the transfers, of one account (`?account=`) or all |
| `POST /v1/payouts/{id}/outcome` | clerk | what the bank did: `executed`, or `returned` (booked back as credit) |
| `GET /v1/payout-runs/{run}` | clerk | a run and its transfers |
| `GET /v1/payout-runs/{run}/pain.001` | clerk | the run's SEPA credit transfer file |
| `POST /v1/bank/files` | clerk, bank | read a camt.053, camt.054 or pain.002 file of the own account and book what it reports |
| `GET /v1/bank/outbox` | clerk, bank | the runs on their way to the bank, earliest due first; `?state=` `open` (default), `sending`, `sent`, `uncertain`, `refused` or `all` |
| `GET /v1/bank/outbox/{run}` | clerk, bank | the run's file as stored, with `Repr-Digest` |
| `POST /v1/bank/outbox/{run}/claim` | clerk, bank | take an open run for sending, naming its file's `digest`; once only |
| `POST /v1/bank/outbox/{run}/sent` | clerk, bank | the bank holds it: `order_id` from the bank channel; a clerk may report any unsent run |
| `POST /v1/bank/outbox/{run}/failed` | clerk, bank | a claimed run `refused`, `uncertain` or `unsent`, with `reason` |
| `POST /v1/bank/outbox/{run}/requeue` | clerk | put a run back in the outbox, after checking with the bank |
| `GET /v1/bank/lines` | clerk | the bank lines, newest first; `?state=open` is the queue |
| `POST /v1/bank/lines/{id}/assign` | clerk | book an open line: money in as a payment for an account, money out as the return of a payment |
| `POST /v1/bank/lines/{id}/dismiss` | clerk | close an open line without booking, with a reason |
| `POST /v1/debits/review` | clerk | review a direct debit run: whom it debits, whom it skips and why |
| `POST /v1/debits` | clerk | confirm it: book the debits on the collection day, keep the pain.008 file |
| `GET /v1/debits` | clerk | the direct debits, of one account (`?account=`) or all |
| `POST /v1/debits/{id}/return` | clerk | a return the bank reported outside a file: items open again, fee as its own item |
| `GET /v1/debit-runs/{run}` | clerk | a run and its debits |
| `GET /v1/debit-runs/{run}/pain.008` | clerk | the run's SEPA direct debit file |
| `POST /v1/ledger/handovers` | accounting, clerk | cut the next [Übergabe](@/docs/general-ledger.md): 201 a new one, 200 the open one, 204 nothing new |
| `GET /v1/ledger/handovers` | accounting, clerk | the Übergaben, newest first, without their lines (`before`, `limit` up to 100) |
| `GET /v1/ledger/handovers/{number}` | accounting, clerk | one Übergabe with its postings, documents and totals |
| `POST /v1/ledger/handovers/{number}/outcome` | accounting, clerk | what the general ledger did: `posted` with its reference and, optionally, its turnover per account; or `rejected` |
| `GET /v1/ledger/handovers/{number}/datev/{month}` | accounting, clerk | one month of an Übergabe as a [DATEV booking batch](@/docs/general-ledger.md#datev) (`?lines=postings` summed, the default, or `documents`); the same bytes on every request |
| `GET /v1/ledger/months/{month}` | accounting, clerk | the month per day, and whether it can close |
| `POST /v1/ledger/imports` | clerk | take over another ledger: open items, balances and mandates, proven to the cent |
| `GET /v1/feed` | subscriber, producer (its engine's), clerk | [konto's events](@/docs/subscribe.md) for the caller, by cursor (`after`, `limit` up to 500, `filter`) |
| `GET /v1/subscriptions` | clerk | where the events are pushed and how far each subscriber got; never a key |
| `GET /v1/event-types` | none | every event type konto emits and every document it takes |
| `GET /v1/signin` | none | which ways of signing in are on, and the provider's name |
| `POST /v1/signin` | none | start a passkey sign-in |
| `POST /v1/signin/finish` | none | finish it; sets the session cookie |
| `POST /v1/signin/register` | none | start setting up a passkey with an invitation |
| `POST /v1/signin/register/finish` | none | finish it; starts the grant and a session |
| `POST /v1/signin/oidc` | none | start a sign-in at the operator's provider; answers its address |
| `GET /v1/signin/oidc/callback` | the provider's redirect | finish it and go back to the portal |
| `POST /v1/signout` | customer, staff | end the session; answers the provider's logout address for a provider session |
| `GET /v1/me` | customer, staff | the signed-in person and their accounts at every creditor, with what is open and how it is paid; for staff, the companies they work for |
| `GET /v1/staff` | clerk | the company's staff, how each signs in, open staff invitations and the grants ended last |
| `POST /v1/staff/invitations` | clerk | invite a colleague by name; the code is shown once and valid 14 days |
| `DELETE /v1/staff/{id}` | clerk | end a staff grant at once or withdraw a staff invitation; never one's own last |
| `GET /v1/search` | clerk | [find an account](@/docs/desk.md#find) by number, holder name, bill number or mandate reference (`?q=`, 2 to 100 characters, at most 20) |
| `GET /v1/worklist` | clerk | [what waits for a person](@/docs/desk.md#the-worklist): returned debits, unplaced bank lines, payout accounts to verify, undelivered bills |
| `POST /v1/me/invitations` | customer, staff | redeem another invitation, of any creditor of the sign-in: an account, or a place on its staff |
| `GET /v1/me/delegations` | customer (holder) | who else may read the accounts the person holds, at every creditor |
| `POST /v1/me/delegations` | customer (holder) | share an account read-only until a date |
| `DELETE /v1/me/delegations/{id}` | customer (holder) | revoke a delegation |

In [development mode](@/docs/demo.md#the-clock) only, `/api/v1/dev/clock` reads and sets the
business clock; these routes are not part of the contract.

A `customer` is a session from [customer sign-in](@/docs/sign-in.md): it reaches only the
accounts of its current grants, and its calls that change something must come from the
sign-in origin. A session with accounts at [several companies](@/docs/several-creditors.md)
names one with `?creditor=` on account and bill routes.

A `staff` session is a colleague [invited to the Desk](@/docs/desk.md): it acts as `clerk`
at the company that invited the person, recorded in the person's own name, with the same
rules for changes as a customer's.

## Requests

- Bodies are JSON; an unknown field is refused and named.
- Every authenticated `POST`, `PUT` and `DELETE` takes an optional `Idempotency-Key` (1 to
  255 printable ASCII characters). Sent again with the same request, it answers the first
  answer with `Idempotent-Replayed: true`; while the first runs, `409
  idempotency_key_in_flight`; with another request, `422 idempotency_key_reused`. Where the
  body has its own reference (`client_reference`, else `id`), the key must equal it (`400
  idempotency_key_mismatch`). A key belongs to the token or session that sent it and is
  remembered 30 days; a server error forgets it, so the request can be sent again.
- A confirmation (`…/bills/confirm`, `…/allocations/confirm`, `POST /v1/debits`, `POST
  /v1/payouts`) is idempotent by its review, with or without a key. Sent again by the same
  actor, it answers what it confirmed, with `Idempotent-Replayed: true`, and books nothing.
  A payment sent again under its `id`, and the same report on an Übergabe, are answered the
  same way: the effect is held, so a crash that lost the key's answer still ends in a replay.
- A changeable resource carries a strong `ETag`: the holder (`GET …/holder`) and the
  settings (`GET …/settings`, which covers payment, delivery and payout account). Its `PUT`
  or `DELETE` sends that tag back as `If-Match` [RFC 9110 § 13.1.1]. Without it the answer is
  `428 precondition_required` [RFC 6585 § 3]; when someone changed it since, `412
  precondition_failed`: read again, check, send again. A weak tag never matches. The
  holder's first `PUT` goes without one. A changed resource answers with its new tag.
- `429`, `503` and the two `409`s that pass by themselves carry `Retry-After` in seconds
  [RFC 9110 § 10.2.3].
- Money is a decimal string (`"27.71"`); a JSON number for money is refused.
- Dates are `YYYY-MM-DD`; periods are half-open (`end` is the first day after).
- The request body is at most 16 MiB, an evidence document 4 MiB.

## Errors

Errors are `application/problem+json` documents [RFC 9457]:

```json
{
  "type": "urn:konto:refusal:stale_evidence",
  "title": "Neu prüfen und erneut bestätigen: Seit der Prüfung hat sich eine Eingabe geändert.",
  "status": 409,
  "detail": "Seit der Prüfung haben sich Positionen oder Abschnitte geändert; bitte neu prüfen."
}
```

`type` carries a stable code, `title` says what to do and `detail` what is wrong, both in
German. [Refusal codes](@/docs/refusals.md) lists every code.

| Status | When |
|---|---|
| 400 | a body that is not JSON; an `Idempotency-Key` that is malformed or differs from the body's reference |
| 401 | no or unknown token, without a body; `not_signed_in` or `signin_failed` for a customer; an event without a valid signature |
| 403 | the body names another creditor, the role may not use the route, or a customer call from another origin |
| 404 | an unknown bill or delivery, a payment with nothing open, or an account or bill outside a customer's grants |
| 409 | the state is another than the request assumes: a stale or used review, a number that is not the next one, a delivery already reported otherwise, a line corrected at the same moment, an `Idempotency-Key` whose first request still runs |
| 410 | a feed cursor older than the events konto keeps; the detail says where to continue |
| 413 | a body or a delivery above its limit |
| 422 | an invalid field, an id or number taken by other content, or any other refusal |
| 503 | stored commands do not replay to their recorded state, or customer sign-in is not available |

Another creditor's account or bill answers exactly like one that does not exist.

### What an outbox does with an answer

A sender that delivers from an outbox needs three rules, and no list of codes:

| Answer | Do |
|---|---|
| `2xx` | done; `Idempotent-Replayed: true` says it was done before |
| `Retry-After`, `5xx`, or no answer | send the same request again, after the seconds named or with growing pauses |
| any other `4xx` | stop and show `detail` to a person: the same request will be refused again |

Only `409 correction_conflict` and `409 idempotency_key_in_flight` pass by themselves, and
both say so with `Retry-After`. An id or number already taken by other content is `422`,
because no repetition helps: changed content needs a new id.
