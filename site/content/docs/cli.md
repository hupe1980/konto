+++
title = "Command line"
description = "Check a bill to the cent, verify an Übergabe and its DATEV batches, render a bill as PDF, XRechnung or HTML, and explain what changed between two bills."
weight = 108

[extra]
seo_title = "The konto command: check and render e-invoices"
topic = "Reference"
+++

`konto` checks, renders and compares bills on your machine, without a server. An auditor,
a consumer advice centre or a customer can verify a bill offline; a script or CI job can
rely on its exit code.

```sh
cargo install konto          # or from a checkout: cargo install --path crates/konto
konto --help
```

## Commands

| Command | Does |
|---|---|
| `konto check <bill> [--evidence file]…` | recomputes the bill from its own inputs: „Stimmt auf den Cent.“ or the first difference; with `--evidence`, follows the lines to their [quarter hours](@/docs/evidence.md) |
| `konto check <übergabe> [--datev file]…` | checks an [Übergabe](@/docs/general-ledger.md) to the general ledger; with `--datev`, compares its DATEV batches |
| `konto render <bill> [-f pdf\|cii\|ubl\|html] [-o file]` | writes the PDF (with the e-invoice embedded), the e-invoice in CII or UBL, or the HTML bill |
| `konto diff <older> <newer>` | „Was hat sich geändert?“ between two bills of the same account |
| `konto example [--transfer]` | prints a sealed household bill to try the others on; `--transfer` drops the mandate, so the PDF carries a GiroCode |

`<bill>` is a file or `-` for stdin. It may be the bill itself or kontod's answer to
`GET /v1/bills/{number}`, so this works:

```sh
curl -s -H "Authorization: Bearer $TOKEN" localhost:8080/v1/bills/R-2027-000001 | konto check -
```

`check` also takes an [Übergabe](@/docs/general-ledger.md), itself or kontod's answer to
`GET /v1/ledger/handovers/{number}`: it balances, its postings add up to its documents and
its digest is its content. That proves the file is consistent, not that kontod issued it;
the same digest from kontod does.

```sh
konto check uebergabe-7.json
# Stimmt: Übergabe 7, 24 Buchungszeilen aus 46 Belegen, Soll = Haben = 3.030,51 €.
```

With `--datev`, it also compares [DATEV batches](@/docs/general-ledger.md#datev) with the
Übergabe: each must post, per account, exactly the Übergabe's lines of its month.

```sh
konto check uebergabe-7.json --datev EXTF_*_Uebergabe-7_2027-01.csv
# EXTF_…_2027-01.csv: Stimmt mit Übergabe 7 überein: 31 Buchungen, 01.01.2027 bis 31.01.2027.
```

`--evidence` takes kontod's answer to `GET /v1/bills/{number}/evidence/{charge}` and finds
its line by the digest on the bill.

`--json` on `check` and `diff` prints the verdict or the full variance as JSON. A PDF is
never written to a terminal; redirect it or use `--output`.

## Exit codes

| Code | Means |
|---|---|
| 0 | the bill holds, or the command succeeded |
| 1 | `check`: the bill, a line's evidence, the Übergabe or a DATEV batch differs |
| 2 | the input cannot be read, is not a konto bill, Übergabe or DATEV batch, or the command cannot run (the reason is on stderr) |

## Example

```text
$ konto example > rechnung.json
$ konto check rechnung.json
Stimmt auf den Cent.
$ konto render rechnung.json -o rechnung.pdf
$ konto render rechnung.json -f ubl | head -n 2
<?xml version="1.0" encoding="UTF-8"?>
<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2" …>
```
