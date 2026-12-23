+++
title = "Der Arbeitsplatz"
description = "Mitarbeitende melden sich persönlich an, finden ein Konto nach Name, Nummer, Rechnung oder Mandat und erledigen, was auf einen Menschen wartet."
weight = 89

[extra]
seo_title = "Arbeitsplatz der Sachbearbeitung mit Arbeitsliste"
topic = "Run kontod"
+++

Der Arbeitsplatz ist das Kundenportal für die Mitarbeitenden eines Unternehmens. Eine
Kollegin meldet sich als Person an, nicht mit einem geteilten Token, und jede Änderung wird
in ihrem Namen festgehalten. Sie findet ein Konto so, wie die Kundin es am Telefon nennt,
erledigt, was konto einem Menschen überlässt, und öffnet ein Konto genau so, wie die Kundin
es sieht.

![Der Arbeitsplatz: eine Suche mit Treffer und die Arbeitsliste nach Art](/screenshots/konto-desk-light.png)

## Kollegen einladen {#invite-a-colleague}

Ein Sachbearbeiter lädt eine Kollegin mit Namen ein; der Code wird einmal gezeigt und gilt
14 Tage:

```sh
curl -s "${C[@]}" localhost:8080/v1/staff/invitations -d '{"name":"Anna Beispiel"}'
# {"id":"…","account":"*","kind":"clerk","name":"Anna Beispiel","code":"7QK4-…","expires":"…"}
```

Die Kollegin öffnet das Portal mit `#invitation=<Code>` und richtet einen Passkey ein oder
verbindet den [OpenID-Connect-Login](@/docs/sign-in.de.md#sign-in-with-your-customer-login)
des Betreibers. Danach handelt die Sitzung 8 Stunden lang als `clerk` beim einladenden
Unternehmen, und ihre Änderungen kommen nur vom Ursprung des Portals, wie bei Kunden. Vier
Augen bleiben zwei Menschen: Wer ein Auszahlungskonto erfasst hat, prüft es nicht
(`four_eyes`).

`GET /v1/staff` listet, wer am Arbeitsplatz arbeitet und wie sich jede Person anmeldet,
offene Einladungen und die zuletzt beendeten Zugänge mit dem, der sie beendet hat.
`DELETE /v1/staff/{id}` beendet einen Zugang sofort: Die nächste Anfrage der Sitzung wird
abgelehnt. Den letzten Zugang eines Unternehmens beendet niemand am Arbeitsplatz
(`staff_last`); ein Sachbearbeiter-Token kann es.

Wer für mehrere Unternehmen der Anmeldung arbeitet, löst die Einladung jedes Unternehmens
ein, die weiteren angemeldet am Arbeitsplatz (`POST /v1/me/invitations`). Nach der
Anmeldung wählt die Person eines und kann jederzeit wechseln; jede Anfrage nennt es mit
`?creditor=`.

## Finden {#find}

`GET /v1/search?q=` findet ein Konto nach seiner Nummer, dem Namen des Inhabers, einer
Rechnungsnummer oder einer Mandatsreferenz. Groß- und Kleinschreibung und Akzente zählen
nicht: `muller`, `MÜLLER` und `Mueller` finden Müller. Eine genau passende Rechnungsnummer
oder Mandatsreferenz steht vorn; höchstens 20 Konten, jedes mit offenem Betrag und
Fälligkeit:

```sh
curl -s "${C[@]}" 'localhost:8080/v1/search?q=muster'
# {"results":[{"account":"VK-1000123","name":"Erika Mustermann","matched":"name",
#   "open":"201.15","open_de":"offen 201,15 €","due":"2027-01-18","due_de":"18.01.2027"}],
#  "more":false}
```

Eine Suche hat 2 bis 100 Zeichen (`query_too_short`). `%` und `_` sind Text, keine
Platzhalter. Das Portal sucht beim Tippen und öffnet mit Enter das erste Konto.

## Die Arbeitsliste {#the-worklist}

`GET /v1/worklist` listet, was auf einen Menschen wartet, in dieser Reihenfolge und je Art
das Älteste zuerst:

| Art | Wartet, bis | Erledigt durch |
|---|---|---|
| `return` | der Betrag einer zurückgegebenen Lastschrift bezahlt ist | die Zahlung der Kundin |
| `bank_line` | eine [Bankzeile](@/docs/bank.de.md#the-open-lines), die keine Regel zugeordnet hat, zugeordnet ist (ein Eingang einem Konto, ein Ausgang als Rückgabe einer Zahlung, die er unter `returns` nennt) oder verworfen | `POST /v1/bank/lines/{id}/assign` oder `…/dismiss` |
| `payout_account` | eine zweite Person ein [Auszahlungskonto](@/docs/payouts.de.md) geprüft hat | `POST /v1/accounts/{account}/payout-account/verification` |
| `delivery` | eine nicht zugestellte Rechnung erneut gesendet ist | `POST /v1/deliveries/{number}/requeue` |
| `transmission` | ein Lauf, den [ebicsd](@/docs/ebicsd.de.md) nicht klären konnte (`uncertain`, `refused` oder über eine Stunde `sending`), bei der Bank geprüft ist | `POST /v1/bank/outbox/{run}/sent` oder `…/requeue` |

Jeder Eintrag nennt Konto (ein Lauf: den Lauf), Betrag und Tag, einen deutschen Satz und die `action`, die ihn
erledigt (`wait`, wenn der Aufrufer das Auszahlungskonto selbst erfasst hat). Für die Liste
wird nichts gespeichert: Ein Eintrag verschwindet, sobald die erledigende Route aufgerufen
wurde. Erledigen zwei Kollegen denselben Eintrag gleichzeitig, gelingt es einem, und der
andere erfährt, dass er erledigt ist.

## Der Arbeitsplatz im Portal {#the-arbeitsplatz}

- **Die Suche** steht oben: `/` springt hinein, ↓ und ↑ gehen durch die gefundenen Konten,
  Enter öffnet das erste.
- **Die Arbeitsliste** filtert eine Zahl je Art und zeigt, wie lange jeder Eintrag wartet.
  Alles wird an Ort und Stelle erledigt: Eine Zahlung wird nach einer Suche, die beim Zahler
  beginnt, dem Konto oder einem seiner Verträge zugeordnet oder mit Grund verworfen; ein
  Ausgang wird als Rückgabe der Zahlung gebucht, zu der er passt; ein Auszahlungskonto wird
  freigegeben; eine
  Rechnung erneut oder per Post gesendet.
- **Ein geöffnetes Konto** zeigt den **Rechnungsempfänger** (an wen und wie die Rechnungen
  gehen, wer ihn gemeldet hat, eine angekündigte Änderung), **Noch nicht abgerechnet**
  (gelieferte Positionen, die auf keiner Rechnung stehen) und danach Übersicht und Rechnung
  des Kunden. Eine [für einen Vertrag vorgemerkte
  Zahlung](@/docs/bank.de.md#payments-for-one-contract) lässt sich dort freigeben und eine
  Zahlung im Verlauf mit Grund [zurücknehmen](@/docs/bank.de.md#payments-taken-back). Zurück
  im Browser führt zur Liste.
- **Kunden einladen** erzeugt den Einladungscode zum Vorlesen am Telefon oder zum Drucken.
- **Die Kollegen** stehen neben der Liste, mit Einladen und Beenden.

Die Sandbox (`just portal`) gibt die Einladung einer Kollegin aus und legt je einen Eintrag
jeder Art außer einer Rückgabe an.
