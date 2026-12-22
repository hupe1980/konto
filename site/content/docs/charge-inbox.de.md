+++
title = "Positionen liefern"
description = "Senden Sie Netto- oder Endpreise als rated-charge@1 mit Rechnungsabschnitten an kontod, prüfen Sie die Rechnung in Vorschau und Review, bestätigen Sie sie."
weight = 75

[extra]
seo_title = "Bewertete Positionen liefern, Rechnung erstellen"
topic = "Run kontod"
+++

Eine Engine meldet, was sie bewertet hat; konto stellt die Rechnung zusammen. Die Engine
braucht ein Token mit der Rolle `producer`.

## Positionen senden {#send-charges}

Jede Position ist ein `rated-charge@1`-Dokument, das Profil des Open Utility Stack für eine
bewertete Position. Ihr Konto ist das `account` des Dokuments, sonst das der Lieferung:

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"account":"VK-1000123","charges":[{
        "profile": "rated-charge@1",
        "client_reference": "strom-2027-01-arbeit",
        "source_reference": "mako:vertrag/V-77",
        "product": "strom-arbeitspreis",
        "section": "strom",
        "service_period": { "from": "2027-01-01", "to": "2027-01-31", "zone": "Europe/Berlin" },
        "net_amount": { "currency": "EUR", "value": "97.4688", "scale": 4 },
        "quantity": { "value": "312.4", "unit": "KWH" },
        "unit_price": { "currency": "EUR", "value": "0.3120", "scale": 4 },
        "tax_category": "S",
        "tax_rate": "0.19",
        "description": "Arbeitspreis 312,4 kWh × 31,20 ct",
        "rating_evidence_digest": "sha256:…"
      }]}' \
  localhost:8080/v1/charges
# {"received":1,"replayed":0}
```

- **Unveränderlich per Referenz.** Eine Position wird je Gläubiger über ihre Engine und
  ihre `client_reference` identifiziert. Dasselbe Dokument erneut ist ein Replay, auch wenn
  es nach einem Timeout die erste Lieferung überholt; anderer Inhalt unter derselben
  Referenz wird abgelehnt (`422 duplicate_id`).
- **Jede Engine hat ihre eigenen Referenzen.** Zwei Engines dürfen dieselbe wählen: Beide
  Positionen bleiben erhalten. Auf der Rechnung trägt die Kennung einer Position die Engine,
  `mako:strom-2027-01-arbeit`; einer Engine antwortet konto immer mit der Referenz, die sie
  gesendet hat.
- **Eine Korrektur nennt die Position.** Eine Korrektur ist eine neue Position, die die
  ursprüngliche in `corrects` nennt, nie eine andere Korrektur: eine Position desselben
  Kontos, vorher oder in derselben Lieferung geliefert (sonst `correction_unknown`), mit
  derselben Steuerkategorie und demselben Steuersatz (sonst `correction_vat_changed`). Sie
  verschiebt die Position um das, was sich seit dem vorigen Stand geändert hat. Sie kommt auf
  die nächste Rechnung, unabhängig von ihrem Leistungszeitraum, und diese Rechnung nennt die
  frühere Rechnung, die die Position trug.
- **konto führt den Verlauf der Position.** Jede Korrektur bekommt die nächste Stelle ihrer
  Position. Die Korrektur, die die Position auf null bringt, ist ihr Storno („Storno“); die
  erste nach einem Storno auf derselben Rechnung ist die Neuberechnung („Neu berechnet“);
  jede andere ist eine Differenz („Korrektur“). konto entscheidet das aus den Beträgen.
  Ablesungen von 10, 20, 10 und 0 kWh kommen als Position und drei Korrekturen, +10, −10 und
  −10, und lesen sich „Korrektur“, „Korrektur“, „Storno“. Ein `reversal`-Feld des Erzeugers
  wird ignoriert.
- **Eine Position wird nie doppelt abgerechnet.** Keine Korrektur führt eine Position über
  null hinaus, und eine Position steht zu einem Preis: Eine Korrektur zu einer anderen
  Einheit oder einem anderen Preis oder eine ohne Menge braucht die Position zuerst auf null.
  Ein neuer Preis ist daher das Storno der Position, wie sie steht, und ihre Neuberechnung,
  das Storno zuerst, in einer Lieferung. Alles andere wird abgelehnt
  (`correction_unbalanced`), und nichts aus der Lieferung wird gespeichert. Eine Position
  nimmt höchstens 100 Korrekturen (`too_large`).
- **Gleichzeitig gilt eine.** Zwei Lieferungen, die eine Position im selben Moment
  korrigieren, landen nicht beide: Die spätere wird abgelehnt (`409 correction_conflict`,
  mit `Retry-After`). Unverändert erneut senden; konto entscheidet sie gegen den Stand, den
  die Position dann hat.
- **Geprüft, bevor es gespeichert wird.** Menge mal Einzelpreis muss genau den angegebenen
  Betrag ergeben: Senden Sie das Produkt mit allen Stellen, konto rundet. Eine Position der
  Kategorie `E`, `AE` oder `O` braucht ihre `tax_exemption` (Text, VATEX-Code oder beides),
  die die E-Rechnung als BT-120 und BT-121 trägt. Eine andere Währung als EUR oder ein
  Dokument, das ein anderes Konto als seine Lieferung nennt, wird abgelehnt, und nichts
  gelangt in die Inbox. Ein Feld, das konto nicht kennt, wird ignoriert.
- **Sagen Sie, woher eine Menge stammt.** `rating_evidence_digest` ist der Digest des
  Dokuments, aus dem die Position bewertet wurde. Liefern Sie dieses Dokument als
  [Nachweis](@/docs/evidence.de.md), und der Kunde kann die Menge bis zu ihren
  Viertelstunden zurückverfolgen.
- **Die Zone reist mit.** Die Zone des Leistungszeitraums wird zur Zone des
  Rechnungszeitraums; eine Rechnung, deren Positionen in verschiedenen Zonen bewertet
  wurden, wird abgelehnt.
- **Liefern Sie nur, was konto abrechnen soll.** Jede hier angenommene Position endet auf
  einer Rechnung. Eine Rechnung, die ein anderes System versiegelt, wird
  [als solche übergeben](@/docs/receivables.de.md); soll konto eine Differenz dazu abrechnen,
  senden Sie sie als gewöhnliche Position, nicht als Korrektur, denn die Position, die sie
  korrigieren würde, hatte konto nie.
- **Ihre Erweiterungen bleiben Ihre.** Sparten-`extensions` im Dokument werden angenommen
  und nie gelesen.
- **Oder als Events.** Dieselben Dokumente können als
  [signierte Events](@/docs/events.de.md) ankommen.

## Preise einschließlich Umsatzsteuer {#prices-that-include-vat}

Ein Verbraucherpreis ist ein Endpreis: 39,99 € im Monat, einschließlich Umsatzsteuer [PAngV
§ 3 Abs. 1]. Kein Nettobetrag ergibt ihn, denn 33,60 € plus 19 % sind 39,98 € und 33,61 €
plus 19 % sind 40,00 €. Nennen Sie den Preis, den der Kunde unterschrieben hat, als
`gross_amount` statt `net_amount`:

```json
"gross_amount": { "currency": "EUR", "value": "39.99", "scale": 2 },
"tax_category": "S", "tax_rate": "0.19"
```

- Der Kunde zahlt genau 39,99 €. konto rechnet die Umsatzsteuer aus jedem Endpreis heraus,
  einmal je Position gerundet [UStG § 10 Abs. 1 Satz 2], hier 33,61 € und 6,38 €, sodass die
  Engine dasselbe Netto errechnet. Es zeigt den Endpreis neben dem Netto am Bildschirm, in der
  PDF und in der Positionsbemerkung der E-Rechnung; `bill@1` nennt ihn als `gross` an der
  Position und ihrer Steuergruppe.
- Eine Position hat einen der beiden Beträge. Mit `gross_amount` enthält auch ein `unit_price`
  die Umsatzsteuer.
- Endpreise und Nettopreise dürfen sich Rechnung, Abschnitt und Steuersatz teilen.
- Eine Korrektur nennt ihren Betrag so, wie es ihre Position tut.

## Teilgutschriften und verspätete Monate {#credits-and-late-months}

- **Einen Teil eines Monats gutschreiben** Sie als eigene Position: eine negative Menge zum
  selben Einzelpreis, etwa −0,5 Monate × 39,99 €, oder ein negativer Betrag ohne Menge. Um
  eine schon gelieferte Position zu ändern, senden Sie stattdessen eine
  [Korrektur](#send-charges).
- **Mehrere Monate auf einmal** brauchen nichts Besonderes. Liefern Sie jeden Monat als eigene
  Position mit eigenem Zeitraum; die nächste Rechnung nimmt alle mit und kennzeichnet die
  früheren als „Nachberechnet“.

## Abschnitte senden {#send-sections}

Ein Abschnitt ist, was das Gesetz der Engine auf der Rechnung eines Vertrags verlangt, als
`bill-section@1`: der Titel, die Normen, die er umsetzt, die Pflichtangaben (`facts`) und
Texte (`blocks`).

```sh
curl -s -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  -d '{"sections":[{"profile":"bill-section@1","key":"strom","producer":"mako",
       "contract":"mako:vertrag/V-77","ordinal":1,"title":"Strom","legal_basis":["§ 40 EnWG"],
       "facts":[{"id":"consumption","label":"Verbrauch","value":"312,4 kWh"}],
       "blocks":[{"id":"lieferstelle","text":"Lieferstelle Musterstraße 4"}]}]}' \
  localhost:8080/v1/sections
```

Eine Rechnung nimmt für jeden Abschnitt, den ihre Positionen nennen, den Abschnitt des
Vertrags, aus dem sie stammen. Eine neuere Lieferung für einen Vertrag und Schlüssel
ersetzt die ältere für danach versiegelte Rechnungen; eine versiegelte Rechnung behält den
Abschnitt, mit dem sie versiegelt wurde, und vermerkt den Digest des Dokuments. `ordinal`
ist eine Präferenz: Bei Gleichstand entscheidet der Schlüssel, und ein Abschnitt ohne
`ordinal` steht zuletzt. Zwei Verträge auf einer Rechnung brauchen zwei Schlüssel.

Eine Angabe oder ein Text darf mit `basis` die Norm nennen, die sie verlangt, in höchstens
80 Zeichen. konto prüft die Länge und nimmt sie in den Digest des Dokuments auf; der Kunde
sieht sie nicht.

## Wer was liefern darf {#who-may-deliver-what}

Eine Vertragsreferenz hat die Form `<producer>:<kind>/<id>`, und ihr Erzeuger besitzt sie.
Eine Engine – ein Token oder Absender mit einer `engine` – liefert nur zu ihren eigenen
Verträgen:

- einen Abschnitt, dessen `producer` und Vertrag sie nennen;
- die [Mahnregeln](@/docs/collections.de.md) ihrer eigenen Verträge;
- eine Position, deren `source_reference` einer ihrer Verträge ist. Eine Lieferstelle oder
  Einsatz-ID nennt keinen Erzeuger und wird von jeder Engine angenommen.

Alles andere wird mit `403 foreign_contract` abgelehnt, und nichts wird gespeichert.
Abschnitte und Regeln werden je Vertrag geführt, daher kann keine Engine Text oder Regeln
einer anderen ersetzen, und keine Position landet im Abschnitt einer anderen Engine. Ein
Token ohne Engine, etwa ein Import des Betreibers, ist an die Regel nicht gebunden.

Eine Rechnung kann daher mehrere Engines tragen: Strom und Gas von mako, Glasfaser von
telco, jeder Abschnitt in eigenen Worten und jede Position unter dem Abschnitt des
Vertrags, aus dem sie stammt. Das `bill@1`-Dokument nennt den `producer` jedes Abschnitts.

## Vorschau, Review, Bestätigung {#preview-review-confirm}

Eine Rechnung nimmt jede offene Position des Kontos, deren Leistung im Rechnungszeitraum
endet, auch verspätete und Korrekturen früherer Zeiträume; die Abschnitte, die sie nennen;
und die Zahlungen mit offenem Betrag, die auf oder vor das Ende des Zeitraums datiert sind.

**Keine Position bleibt liegen.** Eine Zeile für einen früheren Zeitraum trägt
„Nachberechnet“ und nennt ihre eigenen Daten. Eine Position, deren Leistung später endet,
wartet, und Vorschau und Review nennen sie, sodass niemand rätseln muss, wo sie blieb:

```json
"later": [{ "charge": "telco:glasfaser-2027-02", "contract": "telco:subscription/S-9",
            "description": "Glasfaser 500 Mbit/s, Februar", "start": "2027-02-01",
            "end": "2027-03-01", "net": "39.99", "net_de": "39,99 €" }]
```

Um im Voraus abzurechnen, senden Sie `charges_end`, den ersten Tag nach der letzten
Leistung, die mitkommen soll, etwa `"charges_end":"2027-03-01"`: Positionen bis zu diesem
Tag kommen mit und tragen „Im Voraus“. Der Rechnungszeitraum selbst bleibt, und das Review
umfasst `charges_end`; die Bestätigung sendet also dasselbe. Endet im Zeitraum nichts, gibt es
nichts abzurechnen: Die Vorschau antwortet `"bill": null` mit einer `message`, die die nächste
Position und das Datum nennt, das sie mitnimmt, und das Review lehnt mit `422 nothing_to_bill`
ab. Was wartet, sieht eine
Sachbearbeiterin auf der Seite des Kontos am
[Arbeitsplatz](@/docs/desk.de.md#the-arbeitsplatz).

**Nicht steuerbare Beträge kommen auf ein eigenes Dokument.** Eine Position der Kategorie
`O`, etwa eine Mahngebühr oder Verzugszinsen, darf kein Dokument mit steuerbaren
Positionen teilen [EN 16931 BR-O-11 … BR-O-14]. Die Inbox macht aus einem solchen Monat
daher zwei Dokumente: die Rechnung und eine „Aufstellung nicht steuerbarer Beträge“ mit
der nächsten Nummer der Serie. Benennen Sie das Dokument mit `"scope": "taxed"` oder
`"out_of_scope"`; ohne diese Angabe kommt die steuerbare Rechnung zuerst, solange eine
steuerbare Position des Zeitraums offen ist. Vorschau und Review antworten
`"waiting": {"scope": "out_of_scope", "count": 1}`, solange das andere Dokument wartet;
führen Sie Review und Bestätigung dafür also noch einmal aus.

```sh
C=(-H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json')   # a clerk's token
JAN='"period":{"start":"2027-01-01","end":"2027-02-01"},"issue_date":"2027-02-03","due_date":"2027-02-17"'
curl -s "${C[@]}" -d "{$JAN}" localhost:8080/v1/accounts/VK-1000123/bills/preview
R=$(curl -s "${C[@]}" -d "{\"series\":\"R-2027\",$JAN}" localhost:8080/v1/accounts/VK-1000123/bills/review)
curl -s "${C[@]}" -d "$(jq -n --argjson r "$R" "{series:\"R-2027\",number:\$r.number,review:\$r.review,$JAN}")" \
  localhost:8080/v1/accounts/VK-1000123/bills/confirm
```

Zeiträume sind halboffen: `end` ist der erste Tag nach dem Zeitraum. Die Bestätigung
stellt die Rechnung erneut zusammen; hat sich seit dem Review eine Position, ein Abschnitt
oder eine Zahlung geändert, antwortet sie mit `409 stale_evidence`, und nichts wird
versiegelt. Bei Erfolg wird die Rechnung versiegelt und gebucht, ihre Positionen verlassen
die Inbox und ihr Versand wird eingereiht, alles in einer Transaktion.

Das Konto braucht zuerst einen Inhaber, gemeldet von der Engine, die den Vertrag geschlossen
hat, oder erfasst von einem Sachbearbeiter ([Rechnungen
zustellen](@/docs/delivery.de.md#how-a-holder-receives-bills)); ein Lastschriftmandat und
der Versand per E-Mail sind optional ([Zahlung und Zustellung](@/docs/self-service.de.md)).

## Einen Abschnitt allein prüfen {#check-a-section-on-its-own}

Ein Erzeuger kann mit `POST /v1/bills/preview` eine explizite Rechnungsanfrage in der
Vorschau ansehen, um zu sehen, wie sein Abschnitt dargestellt wird, ohne Inbox und ohne
Buchung.
