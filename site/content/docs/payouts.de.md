+++
title = "Einspeisung und Auszahlungen"
description = "Rechnen Sie Einspeisung als Gutschrift ab (§ 14 UStG) und zahlen Sie Guthaben per SEPA aus: Auszahlungskonten im Vier-Augen-Prinzip, geprüfte Läufe, pain.001."
weight = 65

[extra]
seo_title = "Einspeisung als Gutschrift, Auszahlung per SEPA"
topic = "Money"
+++

Geld fließt auch zum Kunden. Ein Haushalt mit Solardach wird für seine Einspeisung bezahlt,
und jeder Kunde, der mehr gezahlt hat, als er schuldet, hat ein Guthaben. konto rechnet das
Erste als Gutschrift ab und zahlt beides per SEPA-Überweisung aus, in geprüften Läufen. Die
Engine bewertet die Einspeisung nach ihrem eigenen Recht; konto erfährt nie, was eine
Einspeisevergütung ist.

## Die Lieferstelle eines Erzeugers {#a-generator-s-site}

Der Betreiber bindet die Lieferstelle des Erzeugers mit `"purpose": "feed-in"` (siehe
[Lieferstellen](@/docs/collections.de.md#sites)). Ein `rated-charge@1`, das kein Konto nennt,
bucht dann auf das eine Konto, an das die Lieferstelle gebunden ist, gefunden über die
`source_reference` der Position (den Vertrag oder die Lieferstelle). konto lehnt mit
`422 account_unresolved` ab, wenn keine Einspeise-Lieferstelle passt, wenn die Lieferstelle
nur für die Belieferung gebunden ist, wenn mehrere Konten passen oder wenn die Position ein
anderes Konto nennt als die Bindung.

## Die Gutschrift {#the-gutschrift}

Rechnet der Kunde über die Lieferung des leistenden Unternehmers ab, ist die Rechnung eine
Gutschrift. Sie braucht die vorherige Vereinbarung mit dem leistenden Unternehmer
[UStG § 14 Abs. 2 Satz 5], ist als „Gutschrift“ bezeichnet [UStG § 14 Abs. 4 Satz 1 Nr. 10]
und nennt seine Steuernummer oder USt-IdNr. [UStG § 14 Abs. 4 Satz 1 Nr. 2]; bei einem
Kleinunternehmer seine Steuernummer, USt-IdNr. oder Kleinunternehmer-Identifikationsnummer
[UStDV § 34a Satz 1 Nr. 2]. Ein Sachbearbeiter erfasst die Vereinbarung beim Inhaber:

```sh
curl -s "${C[@]}" -X PUT localhost:8080/v1/accounts/VK-3000789/holder -d '{
  "buyer": {"name":"Solar Schmidt GbR","address":{"lines":["Sonnenweg 7"],"post_code":"12345","city":"Musterstadt","country":"DE"}},
  "self_billing": {"agreed_on":"2026-12-01","vat_id":"DE987654321"}}'
```

Die Rechnungen des Kontos sind dann Gutschriften: HTML und PDF sagen „Gutschrift“, zeigen
die Beträge aus Sicht des Erzeugers und nennen seine steuerliche Kennung; die E-Rechnung
ist EN 16931 mit BT-3 `389`, dem Erzeuger als Verkäufer, dem Betreiber als Käufer und
Zahlung auf das Konto des Erzeugers. Es ist der Kern von EN 16931, nicht XRechnung, die
eine Telefonnummer des Verkäufers verlangt, die ein Haushalt nicht angegeben hat. Das
Versiegeln ohne Vereinbarung oder ohne verifiziertes Auszahlungskonto wird mit
`422 self_billing_missing` abgelehnt.

In den Büchern ist eine Gutschrift ein Einkauf des Gläubigers: Ihre Abschnitte sind
Aufwand, ihre Umsatzsteuer ist Vorsteuer [UStG § 15 Abs. 1 Satz 1 Nr. 1], und so gehen sie
an das [Hauptbuch](@/docs/general-ledger.de.md), nie als negativer Umsatz.

Eine Gutschrift zieht keine Zahlung ab: Geld, das der Erzeuger gezahlt hat, bleibt auf dem
Konto offen. Wo Korrekturen mehr zurücknehmen, als geliefert wurde, steht dort „Zu zahlen“
mit dem Fälligkeitsdatum statt „Wir zahlen Ihnen“. Ihr `bill@1` hat `kind: "self-billed"`.

## Das Auszahlungskonto {#the-payout-account}

Wohin Guthaben geht, trägt der Inhaber (angemeldet innerhalb der letzten 15 Minuten) oder
ein Sachbearbeiter ein, und ein anderer Sachbearbeiter verifiziert es. So kann keine
einzelne Person eine Auszahlung umleiten. `C` und `D` enthalten die Header zweier
verschiedener Sachbearbeiter:

```sh
curl -s "${C[@]}" -X PUT localhost:8080/v1/accounts/VK-3000789/payout-account \
  -d '{"iban":"DE02120300000000202051","name":"Solar Schmidt GbR"}'
# {"account":"VK-3000789","payout_account":{"iban":"DE02…","name":"…","verified":false,"revision":1,…}}
curl -s "${D[@]}" localhost:8080/v1/accounts/VK-3000789/payout-account/verification -d '{"revision":1}'
```

Der Sachbearbeiter, der es eingetragen hat, erhält `409 four_eyes`; eine zwischenzeitlich
geänderte Revision `409 payout_account_unverified`. Eine Änderung ist eine neue, nicht
verifizierte Revision. Kunden sehen die IBAN maskiert; jeder Schritt steht im
Änderungsprotokoll des Kontos.

## Ein Auszahlungslauf {#a-payout-run}

```sh
curl -s "${C[@]}" localhost:8080/v1/payouts/review -d '{"on":"2027-02-20","execution":"2027-02-22"}'
# {"run":"PO20270220…","payouts":[{"id":"PO…-0001","account":"VK-3000789","amount":"100.20",…}],
#  "skipped":[{"account":"VK-1000123","amount":"2.29","reason":"unverified"}],"review":{…}}
curl -s "${C[@]}" localhost:8080/v1/payouts -d '{"on":"2027-02-20","execution":"2027-02-22","review":{…}}'
curl -s "${C[@]}" -o run.xml localhost:8080/v1/payout-runs/PO20270220…/pain.001
```

Die Prüfung zahlt jedes Konto aus, dem nach Ausgleich der Forderungen, die seine Verträge
erlauben, mindestens ein Cent Guthaben bleibt und dessen Auszahlungskonto verifiziert ist,
höchstens 1.000 je Lauf (darüber hinaus `more: true`); die übrigen werden mit `no_account`
oder `unverified` übersprungen. Was ein Guthaben ausgleicht, sagt `set_off` seines Vertrags in
[`collection-terms@1`](@/docs/collections.de.md): `own_contract` (Vorgabe) nur Forderungen
desselben Vertrags, `none` nichts, `any` jede Forderung des Kontos. Eine Gutschrift über
95,20 € neben einer offenen Rechnung über 40,00 € eines anderen Vertrags wird ganz
ausgezahlt, es sei denn, ihre Regeln sagen `any`; dann gehen 55,20 € hinaus.

Das Bestätigen bucht eine Überweisung je Konto, verrechnet die Forderungen mit den Guthaben
und den Rest mit der Überweisung, sodass kein Guthaben doppelt ausgezahlt wird, und bewahrt
die pain.001.001.09-Datei des Laufs auf: bei jedem Lesen dieselben Bytes, für den Bankkanal
des Betreibers. Ein seit der Prüfung geändertes Auszahlungskonto wird mit `409
payout_account_unverified` abgelehnt; ein geändertes Guthaben, eine geänderte
Aufrechnungsregel oder eine geänderte Menge von Konten mit `409 stale_evidence`; eine zweite
Bestätigung mit `409 review_already_used`. Die Engines lesen Verrechnung und Auszahlung je
Position als
[`payment-outcome@1`](@/docs/subscribe.de.md#what-an-engine-learns-about-money).

## Was die Bank getan hat {#what-the-bank-did}

`POST /v1/payouts/{id}/outcome` erfasst es je Überweisung: `{"state":"executed","on":…}`
oder `{"state":"returned","on":…,"reason":…}`, das den Betrag als offenes Guthaben für den
nächsten Lauf zurückbucht. Dasselbe Ergebnis noch einmal liefert die Überweisung, wie sie
steht. Der Kontoauszug zeigt „Auszahlung …“ und „Auszahlung … zurückgekommen“.
