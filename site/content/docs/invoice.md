+++
title = "Invoices and documents"
description = "A legal German invoice per § 14 UStG: XRechnung 3.0 or EN 16931 in CII and UBL, one PDF/A-3b and PDF/UA-1 file with ZUGFeRD, and accessible HTML."
weight = 40

[extra]
seo_title = "XRechnung, ZUGFeRD and PDF/UA invoices"
topic = "The bill"
+++

A sealed bill becomes four documents, all from the same computation, so none of them can
state another amount than the bill.

| Form | For | kontod route |
|---|---|---|
| E-invoice (XRechnung 3.0 or EN 16931), CII or UBL | accounting software, public buyers | `GET /v1/bills/{number}/xrechnung?syntax=cii` |
| PDF with the e-invoice embedded | every customer: read, archive, import | `GET /v1/bills/{number}/pdf` |
| HTML | the bill in a browser or e-mail | `GET /v1/bills/{number}/html` |
| JSON with konto's verdict | your own rendering, the recompute | `GET /v1/bills/{number}` |

## A legal invoice

An invoice names the supplier and the recipient with full name and address and the
supplier's tax number or VAT ID [UStG § 14 Abs. 4 Satz 1 Nr. 1, 2]; it carries a unique,
sequential number [UStG § 14 Abs. 4 Satz 1 Nr. 4]. konto refuses a bill without them.

- **The seller** comes from `KONTO_CREDITORS` only
  ([Run kontod](@/docs/kontod.md#the-invoicing-profile)).
- **The buyer** is the account's holder, [stated by the
  engine](@/docs/delivery.md#how-a-holder-receives-bills) that signed the contract or
  recorded by a clerk. A sealed bill keeps the holder it was sealed with; a later change of
  address affects only later bills.

Both are inside the bill's digest, so a changed address is caught by recompute like a
changed amount.

## Instalments already paid

The totals list each payment received with its day, and the VAT in it where an invoice for
the instalment stated it (`tax` on the payment): the final invoice deducts the instalment
and its tax [UStG § 14 Abs. 5 Satz 2]. What a bill leaves open of a payment goes to the
next bill without tax, so no tax is stated twice.

The e-invoice carries their sum as the prepaid amount (BT-113) and names each in one
invoice note (BT-22), because XRechnung allows a single note (`PEPPOL-EN16931-R002`).

## Corrections and charges not subject to VAT

- **A correction names the bill it corrects.** When a bill carries a correction of a
  charge an earlier bill carried, it names that bill by number and issue date: under the
  heading of the HTML and the PDF („Korrigiert Rechnung R-2026-000012 vom 31.12.2026.“)
  and in the e-invoice as the preceding invoice reference (BG-3: BT-25, BT-26). The
  reference is part of the sealed bill and its digest. CII allows one preceding invoice, so
  a bill correcting several carries the first there, and all of them in UBL and in the
  documents a person reads.
- **Charges not subject to VAT stand on their own.** An „Aufstellung nicht steuerbarer
  Beträge“ carries only category `O` charges, a single VAT breakdown `O` with the reason,
  no rate on a line and no VAT identifier of seller or buyer [EN 16931 BR-O-02, BR-O-05,
  BR-O-10]. Without the VAT ID, it names the seller by its register entry (BT-30), which
  the creditor's profile then needs. It is no invoice of a supply, so the HTML, PDF and
  notice call it what it is and show „Nicht umsatzsteuerbar“ instead of VAT.

## The e-invoice

The e-invoice is EN 16931. konto builds it from the same `billing` document it composed
the bill from, through the `en16931` crate, and validates it against every rule of its
profile before writing it:

- **XRechnung 3.0**, the German CIUS, when the buyer has an electronic address: a PEPPOL
  participant, the e-mail address bills go to, or a public buyer's Leitweg-ID (scheme
  `0204`).
- **EN 16931** itself for a household that gets its bills by post. XRechnung requires the
  buyer's electronic address (`PEPPOL-EN16931-R010`), which such a household has not given.

A bill that breaks a rule is not written; the refusal (`einvoice_rejected`) names each
rule, for example `BR-AE-02` for reverse charge without the buyer's VAT ID. The download is
named `R-2027-000001-xrechnung.xml` or `R-2027-000001-en16931.xml`.

| Field | Value |
|---|---|
| Specification (BT-24) | `urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0`, or `urn:cen.eu:en16931:2017` |
| Business process (BT-23) | the Peppol billing process (XRechnung) |
| Buyer electronic address (BT-49) | the PEPPOL participant with its EAS scheme, else the e-mail address, else the Leitweg-ID |
| Exemption (BT-120, BT-121) | for an exempt or reverse-charge line: its reason, its VATEX code, or both |
| Buyer reference (BT-10) | the Leitweg-ID of a public buyer, otherwise the contract account |
| Payment means | 59 SEPA direct debit with mandate and creditor identifier, or 58 credit transfer |
| Line period (BG-26) | the line's service period, when it lies within the bill's period |
| Line object identifier (BT-128) | the contract the line was rated under |
| Seller's item identifier (BT-155) | the producer's product |
| Line note (BT-127) | the section, the correction's kind and the bill it corrects, and the service period of a line outside the bill's period; at most 512 characters |

Each line therefore says what it bills without the PDF beside it: „Strom aus dem Netz: Neu
berechnet zu Rechnung N-2026-000001 vom 05.11.2026; Leistungszeitraum 01.10.2026 bis
31.10.2026“. A line period must lie within the invoice period (`PEPPOL-EN16931-R110`,
`R111`), so a correction of an earlier month carries its period in the note.

Every bill names the e-invoice it carries, in the HTML, the PDF and `GET
/v1/bills/{number}` (`einvoice`): „E-Rechnung nach XRechnung 3.0 (EN 16931), als XML in CII
und UBL; in der PDF eingebettet (ZUGFeRD).“

Between businesses in Germany an invoice must be an electronic invoice in a structured
format [UStG § 14 Abs. 2 Satz 2 Nr. 1]; XRechnung is one.

## The PDF

One file for people and machines:

- **PDF/A-3b**, so it can be archived for the retention period;
- **PDF/UA-1**, tagged, with the document language set, so screen readers read it in
  order;
- **ZUGFeRD**: the validated e-invoice is embedded, as `xrechnung.xml` (profile XRECHNUNG)
  or `factur-x.xml` (profile EN 16931), so accounting software, and a household's own
  assistant, read the bill exactly;
- a **GiroCode** (EPC QR) when the customer pays by transfer: name, IBAN, amount and the
  bill number for the banking app. A direct debit or a Guthaben gets none.

The PDF is typeset by Typst in a sandbox that sees only its template and the bill as
data, so no producer text is ever evaluated as markup. The same bill gives the same
bytes: the file's timestamps are the issue date.

## The HTML bill

The order follows what a customer asks first: how much, by when and how it is paid; then
what changed; then the sections, VAT and totals; and how to check it. It has no script,
escapes every text it did not write, works at 320 px, in light and dark, with forced
colours and on A4 paper. kontod serves it with a Content-Security-Policy that allows no
script, no foreign resource and no framing.

## On the command line

```sh
konto render rechnung.json -o rechnung.pdf        # or -f cii, ubl, html
```

See [Command line](@/docs/cli.md).

## In Rust

```rust
use konto_render::{Syntax, html, pdf, xrechnung};

let xml = xrechnung(&bill, Syntax::Cii)?;      // validated, or refused naming the rules
let file = pdf(&bill, Some(&change))?;         // PDF/A-3b + PDF/UA-1, e-invoice inside
let page = html(&bill, Some(&change));         // „Was hat sich geändert?“ included
```
