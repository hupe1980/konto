+++
title = "Rechnungen zustellen"
description = "An wen eine Rechnung geht und wie sie ankommt: der Inhaber aus dem Vertragssystem, E-Mail mit Zustimmung oder Post, und ein Kurier, der versendet und meldet."
weight = 80

[extra]
seo_title = "Rechnungen zustellen: Empfänger, Zustimmung, Versand"
topic = "Run kontod"
+++

Eine versiegelte Rechnung, die den Kunden nie erreicht, ist eine ausbleibende Zahlung und
eine Beschwerde. kontod reiht die Zustellung jeder Rechnung in derselben Transaktion ein,
die sie versiegelt, und ein Kurier, Ihr Mail-, Druck- oder Portal-Adapter, versendet sie.

## Wie ein Inhaber Rechnungen erhält {#how-a-holder-receives-bills}

Die Engine, die den Vertrag mit dem Kunden geschlossen hat, meldet mit ihrem eigenen Token,
an wen Rechnungen adressiert werden:

```json
POST /v1/accounts/VK-1000123/holder
{
  "profile": "account-holder@1",
  "client_reference": "holder-H-4711-2027-01-01",
  "producer": "mako",
  "holder": "mako:holder/H-4711",
  "party": { "kind": "individual", "given_name": "Erika", "family_name": "Mustermann" },
  "contracts": ["mako:vertrag/V-77"],
  "postal_address": { "street": "Musterstraße", "house_number": "4",
                      "postal_code": "12345", "city": "Musterstadt", "country": "DE" },
  "contact": { "email": "erika@example.org" },
  "delivery": { "channel": "email" },
  "language": "de",
  "valid_from": "2027-01-01"
}
# {"account":"VK-1000123","holder":"mako:holder/H-4711","use":"now","valid_from":"2027-01-01","delivery":"email"}
```

Ein Umzug oder ein neuer Name ist eine neue Meldung mit neuer `client_reference` und dem Tag,
ab dem sie gilt; `use` sagt, was konto daraus gemacht hat:

| `use` | Bedeutung |
|---|---|
| `now` | ab heute versiegelte Rechnungen gehen an diesen Inhaber |
| `later` | aufbewahrt und ab `valid_from` verwendet |
| `outdated` | eine spätere Meldung ist bereits in Gebrauch |
| `other_holder` | das Konto führt eine andere Inhaberkennung, die zuerst gemeldete; aufbewahrt, nicht verwendet |

Die erste Meldung zu einem Konto gilt sofort, unabhängig von ihrem Tag, damit die erste
Rechnung immer einen Empfänger hat. Dasselbe Dokument erneut ist ein Replay; anderer Inhalt
unter seiner Referenz ist `422 duplicate_id`. Rechnungen gehen an die `billing_address`, wo es
eine gibt, sonst an die `postal_address`. Telefonnummer und Sprache bewahrt konto nicht auf.

konto stellt per E-Mail oder Post zu und übernimmt die vier Kanäle einer Meldung deshalb so:

| `channel` | konto |
|---|---|
| `email` | per E-Mail; der Tag, an dem die Meldung eintraf, wird als Zustimmung festgehalten |
| `post` | per Post |
| `portal` | per E-Mail an `contact.email`, ohne Adresse per Post; im Portal steht die Rechnung in jedem Fall |
| `peppol` | per Post; eine Teilnehmerkennung `0204:…` wird zur Leitweg-ID auf der Rechnung |

Hat der Inhaber oder ein Sachbearbeiter die Zustellung in konto gewählt, gilt diese Wahl;
spätere Meldungen ändern sie nicht mehr.

Ohne eine Engine, die Inhaber meldet, erfasst ein Sachbearbeiter den Käufer; er kann ihn auch
berichtigen:

```json
PUT /v1/accounts/VK-1000123/holder
{
  "buyer": {
    "name": "Erika Mustermann",
    "address": { "lines": ["Musterstraße 4"], "post_code": "12345", "city": "Musterstadt", "country": "DE" }
  }
}
```

Die Berichtigung gilt, bis die Engine etwas Neueres meldet. `GET` liefert den Inhaber in
Gebrauch, seine Zustellung, wer ihn gemeldet hat (`stated_by`) und eine angekündigte Änderung
(`next`).

Ein vom Sachbearbeiter erfasster Inhaber erhält Rechnungen per Post; der Inhaber oder ein
Sachbearbeiter wechselt mit Zustimmung auf E-Mail ([Zahlung und
Zustellung](@/docs/self-service.de.md)). Eine Rechnung elektronisch zu versenden erfordert
die Zustimmung des Empfängers, sofern nicht die E-Rechnungspflicht zwischen Unternehmen
greift [UStG § 14 Abs. 1 Satz 5]. Energielieferanten müssen die elektronische Übermittlung
unentgeltlich anbieten und mindestens einmal jährlich Papier [EnWG § 40b Abs. 1 Satz 2 Nr.
2, 3].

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
