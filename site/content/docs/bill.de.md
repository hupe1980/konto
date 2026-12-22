+++
title = "Eine Rechnung, die sich selbst beweist"
description = "Wie konto eine Rechnung erstellt und versiegelt, was ihr Digest abdeckt, wie jeder sie auf den Cent nachrechnet und „Was hat sich geändert?“ Änderungen erklärt."
weight = 30

[extra]
seo_title = "Eine Rechnung, die sich auf den Cent nachrechnet"
topic = "The bill"
+++

Wer an einer Rechnung zweifelt, sollte nicht dem Unternehmen vertrauen müssen, das sie
geschrieben hat. Eine Rechnung von konto trägt alle ihre Eingaben, ihre Ergebnisse und einen
Digest über beides. So kann jeder sie nachrechnen, auch im Browser, und sehen, dass sie auf
den Cent stimmt.

## Zusammenstellen {#compose}

Eine Rechnungsanfrage nennt das Konto, den Gläubiger, den Zeitraum, Rechnungs- und
Fälligkeitsdatum, Verkäufer und Käufer, die Abschnitte, die Positionen und die bereits
eingegangenen Zahlungen. konto dann:

- platziert den Abschnitt jeder Engine in seiner Reihenfolge, mit den Texten, die die
  Engine liefert, und ändert sie nie;
- ermittelt die Umsatzsteuer einmal je Steuergruppe (Kategorie und Satz) und rundet jeden
  Betrag einmal; aus einem [Endpreis](@/docs/charge-inbox.de.md#prices-that-include-vat)
  rechnet es die Steuer je Position heraus, statt sie aufzuschlagen, sodass der Preis auf den
  Cent hält;
- zieht eingegangene Zahlungen (Abschläge) ab; ein negativer Zahlbetrag ist ein Guthaben;
- lehnt ab, was es nicht abrechnen kann: einen unbekannten Abschnitt, eine Position,
  deren Leistung danach endet, eine befreite Position ohne Grund, eine nicht
  umsatzsteuerbare Gebühr auf einer Rechnung.

Jede Ablehnung nennt auf Deutsch, was falsch ist, mit einem stabilen Code
([Ablehnungscodes](@/docs/refusals.de.md)).

## Versiegeln oder Vorschau {#seal-or-preview}

`preview` und `seal` sind dieselbe Berechnung. Eine Vorschau hat keine Nummer und wird
nicht gebucht; sie beantwortet „Was kommt auf die nächste Rechnung?“. Das Versiegeln nimmt
die nächste Nummer einer lückenlosen Folge (`R-2027-000001`, `R-2027-000002`, …) und lehnt
eine Nummer ab, die nicht die nächste ist. Eine Rechnung über 0,00 € wird versiegelt und
versendet wie jede andere und bucht nichts.

In kontod wird das Versiegeln immer erst geprüft und dann bestätigt, und die Bestätigung
stellt die Rechnung neu zusammen: Hat sich nach der Prüfung eine Position, ein Abschnitt oder eine
Zahlung geändert, ist die Bestätigung veraltet, und nichts wird versiegelt.

## Der Digest {#the-digest}

Der Digest einer Rechnung ist der des Open Utility Stack: SHA-256 über die Form nach RFC 8785
(JSON Canonicalization Scheme) der Rechnung als `bill@1`-Dokument, geschrieben
`sha256:<hex>`. Jeder rechnet ihn mit einer JCS-Bibliothek nach, ohne Code von konto.
kontod liefert das Dokument unter `GET /v1/bills/{number}/document`, nennt seinen Digest in
`GET /v1/bills/{number}`, und das Portal zeigt ihn als Prüfsumme. Sein `kind` sagt, ob es
eine `invoice`, `self-billed` (eine Gutschrift) oder ein `statement` über nicht
umsatzsteuerbare Posten ist, und `preceding` nennt die Rechnungen, die es korrigiert. Die
Haushaltsrechnung in `crates/konto-bill/tests/fixtures/household.json` ist das
`bill@1`-Beispiel des Dachprojekts; ihr Digest ist
`sha256:d14201e45cfc0b56d29f8542d3df56a333f8355435a90ae414eb18c5d5ff5890`.

Intern versiegelt `konto-bill` jede Rechnung mit einer eigenen Kodierung, sodass das Crate
nichts vom Dachprojekt wissen muss. „Rechnung nachrechnen“ prüft dieses Siegel:

| Wert | Bytes |
|---|---|
| Domänen-Tag | das Tag als Text, zuerst (`konto/bill/v1`) |
| Text | Bytelänge als u64 big-endian, dann die UTF-8-Bytes |
| Dezimalzahl | der Text ihrer normalisierten Form: keine Nullen am Ende, `-` für negative Werte, `0` für null |
| Datum | der Text `YYYY-MM-DD` |
| u64, u32 | big-endian, 8 oder 4 Bytes |
| Tag | ein Byte, der Index der Variante |
| Option | `0x00` für keinen Wert; `0x01`, dann der Wert |
| Liste | Anzahl als u64 big-endian, dann jedes Element |
| Digest | seine 32 Rohbytes |

Ein Digest beweist, dass die Rechnung in sich stimmig ist, nicht, wer sie ausgestellt hat:
Wer eine Rechnung ändert, kann einen neuen Digest berechnen. Wer eine Rechnung ausgestellt
hat, ergibt sich aus ihrer Herkunft, dem authentifizierten Portal oder dem eigenen Versand
des Gläubigers.

## Nachrechnen {#recompute-nachrechnen}

`recompute` nimmt eine Rechnung, stellt sie aus ihren eigenen Eingaben neu zusammen und
vergleicht Zeile für Zeile, Steuergruppe für Steuergruppe, Summe für Summe und zuletzt den
Digest. Es antwortet „Stimmt auf den Cent.“ oder nennt die erste Abweichung:

```text
Abweichung bei Zeile strom-2027-01-arbeit: angegeben 1,00 €, nachgerechnet 97,47 €.
```

Hinter einer gemessenen Menge können [Nachweise](@/docs/evidence.de.md) stehen: die Werte
jeder Viertelstunde, unter dem Digest, den die versiegelte Rechnung abdeckt. So geht die
Prüfung von der Zeile weiter bis zum Intervall.

Dieselbe Funktion läuft in kontod (`GET /v1/bills/{number}` liefert ihr Urteil), im
Rust-Crate und im Browser als WebAssembly
([Nachrechnen im Browser](@/docs/browser-recompute.de.md)). Probieren Sie es auf der
[Startseite](@/_index.de.md) aus.

## Was hat sich geändert? {#what-changed-was-hat-sich-geandert}

`variance` vergleicht zwei Rechnungen desselben Kontos und Gläubigers und zerlegt die
Änderung jedes Abschnitts in Effekte, die sich genau auf den Cent aufsummieren:

| Effekt | Bedeutet |
|---|---|
| Zeitraum | ein längerer oder kürzerer Abrechnungszeitraum |
| Menge | mehr oder weniger Verbrauch |
| Preis | ein geänderter Preis oder Festbetrag |
| Neu | ein Produkt, das auf der älteren Rechnung nicht stand |
| Entfallen | ein Produkt, das nicht mehr abgerechnet wird |
| Korrektur | Korrekturen früherer Positionen |

Die deutsche Zusammenfassung nennt die Gesamtänderung und, für die drei Abschnitte mit der
größten Änderung, deren zwei größte Effekte:

```text
Der Rechnungsbetrag ist um 22,54 € höher als die Rechnung R-2027-000001.
Strom +18,94 € netto (Zeitraum +9,36 €, Preis +6,46 €).
```

Auf einer Gutschrift spricht der Satz vom Gutschriftsbetrag und zeigt die Beträge so, wie
der Erzeuger sie erhält.

Rechnungen mit unterschiedlich langen Zeiträumen oder anderen Abschnitten werden nicht
verglichen; die Kontoansicht zeigt dann einfach keinen Satz.
