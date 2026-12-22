+++
title = "Feed-in and payouts"
description = "Bill feed-in as a Gutschrift (self-billing, § 14 UStG) and pay credit out by SEPA: four-eyes payout accounts, reviewed runs, pain.001 and returns."
weight = 65

[extra]
seo_title = "Feed-in Gutschrift and SEPA payouts (pain.001)"
topic = "Money"
+++

Money also flows to the customer. A household with a solar roof is paid for what it feeds
in, and any customer who paid more than they owe has a Guthaben. konto bills the first as a
Gutschrift and pays both out by SEPA credit transfer, in reviewed runs. The engine rates the
feed-in under its own law; konto never learns what a feed-in tariff is.

## A generator's site

The operator binds the generator's site with `"purpose": "feed-in"` (see
[sites](@/docs/collections.md#sites)). A `rated-charge@1` that names no account then books
to the one account the site is bound to, found by the charge's `source_reference` (the
contract or the site). konto refuses `422 account_unresolved` when no feed-in site matches,
when the site is bound only for supply, when several accounts match, or when the charge
names another account than the binding.

## The Gutschrift

When the customer issues the invoice for the supplier's delivery, the invoice is a
Gutschrift. It needs the supplier's prior agreement [UStG § 14 Abs. 2 Satz 5], is marked
„Gutschrift“ [UStG § 14 Abs. 4 Satz 1 Nr. 10] and names the supplier's tax number or VAT
ID [UStG § 14 Abs. 4 Satz 1 Nr. 2]; for a small business, its tax number, VAT ID or
small-business identification number [UStDV § 34a Satz 1 Nr. 2]. A clerk records the
agreement with the holder:

```sh
curl -s "${C[@]}" -X PUT localhost:8080/v1/accounts/VK-3000789/holder -d '{
  "buyer": {"name":"Solar Schmidt GbR","address":{"lines":["Sonnenweg 7"],"post_code":"12345","city":"Musterstadt","country":"DE"}},
  "self_billing": {"agreed_on":"2026-12-01","vat_id":"DE987654321"}}'
```

The account's bills are then Gutschriften: the HTML and PDF say „Gutschrift“, show the
amounts from the generator's side and name its tax identification; the e-invoice is EN
16931 with BT-3 `389`, the generator as seller, the operator as buyer and payment to the
generator's account. It is the core EN 16931, not XRechnung, which asks for a seller phone
number a household has not given. Sealing without the agreement or a verified payout account
is refused `422 self_billing_missing`.

In the books a Gutschrift is the creditor's purchase: its sections are expense and its VAT
is input VAT [UStG § 15 Abs. 1 Satz 1 Nr. 1], handed to the
[general ledger](@/docs/general-ledger.md) as such, never as negative revenue.

A Gutschrift deducts no payment: money the generator paid stays open on the account. Where
corrections take back more than was supplied, it says „Zu zahlen“ with the due date instead
of „Wir zahlen Ihnen“. Its `bill@1` is of `kind: "self-billed"`.

## The payout account

Where credit goes is entered by the holder (signed in within the last 15 minutes) or a
clerk, and verified by another clerk, so no single person can redirect a payout. `C` and
`D` hold the headers of two different clerks:

```sh
curl -s "${C[@]}" -X PUT localhost:8080/v1/accounts/VK-3000789/payout-account \
  -d '{"iban":"DE02120300000000202051","name":"Solar Schmidt GbR"}'
# {"account":"VK-3000789","payout_account":{"iban":"DE02…","name":"…","verified":false,"revision":1,…}}
curl -s "${D[@]}" localhost:8080/v1/accounts/VK-3000789/payout-account/verification -d '{"revision":1}'
```

The clerk who entered it gets `409 four_eyes`; a revision that changed meanwhile, `409
payout_account_unverified`. A change is a new, unverified revision. Customers see the IBAN
masked; every step is in the account's change log.

## A payout run

```sh
curl -s "${C[@]}" localhost:8080/v1/payouts/review -d '{"on":"2027-02-20","execution":"2027-02-22"}'
# {"run":"PO20270220…","payouts":[{"id":"PO…-0001","account":"VK-3000789","amount":"100.20",…}],
#  "skipped":[{"account":"VK-1000123","amount":"2.29","reason":"unverified"}],"review":{…}}
curl -s "${C[@]}" localhost:8080/v1/payouts -d '{"on":"2027-02-20","execution":"2027-02-22","review":{…}}'
curl -s "${C[@]}" -o run.xml localhost:8080/v1/payout-runs/PO20270220…/pain.001
```

The review pays every account with at least a cent of credit left once the debits its
contracts allow are settled, and whose payout account is verified, at most 1,000 per run
(`more: true` beyond); the rest are skipped with `no_account` or `unverified`. What a credit
settles is its contract's `set_off` in [`collection-terms@1`](@/docs/collections.md):
`own_contract` (the default) settles that contract's debits only, `none` nothing, `any`
every debit on the account. A Gutschrift of 95,20 € beside an open 40,00 € invoice of
another contract is paid in full unless its terms say `any`; then 55,20 € go out.

Confirming books one transfer per account, clears the debits against the credits and the
rest against the transfer, so no credit is paid twice, and keeps the run's pain.001.001.09
file: the same bytes on every read, for the operator's bank channel. A payout account changed
since the review refuses `409 payout_account_unverified`; a changed credit, set-off rule or
set of accounts `409 stale_evidence`; a second confirmation `409 review_already_used`. The
engines read the set-off and the payout per charge as
[`payment-outcome@1`](@/docs/subscribe.md#what-an-engine-learns-about-money).

## What the bank did

`POST /v1/payouts/{id}/outcome` records it per transfer: `{"state":"executed","on":…}`, or
`{"state":"returned","on":…,"reason":…}`, which books the amount back as an open credit for
the next run. The same outcome again answers the transfer as it stands. The Kontoauszug
shows „Auszahlung …“ and „Auszahlung … zurückgekommen“.
