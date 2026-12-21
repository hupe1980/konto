+++
title = "Invoices from elsewhere"
description = "Hand konto an invoice another system numbered, sealed and sent, so it is owed, paid, debited and dunned on the same account as konto's own bills."
weight = 61

[extra]
seo_title = "Collect invoices another system issued"
topic = "Money"
+++

Some invoices never pass through konto: a prepaid shop, a fibre platform or a predecessor
system numbers, seals and sends its own. The customer still has one account.
`POST /v1/receivables` books such an invoice as what it is there, a receivable. The issuer
keeps the document and answers for it; konto never renders, changes or sends it.

Rated lines that konto shall bill go to the [inbox](@/docs/charge-inbox.md) instead. Send
an amount one way or the other, never both: konto cannot tell that a line and an invoice
from elsewhere are the same service.

## Hand over an invoice

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"number":"TK-2027-000001","digest":"sha256:9f2c…","account":"VK-1000123",
       "issue_date":"2027-02-03","due_date":"2027-02-17",
       "items":[{"contract":"telco:subscription/S-9","section":"glasfaser",
                 "category":"S","rate":"19","net":"33.61","tax":"6.39"}],
       "gross":"40.00"}' \
  localhost:8080/v1/receivables
# {"number":"TK-2027-000001","entry":"…","replayed":false,"open":"40.00","open_de":"offen 40,00 €"}
```

| Field | Meaning |
|---|---|
| `number` | the invoice number as the customer reads it, up to 64 characters |
| `digest` | the SHA-256 of the document that was sent, in hex, with or without `sha256:` |
| `issue_date`, `due_date` | its booking date, and when dunning may start to count |
| `items` | net and tax per contract, section, VAT category (`S`, `Z`, `E`, `AE`, `O`) and rate in percent; at most 200 |
| `gross` | the sum of all net and tax amounts, checked to the cent |
| `mandate` | optional: the mandate the invoice announced its direct debit under |
| `cancels` | optional: the number of the invoice this one cancels |

An engine hands over only invoices on its own contracts, as with charges
(`403 foreign_contract`). The tax of each category and rate may differ from the rate by one
cent per item, because an issuer may round per line or per invoice.

## One number, one invoice

A number names one invoice in a creditor's books, whoever sealed it. The same invoice again
is a replay; the number with any other content is refused `422 duplicate_id`, and so is a
number in a series konto itself seals. Use a series of your own.

## Cancel one

A cancellation is an invoice with its own number that names the original in `cancels` and
carries exactly the opposite amounts: the same account, contracts, sections and rates with
every sign turned. It clears what is still open; what was already paid stays as credit on
the account, to be offset or [paid out](@/docs/payouts.md).

A cancellation that does not match, comes second or names one of konto's own bills is
refused `422 cancellation_mismatch`. konto's own bills are corrected with a [correcting
charge](@/docs/charge-inbox.md#send-charges). There are no partial cancellations: cancel the
invoice and hand over the right one, or hand over a credit for the part, an invoice of its
own with negative amounts and without `cancels`.

## From then on

- **The customer** reads „Rechnung TK-2027-000001, gesondert zugestellt“ in the Verlauf and
  the Kontoauszug, and pays one balance.
- **Payments** find it by its number in the Verwendungszweck, and are
  [allocated](@/docs/ledger.md#payments-and-allocation) like any other.
- **Direct debits** take it only when it named the current mandate, for then the invoice
  was the pre-notification ([Direct debit runs](@/docs/bank.md#direct-debit-runs)).
- **Dunning** counts it per contract. The [claims behind an
  order](@/docs/collections.md#the-claims-behind-an-order) mark it `elsewhere`: its lines
  are the issuer's to show.
- **The general ledger** gets it as „Rechnungen aus Vorsystemen“, its revenue and VAT on the
  accounts of the same sections and rates.
- **The Desk** finds the account by its number.

Take over a whole ledger with open items from before konto with an
[import](@/docs/bank.md#taking-over-another-ledger) instead: it books opening balances, not
revenue.
