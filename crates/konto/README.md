# konto

Check, render and compare [konto](https://hupe1980.github.io/konto/) bills from the
command line, without a server.

```sh
cargo install konto
```

```sh
konto example > rechnung.json          # a sealed household bill
konto check rechnung.json              # Stimmt auf den Cent.  (exit 0; 1 when it differs)
konto render rechnung.json -o rechnung.pdf        # PDF/A-3b and PDF/UA-1, e-invoice inside
konto render rechnung.json -f cii > rechnung.xml  # XRechnung 3.0 (or: ubl, html)
konto diff older.json newer.json       # Was hat sich geändert?
konto check uebergabe-7.json           # Stimmt: Übergabe 7, … Soll = Haben = 3.030,51 €.
```

Every command reads a file or `-` for stdin: the bill itself or kontod's answer to
`GET /v1/bills/{number}`; `check` also reads an Übergabe to the general ledger and
compares DATEV batches with it (`--datev`). Guide: [Command line](https://hupe1980.github.io/konto/docs/cli/).

Licensed under either of Apache License, Version 2.0 or MIT licence at your option.
