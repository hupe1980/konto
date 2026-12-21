+++
title = "To the general ledger"
description = "Hand konto's books to SAP, DATEV or any ERP: a numbered Übergabe, DATEV EXTF booking batches per month, turnover reconciled to the cent, and the month close."
weight = 55

[extra]
seo_title = "General ledger handover to SAP and DATEV EXTF"
topic = "Money"
+++

konto is a sub-ledger. The open items, the customer accounts and the dunning stay in
konto; the general ledger (Hauptbuch) gets one collective receivables account and the
revenue, expense, VAT and money accounts. konto hands them over as an **Übergabe**: a
numbered, immutable set of postings that covers every booking since the previous one,
exactly once.

```text
konto journal ──cut──▶ Übergabe 7 ──adapter──▶ SAP · any ERP
 (positions 412–530)    postings,       │
                        documents,      ▼
                        totals,    ◀── posted FI-4711, turnover per account
                        digest          konto compares: abgestimmt or Differenz
                          │
                          └──EXTF──▶ DATEV, one booking batch per month
```

## What an Übergabe holds

| Part | What it is |
|---|---|
| `postings` | the lines to post: one per booking date, kind, debit and credit account, summed, with a German text such as „Rechnungen 05.11.2026“, or „Rechnungen aus Vorsystemen 05.11.2026“ for [invoices from elsewhere](@/docs/receivables.md) |
| `documents` | every line of a bill, an invoice from elsewhere, Gutschrift, payment, payout or returned payout behind them, with its reference and the contract account; the drill-down |
| `totals` | debit and credit per target account, the figures the general ledger reports back |
| `from`, `to`, `root` | the journal positions it covers and the journal's root at the cut |
| `mapping` | the digest of the account mapping it was cut with |
| `digest` | SHA-256 over its content; the same Übergabe always has the same digest |

Debit equals credit in every Übergabe, the postings add up to their documents, and no
personal data is in it: the general ledger learns contract account numbers, never a name
or an IBAN.

## Map the accounts

The operator, with the tax adviser, tells kontod where each of konto's accounts lands, per
creditor, in `KONTO_LEDGER`:

```json
{
  "stadtwerke-musterstadt": {
    "receivables": "1400",
    "transit": "1360",
    "revenue": { "strom": "8400", "glasfaser": "8401", "wasser": "8402" },
    "expense": { "einspeisung": "3401" },
    "vat": { "S-19": { "output": "1776", "input": "1576" }, "S-7": { "output": "1771" } },
    "accounts_compute_no_tax": true,
    "datev": { "adviser": 29098, "client": 55003, "fiscal_year_start": 1,
               "account_length": 4, "lock": "open", "chart": "03" }
  }
}
```

| Field | konto's accounts | Lands on |
|---|---|---|
| `receivables` | every contract account's receivables | one collective account (Forderungen) |
| `transit` | the bank | a transit account (Geldtransit); the general ledger books the bank statement itself and clears it |
| `revenue` | `Income:{section}` | the revenue account of each bill section |
| `expense` | `Expenses:{section}` | the expense account of each Gutschrift section |
| `vat` | `Liabilities:VAT:{category}-{rate}`, `Assets:VAT:Input:{category}-{rate}` | output VAT from bills, input VAT from Gutschriften |
| `accounts_compute_no_tax` | | must be `true`: konto books the VAT itself, and an account that computes tax (a DATEV Automatikkonto) would book it a second time |
| `opening` | `Equity:Opening` | optional: the opening balance account (Saldenvorträge) a [ledger import](@/docs/bank.md#taking-over-another-ledger) books against; needed once an import was booked |
| `datev` | | optional: the batch header for [DATEV](#datev) |

A Gutschrift is the creditor's purchase from the generator: konto books its sections as
expense and its VAT as input VAT [UStG § 15 Abs. 1 Satz 1 Nr. 1], never as negative
revenue. The numbers above are examples; konto ships no chart of accounts.

kontod refuses to start when the mapping is invalid, and refuses a cut
`422 ledger_unmapped` when a booking lands on an account the mapping does not name. The
detail names every such account, since when, and a document:

```text
Für das Hauptbuch fehlt die Zuordnung von 1 Konto: Income:fernwaerme (seit 03.02.2027, z. B. R-2027-000118).
```

Map it, restart kontod and cut again; the same bookings are handed over.

## The daily cycle

The operator's accounting integration holds a token of the role `accounting` (a clerk may
do the same). Once a day, or whenever it is ready to post:

```sh
L=(-H "Authorization: Bearer $ACCOUNTING_TOKEN" -H 'Content-Type: application/json')
curl -s "${L[@]}" -X POST localhost:8080/v1/ledger/handovers
# 201 {"number":7,"status":"open","status_de":"übergeben","postings":24,"total_de":"3.030,51 €","handover":{…}}
```

| Answer | Means |
|---|---|
| `201` | a new Übergabe, with everything booked since the last one |
| `200` | the open one, unchanged: one Übergabe is open at a time, so a retry after a timeout never cuts twice |
| `204` | nothing new to hand over |

Post it, then report what the general ledger did:

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome \
  -d '{"outcome":"posted","reference":"FI-4711"}'
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome \
  -d '{"outcome":"rejected","message":"Periode 01/2027 ist gesperrt."}'
```

A posted Übergabe keeps its reference; the same report again changes nothing, another
reference is refused `409 handover_settled`. A rejected one is replaced by the next cut,
which covers the same bookings again and marks it `superseded`.

Before every cut kontod proves that the journal still extends the head of the last
Übergabe. If the stored books changed under it, the cut is refused `503 integrity_failure`
and nothing is handed over.

## Reconcile

With the posting, or later, the integration reports the general ledger's own turnover
for the accounts konto handed over. konto compares it account by account:

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome -d '{
  "outcome":"posted","reference":"FI-4711",
  "turnover":[{"account":"1400","debit":"2052.37","credit":"456.99"},
              {"account":"8400","debit":"0.00","credit":"1573.38"}]}'
# {"status":"difference","status_de":"Differenz","comparison":{"matches":false,
#   "differences":[{"account":"8400","konto":{…},"reported":{…}}]}}
```

`reconciled` (abgestimmt) when every account matches to the cent, `difference` naming each
account that does not. After the general ledger is corrected, report the turnover again.
Amounts are strings with at most two decimals, never negative, at most 10,000 accounts.

## The month

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/months/2027-01
```

answers each day's status and whether the month can close:

| Status | Day |
|---|---|
| keine Buchungen | nothing booked |
| abgestimmt | handed over, posted and reconciled |
| gebucht | handed over and posted |
| übergeben | handed over, not yet posted |
| nicht übergeben | booked in konto since the last cut |
| abgelehnt | the general ledger rejected its Übergabe |
| Differenz | the general ledger's turnover differs |

The last four block the close, and the sentence says why:

```text
Januar 2027 kann noch nicht abgeschlossen werden: am 20.01.2027 sind Buchungen noch nicht übergeben.
```

A payment received late, with a January value date, shows up here: it keeps its own
booking date and goes into the next Übergabe.

## DATEV

With `datev` in the mapping, kontod renders every Übergabe as DATEV booking batches (EXTF
Buchungsstapel), one per calendar month it touches, ready for the tax adviser's
Kanzlei-Rechnungswesen or DATEV Unternehmen online. Every Übergabe answer names its months:

```json
{ "number": 7, "status": "open", "datev": ["2027-01", "2027-02"], … }
```

```sh
curl -OJ -H "Authorization: Bearer $ACCOUNTING_TOKEN" \
  localhost:8080/v1/ledger/handovers/7/datev/2027-01
# EXTF_stadtwerke-musterstadt_Uebergabe-7_2027-01.csv
```

| Setting | Header field | Note |
|---|---|---|
| `adviser` | Beraternummer | 1001–9999999 |
| `client` | Mandantennummer | 1–99999 |
| `fiscal_year_start` | WJ-Beginn | the month the fiscal year starts, 1–12 |
| `account_length` | Sachkontenlänge | 4–8; every mapped account must fit |
| `lock` | Festschreibung | `open` lets the adviser still change the bookings, `final` writes them down on import |
| `chart` | SKR | optional, `03` or `04` |

The settings are part of the mapping's digest, and kontod refuses to start when they do not
fit it, naming the field.

`lines` chooses what a batch holds:

| `lines` | One Buchungssatz per | Belegfeld 1 | Buchungstext |
|---|---|---|---|
| `postings` (default) | summed posting line of the month | `UE-7` | „Rechnungen 05.11.2026“ |
| `documents` | line of a bill, Gutschrift or payment | its number, `R-2027-000118` | „Rechnung VK-1000123“ |

Both carry Konto and Gegenkonto as handed over and no BU key: the accounts compute no tax.
A batch is a header, a column line and its bookings, in Windows-1252 with CRLF, as DATEV
reads it.

- **The same bytes every time.** „Erzeugt am“ is the cut, on a German clock; a batch fetched
  twice, or from a restored backup, is the same file.
- **Safe to open.** konto writes every text itself, German word first. A reference goes into
  a field only when the field's character set holds it (umlauts in the Buchungstext, plain
  ASCII in Belegfeld 1), it fits, and it cannot start a spreadsheet formula (`= + - @`);
  otherwise the field holds `UE-7` or the word with the Übergabe's number.
- **No personal data.** Contract account numbers and document numbers, never a name, an
  address or an IBAN.

The adviser imports the file into DATEV as a booking batch. Before or after, `konto check`
proves that the batch posts exactly the Übergabe's lines of its month:

```sh
konto check uebergabe-7.json --datev EXTF_*_Uebergabe-7_2027-01.csv
# EXTF_…_2027-01.csv: Stimmt mit Übergabe 7 überein: 31 Buchungen, 01.01.2027 bis 31.01.2027.
# EXTF_…_2027-01.csv: Weicht von Übergabe 7 ab (01.01.2027 bis 31.01.2027): Konto 1400: Übergabe Soll 2.052,37 € …
```

Exit 0 when every batch matches, 1 when one differs, 2 when a file is not a DATEV batch.

| Answer | Means |
|---|---|
| `404 not_found` | the Übergabe has no booking in that month, or is another creditor's |
| `409 ledger_off` | the mapping has no `datev` |
| `422 datev_refused` | DATEV cannot take the batch, for example more than 99,999 document lines in a month; the detail names the line and field, the summed batch always fits |
| `503 integrity_failure` | the stored Übergabe no longer matches its digest; nothing is rendered |

## Build the adapter

kontod speaks no SAP or DATEV protocol; the integration maps the neutral JSON:

- **SAP S/4HANA**: one journal entry per Übergabe through `JournalEntryBulkCreationRequest_In`,
  one item per posting line, the Übergabe number as the reference document, the returned
  accounting document as `reference`. The turnover comes from the G/L account balances of
  the same period.
- **DATEV**: kontod renders the batches itself, see [DATEV](#datev).
- **Any other ERP**: post `postings`, report back the document id and, where the ledger
  can tell, `totals` as it sees them.

An Übergabe saved as a file is checked offline, without kontod:

```sh
konto check uebergabe-7.json
# Stimmt: Übergabe 7, 24 Buchungszeilen aus 46 Belegen, Soll = Haben = 3.030,51 €.
```

The check proves the file is consistent in itself, not that kontod issued it; the same
digest from `GET /v1/ledger/handovers/7` proves that.

10,000 documents make an Übergabe of about 1.3 MB of JSON, cut in well under a second.

## Routes

| Route | Does |
|---|---|
| `POST /v1/ledger/handovers` | cut, or answer the open one |
| `GET /v1/ledger/handovers` | the list, newest first (`before`, `limit` up to 100) |
| `GET /v1/ledger/handovers/{number}` | one Übergabe with its content |
| `POST /v1/ledger/handovers/{number}/outcome` | report posted or rejected |
| `GET /v1/ledger/handovers/{number}/datev/{month}` | the month's DATEV batch (`lines`: `postings` or `documents`) |
| `GET /v1/ledger/months/{month}` | the month, `2027-01` |

Without a mapping for the caller's creditor every route answers `409 ledger_off`. See the
[HTTP API](@/docs/api.md) and [refusals](@/docs/refusals.md).
