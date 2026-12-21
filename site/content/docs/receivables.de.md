+++
title = "Rechnungen aus anderen Systemen"
description = "Übergeben Sie eine Rechnung, die ein anderes System versendet hat: konto führt sie als offenen Posten, zieht sie ein und mahnt sie wie jede eigene."
weight = 61

[extra]
seo_title = "Fremdrechnungen als offene Posten übernehmen"
topic = "Money"
+++

Manche Rechnungen laufen nicht durch konto: Ein Prepaid-Shop, eine Glasfaserplattform oder
ein Vorsystem nummeriert, versiegelt und versendet selbst. Der Kunde hat trotzdem ein
Konto. `POST /v1/receivables` bucht eine solche Rechnung als das, was sie dort ist: eine
Forderung. Der Aussteller bewahrt das Dokument auf und verantwortet es; konto stellt es nie
dar, ändert es nicht und versendet es nicht.

Bewertete Positionen, die konto abrechnen soll, gehen stattdessen an die
[Inbox](@/docs/charge-inbox.de.md). Senden Sie einen Betrag auf dem einen oder dem anderen
Weg, nie auf beiden: konto kann nicht erkennen, dass eine Position und eine Rechnung aus
einem anderen System dieselbe Leistung sind.

## Eine Rechnung übergeben {#hand-over-an-invoice}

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

| Feld | Bedeutung |
|---|---|
| `number` | die Rechnungsnummer, wie der Kunde sie liest, höchstens 64 Zeichen |
| `digest` | der SHA-256 des versendeten Dokuments, hexadezimal, mit oder ohne `sha256:` |
| `issue_date`, `due_date` | das Buchungsdatum, und ab wann das Mahnwesen zählen darf |
| `items` | Netto und Steuer je Vertrag, Abschnitt, Steuerkategorie (`S`, `Z`, `E`, `AE`, `O`) und Steuersatz in Prozent; höchstens 200 |
| `gross` | die Summe aller Netto- und Steuerbeträge, auf den Cent geprüft |
| `mandate` | optional: das Mandat, unter dem die Rechnung ihre Lastschrift angekündigt hat |
| `cancels` | optional: die Nummer der Rechnung, die diese storniert |

Eine Engine übergibt nur Rechnungen zu ihren eigenen Verträgen, wie bei Positionen
(`403 foreign_contract`). Die Steuer je Kategorie und Satz darf um einen Cent je Posten vom
Steuersatz abweichen, denn ein Aussteller darf je Zeile oder je Rechnung runden.

## Eine Nummer, eine Rechnung {#one-number-one-invoice}

Eine Nummer benennt in den Büchern eines Gläubigers eine Rechnung, wer immer sie versiegelt
hat. Dieselbe Rechnung erneut ist ein Replay; die Nummer mit anderem Inhalt wird mit
`422 duplicate_id` abgelehnt, ebenso eine Nummer aus einem Nummernkreis, in dem konto selbst
versiegelt. Verwenden Sie einen eigenen Nummernkreis.

## Stornieren {#cancel-one}

Ein Storno ist eine Rechnung mit eigener Nummer, die das Original in `cancels` nennt und
genau die umgekehrten Beträge trägt: dasselbe Konto, dieselben Verträge, Abschnitte und
Steuersätze, jedes Vorzeichen gedreht. Es gleicht aus, was noch offen ist; was schon bezahlt
wurde, bleibt als Guthaben auf dem Konto und wird verrechnet oder
[ausgezahlt](@/docs/payouts.de.md).

Ein Storno, das nicht passt, das zweite ist oder eine von konto erstellte Rechnung nennt,
wird mit `422 cancellation_mismatch` abgelehnt. Eigene Rechnungen berichtigt konto mit einer
[Korrekturposition](@/docs/charge-inbox.de.md#send-charges). Teilstornos gibt es nicht:
Stornieren Sie die Rechnung und übergeben Sie die richtige, oder übergeben Sie einen
Nachlass über den Teil: eine eigene Rechnung mit negativen Beträgen, ohne `cancels`.

## Von da an {#from-then-on}

- **Der Kunde** liest „Rechnung TK-2027-000001, gesondert zugestellt“ im Verlauf und im
  Kontoauszug und bezahlt einen Saldo.
- **Zahlungen** finden sie über ihre Nummer im Verwendungszweck und werden
  [zugeordnet](@/docs/ledger.de.md#payments-and-allocation) wie jede andere.
- **Lastschriften** ziehen sie nur ein, wenn sie das aktuelle Mandat genannt hat, denn dann
  war die Rechnung die Vorabankündigung
  ([Lastschriftläufe](@/docs/bank.de.md#direct-debit-runs)).
- **Das Mahnwesen** zählt sie je Vertrag. Die [Forderungen hinter einem
  Auftrag](@/docs/collections.de.md#the-claims-behind-an-order) kennzeichnen sie als
  `elsewhere`: Ihre Positionen weist der Aussteller nach.
- **Das Hauptbuch** erhält sie als „Rechnungen aus Vorsystemen“, Erlös und Steuer auf den
  Konten derselben Abschnitte und Steuersätze.
- **Der Arbeitsplatz** findet das Konto über ihre Nummer.

Ein ganzes Nebenbuch mit offenen Posten aus der Zeit vor konto übernehmen Sie dagegen mit
einem [Import](@/docs/bank.de.md#taking-over-another-ledger): Er bucht Eröffnungssalden,
keinen Erlös.
