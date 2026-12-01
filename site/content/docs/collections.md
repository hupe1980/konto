+++
title = "Collections"
description = "Reminders, threats, suspension proposals and payment plans that follow each sector's own collection terms, with a person deciding every suspension."
weight = 60

[extra]
topic = "Money"
+++

One account can hold electricity, broadband and water under three different laws. Each
law says when a customer may be reminded, threatened with a suspension or cut off, and
which claims never count. konto does not know these laws. The engine of each contract
sends its rules as `collection-terms@1`, and konto evaluates them exactly.

## Collection terms

| Term | Says |
|---|---|
| claim nature | civil or public law; a public-law fee gets a reminder and stops |
| minimum arrears | the floor before a threat: an absolute amount, a multiple of the monthly instalment, or a share of the expected annual amount |
| excluded states | claim states that never count as arrears, such as disputed |
| threat lead | from the threat to the earliest suspension, in calendar, working (Mon–Sat) or business days (Mon–Fri) |
| announcement lead | from the decision to the suspension, if the law asks for one |
| suspension | whether the engine suspends at all |
| plan | the instalment ranges the law allows |
| letter blocks | the texts every letter must carry |
| legal basis | the norms the terms implement, as the law cites them |

Public holidays differ per Land and are an input; konto keeps no calendar of law.

## Assess

```rust
use konto_collect::assess;

let a = assess(&case, today)?;
println!("{}", a.contracts[0].summary_de);
// Strom: Rückstand 172,41 € (39,99 € ausgenommen), Schwelle 160,00 €. Nächster Schritt:
// Vorschlag zur Sperrung (Entscheidung durch eine Person), frühestens am 29.03.2027.
```

For every contract the assessment says how much counts as arrears, which claims are
excluded and why, the threshold, the next step (reminder, threat or proposal) and its
earliest date. When a step is not possible yet, it says why, with a code and a German
sentence that names the amount or the date.

## A person decides

A suspension proposal is made only when every term holds. A person then decides against
a fresh assessment, and only an approval with a reason creates a `SuspendOrder`. The type
has no public constructor and no deserialiser, so no other code path can make one. The
order carries the reviewer and the digest of the evidence, never the reason, which may
describe a hardship. The engine then performs the suspension under its own law, and may
refuse.

## Help before dunning

`plan` splits arrears into monthly instalments inside the engine's and the creditor's
ranges, exact to the cent; earlier instalments carry any extra cent:

```text
3 Raten zu je 70,80 €, monatlich ab 15.04.2027, zinsfrei. Zusammen 212,40 €.
```

## In the service

`POST /v1/accounts/{account}/collections/assess` takes the contracts with their terms as
`collection-terms@1` documents, or names a `contract` whose terms the engine sent as an
[event](@/docs/events.md), with the date and the holidays; it reads the account's open
claims from the ledger and answers the assessment. konto counts only claims that are due
and only claims from bills, so the profile's `not_yet_due` and `advance_payment`
exclusions always hold; an exclusion or a currency konto does not evaluate is refused
(`unknown_terms`).

## A suspension, from proposal to the engine's outcome

The engine sends its terms and its products (`collection-terms@1`, `product-lifecycle@1`)
as [events](@/docs/events.md). A clerk then asks for a proposal on the stored terms:

```sh
curl -s "${C[@]}" -d '{"contract":"mako:vertrag/V-77","on":"2027-04-01",
  "letters":{"reminder":"2027-02-20","threat":"2027-03-01"}}' \
  localhost:8080/v1/accounts/VK-1000123/suspensions/proposal
# {"proposal":{…},"engine":"mako","products":[{"id":"malo-a","sector":"electricity","energy":{"marktlokation":"…"}},…],"summary_de":"…"}
```

The answer lists the account's active products at the contract's engine: the sites a
suspension may cover. konto does not infer them from the contract; the person deciding
names them. `POST …/suspensions/decision` with the proposal, `"decision": "approve"`, the
reason and the `products` re-assesses the case and, when nothing changed, hands the engine
one `order@1` with one `suspend` item per site, each echoing the site's `energy` extension
as the engine wrote it. The reviewer is the caller; the reason stays in konto. An approval
without reason, without a site, or naming a site that is not an active product of this
account and engine is refused.

The engine pulls its open orders with its producer token, `GET /v1/orders`, and answers
with `order@1` events. konto correlates them on `data.client_reference`, keeps an order
open while it is `acknowledged`, `inProgress`, `held` or `pending`, and finishes it only in
`completed`, `partial`, `failed`, `rejected` or `cancelled`. An item is done only when the
engine says `completed`: for energy, when the disconnection was carried out.
`GET …/suspensions` shows each decision and its order's state per site, in German, with
the German text of the profile's reason code; an engine's own words are not shown.
