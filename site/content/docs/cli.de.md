+++
title = "Kommandozeile"
description = "Mit dem Befehl konto prüfen Sie Rechnungen auf den Cent und Übergaben samt DATEV-Stapeln, erzeugen PDF, XRechnung oder HTML und vergleichen zwei Rechnungen."
weight = 108

[extra]
seo_title = "Der Befehl konto: E-Rechnungen prüfen und erzeugen"
topic = "Reference"
+++

`konto` prüft, erzeugt und vergleicht Rechnungen auf Ihrem Rechner, ohne Server. Eine
Prüferin, eine Verbraucherzentrale oder ein Kunde kann eine Rechnung offline
nachvollziehen; ein Skript oder CI-Job kann sich auf den Exit-Code verlassen.

```sh
cargo install konto          # or from a checkout: cargo install --path crates/konto
konto --help
```

## Befehle {#commands}

| Befehl | Tut |
|---|---|
| `konto check <bill> [--evidence file]…` | rechnet die Rechnung aus ihren eigenen Eingaben nach: „Stimmt auf den Cent.“ oder die erste Abweichung; mit `--evidence` verfolgt er die Zeilen bis zu ihren [Viertelstunden](@/docs/evidence.de.md) |
| `konto check <übergabe> [--datev file]…` | prüft eine [Übergabe](@/docs/general-ledger.de.md) an das Hauptbuch; mit `--datev` vergleicht er ihre DATEV-Stapel |
| `konto render <bill> [-f pdf\|cii\|ubl\|html] [-o file]` | schreibt das PDF (mit eingebetteter E-Rechnung), die E-Rechnung in CII oder UBL oder die HTML-Rechnung |
| `konto diff <older> <newer>` | „Was hat sich geändert?“ zwischen zwei Rechnungen desselben Kontos |
| `konto example [--transfer]` | gibt eine versiegelte Haushaltsrechnung aus, an der Sie die anderen ausprobieren; `--transfer` lässt das Mandat weg, sodass das PDF einen GiroCode trägt |

`<bill>` ist eine Datei oder `-` für stdin. Es kann die Rechnung selbst sein oder die
Antwort von kontod auf `GET /v1/bills/{number}`, sodass dies funktioniert:

```sh
curl -s -H "Authorization: Bearer $TOKEN" localhost:8080/v1/bills/R-2027-000001 | konto check -
```

`check` nimmt auch eine [Übergabe](@/docs/general-ledger.de.md), selbst oder als Antwort
von kontod auf `GET /v1/ledger/handovers/{number}`: Sie ist ausgeglichen, ihre Buchungen
ergeben in Summe ihre Belege und ihr Digest entspricht ihrem Inhalt. Das beweist, dass die
Datei stimmig ist, nicht dass kontod sie ausgestellt hat; das beweist derselbe Digest von
kontod.

```sh
konto check uebergabe-7.json
# Stimmt: Übergabe 7, 24 Buchungszeilen aus 46 Belegen, Soll = Haben = 3.030,51 €.
```

Mit `--datev` vergleicht er außerdem [DATEV-Stapel](@/docs/general-ledger.de.md#datev) mit
der Übergabe: Jeder muss je Konto genau die Zeilen der Übergabe in seinem Monat buchen.

```sh
konto check uebergabe-7.json --datev EXTF_*_Uebergabe-7_2027-01.csv
# EXTF_…_2027-01.csv: Stimmt mit Übergabe 7 überein: 31 Buchungen, 01.01.2027 bis 31.01.2027.
```

`--evidence` nimmt die Antwort von kontod auf `GET /v1/bills/{number}/evidence/{charge}`
und findet ihre Zeile über den Digest auf der Rechnung.

`--json` bei `check` und `diff` gibt das Ergebnis oder die vollständige Abweichung als JSON
aus. Ein PDF wird nie in ein Terminal geschrieben; leiten Sie es um oder nutzen Sie
`--output`.

## Exit-Codes {#exit-codes}

| Code | Bedeutet |
|---|---|
| 0 | die Rechnung stimmt, oder der Befehl war erfolgreich |
| 1 | `check`: die Rechnung, der Nachweis einer Zeile, die Übergabe oder ein DATEV-Stapel weicht ab |
| 2 | die Eingabe ist nicht lesbar, ist keine konto-Rechnung, Übergabe oder kein DATEV-Stapel, oder der Befehl kann nicht laufen (der Grund steht auf stderr) |

## Beispiel {#example}

```text
$ konto example > rechnung.json
$ konto check rechnung.json
Stimmt auf den Cent.
$ konto render rechnung.json -o rechnung.pdf
$ konto render rechnung.json -f ubl | head -n 2
<?xml version="1.0" encoding="UTF-8"?>
<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2" …>
```
