+++
title = "Legal requirements"
description = "The German rules konto implements for invoices, e-invoices, electronic delivery, payment allocation, archiving and accessibility, each with its primary source."
weight = 120

[extra]
seo_title = "German invoice and e-invoice law in konto"
topic = "Reference"
+++

konto implements the rules every sector shares. Sector law (what an energy or telecom
bill must say, when a supply may be suspended) stays with the engines, which send it as
bill sections and collection terms. Each citation names the paragraph of the published
law; the texts are at [gesetze-im-internet.de](https://www.gesetze-im-internet.de).

This page describes what the software does. It is not legal advice.

## Invoices

| Requirement | Source | konto |
|---|---|---|
| Full name and address of supplier and recipient | [UStG § 14 Abs. 4 Satz 1 Nr. 1] | seller from the operator's configuration, buyer as the account's holder; both inside the bill's digest |
| The supplier's tax number or VAT ID | [UStG § 14 Abs. 4 Satz 1 Nr. 2] | refused without one |
| A unique, sequential invoice number | [UStG § 14 Abs. 4 Satz 1 Nr. 4] | a gapless series per creditor; a number that is not the next one is refused |
| The tax is part of what the recipient pays, and the invoice states it per rate | [UStG § 10 Abs. 1 Satz 2], [UStG § 14 Abs. 4 Satz 1 Nr. 7, 8] | the VAT in an [end price](@/docs/charge-inbox.md#prices-that-include-vat) is taken out of it, never added |
| Electronic invoice in a structured format between businesses in Germany | [UStG § 14 Abs. 2 Satz 2 Nr. 1] | XRechnung 3.0 (EN 16931) in CII or UBL, validated before it is written, and embedded in every PDF |
| Transition: paper or other formats allowed through 31.12.2026, and through 31.12.2027 for a prior-year turnover up to 800.000 € | [UStG § 27 Abs. 38] | the same e-invoice for every bill, so no switch-over is needed |
| A final invoice deducts the instalments received and the tax on them, where invoices stated it | [UStG § 14 Abs. 5 Satz 2] | every payment listed with its day and tax in the HTML, the PDF and the e-invoice |

## Delivery

| Requirement | Source | konto |
|---|---|---|
| Sending an invoice electronically needs the recipient's consent, unless the B2B obligation applies | [UStG § 14 Abs. 1 Satz 5] | e-mail only with a recorded consent date; the default is post |
| Energy suppliers offer free electronic transmission of bills, and paper at least once a year | [EnWG § 40b Abs. 1 Satz 2 Nr. 2, 3] | a delivery channel per holder; the engine makes the offer |

## Payments

| Requirement | Source | konto |
|---|---|---|
| A payment covers the debt the debtor names; otherwise what is due, the least secured, the most burdensome, the oldest, and equal debts in proportion | [BGB § 366 Abs. 1, 2] | allocation: named first, by hand or by a contract's [payment reference](@/docs/bank.md#payments-for-one-contract), due before not due, oldest first, equal dates in proportion |
| A partial payment on a telecom bill is split across its services in proportion | [TKG § 62 Abs. 3] | met by the proportional step of the same order |

## Metered quantities

| Requirement | Source | konto |
|---|---|---|
| The hour repeated at the end of summer time is named 2A and 2B | [SoZV § 2 Abs. 2] | the [quarter hours](@/docs/evidence.md) of that day are labelled so |

## Archiving and accessibility

| Requirement | Source | konto |
|---|---|---|
| Accounting vouchers are kept for 8 years, books for 10 | [AO § 147 Abs. 3], [HGB § 257 Abs. 4] | the PDF is PDF/A-3b; bills are stored with their digest |
| Accessibility of consumer services in e-commerce and telecommunications | [BFSG § 1 Abs. 3], [BFSG § 2 Nr. 26] | a Kundenportal checked with axe at WCAG 2.2 AA, a tagged PDF/UA-1 bill, an HTML bill without script |

## Left to the engines

What a sector's bill must say, such as the comparison with last year for energy, the
dispute body or the itemisation of calls, comes from the engine as its bill section.
When a supply may be suspended, and how, comes as its collection terms; the suspension
itself is the engine's act.
