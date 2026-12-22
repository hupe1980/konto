+++
title = "Die Bank"
description = "SEPA-Lastschriftläufe als pain.008, Kontoauszüge (camt.053, camt.054) den Konten zugeordnet, Rücklastschriften mit Grund und Gebühr, RF-Referenzen für Prepaid."
weight = 62

[extra]
seo_title = "SEPA-Lastschrift und Kontoauszugsabgleich"
topic = "Money"
+++

konto spricht mit der Bank des Gläubigers in ISO-20022-Dateien. Es schreibt die
Lastschriften, die es einzieht (pain.008), und liest, was die Bank gebucht (camt.053-Auszüge,
camt.054-Avise) und abgelehnt hat (pain.002). Jede Datei entsteht aus dem, was konto
gespeichert hat, und wird gegen das gelesen, was konto gebucht hat: Derselbe Lauf ergibt
dieselben Bytes, und derselbe Auszug bucht nichts doppelt. konto spricht nicht selbst mit
der Bank; der Bankkanal des Betreibers (das Online-Banking oder [EBICS](#files-over-ebics))
trägt die Dateien.

## Lastschriftläufe {#direct-debit-runs}

Die Rechnung ist die Vorabankündigung. Sie nennt Mandat, Gläubiger-ID, Betrag und den
frühesten Einzugstag; das SEPA-Core-Regelwerk lässt das zu, wenn sie den Zahler 14
Kalendertage vorher erreicht, sofern beide nichts anderes vereinbart haben [EPC016-06 2025
v1.1, §4.3.4 PT-04.02]. Ein Lauf zieht einen Posten deshalb nur ein, wenn seine Rechnung
das aktuelle Mandat des Kontos nennt und mindestens `KONTO_PRENOTIFICATION_DAYS` (Standard
14) Tage vor dem Einzugstag gestellt wurde. Ein Sachbearbeiter prüft den Lauf und bestätigt
ihn dann:

```sh
curl -s "${C[@]}" localhost:8080/v1/debits/review -d '{"collection":"2027-03-03"}'
# {"run":"DD20270301…","debits":[{"id":"DD…-0001","account":"VK-1000123","amount":"27.71",
#   "mandate":"VK-1000123-01","sequence":"FRST","bills":["R-2026-000001"],…}],
#  "skipped":[{"account":"VK-1000456","reason":"not_announced",…}],"review":{…}}
curl -s "${C[@]}" localhost:8080/v1/debits -d '{"collection":"2027-03-03","review":{…}}'
curl -s "${C[@]}" -o run.xml localhost:8080/v1/debit-runs/DD20270301…/pain.008
```

- **Was eine Lastschrift einzieht:** die angekündigten Posten, die bis zum Einzugstag fällig
  sind, abzüglich der offenen Guthaben des Kontos, wenn das mindestens einen Cent ergibt.
  Guthaben werden zuerst verrechnet, die ältesten zuerst; die Lastschrift gleicht den Rest
  aus. Aus einem anderen Nebenbuch übernommene Posten haben keine Rechnung; kein Lauf zieht
  sie ein.
- **Wer übersprungen wird:** `not_announced` (die Rechnung kam zu spät, um diesen Einzug
  anzukündigen), `returned` (eine frühere Lastschrift kam zurück und ist noch nicht geklärt).
- **Der Tag des Laufs** ist kontods heutiger Tag, der deutsche Kalendertag; eine Anfrage,
  die einen nennt, wird abgelehnt. So lässt sich kein Lauf zurückdatieren, damit eine zu
  spät gestellte Rechnung angekündigt erscheint, und eine Prüfung, die an einem späteren
  Tag bestätigt wird, ist veraltet.
- **Der Einzugstag** ist ein TARGET-Geschäftstag nach dem Tag des Laufs und höchstens 14
  Tage voraus [EPC016-06 2025 v1.1, §4.3.4]. TARGET ist an Wochenenden, am 1. Januar,
  Karfreitag, Ostermontag, 1. Mai, 25. und 26. Dezember geschlossen [Leitlinie (EU)
  2022/912, Anhang I, Anlage V, Nr. 2]. Ein anderer Tag wird mit `422 not_a_target_day`
  abgelehnt; der Betreff nennt den nächsten möglichen Tag.
- **`FRST` oder `RCUR`:** Ein Mandat zieht mit `FRST` ein, bis eine Lastschrift darunter
  nicht abgelehnt wurde, danach mit `RCUR`; ein als genutzt übernommenes Mandat beginnt mit
  `RCUR`. Das Regelwerk erlaubt `RCUR` auch für den ersten Einzug [EPC016-06 2025 v1.1,
  §4.8.7 AT-M006]; konto sagt trotzdem `FRST`, wo es stimmt, für Banken, die es prüfen.
- **Die Bestätigung** bucht jede Lastschrift zum Einzugstag (Forderung an Bank) und bewahrt
  die pain.008.001.08-Datei auf: ein Zahlungsblock je Sequenztyp (`{run}-FRST`,
  `{run}-RCUR`), die Kennung der Lastschrift als Ende-zu-Ende-Referenz, die
  Rechnungsnummern als Verwendungszweck. Ein geänderter Posten, eine geänderte Rechnung oder
  ein geändertes Mandat ergibt `409 stale_evidence`; ein Gläubiger ohne Gläubiger-ID `422
  direct_debit_unavailable`.
- **Erneut bestätigen** nach einem Absturz, einer Zeitüberschreitung oder einer verlorenen
  Antwort, durch den Sachbearbeiter, der bestätigt hat: Die Antwort ist der Lauf, wie er
  bestätigt wurde, mit `Idempotent-Replayed: true`, und nichts wird gebucht. Ein anderer
  Sachbearbeiter erhält `409 review_already_used`.
- **Zwei Läufe in einer Woche** sind zwei Läufe. Nach einem Ausfall können die
  November-Lastschriften am Mittwoch gehen und die Dezember-Lastschriften am Freitag. Jeder
  Lauf zieht nur Posten ein, die in keinem bestätigten Lauf stehen, aus Rechnungen, die
  rechtzeitig für seinen eigenen Tag gestellt wurden. Jeder hat seine eigene Datei, und eine
  Rücklastschrift öffnet nur die Posten ihrer eigenen Lastschrift wieder.
- **Was die Bank sagt:** `GET /v1/debit-runs/{run}` hat `bank`. Es ist `booked` (mit `on`),
  sobald ein Auszug den Lauf als Sammelbuchung oder jede Lastschrift bucht. Bis zwei
  TARGET-Tage nach dem Einzugstag ist es `pending`, danach `unconfirmed` (mit `since`).
  Prüfen Sie `bank`, bevor Sie eine Datei erneut senden.

## Bankdateien {#bank-files}

```sh
curl -s "${C[@]}" -H 'Content-Type: application/xml' --data-binary @auszug.xml \
  localhost:8080/v1/bank/files
# {"file":{"message":"STMT-0303","kind":"camt.053"},"booked":3,"open":1,"replayed":0,
#  "lines":[{"id":"…","amount":"27.71","state":"booked","target":"debit:DD…-0001",…},…]}
```

Die Datei eines anderen Kontos wird mit `403 statement_foreign` abgelehnt; ein Auszug, dessen
Anfangssaldo und Umsätze nicht seinen Endsaldo ergeben oder dessen Einzelumsätze nicht
aufgehen, mit `422 statement_unbalanced`. Jeder gebuchte Umsatz wird nach der ersten Regel
zugeordnet, die einen Kandidaten nennt:

| Regel | Trifft | Wird |
|---|---|---|
| `end_to_end` | eine Lastschrift, die konto eingezogen hat | der Einzug (`debit:…`) oder seine Rückgabe |
| `end_to_end` | eine Auszahlung von konto | ausgeführt, oder zurückgekommen und als Guthaben zurückgebucht |
| `end_to_end` | ein Ausgang mit Rückgabegrund, zu einer Zahlung gleichen Betrags unter dieser Referenz | die Zahlung [zurückgebucht](#payments-taken-back) |
| `batch` | die Nachrichten-ID eines Laufs, ohne Einzelumsätze | der Lauf (`run:…`), nichts Neues zu buchen |
| `reference` | eine für einen Vertrag registrierte [Zahlungsreferenz](#payments-for-one-contract) | eine Zahlung für diesen Vertrag |
| `mandate` | eine Mandatsreferenz | eine Zahlung für dessen Konto |
| `remittance` | eine Rechnungsnummer oder ein Konto im Verwendungszweck | eine Zahlung für dieses Konto |
| `iban` | die IBAN eines aktuellen Mandats oder Auszahlungskontos | eine Zahlung für dieses Konto |

Genau ein Kandidat bucht eine Zahlung `bank-<Umsatz>`; keiner oder mehrere lassen den Umsatz
`open`, mit einer Notiz, warum. Ein Umsatz ist an der Referenz der Bank erkennbar: Ein
camt.054 und der camt.053, der ihn wiederholt, buchen einmal, und dieselbe Datei noch einmal
antwortet mit `replayed`. Eine andere Datei unter einer schon gelesenen Nachrichten-ID wird
mit `422 bank_file_changed` abgelehnt. Vorgemerkte und informative Umsätze werden gezählt,
nicht gebucht.

### Die offenen Umsätze {#the-open-lines}

`GET /v1/bank/lines?state=open` ist die Klärungsliste. Ein Sachbearbeiter ordnet einen
Zahlungseingang einem Konto zu (`POST /v1/bank/lines/{id}/assign` mit `{"account":…}`, und mit
`"contract"`, wenn er nur einem Vertrag gilt), was die Zahlung bucht; bucht einen Ausgang als
[Rückgabe einer Zahlung](#payments-taken-back) (`{"payment":…}`); oder erledigt einen Umsatz
mit Grund (`POST /v1/bank/lines/{id}/dismiss` mit `{"reason":…}`), was nichts bucht.

## Zahlungen für einen Vertrag {#payments-for-one-contract}

Eine Prepaid-Aufladung oder eine Kaution gehört zu einem Vertrag: Wer zahlt, bestimmt, welche
Schuld er tilgt [BGB § 366 Abs. 1]. Die Engine des Vertrags registriert dafür eine Referenz,
eine RF-Referenz (ISO 11649), und gibt sie dem Kunden:

```sh
curl -s -X PUT -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  localhost:8080/v1/payment-references/RF18539007547034 \
  -d '{"account":"VK-1000123","contract":"telco:contract/C-9"}'
# {"reference":"RF18539007547034","reference_de":"RF18 5390 0754 7034",…,"replayed":false}
```

- **Jede Überweisung mit der Referenz zählt,** gleich von welchem Bankkonto, im strukturierten
  Feld oder in den Verwendungszweck getippt, mit Leerzeichen oder klein geschrieben. Die
  Prüfziffern unterscheiden einen Tippfehler von einer Referenz.
- **Sie bezahlt nur diesen Vertrag.** Sie gleicht sonst nichts aus, weder auf einer Rechnung
  noch in einer Verrechnung oder einem Lastschriftlauf, und was übrig ist, wird nicht
  ausgezahlt. Die Kontoansicht zeigt sie getrennt vom offenen Betrag, unter „Für einzelne
  Verträge bezahlt“.
- **Die Engine erfährt es** mit einem `payment-outcome@1` (`booked`: Vertrag, RF-Referenz,
  Betrag) und liest die Zahlung unter `GET /v1/payments/{id}`: `amount`, `open` und
  `reserved`. Eine andere Engine erhält `404`. Siehe
  [was eine Engine erfährt](@/docs/subscribe.de.md#what-an-engine-learns-about-money).
- **Den Rest freigeben,** wenn der Vertrag endet: `POST /v1/payments/{id}/release`, durch die
  Engine oder einen Sachbearbeiter am Arbeitsplatz. Der Rest gleicht dann jeden offenen Posten
  aus oder wird als Guthaben ausgezahlt.
- **Eine Referenz wechselt nie** zu einem anderen Vertrag (`422 duplicate_id`), denn Kunden
  behalten sie in ihrer Banking-App. `DELETE` beendet sie; spätere Überweisungen warten auf
  einen Sachbearbeiter.

## Dateien über EBICS {#files-over-ebics}

Der Befehl `ebics` aus [ebics-kit](https://github.com/hupe1980/ebics-kit) bewegt die Dateien
zwischen Bank und konto. Er ist experimentell: Erproben Sie ihn zuerst am Testsystem Ihrer
Bank. Betreiben Sie ihn getrennt von kontod, unter einem eigenen Benutzer, denn sein Schlüssel
unterschreibt Zahlungsdateien:

```sh
ebics download camt.053 --dir auszuege            # jede Datei, quittiert, sobald gespeichert
mkdir -p erledigt && for f in auszuege/*; do
  curl -sf "${C[@]}" -H 'Content-Type: application/xml' --data-binary @"$f" \
    localhost:8080/v1/bank/files && mv "$f" erledigt/
done

curl -sf "${C[@]}" -o lauf.xml localhost:8080/v1/debit-runs/DD20270301…/pain.008
ebics upload sdd-core lauf.xml                    # ein Auszahlungslauf: pain.001 und `sct`
```

Einen Auszug erneut zu lesen, bucht nichts. Ein erneut hochgeladener Lauf kann doppelt
einziehen: Prüfen Sie zuerst `bank` am Lauf.

## Rücklastschriften {#returns}

Eine Lastschrift kann zurückkommen: vor der Verrechnung abgelehnt (pain.002), danach
zurückgegeben (camt), oder auf Verlangen des Zahlers binnen acht Wochen erstattet, binnen 13
Monaten, wenn sie nicht autorisiert war [BGB § 675x Abs. 2 und 4, § 676b Abs. 2]. konto

- öffnet jeden Posten wieder, den die Lastschrift ausgeglichen hat, mit Vertrag,
  Fälligkeit und dem Grund der Bank, damit das [Mahnwesen](@/docs/collections.de.md) ihn
  sieht: „Lastschrift … am 03.03.2027 zurückgegeben: Deckung unzureichend (AM04).“;
- bucht, was die Bank über den Einzug hinaus belastet hat, als eigenen Posten: den Schaden
  des Gläubigers, den der Zahler schuldet [BGB § 280 Abs. 1], ohne Umsatzsteuer, weil er
  keine Leistung bezahlt [UStAE 1.3 Abs. 1]. konto berechnet die tatsächliche Gebühr der
  Bank, nie eine Pauschale, die in AGB unwirksam ist, wenn sie den zu erwartenden Schaden
  übersteigt [BGB § 309 Nr. 5];
- zeigt „Rücklastschrift …: Deckung unzureichend (AM04)“ im Kontoauszug und sendet
  `de.konto.debit.returned`;
- überspringt das Konto in späteren Läufen, bis die zurückgegebenen Posten geklärt sind;
- beendet das Mandat in derselben Buchung, wenn der Grund sagt, dass es nicht mehr trägt:
  AC01 (IBAN fehlerhaft), AC04 (Konto erloschen), AC06 (Konto gesperrt), AG01 (Lastschrift
  auf diesem Konto nicht zulässig), MD01 (kein Mandat), MD07 (Zahler verstorben) und SL01
  (die Bank des Zahlers lässt diesen Gläubiger nicht zu) [EPC173-14 v8.0]. Das Konto zahlt
  dann per Überweisung, die nächste Rechnung sagt es, und das Ende des Mandats ist das
  Event `de.konto.mandate.changed` mit `state: ended`. Jeder andere Grund, etwa AM04,
  lässt das Mandat bestehen; ebenso jeder Grund, wenn der Inhaber seit dem Lauf ein neueres
  Mandat erteilt hat.

Der Kunde sieht all das im [Kundenportal](@/docs/portal.de.md): eine bestätigte Lastschrift
als „Wird am 03.03.2027 von DE02 … 2051 abgebucht: 27,71 €.“ (die IBAN nur der Inhaber,
nie jemand, mit dem er den Zugang teilt); eine Rücklastschrift als kritischen Hinweis mit
Tag, Grund auf Deutsch, der Gebühr der Bank und der Überweisung, die sie ausgleicht
(Empfänger, IBAN, Verwendungszweck, Betrag), bis sie bezahlt ist; ein beendetes Mandat
unter „Bezahlen“ mit Tag und Grund, und das Formular für ein neues ist geöffnet.

Eine Rückgabe, die die Bank außerhalb einer Datei meldet, wird mit
`POST /v1/debits/{id}/return` und `{"on":…,"reason":"AM04","fee":"3.00"}` erfasst. Die
Rückgabegründe sind die des EPC [EPC173-14 v8.0]; konto nennt sie auf Deutsch.

### Zurückgebuchte Zahlungen {#payments-taken-back}

Auch eine Überweisung kann zurückkommen: Die Bank des Zahlers ruft sie zurück, oder die Bank
gibt sie als Betrug oder Doppelzahlung zurück, unter der Ende-zu-Ende-Referenz der Überweisung
und mit einem Grund wie FRAD, DUPL oder CUST [EPC135-18 v6.0]. konto bucht sie in einem
Schritt zurück:

- **Was sie beglichen hat, ist wieder offen,** jeder Posten mit seinem Vertrag und
  Fälligkeitstag. Für einen Vertrag vorgehaltenes Geld ist weg; ein ausgezahltes Guthaben ist
  wieder geschuldet.
- **Der Verlauf sagt es:** „Zahlung bank-… zurückgebucht: Betrugsverdacht (FRAD)“.
- **Die Engine erfährt es** mit einem `payment-outcome@1` (`returned`: die wieder offenen
  Positionen, der Rückgabegrund, der Tag), und `GET /v1/payments/{id}` zeigt `returned`. Eine
  Rückbuchung durch einen Sachbearbeiter trägt `NARR`, „Grund im Text angegeben“.

Eine Rückgabe trifft über Ende-zu-Ende-Referenz, Grund und Betrag. Ein wiederkehrender Betrag
von derselben IBAN nennt keine bestimmte Überweisung; ein solcher Umsatz wartet, der
[Arbeitsplatz](@/docs/desk.md) bietet die Zahlungen an, die er zurücknehmen kann (von
derselben IBAN oder unter derselben Referenz), und der Sachbearbeiter wählt eine.

Ein Sachbearbeiter nimmt auch eine Zahlung zurück, die dem falschen Konto zugeordnet ist:
`POST /v1/payments/{id}/return` mit `{"reason":"Falschem Konto zugeordnet"}`. Ihr Bankumsatz
ist wieder offen, mit dem Grund als Notiz; neu zugeordnet bucht er die Zahlung
`bank-<line>-2`. Eine Zahlung wird einmal und ganz zurückgenommen; auf die Rückgabe einer
Überweisung fällt keine Gebühr an.

### Statusberichte (pain.002) {#status-reports-pain-002}

Ein pain.002 bucht nur innerhalb des Laufs, den er nennt. Eine abgelehnte Datei oder ein
abgelehnter Zahlungsblock öffnet jede Lastschrift darin wieder; eine abgelehnte Zahlung öffnet
ihre eigene, mit ihrem eigenen Grund. Eine Ablehnung, die keine Lastschrift dieses Laufs oder
gar keine nennt, bucht nichts: Sie ist ein [offener Umsatz](#the-open-lines), dessen Notiz
sagt, was unklar ist. Hat die Bank die Lastschrift genannt, erfassen Sie die Rückgabe von Hand
und erledigen den Umsatz.

## Ein anderes Nebenbuch übernehmen {#taking-over-another-ledger}

```sh
curl -s "${C[@]}" localhost:8080/v1/ledger/imports -d '{
  "id":"altsystem-2027-02","on":"2027-02-28","total":"40.00",
  "accounts":[
    {"account":"VK-2000001","balance":"50.00",
     "items":[{"key":"OP-1","contract":"mako:vertrag/V-91","due":"2027-01-15","amount":"30.00","text":"Abschlag Januar"},
              {"key":"OP-2","contract":"mako:vertrag/V-91","due":"2027-02-15","amount":"20.00"}],
     "mandate":{"reference":"ALT-4711","iban":"DE75512108001245126199","account_holder":"Max Müller","signed":"2024-05-02","used":true}},
    {"account":"VK-2000002","balance":"-10.00",
     "items":[{"key":"OP-3","due":"2027-02-01","amount":"-10.00","text":"Guthaben Schlussrechnung"}]}]}'
# {"import":"altsystem-2027-02","accounts":2,"items":3,"total":"40.00","total_de":"40,00 €","mandates":1,"replayed":false}
```

Die Übernahme wird bewiesen, bevor etwas gebucht wird: Die Posten jedes Kontos ergeben
seinen Saldo, die Salden `total`, auf den Cent. Eine Abweichung lehnt die ganze Übernahme mit
`422 import_unbalanced` ab; der Betreff nennt jedes abweichende Konto. Eine bewiesene
Übernahme bucht die Posten jedes Kontos in einem Schritt als Eröffnungsbuchungen gegen
`Equity:Opening`, mit Vertrag und Fälligkeit, sodass Mahnwesen und Kontoauszug sie wie
die eigenen behandeln; ein negativer Posten ist ein Guthaben, das der nächste
Auszahlungslauf auszahlt. Die Mandate kommen mit ihrer Referenz mit; `used: true` sagt, dass
das bisherige System darunter eingezogen hat. Ein Konto mit Buchungen oder einem Mandat in
konto wird mit `409 import_conflict` abgelehnt; dieselbe Übernahme noch einmal antwortet mit
`replayed: true`. Mit `opening` in `KONTO_LEDGER` gehen die Eröffnungsbuchungen an das
[Hauptbuch](@/docs/general-ledger.de.md).
