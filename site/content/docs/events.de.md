+++
title = "Events senden"
description = "Engines senden bewertete Positionen, Abschnitte, Mahnregeln, Produkte und Auftragsergebnisse an einen Webhook, signiert nach Standard Webhooks, genau einmal."
weight = 76

[extra]
seo_title = "Events senden: CloudEvents, Standard Webhooks"
topic = "Run kontod"
+++

Eine Engine, die die Events des Dachprojekts erzeugt, sendet sie an `POST /v1/events`,
statt je Dokument eine Route aufzurufen. konto liest fünf Profile:

| `dataschema` | konto |
|---|---|
| `urn:open-utility-stack:rated-charge:1` | legt die Position in die Inbox des Kontos, wie [`POST /v1/charges`](@/docs/charge-inbox.de.md); `data.account` nennt das Konto |
| `urn:open-utility-stack:bill-section:1` | speichert den Abschnitt des Vertrags, wie `POST /v1/sections` |
| `urn:open-utility-stack:collection-terms:1` | speichert die [Mahnregeln](@/docs/collections.de.md) des Vertrags; ein späteres Dokument ersetzt das frühere |
| `urn:open-utility-stack:product-lifecycle:1` | speichert das Produkt: sein Konto, seinen Vertrag, Zustand, seine Sparte und die Erweiterung `energy`, jeweils das neueste nach `time` |
| `urn:open-utility-stack:order:1` | verfolgt eine [Sperrung](@/docs/collections.de.md#a-suspension-from-proposal-to-the-engine-s-outcome), die konto ausgegeben hat; ein Auftrag, der nicht von konto stammt, wird ignoriert |

Jedes andere `dataschema` wird abgelehnt (`profile_not_consumed`). `flex-settlement@1` wird
nicht gelesen: Sein Geld erreicht konto als `rated-charge@1`.

## Den Absender konfigurieren {#configure-the-sender}

Der Betreiber gibt jeder Engine einen Signaturschlüssel und teilt kontod mit, wer sie ist:

```sh
KEY="whsec_$(openssl rand -base64 32)"
export KONTO_SENDERS="[{\"name\":\"mako\",\"creditor\":\"stadtwerke-musterstadt\",\"engine\":\"mako\",
  \"source\":\"https://estate.example/tenants/stadtwerke-musterstadt/mako\",\"keys\":[\"$KEY\"]}]"
```

- `creditor` ist der Mandant, dessen Daten die Events des Absenders sind; ein Event
  erreicht nie einen anderen.
- `engine` ist der Erzeuger, der der Absender ist: Er liefert Abschnitte, Regeln und
  Positionen nur unter seinen eigenen Verträgen
  ([wer was liefern darf](@/docs/charge-inbox.de.md#who-may-deliver-what)), und seine
  Produkte und Aufträge sind seine eigenen.
- `source` ist das Präfix der `source` jedes Events und nennt den Mandanten: eine
  `https`-URL oder eine URN (`urn:de:mako:tenant:swm`). Die Source eines Events passt,
  wenn auf das Präfix nichts, `/` oder `:` folgt, daher passt `…:swm` nie auf `…:swmx`;
  alles andere wird abgelehnt.
- `keys` enthält einen Schlüssel oder zwei während einer Rotation: Der Absender signiert
  mit dem neuen, kontod akzeptiert beide, dann entfällt der alte.

## Senden {#send}

Events reisen im strukturierten Modus von CloudEvents, eines je Anfrage
(`application/cloudevents+json`) oder bis zu 1.000 in einer JSON-Liste
(`application/cloudevents-batch+json`), signiert nach Standard Webhooks:

```text
POST /v1/events
Content-Type: application/cloudevents-batch+json
webhook-id: msg_2Zq1…
webhook-timestamp: 1803891600
webhook-signature: v1,K5oZ…

[{"specversion":"1.0","id":"e-4711","source":"https://estate.example/tenants/stadtwerke-musterstadt/mako",
  "type":"de.mako.product.changed","dataschema":"urn:open-utility-stack:product-lifecycle:1",
  "dataclassification":"confidential","dataregulation":"GDPR","datacategory":"standard",
  "time":"2027-03-01T08:00:00Z","partitionkey":"p-77","data":{"profile":"product-lifecycle@1", …}}]
```

Die Signatur ist `v1,` und der Base64-HMAC-SHA-256 von
`{webhook-id}.{webhook-timestamp}.{body}` unter dem aus `whsec_` dekodierten Schlüssel.
Jede Standard-Webhooks-Bibliothek signiert so.

```json
{"events":[{"id":"e-4711","source":"https://estate.example/…/mako","outcome":"applied"}]}
```

## Was konto prüft {#what-konto-checks}

- **Zuerst die Signatur.** Bevor kontod den Body liest, prüft es die Signatur gegen jeden
  konfigurierten Schlüssel, in konstanter Zeit, und den Zeitstempel gegen seine Uhr:
  höchstens 5 Minuten Abstand. Alles andere ist `401 event_signature`, und nichts wird
  gelesen oder gespeichert.
- **Der Umschlag.** `specversion` `1.0`; `id` mit 1 bis 256 Zeichen ohne Steuerzeichen;
  `source` innerhalb des Präfixes des Absenders; `type`; `dataschema` genau wie oben;
  `time` in UTC; `partitionkey`, der die Events einer Entität ordnet;
  `dataclassification` einer von `public`, `internal`, `confidential`, `restricted`, und
  `datacategory`, sobald `dataregulation` gesetzt ist; `datacontenttype`, falls angegeben,
  JSON; `data` ein Objekt. Eine Ablehnung (`event_invalid`) nennt Position und ID des
  Events.
- **Die Daten.** Jedes Dokument muss zu seinem Profil passen, wie es die ungültigen Fälle
  des Dachprojekts nicht tun; eine Ablehnung (`document_invalid`) nennt den Pfad des Felds.
  Eine Position wird wie bei `POST /v1/charges` geprüft. Ein
  Feld, das konto nicht kennt, wird ignoriert, nie gespeichert oder weitergegeben, daher
  bricht eine additive Änderung eines Profils nichts. Eine `O`-Position braucht keine
  `tax_rate`.

## Einmal und in Reihenfolge {#once-and-in-order}

konto speichert jedes angewendete Event nach Absender, `source` und `id`. Dasselbe Event
erneut ist ein Replay (`"outcome": "replayed"`); dieselbe ID mit anderem Inhalt wird mit
`422 event_conflict` abgelehnt, ein geändertes Dokument braucht also eine neue ID. Ein Batch
wird in Reihenfolge angewendet: Wird ein Event abgelehnt, bleiben die vorherigen
angewendet, und das Problem sagt, wie viele; senden Sie den Batch erneut, kommen sie als
Replays zurück. Jeder Umschlag eines Batches wird geprüft, bevor der erste angewendet wird,
daher ändert ein fehlerhafter Batch nichts.

Ein Produkt-Event, das älter ist als der Zustand, den konto führt (nach `time`), erhält
`ignored`, sodass verspätete Lieferungen keinen neueren Zustand rückgängig machen.
