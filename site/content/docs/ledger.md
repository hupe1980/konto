+++
title = "The ledger"
description = "Open items per bill and contract, payments allocated in the statutory order of § 366 BGB, review-then-confirm, and the Kontoauszug with a running balance."
weight = 50

[extra]
seo_title = "Customer sub-ledger: open items, § 366 BGB"
topic = "Money"
+++

`konto-ledger` keeps one creditor's books on the append-only, hash-chained journal of
the `doubleentry` crate. It ties every receivable to the sealed bill it came from, and
hands open claims to collections.

## Open items

A sealed bill is booked once. It becomes one open item per contract on the bill: the
contract's end prices, its net amounts and their share of each VAT group, split by largest
remainder so the items add up to the bill's gross exactly. Each item knows its charges'
parts, so what a payment, a set-off or a payout settles is named per charge.
The bill's prepaid Abschläge are cleared against
it in the same booking.

Each posting carries the dimensions `bill`, `contract` and `due`; the journal entry
carries the bill number and its digest. Every receivable therefore traces back to a bill
that [proves itself](@/docs/bill.md), or to an [invoice from elsewhere](@/docs/receivables.md)
by its number and digest.

## Accounts

Each contract account has its receivables, `Assets:Receivables:{account}`. A bill credits
`Income:{section}` and `Liabilities:VAT:{category}-{rate}`; a Gutschrift, the creditor's
purchase from a generator, debits `Expenses:{section}` and the input VAT
`Assets:VAT:Input:{category}-{rate}` [UStG § 15 Abs. 1 Satz 1 Nr. 1]. Money received and
paid out moves through `Assets:Bank`. How these land in the operator's general ledger is
[To the general ledger](@/docs/general-ledger.md).

## Payments and allocation

A received payment is booked from the bank to the account's receivables, keyed by its
payment id, so a retried payment books nothing twice. Allocating it to open items follows
the statutory order [BGB § 366 Abs. 1, 2]:

1. what the customer named (a bill or a contract);
2. otherwise items already due before items not yet due;
3. among those, the oldest first;
4. items due on the same day, in proportion.

The proportional rule also meets the telecom rule that a partial payment is split across
the services of a bill [TKG § 62 Abs. 3]. What remains is an open credit, a Guthaben.

Allocation is reviewed, then confirmed. The review is bound to the open amounts it read;
if a booking changed them in between, the confirm is stale.

A payment [taken back](@/docs/bank.md#payments-taken-back) (`Books::return_payment`) undoes
what it settled in one booking: each item is open again with its contract and due day, and the
Kontoauszug names the reason.

```rust
use konto_ledger::{Books, Purpose};

let mut books = Books::new(&creditor, 2026..=2028)?;
books.receive(&abschlag)?;
books.post_bill(&sealed)?;
let (review, plan) = books.review_allocation(&key, id, "clerk:anna", &account, &payment, &Purpose::None, today)?;
println!("{}", plan.summary_de());
// 27,71 € auf 3 offene Posten verteilt, 2,29 € bleiben als Guthaben.
books.confirm_allocation(&key, &review, "clerk:anna", &account, &payment, &Purpose::None, today, false)?;
```

## The Kontoauszug

`statement` gives one line per journal entry with its date, kind (`bill`, `payment`,
`payout`, `booking`), reference (the bill number or payment id), German text, signed amount and
running balance, and closes with „Offen …“, „Guthaben …“ or „Ausgeglichen“:

```text
02.01.2027  Zahlung: Abschlag Januar Strom  −80,00 €  −80,00 €
15.01.2027  Zahlung: Abschlag Januar Glasfaser und Wasser  −80,00 €  −160,00 €
03.02.2027  Rechnung R-2027-000042  +187,71 €  27,71 €
Offen 27,71 €
```

The account screen's Verlauf is this statement, newest first, each bill linked.

## Payouts

`review_payouts` and `confirm_payouts` pay an account's open credit, net of its open
debits, in one reviewed run: the debits are cleared against the credits, oldest first, and
an entry `payout/<id>` (receivable to bank) clears the rest, so no credit is paid twice.
`return_payout` books a returned transfer back as an open credit. See
[Feed-in and payouts](@/docs/payouts.md).

## Direct debits and imports

`review_collections` and `confirm_collections` collect, per account, its announced items
due by the collection day less its open credits, in one reviewed run: the credits are
cleared first, and an entry `debit/<id>` on the collection day (bank to receivable) clears
the rest. `return_debit` reopens every item a debit cleared, each naming the bank's reason,
and books the bank's fee as an item of its own; `claims` carry the reason on to collections.
`prove` checks another ledger's accounts to the cent, and `open_account` books one as
opening entries against `Equity:Opening`. See [The bank](@/docs/bank.md).

## To collections

`claims` turns the open debit items into the claims `konto-collect` assesses, with the
disputes the caller passes in. See [Collections](@/docs/collections.md).

## In the service

kontod stores every booking with its journal head and replays the commands on first use;
see [Run kontod](@/docs/kontod.md#persistence).
