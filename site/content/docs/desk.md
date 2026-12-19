+++
title = "The clerk's Desk"
description = "Staff sign in with a passkey or the operator's login and work at the Arbeitsplatz: find an account by name, number, bill or mandate, settle the worklist, invite customers and colleagues."
weight = 89

[extra]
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
| `bank_line` | a [bank line](@/docs/bank.md#the-open-lines) no rule placed is assigned or dismissed | `POST /v1/bank/lines/{id}/assign` or `…/dismiss` |
| `payout_account` | a [payout account](@/docs/payouts.md) is verified by a second person | `POST /v1/accounts/{account}/payout-account/verification` |
| `delivery` | a bill the courier could not deliver is sent again | `POST /v1/deliveries/{number}/requeue` |

Each item names its account, amount and day, a German sentence, and the `action` that
settles it (`wait` when the caller entered the payout account themselves). Nothing is
stored for the list: an item leaves it when the route that settles it was called. When
two colleagues settle the same item at once, one succeeds and the other is told it is done.

## The Arbeitsplatz

A signed-in colleague sees the Arbeitsplatz instead of the customer's accounts. The search
sits on top (`/` jumps to it, ↓ and ↑ walk the accounts found, Enter opens the first).
Below, a count per kind filters the worklist; each item shows how long it has waited and
settles in place: a payment is assigned after a search that starts from its payer and a
confirmation, or dismissed with a reason; a payout account is verified; a bill is sent
again or by post. An opened account shows the customer's overview and bill, the browser's
Back returns to the list, and **Kunden einladen** makes the customer's invitation code to
read out on the phone or print. The colleagues stand beside the list, with invite and end.
The sandbox (`just portal`) prints a colleague's invitation and seeds one item of each kind
but a return.
