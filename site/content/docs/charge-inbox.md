+++
title = "Deliver charges"
description = "Send rated-charge@1 documents and bill sections to kontod, then preview, review and confirm the bill konto assembles from them."
weight = 75

[extra]
topic = "Run kontod"
+++

An engine reports what it rated; konto assembles the bill. The engine needs a token with
the role `producer`.

## Send charges

Each charge is a `rated-charge@1` document. The account it belongs to comes with the
delivery:

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"account":"VK-1000123","charges":[{
        "profile": "rated-charge@1",
        "client_reference": "strom-2027-01-grund",
        "source_reference": "mako:vertrag/V-77",
        "product": "strom-grundpreis",
        "section": "strom",
        "service_period": { "from": "2027-01-01", "to": "2027-01-31" },
        "net_amount": { "currency": "EUR", "value": "12.50", "scale": 2 },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Grundpreis Januar",
        "rating_evidence_digest": "sha256:…"
      }]}' \
  localhost:8080/v1/charges
# {"received":1,"replayed":0}
```

- **Immutable by reference.** A charge is identified by its `client_reference` per
  creditor. Sending the same document again is a replay; sending other content under the
  same reference is refused (`409 duplicate_id`). A correction is a new charge with its
  own reference.
- **Checked before it is stored.** An exempt charge without a reason, a currency other
  than EUR or an unknown field is refused, and nothing enters the inbox.
- **Your extensions stay yours.** Sector `extensions` in the document are accepted and
  never read.

## Send sections

A section is what the engine's law requires on the bill: a title, its position and its
mandatory texts, such as the Lieferstelle or the Schlichtungsstelle for energy.

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"sections":[{"key":"strom","producer":"mako","ordinal":1,"title":"Strom",
       "blocks":[{"id":"lieferstelle","text":"Lieferstelle Musterstraße 4, Marktlokation 50000000000"}]}]}' \
  localhost:8080/v1/sections
```

A newer delivery of a key replaces the older one for bills sealed afterwards; a sealed
bill keeps the section it was sealed with.

## Preview, review, confirm

A bill takes the account's open charges whose service period lies within the bill
period, the sections they name, and the payments with an open amount dated on or before
the period's end. Charges for a later period wait.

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

The account needs a holder first: `PUT /v1/accounts/{account}/holder` with the buyer
([Deliver bills](@/docs/delivery.md)); a mandate and e-mail delivery are optional
([Payment and delivery](@/docs/self-service.md)).

## Check a section on its own

A producer can preview an explicit bill request with `POST /v1/bills/preview` to see how
its section renders, without the inbox and without booking.
