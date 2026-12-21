+++
title = "Down to the quarter hour"
description = "Follow a billed quantity to its quarter hours: the producer's trace, bound to the sealed bill by its digest and checked in the browser or by your own program."
weight = 35

[extra]
seo_title = "Quarter-hour evidence behind an energy bill"
topic = "The bill"
+++

„Stimmt auf den Cent.“ says that 312,4 kWh × 31,20 ct is right. It does not say why it was
312,4 kWh. For a member of an energy community that is the whole question: the share of the
plant counts anew in every quarter hour. So konto keeps the evidence of a charge and lets
the customer follow a line to the day and the metering interval.

konto adds up and compares. What the values mean, and by which rule they were shared, is the
producer's; konto shows that rule and never evaluates it.

## What the producer sends

Every charge already carries the digest of what it was rated from
(`rating_evidence_digest`), and the sealed bill covers it. The evidence is the document
behind that digest:

```json
{
  "profile": "your.rating-evidence@1",
  "trace": {
    "from": "2026-09-30T22:00:00Z",
    "step_minutes": 15,
    "unit": "KWH",
    "values": ["0.056", "0.061", "…"],
    "factors": [
      { "label": "Ihr Verbrauch", "unit": "KWH", "values": ["0.056", "0.061", "…"] },
      { "label": "Erzeugung der Anlage", "unit": "KWH", "values": ["0.4", "0.38", "…"] }
    ],
    "rule": "In jeder Viertelstunde 43,75 % der Erzeugung, höchstens aber Ihr Verbrauch."
  }
}
```

| Field | Rule |
|---|---|
| `from` | the service period's first instant, in UTC: local midnight in Germany |
| `step_minutes` | 15, 30 or 60 |
| `unit` | the unit of the charge |
| `values` | one decimal string per interval, for the whole period, without a gap; their sum is exactly the billed quantity |
| `factors` | optional, at most four: what a value was computed from, as the customer reads it, each with a value per interval |
| `rule` | optional: how a value follows from the factors, in the customer's words |

Beside `trace` the document may hold whatever the producer wants to keep; inside it, an
unknown field is refused. The digest is SHA-256 over the RFC 8785 form of the whole
document.

```sh
curl -X PUT -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  --data-binary @evidence.json \
  localhost:8080/v1/charges/gemeinschaft%2FVK-4000101%2F2026-10/evidence
# {"charge":"…","intervals":2980,"changed":2980,"message":"172,940577 kWh aus 2.980 Viertelstunden: …","replayed":false}
```

Deliver the charge first. konto then refuses, and stores nothing:

| Code | Why |
|---|---|
| `evidence_foreign` | it is not the document the charge was rated from |
| `evidence_invalid` | a gap, a wrong start, another unit, a malformed value, or a sum that is not the billed quantity |
| `evidence_missing` | a correction whose position before it has no evidence yet |

The engine names the charge by the reference it sent; the reads below use the line's id on
the bill, `mako:gemeinschaft/VK-4000101/2026-10`.

The same document again is a replay. A charge without evidence is billed all the same.

## Days with 23 and 25 hours

A trace counts real time, so the last Sunday in March has 92 quarter hours and the last in
October 100. The hour that comes twice is shown as `02:00 (2A)` and `02:00 (2B)`, the names
the law gives it [SoZV § 2 Abs. 2]. The zone of the charge must be `Europe/Berlin`.

## A correction

A correction's evidence is the line's whole trace after it, never the difference. konto
compares it with the trace of the position before it (the line itself for the first
correction) and lists only the intervals that changed, before and now. The quantity is
always the new trace's sum minus the one before; deliver the evidence in the line's order.

| Kind | Trace after it | Shown as |
|---|---|---|
| difference | the revised readings | Korrektur |
| Storno, the line brought to zero | every interval at zero | Storno |
| new rating after a Storno, at a new price | the whole trace | Neu berechnet, with the price before and now |

A late change of a dated price is a Storno and a new rating, delivered together; see
[the charge inbox](@/docs/charge-inbox.md).

## What the customer sees

On a line with evidence the [Kundenportal](@/docs/portal.md) offers **Herleitung**: the
rule, the days as a calendar with each day's quantity, and the chosen day's intervals with
their factors. The values come from kontod, but the browser believes none of them: it checks
the digest against the sealed bill, the period, and the sum, with the code kontod used. A
correction is checked against the position before it, from the sealed bill that carried it.
**Rechnung nachrechnen** checks every such line too and names the first that differs; values
that cannot be loaded are reported as unchecked.

On a Gutschrift the quantities are shown as the generator reads them: what was fed in is
positive.

## Check it with your own program

Nobody has to take konto's word, or run its code. This Python program needs the standard
library only:

```python
import hashlib, json, sys, urllib.parse, urllib.request
from decimal import Decimal

base, token, number = sys.argv[1:]

def get(path):
    request = urllib.request.Request(base + path, headers={"Authorization": f"Bearer {token}"})
    return json.load(urllib.request.urlopen(request), parse_float=Decimal)

def digest(document):  # RFC 8785, for documents without fractional JSON numbers
    text = json.dumps(document, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(text.encode()).hexdigest()

def total(document):
    return sum(map(Decimal, document["trace"]["values"]))

answer = get(f"/v1/bills/{number}")
charges = {c["id"]: c for c in answer["bill"]["request"]["charges"]}
for line in answer["evidence"]:
    charge = charges[line]
    found = get(f"/v1/bills/{number}/evidence/{urllib.parse.quote(line, safe='')}")
    assert digest(found["document"]) == charge["evidence"], f"{line}: another document"
    quantity = total(found["document"])
    if "previous" in found:  # a correction: what changed since the position before it
        before = found["previous"]
        line_id, position = charge["corrects"], charge["position"]
        old = next(c for c in before["bill"]["request"]["charges"]
                   if (position == 1 and c["id"] == line_id)
                   or (c.get("corrects") == line_id and c.get("position") == position - 1))
        assert digest(before["document"]) == old["evidence"], f"{line}: another document before"
        quantity -= total(before["document"])
    assert quantity == Decimal(charge["amount"]["quantity"]), f"{line}: {quantity}"
    print(line, quantity, charge["amount"]["unit"])
```

To go further and recompute the sharing itself, take the [demo's community](@/docs/demo.md):
`just community` prints its meter readings, shares, prices and which company bills what,
from which every bill of the demo follows to the cent. The output is fixed in
`services/kontod/tests/fixtures/community.json`; a test fails when it changes.

On the command line, save an answer of `GET /v1/bills/{number}/evidence/{charge}` and run
`konto check rechnung.json --evidence nachweis.json`. In Rust it is
`konto_bill::explain_line`.

## What is kept, and for how long

A trace shows when somebody was at home. It is read like the bill: by the operator's clerks
and portal and the customer's own session, never by a courier or another engine. It is not
part of the bill document or of any event. [Erasing an account](@/docs/kontod.md#erasure)
deletes it, while the bill and its digest stay.

| Limit | Value |
|---|---|
| document | 4 MiB |
| intervals | 35,136, a leap year of quarter hours |
| factors | 4 |
