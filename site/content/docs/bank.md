+++
title = "The bank"
description = "SEPA direct debit runs as pain.008, camt.053 and camt.054 statements matched to accounts, returns with reason and fee, payment references for prepaid contracts."
weight = 62

[extra]
seo_title = "SEPA direct debit and bank statement matching"
topic = "Money"
+++

konto talks to the creditor's bank in ISO 20022 files. It writes the direct debits it
collects (pain.008) and reads what the bank booked (camt.053 statements, camt.054
notifications) and rejected (pain.002). Every file is built from what konto stored and
read against what konto booked, so the same run gives the same bytes and the same
statement books nothing twice. konto does not talk to the bank itself: the operator's bank
channel (online banking, or [EBICS](#files-over-ebics)) carries the files.

## Direct debit runs

The bill is the pre-notification. It names the mandate, the creditor id, the amount and the
earliest day of collection, which the SEPA Core rulebook allows as long as it reaches the
debtor 14 calendar days ahead unless both agreed otherwise [EPC016-06 2025 v1.1, §4.3.4
PT-04.02]. A run therefore collects an item only when its bill names the account's current
mandate and was issued at least `KONTO_PRENOTIFICATION_DAYS` (default 14) before the
collection day. A clerk reviews the run, then confirms it:

```sh
curl -s "${C[@]}" localhost:8080/v1/debits/review -d '{"collection":"2027-03-03"}'
# {"run":"DD20270301…","debits":[{"id":"DD…-0001","account":"VK-1000123","amount":"27.71",
#   "mandate":"VK-1000123-01","sequence":"FRST","bills":["R-2026-000001"],…}],
#  "skipped":[{"account":"VK-1000456","reason":"not_announced",…}],"review":{…}}
curl -s "${C[@]}" localhost:8080/v1/debits -d '{"collection":"2027-03-03","review":{…}}'
curl -s "${C[@]}" -o run.xml localhost:8080/v1/debit-runs/DD20270301…/pain.008
```

- **What a debit collects:** the announced items due by the collection day, less the
  account's open credits, when that is at least a cent. Credits are cleared first, oldest
  first; the debit clears the rest. Items konto took over from another ledger have no bill,
  so no run collects them.
- **Who is skipped:** `not_announced` (the bill came too late to announce this collection),
  `returned` (an earlier debit came back and is not cleared yet).
- **The run's day** is kontod's today, the German calendar day; a request that names one
  is refused, so no run can be dated back to make a late bill look announced, and a
  review confirmed on a later day is stale.
- **The collection day** is a TARGET business day after the run's day and at most 14 days
  ahead [EPC016-06 2025 v1.1, §4.3.4]. TARGET is closed on weekends, 1 January, Good
  Friday, Easter Monday, 1 May, 25 and 26 December [Guideline (EU) 2022/912, Annex I,
  Appendix V, para. 2]. Another day is refused `422 not_a_target_day`, its subject the next
  possible day.
- **`FRST` or `RCUR`:** a mandate collects `FRST` until a debit under it was not rejected,
  then `RCUR`; a mandate taken over as used starts with `RCUR`. The rulebook allows `RCUR`
  for a first collection too [EPC016-06 2025 v1.1, §4.8.7 AT-M006]; konto still says
  `FRST` where it is true, for banks that check.
- **Confirming** books each debit on the collection day (receivable to bank) and keeps the
  pain.008.001.08 file: one payment information block per sequence type
  (`{run}-FRST`, `{run}-RCUR`), the debit id as end-to-end id, the bill numbers as
  Verwendungszweck. A changed item, bill or mandate refuses `409 stale_evidence`; a
  creditor without a creditor id `422 direct_debit_unavailable`.
- **Confirming again** after a crash, a timeout or a lost answer, by the clerk who
  confirmed, answers the run as it was confirmed, with `Idempotent-Replayed: true`, and
  books nothing. Another clerk gets `409 review_already_used`.
- **Two runs in one week** are two runs. After an outage the November debits may go on
  Wednesday and the December debits on Friday. Each run collects only items in no
  confirmed run, from bills issued in time to announce its own day. Each has its own file,
  and a return reopens only its own debit's items.
- **What the bank says:** `GET /v1/debit-runs/{run}` has `bank`. It is `booked` (with `on`)
  once a statement books the run as a batch or books every debit. Until two TARGET days
  after the collection day it is `pending`, and `unconfirmed` (with `since`) after that.
  Check `bank` before sending a file again.

## Bank files

```sh
curl -s "${C[@]}" -H 'Content-Type: application/xml' --data-binary @statement.xml \
  localhost:8080/v1/bank/files
# {"file":{"message":"STMT-0303","kind":"camt.053"},"booked":3,"open":1,"replayed":0,
#  "lines":[{"id":"…","amount":"27.71","state":"booked","target":"debit:DD…-0001",…},…]}
```

A file of another account is refused `403 statement_foreign`; a statement whose opening
balance and entries do not give its closing balance, or whose batch details do not add up,
`422 statement_unbalanced`. Each booked line is matched by the first rule that names a
candidate:

| Rule | Matches | Becomes |
|---|---|---|
| `end_to_end` | a debit konto collected | the collection (`debit:…`), or its return |
| `end_to_end` | a payout konto made | executed, or returned and booked back as credit |
| `end_to_end` | money out with a return reason, for a payment of the same amount received under that id | the payment [taken back](#payments-taken-back) |
| `batch` | a run's message id, without details | the run (`run:…`), nothing new to book |
| `reference` | a [payment reference](#payments-for-one-contract) registered for a contract | a payment for that contract |
| `mandate` | a mandate reference | a payment for its account |
| `remittance` | a bill number or account in the Verwendungszweck | a payment for that account |
| `iban` | the IBAN of a current mandate or payout account | a payment for that account |

Exactly one candidate books a payment `bank-<line>`; none or several leave the line `open`,
with a note saying why. A line is known by the bank's reference, so a camt.054 and the
camt.053 that repeats it book once, and the same file again answers `replayed`. Another
file under a message id already read is refused `422 bank_file_changed`. Pending and
informational entries are counted, not booked.

### The open lines

`GET /v1/bank/lines?state=open` is the queue. A clerk assigns an incoming line to an
account (`POST /v1/bank/lines/{id}/assign` with `{"account":…}`, and `"contract"` when it is
for one contract only), which books the payment; books an outgoing line as the
[return of a payment](#payments-taken-back) (`{"payment":…}`); or dismisses a line with a
reason (`POST /v1/bank/lines/{id}/dismiss` with `{"reason":…}`), which books nothing.

## Payments for one contract

A prepaid top-up or a deposit belongs to one contract: the debtor who pays says which debt
the payment is for [BGB § 366 Abs. 1]. The contract's engine registers a reference for it, an
RF creditor reference (ISO 11649), and gives it to the customer:

```sh
curl -s -X PUT -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  localhost:8080/v1/payment-references/RF18539007547034 \
  -d '{"account":"VK-1000123","contract":"telco:contract/C-9"}'
# {"reference":"RF18539007547034","reference_de":"RF18 5390 0754 7034",…,"replayed":false}
```

- **Any transfer with the reference counts,** from whatever bank account, in the structured
  field or typed into the Verwendungszweck, with spaces or in lower case. The check digits
  tell a typing error from a reference.
- **It pays that contract only.** It settles nothing else, on a bill, in an allocation or in a
  debit run, and what is left is not paid out. The account screen shows it apart from what is
  open, as „Für einzelne Verträge bezahlt“.
- **The engine is told** with a `payment-outcome@1` (`booked`: contract, RF reference,
  amount), and reads the payment at `GET /v1/payments/{id}`: `amount`, `open` and
  `reserved`. Another engine gets `404`. See [what an engine learns](@/docs/subscribe.md#what-an-engine-learns-about-money).
- **Release the rest** when the contract ends: `POST /v1/payments/{id}/release`, by the engine
  or by a clerk at the Desk. The rest then settles anything open or is paid out as credit.
- **A reference is never moved** to another contract (`422 duplicate_id`), because customers
  keep it in their banking app. `DELETE` ends it; later transfers wait for a clerk.

## Files over EBICS

[ebics-kit](https://github.com/hupe1980/ebics-kit)'s `ebics` command moves the files between
the bank and konto. It is experimental: try it with your bank's test host first. Run it apart
from kontod, under its own user, because its key signs payment files:

```sh
ebics download camt.053 --dir statements          # each file, acknowledged once on disk
mkdir -p done && for f in statements/*; do
  curl -sf "${C[@]}" -H 'Content-Type: application/xml' --data-binary @"$f" \
    localhost:8080/v1/bank/files && mv "$f" done/
done

curl -sf "${C[@]}" -o run.xml localhost:8080/v1/debit-runs/DD20270301…/pain.008
ebics upload sdd-core run.xml                     # a payout run: pain.001 and `sct`
```

Reading a statement again books nothing. Uploading a run again may collect twice: check
`bank` on the run first.

## Returns

A debit can come back: rejected before settlement (pain.002), returned after it (camt), or
refunded at the debtor's request within eight weeks, or 13 months when it was not
authorised [BGB § 675x Abs. 2 und 4, § 676b Abs. 2]. konto then

- reopens every item the debit cleared, with its contract, its due day and the bank's
  reason, so [collections](@/docs/collections.md) sees it: „Lastschrift … am 03.03.2027
  zurückgegeben: Deckung unzureichend (AM04).“;
- books what the bank charged beyond the collection as an item of its own: the creditor's
  damage, which the debtor owes [BGB § 280 Abs. 1], without VAT since it pays for no supply
  [UStAE 1.3 Abs. 1]. konto charges the bank's actual fee, never a flat one, which is void in
  terms when it exceeds the damage to be expected [BGB § 309 Nr. 5];
- shows „Rücklastschrift …: Deckung unzureichend (AM04)“ on the Kontoauszug, and emits
  `de.konto.debit.returned`;
- skips the account in later runs until the returned items are cleared;
- ends the mandate in the same booking when the reason says it cannot serve again: AC01
  (IBAN wrong), AC04 (account closed), AC06 (account blocked), AG01 (no debits on this
  account), MD01 (no mandate), MD07 (debtor deceased) and SL01 (the debtor's bank refuses
  this creditor) [EPC173-14 v8.0]. The account pays by transfer from then on, its next
  bill says so, and the mandate's end is the event `de.konto.mandate.changed` with
  `state: ended`. Any other reason, such as AM04, keeps the mandate; so does every reason
  when the holder has granted a newer mandate since the run.

The customer sees all of it in the [Kundenportal](@/docs/portal.md): a confirmed debit as
„Wird am 03.03.2027 von DE02 … 2051 abgebucht: 27,71 €.“ (the IBAN only for the holder,
never for someone they share access with); a return as a critical note with its day, its
reason in German, the bank's fee and the transfer that settles it (recipient, IBAN,
Verwendungszweck, amount) until it is paid; an ended mandate in „Bezahlen“ with its day and
reason, and the form for a new one opened.

A return the bank reports outside a file is recorded with
`POST /v1/debits/{id}/return` and `{"on":…,"reason":"AM04","fee":"3.00"}`. The reason codes
are the EPC's [EPC173-14 v8.0]; konto names them in German.

### Payments taken back

A transfer can come back too: the payer's bank recalls it, or the bank returns it as a fraud
or a duplicate, under the transfer's own end-to-end id and a reason such as FRAD, DUPL or
CUST [EPC135-18 v6.0]. konto books it back in one step:

- **What it settled is owed again,** each item with its contract and its due day.
  Money kept for a contract is gone; a credit it paid out is owed again.
- **The Verlauf says so:** „Zahlung bank-… zurückgebucht: Betrugsverdacht (FRAD)“.
- **The engine is told** with a `payment-outcome@1` (`returned`: the charges owed again,
  the reason code, the day), and `GET /v1/payments/{id}` shows `returned`. A clerk's return
  carries `NARR`, „Grund im Text angegeben“.

A return matches by its end-to-end id, reason and amount. A recurring amount from the same
IBAN names no single transfer, so such a line waits; the [Desk](@/docs/desk.md) offers the
payments it may take back, from the same IBAN or under the same end-to-end id, and the clerk
picks one.

A clerk also takes back a payment booked to the wrong account:
`POST /v1/payments/{id}/return` with `{"reason":"Falschem Konto zugeordnet"}`. Its bank line
is open again, with the reason as its note; assigned anew it books the payment
`bank-<line>-2`. A payment is taken back once and whole; there is no fee on a transfer's
return.

### Status reports (pain.002)

A pain.002 books only within the run it names. A rejected file or payment information block
reopens every debit in it; a rejected transaction reopens its own debit, with its own reason.
A rejection that names no debit of that run, or none at all, books nothing: it is an
[open line](#the-open-lines) whose note says what is unclear. Once the bank has named the
debit, record its return by hand and dismiss the line.

## Taking over another ledger

```sh
curl -s "${C[@]}" localhost:8080/v1/ledger/imports -d '{
  "id":"altsystem-2027-02","on":"2027-02-28","total":"40.00",
  "accounts":[
    {"account":"VK-2000001","balance":"50.00",
     "items":[{"key":"OP-1","contract":"mako:vertrag/V-91","due":"2027-01-15","amount":"30.00","text":"Abschlag Januar"},
              {"key":"OP-2","contract":"mako:vertrag/V-91","due":"2027-02-15","amount":"20.00"}],
     "mandate":{"reference":"ALT-4711","iban":"DE75512108001245126199","account_holder":"Max Müller","signed":"2024-05-02","used":true}},
    {"account":"VK-2000002","balance":"-10.00",
     "items":[{"key":"OP-3","due":"2027-02-01","amount":"-10.00","text":"Guthaben Schlussrechnung"}]}]}'
# {"import":"altsystem-2027-02","accounts":2,"items":3,"total":"40.00","total_de":"40,00 €","mandates":1,"replayed":false}
```

The import is proven before anything is booked: each account's items add up to its
balance, the balances to `total`, to the cent. A difference refuses the whole import `422
import_unbalanced`, its subject every account that differs. A proven import books each
account's items as opening entries against `Equity:Opening` in one step, with their
contract and due day, so collections and statements treat them like konto's own; a negative
item is a credit the next payout run pays. The mandates come along with their reference;
`used: true` says the earlier system collected under it. An account with bookings or a
mandate in konto is refused `409 import_conflict`; the same import again answers
`replayed: true`. Map `Equity:Opening` with `opening` in `KONTO_LEDGER` to hand the
opening entries to the [general ledger](@/docs/general-ledger.md).
