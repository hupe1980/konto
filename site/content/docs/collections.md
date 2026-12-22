+++
title = "Collections"
description = "Reminders, threats, suspension proposals and payment plans that follow each sector's own collection terms, with a person deciding every suspension."
weight = 60

[extra]
seo_title = "Dunning, suspension proposals and payment plans"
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
| set-off | which debits a credit of the contract settles: `none`, `own_contract` (the default) or `any`; a feed-in credit, for one, may settle only what is undisputed or final [EEG 2023 § 27 Abs. 1 Satz 1] |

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

## Sites

A suspension cuts a site, not a contract, and konto is the authority for which account a
site belongs to. The operator's integration (a token with the role `adapter`) or a clerk
binds each site of an engine's contract to its account:

```sh
curl -s -H "Authorization: Bearer $ADAPTER" -H 'Content-Type: application/json' \
  -d '{"account":"VK-1000123","engine":"mako","contract":"mako:vertrag/V-77",
       "component":"V-77/1","product":"p-77","extensions":{"energy":{"marktlokation":"51238696781"}}}' \
  localhost:8080/v1/sites
# {"site":{"id":"9f…","account":"VK-1000123",…,"active":true},"replayed":false}
```

A site (engine and `component`) has one active binding at a time. The same binding again
is a replay; any other content while it is bound is refused `409 site_bound`, so a site
moves by `DELETE /v1/sites/{id}` first, then a new binding. Revoked bindings stay on record
with who revoked them and when; an account's erasure revokes its bindings. The engine reads
`GET /v1/sites?component=V-77/1` with its producer token before it acts on an order, and
sees only its own sites.

A binding's `purpose` is `supply` (the default: the creditor supplies the holder) or
`feed-in` (the holder supplies the creditor, see [feed-in and payouts](@/docs/payouts.md)).
An account holds sites of one purpose; binding the other is refused `409
site_purpose_mixed`.

## A suspension, from proposal to the engine's outcome

The engine sends its terms (`collection-terms@1`) and its products (`product-lifecycle@1`)
as [events](@/docs/events.md). A clerk then asks for a proposal on the stored terms:

```sh
curl -s "${C[@]}" -d '{"contract":"mako:vertrag/V-77","on":"2027-04-01",
  "letters":{"reminder":"2027-02-20","threat":"2027-03-01"}}' \
  localhost:8080/v1/accounts/VK-1000123/suspensions/proposal
# {"proposal":{…},"engine":"mako","sites":[{"id":"9f…","component":"V-77/1",…},…],"summary_de":"…"}
```

The answer lists the sites a suspension may cover: those bound to the account at the
contract's engine and contract whose product, where konto knows its state, is active. A
contract without a bound site cannot be suspended. The person deciding names the sites:
`POST …/suspensions/decision` with the proposal, `"decision": "approve"`, the reason and the
`sites` re-assesses the case and, when nothing changed, hands the engine one `order@1` with
one `suspend` item per site: the product, the site as `site {component, contract}` and its
`extensions` as bound. The reviewer is the caller; the reason stays in konto.

The engine pulls its open orders with its producer token, `GET /v1/orders`, and answers
with `order@1` events. konto correlates them on `data.client_reference`, keeps an order
open while it is `acknowledged`, `inProgress`, `held` or `pending`, and finishes it only in
`completed`, `partial`, `failed`, `rejected` or `cancelled`. An item is done only when the
engine says `completed`: for energy, when the disconnection was carried out.

## Lifting

When a booked payment or a confirmed allocation leaves no due claim of the suspended
contract open, konto lifts the suspension: one `order@1` with a `resume` item for each of
its sites, once. The engine withdraws a suspension it has not carried out yet and restores
the supply where it has. Revoking a site of an open suspension lifts that site the same
way. `GET …/suspensions` shows each decision with its orders (`suspend`, `resume`) and their
state per site, in German, with the German text of the profile's reason code; an engine's
own words are not shown.

Each `resume` item names the suspend item it ends in `lifts {client_reference, item}`, and
each item is lifted once: a payment after a revocation resumes only the sites still
suspended.

## The claims behind an order

The engine performs the suspension under its own law and may refuse it, so it checks the
claims against its own records. `GET /v1/orders/claims?client_reference=…` with its
producer token answers every claim the reviewer decided on, as it stood at the decision,
and their number as `total`:

```json
{
  "client_reference": "konto:suspend/2027-04-01/cce4dc2c711866c2",
  "account": "VK-1000123",
  "contract": "mako:vertrag/V-77",
  "evidence": "sha256:…",
  "decided_on": "2027-04-01",
  "trace": "traced",
  "total": 1,
  "claims": [{
    "claim": "R-2027-000001#0",
    "bill": "R-2027-000001",
    "posting": 0,
    "due": "2027-02-17",
    "open": "18.58",
    "sentence": "Rechnung R-2027-000001, fällig am 17.02.2027: offen 18,58 €.",
    "trace": "traced",
    "withheld": 0,
    "charges": [
      { "charge": "strom-2026-12-korrektur", "evidence": "sha256:…",
        "corrects": "strom-2026-12-arbeit", "kind": "difference" },
      { "charge": "strom-2027-01-arbeit", "evidence": "sha256:…" },
      { "charge": "strom-2027-01-grund", "evidence": "sha256:…" }
    ]
  }]
}
```

- **A claim is one contract's share of one bill.** A bill books one receivable per
  contract; `claim` is konto's key for it, `bill` and `posting` (the receivable's index in
  the bill's booking) the same as fields, so nothing parses the key.
- **The engine's own lines.** `charges` are the lines of that bill under the contract, by
  the engine's `client_reference` and the `rating_evidence_digest` it sent with each,
  sorted by reference. Two supply points billed the same amount are two references. A
  correction names what it `corrects` and its `kind`: `difference`, `reversal` or
  `rerating`.
- **Only the engine's own.** konto records which engine delivered each charge, by its
  token or its signed events. A line another engine delivered onto the contract is never
  named; `withheld` counts it.
- **Said, not guessed.** `trace` is `traced` when every line of the claim is named,
  `incomplete` when some were withheld, `elsewhere` for an [invoice another system
  sealed](@/docs/receivables.md), whose lines its issuer shows, and `untraced` when konto
  cannot read the claim's bill. The answer's own `trace` is the weakest of its claims'.
- **Fixed at the decision.** `open` is what remained then, after the Abschläge and
  payments allocated before it; a later payment, bill or correction changes nothing here.
  konto allocates to a claim, not to a line, so no line has an open amount of its own.
- **For the engine's clerk.** `sentence` says it in German, from bill, due date and amount.

The reviewer, the reason and the account holder stay in konto; an order of another engine
or creditor answers 404, exactly like one that does not exist.
