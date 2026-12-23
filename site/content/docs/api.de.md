+++
title = "HTTP-API"
description = "Alle Routen von kontod mit den zugelassenen Rollen, dem Problem-Format für Fehler, den HTTP-Statuscodes und dem OpenAPI-Dokument für Ihre Integration."
weight = 105

[extra]
seo_title = "HTTP-API von kontod: Routen, Rollen, OpenAPI"
topic = "Reference"
+++

kontod spricht JSON über HTTP. Jede `/v1`-Route handelt für den Gläubiger des Bearer-Tokens
oder der Sitzung des angemeldeten Kunden und lässt nur die aufgeführten Rollen zu: Die
[Berechtigungsrichtlinie](@/docs/security.de.md#who-may-do-what) entscheidet jede Anfrage.
Der maschinenlesbare Vertrag ist
[openapi.json](https://hupe1980.github.io/konto/openapi.json), den kontod auch unter `GET
/openapi.json` ausliefert; ein Test hält ihn und diese Seite gleich mit dem Router.

## Routen {#routes}

| Route | Rollen | Wirkung |
|---|---|---|
| `GET /health` | none | Lebendprüfung |
| `GET /.well-known/security.txt` | none | die signierte security.txt des Betreibers (RFC 9116), Byte für Byte; 404 ohne eine ([Sicherheit](@/docs/security.de.md#security-txt)) |
| `GET /security.txt` | none | `308` nach `/.well-known/security.txt` |
| `GET /.well-known/api-catalog` | none | der API-Katalog (RFC 9727): diese API, ihr OpenAPI-Dokument, diese Anleitung und die Ereignistypen |
| `GET /openapi.json` | none | das OpenAPI-Dokument |
| `GET /v1/legal` | none | Impressum, Datenschutzerklärung und Erklärung zur Barrierefreiheit des Betreibers für das Kundenportal |
| `POST /v1/charges` | producer, clerk | `rated-charge@1`-Dokumente für ein Konto liefern; eine Korrektur nennt die ursprüngliche Position des Kontos mit derselben Umsatzsteuer und bekommt die nächste Stelle dieser Position; sie führt die Position nie über null; ein neuer Preis kommt als Storno und Neuberechnung in einer Lieferung |
| `PUT /v1/charges/{charge}/evidence` | producer, clerk | den [Nachweis](@/docs/evidence.de.md) einer Position liefern: angenommen nur unter dem Digest, den die Position trägt, und wenn sich ihre Intervalle aufsummieren |
| `POST /v1/events` | a configured sender (signature) | die [Events](@/docs/events.de.md) des Verbunds: ein CloudEvent oder ein Batch, signiert |
| `POST /v1/sections` | producer, clerk | Rechnungsabschnitte liefern |
| `POST /v1/bills/preview` | producer, clerk | Vorschau einer expliziten Rechnungsanfrage |
| `GET /v1/bills/{number}` | clerk, portal, customer | eine besiegelte Rechnung mit dem Urteil von konto, ihrem Titel, den Positionen mit Nachweis, der enthaltenen E-Rechnung und der Lesart jeder Korrekturzeile |
| `GET /v1/bills/{number}/evidence/{charge}` | clerk, portal, customer | was die Prüfung einer Zeile bis auf ihre Intervalle braucht |
| `GET /v1/bills/{number}/document` | clerk, portal, customer | die besiegelte Rechnung als `bill@1`-Dokument des Verbunds |
| `POST /v1/accounts/{account}/erasure` | clerk | die personenbezogenen Daten des Kontos löschen, die konto nach keinem Gesetz aufbewahren muss; antwortet mit dem `erasure@1`-Dokument und sendet es an den Betreiber und die Engines |
| `GET /v1/erasures/{id}` | clerk | eine Löschung und die Bestätigungen der Engines |
| `POST /v1/erasures/{id}/confirmations` | producer, clerk | eine Engine bestätigt, dass sie ihre Kopien gelöscht hat |
| `GET /v1/bills/{number}/xrechnung` | clerk, courier, portal, customer | die XRechnung, `?syntax=cii` (Standard) oder `ubl` |
| `GET /v1/bills/{number}/html` | clerk, portal, customer | die deutsche HTML-Rechnung |
| `GET /v1/bills/{number}/pdf` | clerk, courier, portal, customer | das PDF mit eingebetteter E-Rechnung |
| `GET /v1/deliveries` | clerk, courier | Zustellungen nach `?status=pending` (Standard), `sent` oder `failed` |
| `POST /v1/deliveries/{number}/sent` | clerk, courier | eine Zustellung als versandt melden, mit der Referenz des Zustellers |
| `POST /v1/deliveries/{number}/failed` | clerk, courier | eine Zustellung als gescheitert melden, mit Grund |
| `POST /v1/deliveries/{number}/requeue` | clerk | eine gescheiterte Zustellung erneut senden, auf Wunsch per Post |
| `POST /v1/payments` | clerk | einen Zahlungseingang buchen; mit `contract` zahlt er nur diesen Vertrag |
| `GET /v1/payments/{id}` | producer (seine Verträge), clerk | eine [Zahlung für einen Vertrag](@/docs/bank.de.md#payments-for-one-contract): erhalten, noch offen, noch vorgemerkt |
| `POST /v1/payments/{id}/release` | producer (seine Verträge), clerk | was von ihr übrig ist, gilt für das ganze Konto |
| `POST /v1/payments/{id}/return` | clerk | eine irrtümlich gebuchte Zahlung zurücknehmen, `{reason}`: was sie beglichen hat, ist wieder offen |
| `PUT /v1/payment-references/{reference}` | producer (seine Verträge), clerk | die RF-Referenz registrieren, unter der ein Vertrag bezahlt wird |
| `DELETE /v1/payment-references/{reference}` | producer (seine Verträge), clerk | sie für spätere Zahlungen beenden |
| `POST /v1/receivables` | producer, clerk | eine [Rechnung aus einem anderen System](@/docs/receivables.de.md) oder ihr Storno buchen, mit Nummer und Digest |
| `GET /v1/accounts/{account}/charges` | clerk | die offenen Positionen des Kontos (der Eingang): jede Position, danach ihre Korrekturen in der Reihenfolge ihrer Geschichte; dazu als `lines` zum Lesen, das früheste Ende zuerst, mit ihrem Netto |
| `GET /v1/accounts/{account}/holder` | clerk | der Rechnungsempfänger, seine Zustellung, wer ihn gemeldet hat, eine angekündigte Änderung und die Gutschriftsvereinbarung, mit ihrem `ETag` |
| `POST /v1/accounts/{account}/holder` | producer (its engine) | [den Inhaber melden](@/docs/delivery.de.md#how-a-holder-receives-bills), dem die Verträge der Engine gehören, mit Anschrift und Zustellweg, ab einem Tag (`account-holder@1`) |
| `PUT /v1/accounts/{account}/holder` | clerk | der Empfänger, an den Rechnungen gehen, und die Gutschriftsvereinbarung eines Erzeugers; E-Mail-Adresse, Kanal und Mandat bleiben |
| `GET /v1/accounts/{account}/overview` | clerk, portal, customer | die Kontoansicht: offen, letzte Rechnung mit Änderung, Verlauf |
| `GET /v1/accounts/{account}/statement` | clerk, portal, customer | der Kontoauszug |
| `GET /v1/accounts/{account}/items` | clerk, portal, customer | die offenen Posten |
| `POST /v1/accounts/{account}/bills/preview` | clerk | Vorschau des nächsten Belegs aus dem Eingang und was auf einen weiteren wartet |
| `POST /v1/accounts/{account}/bills/review` | clerk | den nächsten Beleg prüfen: seine Nummer und die Prüfung |
| `POST /v1/accounts/{account}/bills/confirm` | clerk | besiegeln, buchen, die Positionen übernehmen und die Zustellung einreihen |
| `POST /v1/accounts/{account}/allocations/review` | clerk | die Zuordnung einer Zahlung prüfen |
| `POST /v1/accounts/{account}/allocations/confirm` | clerk | sie bestätigen |
| `POST /v1/accounts/{account}/collections/assess` | clerk | die Forderungen des Kontos nach den Bedingungen der Verträge bewerten, gesendet oder gespeichert |
| `POST /v1/accounts/{account}/suspensions/proposal` | clerk | die Sperrung eines Vertrags vorschlagen, mit den zugeordneten Lieferstellen, die eine Entscheidung nennen darf |
| `POST /v1/accounts/{account}/suspensions/decision` | clerk | darüber entscheiden; eine Freigabe übergibt der Engine einen `order@1` |
| `GET /v1/accounts/{account}/suspensions` | clerk | die Entscheidungen und ihre Aufträge (Sperren, Entsperren) je Lieferstelle |
| `GET /v1/orders` | producer (its engine), clerk | die offenen `order@1`-Aufträge, die eine Engine abruft |
| `GET /v1/orders/claims` | producer (its engine), clerk | die Forderungen, über die der Prüfer hinter einem Auftrag entschied (`?client_reference=`), jeweils mit den eigenen Positionsreferenzen und Nachweis-Digests der Engine |
| `POST /v1/sites` | adapter, clerk | eine Lieferstelle aus dem Vertrag einer Engine einem Konto zuordnen |
| `GET /v1/sites` | producer (its engine), adapter, clerk | die Zuordnung einer Lieferstelle (`?component=`) oder eines Kontos (`?account=`) |
| `DELETE /v1/sites/{id}` | adapter, clerk | eine Zuordnung aufheben; nimmt die Lieferstelle aus einer offenen Sperrung |
| `POST /v1/accounts/{account}/invitations` | clerk | den Inhaber des Kontos einladen; der Code wird einmal angezeigt |
| `GET /v1/accounts/{account}/access` | clerk | wer das Konto lesen darf, mit Passkeys, Provider-Logins und offenen Einladungen |
| `DELETE /v1/accounts/{account}/access/{id}` | clerk | eine Freigabe widerrufen oder eine offene Einladung beenden |
| `DELETE /v1/passkeys/{id}` | clerk | einen Passkey entfernen (verlorenes Gerät) und seine Sitzungen beenden |
| `DELETE /v1/identities/{id}` | clerk | die Verknüpfung eines Provider-Logins entfernen und seine Sitzungen beenden |
| `GET /v1/accounts/{account}/settings` | clerk, customer (holder) | wie der Inhaber zahlt und Rechnungen erhält; der Mandatstext; die Änderungen (clerk) |
| `PUT /v1/accounts/{account}/payment` | clerk, customer (holder) | ein SEPA-Lastschriftmandat erteilen oder auf Überweisung wechseln |
| `PUT /v1/accounts/{account}/delivery` | clerk, customer (holder) | Rechnungen per E-Mail mit Einwilligung oder per Post |
| `PUT /v1/accounts/{account}/payout-account` | clerk, customer (holder) | wohin Guthaben ausgezahlt wird; ungeprüft, bis ein zweiter Sachbearbeiter es prüft |
| `DELETE /v1/accounts/{account}/payout-account` | clerk, customer (holder) | das Auszahlungskonto beenden |
| `POST /v1/accounts/{account}/payout-account/verification` | clerk (not the one who entered it) | das Auszahlungskonto prüfen |
| `POST /v1/payouts/review` | clerk | einen Auszahlungslauf prüfen: wer ausgezahlt wird, wer übersprungen wird und warum |
| `POST /v1/payouts` | clerk | ihn bestätigen: die Überweisungen buchen, die pain.001-Datei aufbewahren |
| `GET /v1/payouts` | clerk | die Überweisungen eines Kontos (`?account=`) oder aller |
| `POST /v1/payouts/{id}/outcome` | clerk | was die Bank getan hat: `executed` oder `returned` (als Guthaben zurückgebucht) |
| `GET /v1/payout-runs/{run}` | clerk | ein Lauf und seine Überweisungen |
| `GET /v1/payout-runs/{run}/pain.001` | clerk | die SEPA-Überweisungsdatei des Laufs |
| `POST /v1/bank/files` | clerk, bank | eine camt.053-, camt.054- oder pain.002-Datei des eigenen Kontos lesen und buchen, was sie meldet |
| `GET /v1/bank/outbox` | clerk, bank | die Läufe auf dem Weg zur Bank, früheste Fälligkeit zuerst; `?state=` `open` (Vorgabe), `sending`, `sent`, `uncertain`, `refused` oder `all` |
| `GET /v1/bank/outbox/{run}` | clerk, bank | die Datei des Laufs, wie gespeichert, mit `Repr-Digest` |
| `POST /v1/bank/outbox/{run}/claim` | clerk, bank | einen offenen Lauf zum Senden übernehmen, mit der Prüfsumme (`digest`) seiner Datei; nur einmal |
| `POST /v1/bank/outbox/{run}/sent` | clerk, bank | die Bank hat ihn: `order_id` vom Bankkanal; ein Sachbearbeiter meldet jeden noch nicht übermittelten Lauf |
| `POST /v1/bank/outbox/{run}/failed` | clerk, bank | ein übernommener Lauf `refused`, `uncertain` oder `unsent`, mit Grund (`reason`) |
| `POST /v1/bank/outbox/{run}/requeue` | clerk | einen Lauf nach Prüfung bei der Bank wieder in den Ausgang legen |
| `GET /v1/bank/lines` | clerk | die Bankumsätze, neueste zuerst; `?state=open` ist die Klärungsliste |
| `POST /v1/bank/lines/{id}/assign` | clerk | einen offenen Umsatz buchen: einen Eingang als Zahlung auf ein Vertragskonto, einen Ausgang als Rückgabe einer Zahlung |
| `POST /v1/bank/lines/{id}/dismiss` | clerk | einen offenen Umsatz ohne Buchung erledigen, mit Grund |
| `POST /v1/debits/review` | clerk | einen Lastschriftlauf prüfen: wer eingezogen wird, wer übersprungen wird und warum |
| `POST /v1/debits` | clerk | ihn bestätigen: die Lastschriften zum Einzugstag buchen, die pain.008-Datei aufbewahren |
| `GET /v1/debits` | clerk | die Lastschriften eines Kontos (`?account=`) oder aller |
| `POST /v1/debits/{id}/return` | clerk | eine Rücklastschrift außerhalb einer Bankdatei: Posten wieder offen, Gebühr als eigener Posten |
| `GET /v1/debit-runs/{run}` | clerk | ein Lauf und seine Lastschriften |
| `GET /v1/debit-runs/{run}/pain.008` | clerk | die SEPA-Lastschriftdatei des Laufs |
| `POST /v1/ledger/handovers` | accounting, clerk | die nächste [Übergabe](@/docs/general-ledger.de.md) schneiden: 201 eine neue, 200 die offene, 204 nichts Neues |
| `GET /v1/ledger/handovers` | accounting, clerk | die Übergaben, neueste zuerst, ohne ihre Zeilen (`before`, `limit` bis 100) |
| `GET /v1/ledger/handovers/{number}` | accounting, clerk | eine Übergabe mit ihren Buchungen, Belegen und Summen |
| `POST /v1/ledger/handovers/{number}/outcome` | accounting, clerk | was das Hauptbuch getan hat: `posted` mit seiner Referenz und optional seinem Umsatz je Konto; oder `rejected` |
| `GET /v1/ledger/handovers/{number}/datev/{month}` | accounting, clerk | ein Monat einer Übergabe als [DATEV-Buchungsstapel](@/docs/general-ledger.de.md#datev) (`?lines=postings` summiert, der Standard, oder `documents`); bei jeder Anfrage dieselben Bytes |
| `GET /v1/ledger/months/{month}` | accounting, clerk | der Monat je Tag und ob er abgeschlossen werden kann |
| `POST /v1/ledger/imports` | clerk | ein anderes Nebenbuch übernehmen: offene Posten, Salden und Mandate, auf den Cent bewiesen |
| `GET /v1/feed` | subscriber, producer (its engine's), clerk | [die Events von konto](@/docs/subscribe.de.md) für den Aufrufer, per Cursor (`after`, `limit` bis 500, `filter`) |
| `GET /v1/subscriptions` | clerk | wohin die Events gepusht werden und wie weit jeder Abonnent ist; nie ein Schlüssel |
| `GET /v1/event-types` | none | jeder Event-Typ, den konto sendet, und jedes Dokument, das es annimmt |
| `GET /v1/signin` | none | welche Anmeldewege aktiv sind und der Name des Providers |
| `POST /v1/signin` | none | eine Passkey-Anmeldung beginnen |
| `POST /v1/signin/finish` | none | sie abschließen; setzt das Sitzungs-Cookie |
| `POST /v1/signin/register` | none | die Einrichtung eines Passkeys mit einer Einladung beginnen |
| `POST /v1/signin/register/finish` | none | sie abschließen; startet die Freigabe und eine Sitzung |
| `POST /v1/signin/oidc` | none | eine Anmeldung beim Provider des Betreibers beginnen; antwortet mit dessen Adresse |
| `GET /v1/signin/oidc/callback` | the provider's redirect | sie abschließen und zurück zum Portal |
| `POST /v1/signout` | customer, staff | die Sitzung beenden; antwortet bei einer Provider-Sitzung mit der Logout-Adresse des Providers |
| `GET /v1/me` | customer, staff | die angemeldete Person und ihre Konten bei jedem Gläubiger, mit offenen Beträgen und Zahlweise; für Mitarbeitende die Unternehmen, für die sie arbeiten |
| `GET /v1/staff` | clerk | die Mitarbeitenden des Unternehmens, wie sich jede Person anmeldet, offene Einladungen und zuletzt beendete Zugänge |
| `POST /v1/staff/invitations` | clerk | eine Kollegin oder einen Kollegen mit Namen einladen; der Code wird einmal gezeigt und gilt 14 Tage |
| `DELETE /v1/staff/{id}` | clerk | einen Zugang am Arbeitsplatz sofort beenden oder eine Einladung zurückziehen; nie den eigenen letzten |
| `GET /v1/search` | clerk | [ein Konto finden](@/docs/desk.de.md#find) nach Nummer, Name des Inhabers, Rechnungsnummer oder Mandatsreferenz (`?q=`, 2 bis 100 Zeichen, höchstens 20) |
| `GET /v1/worklist` | clerk | [was auf einen Menschen wartet](@/docs/desk.de.md#the-worklist): zurückgegebene Lastschriften, nicht zugeordnete Bankzeilen, zu prüfende Auszahlungskonten, nicht zugestellte Rechnungen |
| `POST /v1/me/invitations` | customer, staff | eine weitere Einladung eines beliebigen Gläubigers der Anmeldung einlösen: ein Konto oder einen Platz im Team |
| `GET /v1/me/delegations` | customer (holder) | wer sonst die Konten der Person lesen darf, bei jedem Gläubiger |
| `POST /v1/me/delegations` | customer (holder) | ein Konto bis zu einem Datum lesend freigeben |
| `DELETE /v1/me/delegations/{id}` | customer (holder) | eine Freigabe widerrufen |

Nur im [Entwicklungsmodus](@/docs/demo.de.md#the-clock) liest und stellt `/api/v1/dev/clock` die
Geschäftsuhr; diese Routen gehören nicht zum Vertrag.

Ein `customer` ist eine Sitzung aus der [Kundenanmeldung](@/docs/sign-in.de.md): Sie
erreicht nur die Konten ihrer aktuellen Freigaben, und ihre ändernden Aufrufe müssen vom
Ursprung der Anmeldung kommen. Eine Sitzung mit Konten bei [mehreren
Unternehmen](@/docs/several-creditors.de.md) nennt eines mit `?creditor=` auf Konto- und
Rechnungsrouten.

Eine `staff`-Sitzung gehört zu einer Kollegin oder einem Kollegen, die [an den Arbeitsplatz
eingeladen](@/docs/desk.de.md) wurden: Sie handelt als `clerk` beim einladenden Unternehmen,
im eigenen Namen der Person festgehalten, mit denselben Regeln für Änderungen wie eine
Kundensitzung.

## Anfragen {#requests}

- Bodies sind JSON; ein unbekanntes Feld wird abgelehnt und benannt.
- Jedes authentifizierte `POST`, `PUT` und `DELETE` nimmt einen optionalen `Idempotency-Key`
  (1 bis 255 druckbare ASCII-Zeichen). Mit derselben Anfrage erneut gesendet, liefert er die
  erste Antwort mit `Idempotent-Replayed: true`; solange die erste läuft, `409
  idempotency_key_in_flight`; mit einer anderen Anfrage `422 idempotency_key_reused`. Hat
  der Body eine eigene Referenz (`client_reference`, sonst `id`), muss der Key ihr gleichen
  (`400 idempotency_key_mismatch`). Ein Key gehört zum Token oder zur Sitzung, die ihn
  gesendet hat, und wird 30 Tage gemerkt; ein Serverfehler vergisst ihn, sodass die Anfrage
  erneut gesendet werden kann.
- Eine Bestätigung (`…/bills/confirm`, `…/allocations/confirm`, `POST /v1/debits`, `POST
  /v1/payouts`) ist durch ihre Prüfung idempotent, mit oder ohne Key. Erneut vom selben
  Akteur gesendet, antwortet sie, was sie bestätigt hat, mit `Idempotent-Replayed: true`,
  und bucht nichts. Ebenso eine Zahlung, die unter ihrer `id` erneut kommt, und dieselbe
  Rückmeldung zu einer Übergabe: Die Wirkung ist gespeichert, also endet auch ein Absturz,
  der die Antwort des Keys verlor, in einer Wiederholung.
- Eine änderbare Ressource trägt einen starken `ETag`: der Rechnungsempfänger (`GET …/holder`)
  und die Einstellungen (`GET …/settings`, für Zahlung, Zustellung und Auszahlungskonto). Ihr
  `PUT` oder `DELETE` sendet diesen Tag als `If-Match` zurück [RFC 9110 § 13.1.1]. Ohne ihn
  lautet die Antwort `428 precondition_required` [RFC 6585 § 3]; hat jemand sie inzwischen
  geändert, `412 precondition_failed`: neu lesen, prüfen, erneut senden. Ein schwacher Tag
  passt nie. Das erste `PUT` des Rechnungsempfängers geht ohne. Eine geänderte Ressource
  antwortet mit ihrem neuen Tag.
- `429`, `503` und die beiden `409`, die von selbst vergehen, tragen `Retry-After` in
  Sekunden [RFC 9110 § 10.2.3].
- Geld ist ein Dezimal-String (`"27.71"`); eine JSON-Zahl für Geld wird abgelehnt.
- Datumsangaben sind `YYYY-MM-DD`; Zeiträume sind halboffen (`end` ist der erste Tag danach).
- Der Request-Body umfasst höchstens 16 MiB, ein Nachweisdokument 4 MiB.

## Fehler {#errors}

Fehler sind `application/problem+json`-Dokumente [RFC 9457]:

```json
{
  "type": "urn:konto:refusal:stale_evidence",
  "title": "Neu prüfen und erneut bestätigen: Seit der Prüfung hat sich eine Eingabe geändert.",
  "status": 409,
  "detail": "Seit der Prüfung haben sich Positionen oder Abschnitte geändert; bitte neu prüfen."
}
```

`type` trägt einen stabilen Code, `title` sagt, was zu tun ist, und `detail`, was falsch ist, beides
auf Deutsch. [Ablehnungscodes](@/docs/refusals.de.md) listet jeden Code.

| Status | Wann |
|---|---|
| 400 | ein Body, der kein JSON ist; ein `Idempotency-Key`, der fehlerhaft ist oder von der Referenz im Body abweicht |
| 401 | kein oder unbekanntes Token, ohne Body; `not_signed_in` oder `signin_failed` für einen Kunden; ein Event ohne gültige Signatur |
| 403 | der Body nennt einen anderen Gläubiger, die Rolle darf die Route nicht nutzen, oder ein Kundenaufruf von einem anderen Ursprung |
| 404 | eine unbekannte Rechnung oder Zustellung, eine Zahlung ohne offenen Posten oder ein Konto oder eine Rechnung außerhalb der Freigaben eines Kunden |
| 409 | der Stand ist ein anderer, als die Anfrage annimmt: eine veraltete oder verbrauchte Prüfung, eine Nummer, die nicht die nächste ist, eine bereits anders gemeldete Zustellung, eine im selben Moment korrigierte Position, ein `Idempotency-Key`, dessen erste Anfrage noch läuft |
| 410 | ein Feed-Cursor, der älter ist als die Events, die konto aufbewahrt; das Detail sagt, wo es weitergeht |
| 413 | ein Body oder eine Lieferung über ihrer Grenze |
| 422 | ein ungültiges Feld, eine für anderen Inhalt vergebene ID oder Nummer oder jede andere Ablehnung |
| 503 | gespeicherte Befehle ergeben beim Replay nicht ihren aufgezeichneten Stand, oder die Kundenanmeldung ist nicht verfügbar |

Das Konto oder die Rechnung eines anderen Gläubigers antwortet genau wie eines, das nicht
existiert.

### Was eine Outbox mit einer Antwort tut {#what-an-outbox-does-with-an-answer}

Ein Absender, der aus einer Outbox liefert, braucht drei Regeln und keine Liste von Codes:

| Antwort | Tun |
|---|---|
| `2xx` | erledigt; `Idempotent-Replayed: true` sagt, dass es schon zuvor erledigt war |
| `Retry-After`, `5xx` oder keine Antwort | dieselbe Anfrage erneut senden, nach den genannten Sekunden oder mit wachsenden Pausen |
| jedes andere `4xx` | anhalten und `detail` einem Menschen zeigen: Dieselbe Anfrage wird wieder abgelehnt |

Nur `409 correction_conflict` und `409 idempotency_key_in_flight` vergehen von selbst, und
beide sagen das mit `Retry-After`. Eine ID oder Nummer, die schon für anderen Inhalt vergeben
ist, ergibt `422`, denn Wiederholen hilft nicht: Geänderter Inhalt braucht eine neue ID.
