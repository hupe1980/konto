+++
title = "Events von konto empfangen"
description = "konto schreibt zu jedem gebuchten Fakt ein CloudEvent. Lesen Sie sie per Cursor aus GET /v1/feed, oder lassen Sie kontod sie signiert und geordnet senden."
weight = 77

[extra]
seo_title = "Events per Feed oder signiertem Webhook empfangen"
topic = "Embed and integrate"
+++

Jeder Fakt, den konto bucht, eine Zahlung, eine versiegelte Rechnung, eine Sperrung, eine
Auszahlung, schreibt ein [CloudEvent](https://cloudevents.io) in derselben Transaktion: kein
Event ohne seinen Fakt, kein Fakt ohne sein Event. Ihre Systeme lesen sie per Cursor, oder kontod
pusht sie.

## Was konto sendet {#what-konto-emits}

| `type` | Für | Wann |
|---|---|---|
| `de.konto.payment.booked` | Betreiber | eine Zahlung wurde auf ein Konto gebucht |
| `de.konto.payment.released` | Betreiber | was von einer Zahlung für einen Vertrag übrig ist, gilt nun für das ganze Konto |
| `de.konto.payment.returned` | Betreiber | eine Zahlung wurde zurückgebucht: was sie beglichen hat, ist wieder offen |
| `de.konto.payment.outcome` | Engine | was aus Geld für Verträge oder Positionen der Engine wurde; `data` ist ihr `payment-outcome@1`-Dokument |
| `de.konto.holder.changed` | Engine | der Inhaber hat im Portal geändert, wie Rechnungen ihn erreichen; `data` ist das `account-holder@1` der Engine mit konto als Absender |
| `de.konto.bill.sealed` | Betreiber | eine Rechnung wurde versiegelt; `data` ist ihr `bill@1`-Dokument |
| `de.konto.bill.delivered` | Betreiber | eine versiegelte Rechnung ging per E-Mail oder Post hinaus |
| `de.konto.mandate.changed` | Betreiber | ein SEPA-Lastschriftmandat wurde erteilt oder beendet |
| `de.konto.suspension.decided` | Betreiber, Engine | ein Mensch hat eine Sperrung freigegeben oder abgelehnt |
| `de.konto.order.requested` | Engine | konto bittet die Engine, Lieferstellen zu sperren oder wieder freizugeben; `data` ist die `order@1`-Anfrage |
| `de.konto.suspension.lifted` | Betreiber, Engine | eine Sperrung wurde aufgehoben, durch Zahlung oder weil ihre Lieferstelle das Konto verlassen hat |
| `de.konto.site.bound`, `de.konto.site.revoked` | Betreiber, Engine | eine Lieferstelle des Engine-Vertrags kam zu einem Konto hinzu oder verließ es |
| `de.konto.payout.confirmed`, `.executed`, `.returned` | Betreiber | ein Auszahlungslauf wurde bestätigt; die Bank hat eine Überweisung ausgeführt oder zurückgegeben |
| `de.konto.debit.confirmed`, `.returned` | Betreiber | ein Lastschriftlauf wurde bestätigt; die Bank hat eine Lastschrift abgelehnt oder zurückgegeben, mit ihrem Rückgabegrund |
| `de.konto.account.erased` | Betreiber, jede Engine, die eine Lieferstelle hielt | die personenbezogenen Daten eines Kontos wurden gelöscht; `data` ist das `erasure@1`-Dokument |

`GET /v1/event-types` listet sie mit ihrem `dataschema`. kontos eigene Typen tragen IDs,
Zustände und Daten, nie einen Namen, eine Anschrift, eine IBAN oder einen Betrag; ihre JSON
Schemas sind unter
[`/schemas/events/v1/`](https://hupe1980.github.io/konto/schemas/events/v1/de.konto.payment.booked.json)
veröffentlicht. Ein Abonnent, der mehr braucht, liest es über die [API](@/docs/api.de.md) mit
seiner eigenen Autorisierung. Eine Engine erhält nur Events zu ihren eigenen Verträgen; nichts
erreicht einen anderen Gläubiger.

Jedes Event trägt `id` (eine UUIDv7), `source`
(`{KONTO_PUBLIC_URL}/tenants/{creditor}/kontod`), `time`, `subject`, `dataschema`,
`dataclassification` `confidential` mit `dataregulation` `GDPR`, `correlationid` und als
`authtype` und `authid`, wer gehandelt hat. Events eines Kontos teilen dessen `partitionkey`.

## Was eine Engine über Geld erfährt {#what-an-engine-learns-about-money}

Was aus Geld für ihre Verträge wurde, liest eine Engine aus einem Profil, `payment-outcome@1`,
ein Dokument je Engine und Bewegung, nie mit Namen oder IBAN:

| `state` | Wann | Nennt |
|---|---|---|
| `booked` | eine Zahlung mit der RF-Referenz des Vertrags ist auf dem Konto | `contract`, `rf_reference`, `direction` `in` |
| `released` | ihr Rest gilt für das ganze Konto | `contract` |
| `returned` | die Bank oder ein Sachbearbeiter hat eine Zahlung zurückgebucht, oder eine Auszahlung kam zurück | `reason` (ISO 20022, `NARR` für eigene Worte), die wieder offenen Positionen |
| `set_off` | ein Auszahlungs- oder Lastschriftlauf hat eine Forderung mit einem Guthaben verrechnet | `settled`: die Positionen der Engine auf beiden Seiten, mit ihrem Anteil |
| `paid_out` | die Bank hat eine Auszahlung ausgeführt | `settled`: die Gutschriftpositionen der Engine, `direction` `out` |

`settled[].charge` ist die eigene `client_reference` der Engine; die Anteile einer Bewegung
ergeben, was sie bewegt hat. Ein Guthaben nur aus Zahlungen nennt keine Position und erreicht
keine Engine. Eine von anderswo übergebene Rechnung nennt auch keine: ihr Ausgleich erreicht
niemanden.

Welche Forderungen ein Guthaben ausgleicht, sagt `set_off` des Vertrags in
[`collection-terms@1`](@/docs/collections.de.md): `none`, `own_contract` (Vorgabe) oder `any`.
Ein Guthaben, das nichts Offenes ausgleichen darf, wird daneben ganz ausgezahlt.

## Den Feed lesen {#read-the-feed}

```sh
curl -H "Authorization: Bearer $TOKEN" "https://konto.example/v1/feed?after=0&limit=100"
```

```json
{"events": [{"specversion": "1.0", "type": "de.konto.payment.booked", "id": "0193…", …}], "next": 41}
```

Lesen Sie erneut mit `after=41`. Events kommen in der Reihenfolge, in der konto sie geschrieben
hat, und eine Seite überspringt nie eines. `filter` nimmt eine Filterliste nach der
[Subscriptions API](https://github.com/cloudevents/spec/blob/main/subscriptions/spec.md), etwa
`[{"prefix":{"type":"de.konto.payout."}}]` oder, für eine Engine,
`[{"exact":{"dataschema":"urn:open-utility-stack:payment-outcome:1"}}]`; `next` rückt dann trotzdem über das hinaus vor, was
nicht passte.

Ein `subscriber`-Token liest die Events des Betreibers, ein `producer`-Token die seiner Engine:

```sh
export KONTO_TOKENS='[…, {"sha256":"…","creditor":"stadtwerke-musterstadt","actor":"subscriber:erp","role":"subscriber"}]'
```

Events werden 30 Tage aufbewahrt, nachdem jeder Push-Abonnent sie erhalten hat. Ein älterer
Cursor antwortet mit `410` gone, sein `next` ist der Cursor, an dem es weitergeht; gleichen Sie
die Lücke über die API ab.

## Pushen lassen {#have-them-pushed}

```sh
export KONTO_PUBLIC_URL=https://konto.example
export KONTO_SUBSCRIBERS='[{"name":"erp","creditor":"stadtwerke-musterstadt",
  "url":"https://erp.example/konto/events","keys":["whsec_…"],
  "filter":[{"prefix":{"type":"de.konto.bill."}}]}]'
```

kontod sendet jedes Event als `application/cloudevents+json` per POST, signiert nach
[Standard Webhooks](https://www.standardwebhooks.com) mit dem Schlüssel des Abonnenten, einzeln
und in Reihenfolge. Eine `2xx`-Antwort geht weiter; alles andere, oder keine Antwort binnen 10
Sekunden, wird nach 2, 4, 8 … Sekunden wiederholt, höchstens eine Stunde auseinander, und hält
die Events dahinter zurück. Ein neuer Abonnent beginnt mit den Events, die nach seinem Hinzufügen
geschrieben wurden. Nennen Sie `engine`, um die Events einer Engine statt die des Betreibers zu
pushen; `keys` nimmt während einer Rotation einen zweiten Schlüssel.

Deduplizieren Sie nach `source` und `id`: Eine Zustellung kann doppelt ankommen, wenn Ihre
Antwort verloren ging. `GET /v1/subscriptions` zeigt einem Sachbearbeiter, wie weit jeder
Abonnent gekommen ist, und seinen letzten Fehler; `konto_subscriber_lag` auf dem
[Betriebs-Listener](@/docs/kontod.de.md#probes-and-metrics) alarmiert, bevor jemand fragt.

Um sie in Rust zu empfangen, [bauen Sie Ihren eigenen Dienst](@/docs/build-a-service.de.md).
