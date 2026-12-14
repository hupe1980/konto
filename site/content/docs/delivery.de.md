+++
title = "Rechnungen zustellen"
description = "So stellt kontod Rechnungen zu: beim Versiegeln eingereiht, von einem Kurier per E-Mail oder Post versendet, mit festgehaltener Zustimmung zur E-Rechnung."
weight = 80

[extra]
topic = "Run kontod"
+++

Eine versiegelte Rechnung, die den Kunden nie erreicht, ist eine ausbleibende Zahlung und
eine Beschwerde. kontod reiht die Zustellung jeder Rechnung in derselben Transaktion ein,
die sie versiegelt, und ein Kurier, Ihr Mail-, Druck- oder Portal-Adapter, versendet sie.

## Wie ein Inhaber Rechnungen erhält {#how-a-holder-receives-bills}

Ein Sachbearbeiter hält fest, an wen Rechnungen adressiert werden:

```json
PUT /v1/accounts/VK-1000123/holder
{
  "buyer": {
    "name": "Erika Mustermann",
    "address": { "lines": ["Musterstraße 4"], "post_code": "12345", "city": "Musterstadt", "country": "DE" }
  }
}
```

Ein neuer Inhaber erhält Rechnungen per Post; der Inhaber oder ein Sachbearbeiter wechselt
mit Zustimmung auf E-Mail ([Zahlung und Zustellung](@/docs/self-service.de.md)). Eine
Rechnung elektronisch zu versenden erfordert die Zustimmung des Empfängers, sofern nicht
die E-Rechnungspflicht zwischen Unternehmen greift [UStG § 14 Abs. 1 Satz 5].
Energielieferanten müssen die elektronische Übermittlung unentgeltlich anbieten und
mindestens einmal jährlich Papier [EnWG § 40b Abs. 1 Satz 2 Nr. 2, 3].

## Was eine Zustellung enthält {#what-a-delivery-carries}

| Feld | Wert |
|---|---|
| `number`, `account` | die Rechnung |
| `channel` | `email` oder `post` |
| `address` | die E-Mail-Adresse oder die Postanschrift als Zeilen |
| `document` | `pdf`, oder `xrechnung` für einen öffentlichen Auftraggeber (mit Leitweg-ID) auf dem E-Mail-Kanal |
| `subject`, `text` | die deutsche Nachricht: „Ihre Rechnung R-2027-000001“, Betrag, Fälligkeit und Zahlungsweg |
| `status` | `pending`, `sent` oder `failed`, mit der `reference` oder dem `reason` des Kuriers |

Das PDF trägt die E-Rechnung immer in sich, sodass ein Anhang Menschen und
Buchhaltungssoftware bedient.

## Der Kurier {#the-courier}

Ein Token mit der Rolle `courier` sieht nur Zustellungen, PDF und XRechnung der
Rechnungen und seine Meldungen.

```sh
K=(-H "Authorization: Bearer $COURIER" -H 'Content-Type: application/json')
curl -s "${K[@]}" localhost:8080/v1/deliveries          # pending, oldest first, at most 500
curl -s "${K[@]}" localhost:8080/v1/bills/R-2027-000001/pdf > R-2027-000001.pdf
curl -s "${K[@]}" -d '{"reference":"<message-id>"}' localhost:8080/v1/deliveries/R-2027-000001/sent
curl -s "${K[@]}" -d '{"reason":"Postfach existiert nicht"}' localhost:8080/v1/deliveries/R-2027-000001/failed
```

Meldungen sind idempotent: Dieselbe Meldung noch einmal liefert die Zustellung
unverändert; eine andere Meldung zu einer abgeschlossenen Zustellung ergibt
`409 delivery_settled`. Referenzen haben höchstens 200, Gründe höchstens 500 Zeichen,
ohne Steuerzeichen.

## Wenn eine Zustellung fehlschlägt {#when-a-delivery-fails}

Ein Sachbearbeiter sieht fehlgeschlagene Zustellungen mit
`GET /v1/deliveries?status=failed` und stellt eine erneut zu, per Post, wenn die
E-Mail-Adresse nicht mehr funktioniert:

```sh
C=(-H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json')   # a clerk's token
curl -s "${C[@]}" -d '{"channel":"post"}' localhost:8080/v1/deliveries/R-2027-000001/requeue
```

konto wiederholt nie von sich aus; der Kurier entscheidet, wie oft er einen Kanal
versucht.

## Transport {#transport}

konto führt keine Netzwerk-I/O aus. Der Kanal des Kuriers trägt die Rechnung: Nutzen Sie
TLS für SMTP und signieren Sie Ihre Mails (DKIM). Ein gefälschtes PDF ließe sich trotzdem
nachrechnen: siehe [was ein Digest beweist](@/docs/bill.de.md#the-digest).
