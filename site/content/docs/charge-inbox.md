+++
title = "Deliver charges"
description = "Send net or VAT-inclusive prices as rated-charge@1, with bill sections, to kontod, then preview, review and confirm the bill konto assembles."
weight = 75

[extra]
seo_title = "Send rated charges and assemble the bill"
topic = "Run kontod"
+++

An engine reports what it rated; konto assembles the bill. The engine needs a token with
the role `producer`.

## Send charges

Each charge is a `rated-charge@1` document, the Open Utility Stack's profile for one rated
line. Its account is the document's `account`, or else the delivery's:

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"account":"VK-1000123","charges":[{
        "profile": "rated-charge@1",
        "client_reference": "strom-2027-01-arbeit",
        "source_reference": "mako:vertrag/V-77",
        "product": "strom-arbeitspreis",
        "section": "strom",
        "service_period": { "from": "2027-01-01", "to": "2027-01-31", "zone": "Europe/Berlin" },
        "net_amount": { "currency": "EUR", "value": "97.4688", "scale": 4 },
        "quantity": { "value": "312.4", "unit": "KWH" },
        "unit_price": { "currency": "EUR", "value": "0.3120", "scale": 4 },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Arbeitspreis 312,4 kWh × 31,20 ct",
        "rating_evidence_digest": "sha256:…"
      }]}' \
  localhost:8080/v1/charges
# {"received":1,"replayed":0}
```

- **Immutable by reference.** A charge is identified by its engine and its
  `client_reference`, per creditor. Sending the same document again is a replay, also when
  it overtakes the first delivery after a timeout; other content under the same reference
  is refused (`422 duplicate_id`).
- **Each engine has its own references.** Two engines may choose the same one: both lines
  are kept. On the bill a line's id carries the engine, `mako:strom-2027-01-arbeit`; an
  engine is always answered with the reference it sent.
- **A correction names the line.** A correction is a new charge that names the original
  line in `corrects`, never another correction: a charge of the same account delivered
  before or in the same delivery (else `correction_unknown`), with the same VAT category
  and rate (else `correction_vat_changed`). It moves the line by what changed since the
  reading before. It goes on the next bill, whatever its service period, and that bill
  names the earlier bill which carried the line.
- **konto keeps the line's history.** Each correction takes the next position of its line.
  The one that brings the line to zero is its Storno („Storno“); the first one after a
  Storno on the same bill is the line rated anew („Neu berechnet“); every other one is a
  difference („Korrektur“). konto decides this from the amounts. Readings of 10, 20, 10
  and 0 kWh arrive as the line and three corrections, +10, −10 and −10, and read as
  „Korrektur“, „Korrektur“, „Storno“. A producer's `reversal` field is ignored.
- **A line never bills twice.** No correction takes a line past zero, and a line stands at
  one price: a correction at another unit or price, or one without quantity, needs the line
  at zero first. A new price is therefore the Storno of the line as it stands and its new
  rating, the Storno first, in one delivery. Anything else is refused
  (`correction_unbalanced`), and nothing of the delivery is stored. A line takes at most 100
  corrections (`too_large`).
- **Races leave one.** Two deliveries correcting one line at the same moment cannot both
  land: the later is refused (`409 correction_conflict`, with `Retry-After`). Send it again
  unchanged; konto decides it against the line as it now stands.
- **Checked before it is stored.** Quantity times unit price must give the stated amount,
  exactly: send the product with all its places and let konto round. A line in category `E`,
  `AE` or `O` needs its `tax_exemption` (text, VATEX code or both), which the e-invoice
  carries as BT-120 and BT-121. A currency other than EUR or a document naming another account
  than its delivery is refused, and nothing enters the inbox. A field konto does not know is
  ignored.
- **Say where a quantity comes from.** `rating_evidence_digest` is the digest of the
  document the line was rated from. Deliver that document as [evidence](@/docs/evidence.md),
  and the customer can follow the quantity to its quarter hours.
- **The zone travels.** The service period's zone becomes the bill period's zone; a bill
  whose charges were rated in different zones is refused.
- **Deliver only what konto shall bill.** Every charge accepted here ends on a bill. An
  invoice another system seals is [handed over as such](@/docs/receivables.md); when konto
  shall bill a difference to it, send that as a regular charge, not as a correction, because
  konto never had the line it would correct.
- **Your extensions stay yours.** Sector `extensions` in the document are accepted and
  never read.
- **Or as events.** The same documents can arrive as [signed events](@/docs/events.md).

## Prices that include VAT

A consumer price is an end price: 39,99 € a month, VAT included [PAngV § 3 Abs. 1]. No net
amount yields it, since 33,60 € plus 19 % is 39,98 € and 33,61 € plus 19 % is 40,00 €. State
the price the customer signed as `gross_amount` instead of `net_amount`:

```json
"gross_amount": { "currency": "EUR", "value": "39.99", "scale": 2 },
"tax_category": "S", "tax_rate": "0.19"
```

- The customer pays exactly 39,99 €. konto takes the VAT out of each end price, rounded once
  per line [UStG § 10 Abs. 1 Satz 2], here 33,61 € and 6,38 €, so the engine computes the
  same net. It shows the end price beside the net on screen, in the PDF and in the
  e-invoice's line note; `bill@1` states it as `gross` on the line and its VAT group.
- A line has one of the two amounts. With `gross_amount`, a `unit_price` includes VAT too.
- End prices and net prices may share a bill, a section and a rate.
- A correction states its amount the way its line does.

## Credits and late months

- **Credit a part of a month** as a line of its own: a negative quantity at the same unit
  price, such as −0.5 months × 39,99 €, or a negative amount without a quantity. To change a
  line that was already delivered, send a [correction](#send-charges) instead.
- **Several months at once** need nothing special. Deliver each month as its own line with
  its own period; the next bill takes them all and marks the earlier ones „Nachberechnet“.

## Send sections

A section is what the engine's law requires on the bill of one contract, as
`bill-section@1`: the title, the norms it implements, the mandatory figures (`facts`) and
texts (`blocks`).

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"sections":[{"profile":"bill-section@1","key":"strom","producer":"mako",
       "contract":"mako:vertrag/V-77","ordinal":1,"title":"Strom","legal_basis":["§ 40 EnWG"],
       "facts":[{"id":"consumption","label":"Verbrauch","value":"312,4 kWh"}],
       "blocks":[{"id":"lieferstelle","text":"Lieferstelle Musterstraße 4"}]}]}' \
  localhost:8080/v1/sections
```

A bill takes, for each section its charges name, the section of the contract they came
from. A newer delivery for a contract and key replaces the older one for bills sealed
afterwards; a sealed bill keeps the section it was sealed with, and records the digest
of the document. `ordinal` is a preference: ties break by key, and a section without one
goes last. Two contracts on one bill need two keys.

A fact or block may name its `basis`, the norm that requires it, in at most 80 characters.
konto checks the length and keeps it in the document's digest; the customer does not see it.

## Who may deliver what

A contract reference has the form `<producer>:<kind>/<id>`, and its producer owns it. An
engine — a token or sender with an `engine` — delivers only under its own contracts:

- a section whose `producer` and contract name it;
- the [collection terms](@/docs/collections.md) of its own contracts;
- a charge whose `source_reference` is one of its contracts. A supply point or dispatch
  id names no producer and is accepted from any engine.

Anything else is refused with `403 foreign_contract`, and nothing is stored. Sections and
terms are kept per contract, so no engine can replace another's text or terms, and no
line lands in another engine's section. A token without an engine, such as an operator's
import, is not bound by the rule.

One bill can therefore carry several engines: electricity and gas from mako, fibre from
telco, each section in its own words and each line under the section of the contract it
came from. The `bill@1` document names every section's `producer`.

## Preview, review, confirm

A bill takes every open charge of the account whose service ends within the bill period,
late ones and corrections of earlier periods included; the sections they name; and the
payments with an open amount dated on or before the period's end.

**No charge is left behind.** A line for an earlier period reads „Nachberechnet“ and names
its own dates. A charge whose service ends later waits, and preview and review name it, so
nobody has to wonder where it went:

```json
"later": [{ "charge": "telco:glasfaser-2027-02", "contract": "telco:subscription/S-9",
            "description": "Glasfaser 500 Mbit/s, Februar", "start": "2027-02-01",
            "end": "2027-03-01", "net": "39.99", "net_de": "39,99 €" }]
```

To bill in advance, send `charges_end`, the first day after the last service to take, such
as `"charges_end":"2027-03-01"`: charges up to that day come along and read „Im Voraus“. The
bill's own period stays, and the review covers `charges_end`, so confirm sends the same.
When nothing ends in the period, there is nothing to bill: preview answers `"bill": null` with
a `message` that names the next charge and the date that would take it, and review refuses
with `422 nothing_to_bill`. A clerk sees everything that waits on the account's page at the
[Desk](@/docs/desk.md#the-arbeitsplatz).

**Charges not subject to VAT go on their own document.** A charge in category `O`, such as
a dunning fee or default interest, may not share a document with taxed charges [EN 16931
BR-O-11 … BR-O-14]. The inbox therefore makes two documents of such a month: the bill, and
an „Aufstellung nicht steuerbarer Beträge“ with the next number of the series. Name the
document with `"scope": "taxed"` or `"out_of_scope"`; without it the taxed bill comes
first while any taxed charge of the period is open. Preview and review answer
`"waiting": {"scope": "out_of_scope", "count": 1}` while the other document waits, so
review and confirm once more for it.

```sh
C=(-H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json')   # a clerk's token
JAN='"period":{"start":"2027-01-01","end":"2027-02-01"},"issue_date":"2027-02-03","due_date":"2027-02-17"'
curl -s "${C[@]}" -d "{$JAN}" localhost:8080/v1/accounts/VK-1000123/bills/preview
R=$(curl -s "${C[@]}" -d "{\"series\":\"R-2027\",$JAN}" localhost:8080/v1/accounts/VK-1000123/bills/review)
curl -s "${C[@]}" -d "$(jq -n --argjson r "$R" "{series:\"R-2027\",number:\$r.number,review:\$r.review,$JAN}")" \
  localhost:8080/v1/accounts/VK-1000123/bills/confirm
```

Periods are half-open: `end` is the first day after the period. The confirm assembles the
bill again; if a charge, section or payment changed since the review, it answers
`409 stale_evidence` and nothing is sealed. On success the bill is sealed, booked, its
charges leave the inbox and its delivery is queued, all in one transaction.

The account needs a holder first, stated by the engine that signed the contract or entered
by a clerk ([Deliver bills](@/docs/delivery.md#how-a-holder-receives-bills)); a mandate and
e-mail delivery are optional ([Payment and delivery](@/docs/self-service.md)).

## Check a section on its own

A producer can preview an explicit bill request with `POST /v1/bills/preview` to see how
its section renders, without the inbox and without booking.
