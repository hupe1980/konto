+++
title = "An das Hauptbuch"
description = "Übergeben Sie konto-Nebenbuch an SAP, DATEV oder ein ERP: nummerierte Übergabe, DATEV-EXTF-Buchungsstapel je Monat, centgenaue Abstimmung und Monatsabschluss."
weight = 55

[extra]
seo_title = "Übergabe an das Hauptbuch: SAP und DATEV-EXTF"
topic = "Money"
+++

konto ist ein Nebenbuch. Die offenen Posten, die Kundenkonten und das Mahnwesen bleiben in
konto; das Hauptbuch erhält ein Sammelkonto für die Forderungen sowie die Erlös-,
Aufwands-, Umsatzsteuer- und Geldkonten. konto übergibt sie als **Übergabe**: eine
nummerierte, unveränderliche Menge von Buchungen, die jede Buchung seit der vorigen
Übergabe genau einmal enthält.

```text
konto journal ──cut──▶ Übergabe 7 ──adapter──▶ SAP · any ERP
 (positions 412–530)    postings,       │
                        documents,      ▼
                        totals,    ◀── posted FI-4711, turnover per account
                        digest          konto compares: abgestimmt or Differenz
                          │
                          └──EXTF──▶ DATEV, one booking batch per month
```

## Was eine Übergabe enthält {#what-an-ubergabe-holds}

| Teil | Was es ist |
|---|---|
| `postings` | die zu buchenden Zeilen: eine je Buchungsdatum, Art, Soll- und Habenkonto, summiert, mit einem deutschen Text wie „Rechnungen 05.11.2026“, oder „Rechnungen aus Vorsystemen 05.11.2026“ für [Rechnungen aus anderen Systemen](@/docs/receivables.de.md) |
| `documents` | jede Zeile einer Rechnung, auch aus einem anderen System, Gutschrift, Zahlung, Auszahlung oder zurückgegebenen Auszahlung dahinter, mit ihrer Referenz und dem Vertragskonto; der Drill-down |
| `totals` | Soll und Haben je Zielkonto, die Zahlen, die das Hauptbuch zurückmeldet |
| `from`, `to`, `root` | die abgedeckten Journalpositionen und die Wurzel des Journals beim Schnitt |
| `mapping` | der Digest der Kontenzuordnung, mit der geschnitten wurde |
| `digest` | SHA-256 über den Inhalt; dieselbe Übergabe hat immer denselben Digest |

In jeder Übergabe ist Soll gleich Haben, die Buchungen ergeben in Summe ihre Belege, und
sie enthält keine personenbezogenen Daten: Das Hauptbuch erfährt Vertragskontonummern,
nie einen Namen oder eine IBAN.

## Konten zuordnen {#map-the-accounts}

Der Betreiber legt mit der Steuerberatung in `KONTO_LEDGER` je Gläubiger fest, wo jedes
Konto von konto landet:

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

| Feld | Konten von konto | Landet auf |
|---|---|---|
| `receivables` | die Forderungen jedes Vertragskontos | einem Sammelkonto (Forderungen) |
| `transit` | die Bank | einem Transitkonto (Geldtransit); das Hauptbuch bucht den Kontoauszug selbst und gleicht es aus |
| `revenue` | `Income:{section}` | dem Erlöskonto jedes Rechnungsabschnitts |
| `expense` | `Expenses:{section}` | dem Aufwandskonto jedes Gutschriftabschnitts |
| `vat` | `Liabilities:VAT:{category}-{rate}`, `Assets:VAT:Input:{category}-{rate}` | Umsatzsteuer aus Rechnungen, Vorsteuer aus Gutschriften |
| `accounts_compute_no_tax` | | muss `true` sein: konto bucht die Umsatzsteuer selbst, und ein Konto, das Steuer errechnet (ein DATEV-Automatikkonto), würde sie ein zweites Mal buchen |
| `opening` | `Equity:Opening` | optional: dem Saldenvortragskonto, gegen das eine [Übernahme](@/docs/bank.de.md#taking-over-another-ledger) bucht; nötig, sobald eine Übernahme gebucht ist |
| `datev` | | optional: der Stapelkopf für [DATEV](#datev) |

Eine Gutschrift ist der Einkauf des Gläubigers beim Erzeuger: konto bucht ihre Abschnitte
als Aufwand und ihre Umsatzsteuer als Vorsteuer [UStG § 15 Abs. 1 Satz 1 Nr. 1], nie als
negativen Erlös. Die Nummern oben sind Beispiele; konto liefert keinen Kontenrahmen mit.

kontod startet nicht, wenn die Zuordnung ungültig ist, und lehnt einen Schnitt mit
`422 ledger_unmapped` ab, wenn eine Buchung auf einem Konto landet, das die Zuordnung nicht
nennt. Das Detail nennt jedes solche Konto, seit wann, und einen Beleg:

```text
Für das Hauptbuch fehlt die Zuordnung von 1 Konto: Income:fernwaerme (seit 03.02.2027, z. B. R-2027-000118).
```

Ordnen Sie es zu, starten Sie kontod neu und schneiden Sie erneut; dieselben Buchungen
werden übergeben.

## Der tägliche Ablauf {#the-daily-cycle}

Die Buchhaltungsanbindung des Betreibers hält einen Token mit der Rolle `accounting` (ein
Sachbearbeiter kann dasselbe tun). Einmal am Tag oder wann immer sie buchen kann:

```sh
L=(-H "Authorization: Bearer $ACCOUNTING_TOKEN" -H 'Content-Type: application/json')
curl -s "${L[@]}" -X POST localhost:8080/v1/ledger/handovers
# 201 {"number":7,"status":"open","status_de":"übergeben","postings":24,"total_de":"3.030,51 €","handover":{…}}
```

| Antwort | Bedeutet |
|---|---|
| `201` | eine neue Übergabe mit allem, was seit der letzten gebucht wurde |
| `200` | die offene, unverändert: Es ist immer nur eine Übergabe offen, daher schneidet eine Wiederholung nach einem Timeout nie doppelt |
| `204` | nichts Neues zu übergeben |

Buchen Sie sie und melden Sie dann, was das Hauptbuch getan hat:

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome \
  -d '{"outcome":"posted","reference":"FI-4711"}'
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome \
  -d '{"outcome":"rejected","message":"Periode 01/2027 ist gesperrt."}'
```

Eine gebuchte Übergabe behält ihre Referenz; dieselbe Meldung noch einmal ändert nichts,
eine andere Referenz wird mit `409 handover_settled` abgelehnt. Eine abgelehnte Übergabe
wird durch den nächsten Schnitt ersetzt, der dieselben Buchungen erneut enthält und sie als
`superseded` markiert.

Vor jedem Schnitt weist kontod nach, dass das Journal den Kopf der letzten Übergabe noch
fortsetzt. Haben sich die gespeicherten Bücher darunter geändert, wird der Schnitt mit
`503 integrity_failure` abgelehnt und nichts übergeben.

## Abstimmen {#reconcile}

Mit der Buchung oder später meldet die Anbindung die eigenen Verkehrszahlen des Hauptbuchs
für die übergebenen Konten. konto vergleicht sie Konto für Konto:

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/handovers/7/outcome -d '{
  "outcome":"posted","reference":"FI-4711",
  "turnover":[{"account":"1400","debit":"2052.37","credit":"456.99"},
              {"account":"8400","debit":"0.00","credit":"1573.38"}]}'
# {"status":"difference","status_de":"Differenz","comparison":{"matches":false,
#   "differences":[{"account":"8400","konto":{…},"reported":{…}}]}}
```

`reconciled` (abgestimmt), wenn jedes Konto auf den Cent stimmt, `difference` mit jedem
Konto, das nicht stimmt. Melden Sie die Verkehrszahlen erneut, nachdem das Hauptbuch
korrigiert ist. Beträge sind Zeichenketten mit höchstens zwei Nachkommastellen, nie
negativ, höchstens 10.000 Konten.

## Der Monat {#the-month}

```sh
curl -s "${L[@]}" localhost:8080/v1/ledger/months/2027-01
```

nennt den Status jedes Tages und ob der Monat abgeschlossen werden kann:

| Status | Tag |
|---|---|
| keine Buchungen | nichts gebucht |
| abgestimmt | übergeben, gebucht und abgestimmt |
| gebucht | übergeben und gebucht |
| übergeben | übergeben, noch nicht gebucht |
| nicht übergeben | seit dem letzten Schnitt in konto gebucht |
| abgelehnt | das Hauptbuch hat seine Übergabe abgelehnt |
| Differenz | die Verkehrszahlen des Hauptbuchs weichen ab |

Die letzten vier verhindern den Abschluss, und der Satz sagt, warum:

```text
Januar 2027 kann noch nicht abgeschlossen werden: am 20.01.2027 sind Buchungen noch nicht übergeben.
```

Ein verspäteter Zahlungseingang mit Wertstellung im Januar erscheint hier: Er behält sein
eigenes Buchungsdatum und geht in die nächste Übergabe.

## DATEV {#datev}

Mit `datev` in der Zuordnung stellt kontod jede Übergabe als DATEV-Buchungsstapel (EXTF)
dar, einen je berührtem Kalendermonat, bereit für Kanzlei-Rechnungswesen oder DATEV
Unternehmen online der Steuerberatung. Jede Antwort zu einer Übergabe nennt ihre Monate:

```json
{ "number": 7, "status": "open", "datev": ["2027-01", "2027-02"], … }
```

```sh
curl -OJ -H "Authorization: Bearer $ACCOUNTING_TOKEN" \
  localhost:8080/v1/ledger/handovers/7/datev/2027-01
# EXTF_stadtwerke-musterstadt_Uebergabe-7_2027-01.csv
```

| Einstellung | Kopffeld | Hinweis |
|---|---|---|
| `adviser` | Beraternummer | 1001–9999999 |
| `client` | Mandantennummer | 1–99999 |
| `fiscal_year_start` | WJ-Beginn | der Monat, in dem das Wirtschaftsjahr beginnt, 1–12 |
| `account_length` | Sachkontenlänge | 4–8; jedes zugeordnete Konto muss passen |
| `lock` | Festschreibung | `open` lässt der Steuerberatung die Buchungen noch ändern, `final` schreibt sie beim Import fest |
| `chart` | SKR | optional, `03` oder `04` |

Die Einstellungen gehören zum Digest der Zuordnung, und kontod startet nicht, wenn sie
nicht zu ihr passen, und nennt das Feld.

`lines` wählt, was ein Stapel enthält:

| `lines` | Ein Buchungssatz je | Belegfeld 1 | Buchungstext |
|---|---|---|---|
| `postings` (Standard) | summierter Buchungszeile des Monats | `UE-7` | „Rechnungen 05.11.2026“ |
| `documents` | Zeile einer Rechnung, Gutschrift oder Zahlung | ihre Nummer, `R-2027-000118` | „Rechnung VK-1000123“ |

Beide tragen Konto und Gegenkonto wie übergeben und keinen BU-Schlüssel: Die Konten
errechnen keine Steuer. Ein Stapel besteht aus einem Kopf, einer Spaltenzeile und seinen
Buchungen, in Windows-1252 mit CRLF, wie DATEV ihn liest.

- **Jedes Mal dieselben Bytes.** „Erzeugt am“ ist der Schnitt, nach deutscher Uhr; ein
  zweimal abgerufener Stapel oder einer aus einer wiederhergestellten Sicherung ist dieselbe
  Datei.
- **Sicher zu öffnen.** konto schreibt jeden Text selbst, das deutsche Wort zuerst. Eine
  Referenz kommt nur in ein Feld, wenn dessen Zeichensatz sie fasst (Umlaute im
  Buchungstext, reines ASCII in Belegfeld 1), sie hineinpasst und keine
  Tabellenkalkulationsformel beginnen kann (`= + - @`); sonst enthält das Feld `UE-7` oder
  das Wort mit der Nummer der Übergabe.
- **Keine personenbezogenen Daten.** Vertragskontonummern und Belegnummern, nie ein Name,
  eine Anschrift oder eine IBAN.

Die Steuerberatung importiert die Datei als Buchungsstapel in DATEV. Vorher oder nachher
weist `konto check` nach, dass der Stapel genau die Zeilen der Übergabe in seinem Monat
bucht:

```sh
konto check uebergabe-7.json --datev EXTF_*_Uebergabe-7_2027-01.csv
# EXTF_…_2027-01.csv: Stimmt mit Übergabe 7 überein: 31 Buchungen, 01.01.2027 bis 31.01.2027.
# EXTF_…_2027-01.csv: Weicht von Übergabe 7 ab (01.01.2027 bis 31.01.2027): Konto 1400: Übergabe Soll 2.052,37 € …
```

Exit 0, wenn jeder Stapel übereinstimmt, 1, wenn einer abweicht, 2, wenn eine Datei kein
DATEV-Stapel ist.

| Antwort | Bedeutet |
|---|---|
| `404 not_found` | die Übergabe hat in diesem Monat keine Buchung oder gehört einem anderen Gläubiger |
| `409 ledger_off` | die Zuordnung hat kein `datev` |
| `422 datev_refused` | DATEV kann den Stapel nicht aufnehmen, etwa mehr als 99.999 Belegzeilen in einem Monat; das Detail nennt Zeile und Feld, der summierte Stapel passt immer |
| `503 integrity_failure` | die gespeicherte Übergabe passt nicht mehr zu ihrem Digest; nichts wird erzeugt |

## Den Adapter bauen {#build-the-adapter}

kontod spricht kein SAP- oder DATEV-Protokoll; die Anbindung bildet das neutrale JSON ab:

- **SAP S/4HANA**: ein Journaleintrag je Übergabe über `JournalEntryBulkCreationRequest_In`,
  eine Position je Buchungszeile, die Nummer der Übergabe als Referenzbeleg, der
  zurückgegebene Buchhaltungsbeleg als `reference`. Die Verkehrszahlen kommen aus den
  Sachkontensalden derselben Periode.
- **DATEV**: kontod erzeugt die Stapel selbst, siehe [DATEV](#datev).
- **Jedes andere ERP**: Buchen Sie `postings`, melden Sie die Beleg-ID zurück und, soweit
  das Hauptbuch sie kennt, `totals` aus seiner Sicht.

Eine als Datei gespeicherte Übergabe wird offline geprüft, ohne kontod:

```sh
konto check uebergabe-7.json
# Stimmt: Übergabe 7, 24 Buchungszeilen aus 46 Belegen, Soll = Haben = 3.030,51 €.
```

Die Prüfung weist nach, dass die Datei in sich stimmig ist, nicht dass kontod sie
ausgestellt hat; das weist derselbe Digest aus `GET /v1/ledger/handovers/7` nach.

10.000 Belege ergeben eine Übergabe von etwa 1,3 MB JSON, geschnitten in deutlich unter
einer Sekunde.

## Routen {#routes}

| Route | Tut |
|---|---|
| `POST /v1/ledger/handovers` | schneidet oder nennt die offene |
| `GET /v1/ledger/handovers` | die Liste, neueste zuerst (`before`, `limit` bis 100) |
| `GET /v1/ledger/handovers/{number}` | eine Übergabe mit ihrem Inhalt |
| `POST /v1/ledger/handovers/{number}/outcome` | meldet gebucht oder abgelehnt |
| `GET /v1/ledger/handovers/{number}/datev/{month}` | der DATEV-Stapel des Monats (`lines`: `postings` oder `documents`) |
| `GET /v1/ledger/months/{month}` | der Monat, `2027-01` |

Ohne Zuordnung für den Gläubiger des Aufrufers antwortet jede Route mit `409 ledger_off`.
Siehe die [HTTP-API](@/docs/api.de.md) und die [Ablehnungen](@/docs/refusals.de.md).
