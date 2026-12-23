+++
title = "The clerk's Desk"
description = "Staff sign in as themselves, find an account by name, number, bill or mandate, see who the bills go to and what is not billed yet, and settle the worklist."
weight = 89

[extra]
seo_title = "The clerk's Desk: accounts, search and worklist"
topic = "Run kontod"
+++

The Desk (Arbeitsplatz) is the Kundenportal for a company's staff. A colleague signs in as
a person, not with a shared token, and every change they make is recorded in their name.
They find an account the way a customer names it on the phone, work through what konto
leaves to a person, and open an account exactly as its customer sees it.

![The Desk: a search with its result, and the worklist by kind](/screenshots/konto-desk-light.png)

## Invite a colleague

A clerk invites a colleague by name; the code is shown once and is valid for 14 days:

```sh
curl -s "${C[@]}" localhost:8080/v1/staff/invitations -d '{"name":"Anna Beispiel"}'
# {"id":"…","account":"*","kind":"clerk","name":"Anna Beispiel","code":"7QK4-…","expires":"…"}
```

The colleague opens the portal with `#invitation=<code>` and sets up a passkey, or connects
the operator's [OpenID Connect login](@/docs/sign-in.md#sign-in-with-your-customer-login).
From then on the session acts as `clerk` at the company that invited them, for 8 hours,
and its changes come only from the portal's origin, as a customer's do. Four eyes still
mean two people: whoever entered a payout account cannot verify it (`four_eyes`).

`GET /v1/staff` lists who works at the Desk and how each signs in, open invitations and
the access ended last, with who ended it. `DELETE /v1/staff/{id}` ends a colleague's access
at once: the next request of their session is refused. Nobody ends the last access of a
company from the Desk (`staff_last`); a clerk token still can.

A person who works for several companies of the sign-in redeems each company's invitation,
the further ones signed in at the Arbeitsplatz (`POST /v1/me/invitations`). They choose
one after signing in and can switch at any time; every request names it with `?creditor=`.

## Find

`GET /v1/search?q=` finds an account by its number, its holder's name, a bill number or a
mandate reference. Case and accents do not matter: `muller`, `MÜLLER` and `Mueller` find
Müller. A bill number or mandate reference that matches exactly comes first; at most 20
accounts, each with what is open and when it is due:

```sh
curl -s "${C[@]}" 'localhost:8080/v1/search?q=muster'
# {"results":[{"account":"VK-1000123","name":"Erika Mustermann","matched":"name",
#   "open":"201.15","open_de":"offen 201,15 €","due":"2027-01-18","due_de":"18.01.2027"}],
#  "more":false}
```

A query has 2 to 100 characters (`query_too_short`). `%` and `_` are text, never
wildcards. The portal searches as one types and opens the first account on Enter.

## The worklist

`GET /v1/worklist` lists what waits for a person, in this order and the oldest first
within each kind:

| Kind | Waits until | Settled by |
|---|---|---|
| `return` | a returned direct debit's amount is paid | the customer's payment |
| `bank_line` | a [bank line](@/docs/bank.md#the-open-lines) no rule placed is assigned: money in to an account, money out as the return of a payment it lists under `returns`; or dismissed | `POST /v1/bank/lines/{id}/assign` or `…/dismiss` |
| `payout_account` | a [payout account](@/docs/payouts.md) is verified by a second person | `POST /v1/accounts/{account}/payout-account/verification` |
| `delivery` | a bill the courier could not deliver is sent again | `POST /v1/deliveries/{number}/requeue` |
| `transmission` | a run [ebicsd](@/docs/ebicsd.md) could not settle (`uncertain`, `refused`, or `sending` for over an hour) is checked at the bank | `POST /v1/bank/outbox/{run}/sent` or `…/requeue` |

Each item names its account (a run: the run), amount and day, a German sentence, and the `action` that
settles it (`wait` when the caller entered the payout account themselves). Nothing is
stored for the list: an item leaves it when the route that settles it was called. When
two colleagues settle the same item at once, one succeeds and the other is told it is done.

## The Arbeitsplatz

- **Search** sits on top: `/` jumps to it, ↓ and ↑ walk the accounts found, Enter opens the
  first.
- **The worklist** is filtered by a count per kind and shows how long each item has waited.
  Everything settles in place: a payment is assigned after a search that starts from its
  payer, to the account or one of its contracts, or dismissed with a reason; money going out
  is booked as the return of the payment it matches; a payout account is verified; a bill is sent again or by
  post.
- **An opened account** shows the **Rechnungsempfänger** (who the bills go to and how, who
  stated it, a change ahead), **Noch nicht abgerechnet** (delivered charges no bill has taken
  yet), and the customer's own overview and bill. A
  [payment kept for one contract](@/docs/bank.md#payments-for-one-contract) can be released
  there, and a payment in the Verlauf
  [taken back](@/docs/bank.md#payments-taken-back) for a reason. The browser's Back returns
  to the list.
- **Kunden einladen** makes the customer's invitation code, to read out on the phone or print.
- **Colleagues** stand beside the list, with invite and end.

The sandbox (`just portal`) prints a colleague's invitation and seeds one item of each kind
but a return.
