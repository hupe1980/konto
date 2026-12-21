+++
title = "Bis auf die Viertelstunde"
description = "Verfolgen Sie eine abgerechnete Menge bis zu ihren Viertelstunden: die Werte des Erzeugers, per Digest an die versiegelte Rechnung gebunden, im Browser geprüft."
weight = 35

[extra]
seo_title = "Viertelstundenwerte hinter der Stromrechnung prüfen"
topic = "The bill"
+++

„Stimmt auf den Cent.“ sagt, dass 312,4 kWh × 31,20 ct richtig sind. Es sagt nicht, warum es
312,4 kWh waren. Für ein Mitglied einer Energiegemeinschaft ist das die ganze Frage: Der
Anteil an der Anlage zählt in jeder Viertelstunde neu. Darum bewahrt konto die Nachweise
einer Position auf und lässt den Kunden eine Zeile bis zum Tag und zum Messintervall
verfolgen.

konto addiert und vergleicht. Was die Werte bedeuten und nach welcher Regel sie aufgeteilt
wurden, gehört dem Erzeuger; konto zeigt diese Regel und wertet sie nie aus.

## Was der Erzeuger sendet {#what-the-producer-sends}

Jede Position trägt bereits den Digest dessen, woraus sie bewertet wurde
(`rating_evidence_digest`), und die versiegelte Rechnung deckt ihn ab. Der Nachweis ist das
Dokument hinter diesem Digest:

```json
{
  "profile": "your.rating-evidence@1",
  "trace": {
    "from": "2026-09-30T22:00:00Z",
    "step_minutes": 15,
    "unit": "KWH",
    "values": ["0.056", "0.061", "…"],
    "factors": [
      { "label": "Ihr Verbrauch", "unit": "KWH", "values": ["0.056", "0.061", "…"] },
      { "label": "Erzeugung der Anlage", "unit": "KWH", "values": ["0.4", "0.38", "…"] }
    ],
    "rule": "In jeder Viertelstunde 43,75 % der Erzeugung, höchstens aber Ihr Verbrauch."
  }
}
```

| Feld | Regel |
|---|---|
| `from` | der erste Zeitpunkt des Leistungszeitraums in UTC: Mitternacht Ortszeit in Deutschland |
| `step_minutes` | 15, 30 oder 60 |
| `unit` | die Einheit der Position |
| `values` | ein Dezimal-String je Intervall, für den ganzen Zeitraum, ohne Lücke; ihre Summe ist genau die abgerechnete Menge |
| `factors` | optional, höchstens vier: woraus ein Wert berechnet wurde, so wie der Kunde es liest, jeweils mit einem Wert je Intervall |
| `rule` | optional: wie ein Wert aus den Faktoren folgt, in den Worten des Kunden |

Neben `trace` darf das Dokument enthalten, was der Erzeuger aufbewahren möchte; innerhalb
davon wird ein unbekanntes Feld abgelehnt. Der Digest ist SHA-256 über die Form nach
RFC 8785 des ganzen Dokuments.

```sh
curl -X PUT -H "Authorization: Bearer $ENGINE" -H 'Content-Type: application/json' \
  --data-binary @evidence.json \
  localhost:8080/v1/charges/gemeinschaft%2FVK-4000101%2F2026-10/evidence
# {"charge":"…","intervals":2980,"changed":2980,"message":"172,940577 kWh aus 2.980 Viertelstunden: …","replayed":false}
```

Liefern Sie zuerst die Position. konto lehnt dann ab und speichert nichts:

| Code | Grund |
|---|---|
| `evidence_foreign` | es ist nicht das Dokument, aus dem die Position bewertet wurde |
| `evidence_invalid` | eine Lücke, ein falscher Beginn, eine andere Einheit, ein fehlerhafter Wert oder eine Summe, die nicht die abgerechnete Menge ist |
| `evidence_missing` | eine Korrektur, deren vorige Stelle noch keinen Nachweis hat |

Die Engine nennt die Position mit der Referenz, die sie gesendet hat; beim Lesen gilt die
Kennung der Zeile auf der Rechnung, `mako:gemeinschaft/VK-4000101/2026-10`.

Dasselbe Dokument noch einmal ist ein Replay. Eine Position ohne Nachweis wird trotzdem
abgerechnet.

## Tage mit 23 und 25 Stunden {#days-with-23-and-25-hours}

Ein Nachweis zählt echte Zeit: Der letzte Sonntag im März hat 92 Viertelstunden, der letzte
im Oktober 100. Die doppelte Stunde wird als `02:00 (2A)` und `02:00 (2B)` angezeigt, mit
den Namen, die das Gesetz ihr gibt [SoZV § 2 Abs. 2]. Die Zeitzone der Position muss
`Europe/Berlin` sein.

## Eine Korrektur {#a-correction}

Der Nachweis einer Korrektur ist die ganze Messreihe der Position nach ihr, nie die
Differenz. konto vergleicht sie mit der Messreihe der Stelle davor (der Position selbst bei
der ersten Korrektur) und listet nur die geänderten Intervalle auf, vorher und jetzt. Die
Menge ist immer die Summe der neuen Messreihe minus die davor; liefern Sie die Nachweise in
der Reihenfolge der Position.

| Art | Messreihe nach ihr | Angezeigt als |
|---|---|---|
| Differenz | die korrigierten Werte | Korrektur |
| Storno, die Position auf null | jedes Intervall auf null | Storno |
| Neuberechnung nach einem Storno, zu neuem Preis | die ganze Messreihe | Neu berechnet, mit dem Preis vorher und jetzt |

Eine späte Änderung eines datierten Preises ist ein Storno und eine Neuberechnung, gemeinsam
geliefert; siehe [den Positionseingang](@/docs/charge-inbox.de.md).

## Was der Kunde sieht {#what-the-customer-sees}

Auf einer Zeile mit Nachweis bietet das [Kundenportal](@/docs/portal.de.md) **Herleitung**:
die Regel, die Tage als Kalender mit der Menge jedes Tages und die Intervalle des gewählten
Tages mit ihren Faktoren. Die Werte kommen von kontod, aber der Browser glaubt keinem davon:
Er prüft den Digest gegen die versiegelte Rechnung, den Zeitraum und die Summe, mit dem
Code, den kontod verwendet hat. Eine Korrektur wird gegen die Stelle davor geprüft, aus der
versiegelten Rechnung, die sie trug. **Rechnung nachrechnen** prüft jede solche Zeile
ebenfalls und nennt die erste, die abweicht; Werte, die sich nicht laden lassen, werden als
ungeprüft gemeldet.

Auf einer Gutschrift werden die Mengen so gezeigt, wie der Erzeuger sie liest: Eingespeistes
ist positiv.

## Mit Ihrem eigenen Programm prüfen {#check-it-with-your-own-program}

Niemand muss konto beim Wort nehmen oder seinen Code ausführen. Dieses Python-Programm
braucht nur die Standardbibliothek:

```python
import hashlib, json, sys, urllib.parse, urllib.request
from decimal import Decimal

base, token, number = sys.argv[1:]

def get(path):
    request = urllib.request.Request(base + path, headers={"Authorization": f"Bearer {token}"})
    return json.load(urllib.request.urlopen(request), parse_float=Decimal)

def digest(document):  # RFC 8785, for documents without fractional JSON numbers
    text = json.dumps(document, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(text.encode()).hexdigest()

def total(document):
    return sum(map(Decimal, document["trace"]["values"]))

answer = get(f"/v1/bills/{number}")
charges = {c["id"]: c for c in answer["bill"]["request"]["charges"]}
for line in answer["evidence"]:
    charge = charges[line]
    found = get(f"/v1/bills/{number}/evidence/{urllib.parse.quote(line, safe='')}")
    assert digest(found["document"]) == charge["evidence"], f"{line}: another document"
    quantity = total(found["document"])
    if "previous" in found:  # eine Korrektur: was sich seit der Stelle davor geändert hat
        before = found["previous"]
        line_id, position = charge["corrects"], charge["position"]
        old = next(c for c in before["bill"]["request"]["charges"]
                   if (position == 1 and c["id"] == line_id)
                   or (c.get("corrects") == line_id and c.get("position") == position - 1))
        assert digest(before["document"]) == old["evidence"], f"{line}: ein anderes Dokument davor"
        quantity -= total(before["document"])
    assert quantity == Decimal(charge["amount"]["quantity"]), f"{line}: {quantity}"
    print(line, quantity, charge["amount"]["unit"])
```

Um weiterzugehen und die Aufteilung selbst nachzurechnen, nehmen Sie die
[Gemeinschaft der Demo](@/docs/demo.de.md): `just community` gibt ihre Zählerstände,
Anteile, Preise und die Zuständigkeit der Unternehmen für die Abrechnung aus. Daraus folgt
jede Rechnung der Demo auf den Cent. Die Ausgabe liegt fest in
`services/kontod/tests/fixtures/community.json`; ein Test schlägt fehl, wenn sie sich ändert.

Auf der Kommandozeile speichern Sie eine Antwort von
`GET /v1/bills/{number}/evidence/{charge}` und führen
`konto check rechnung.json --evidence nachweis.json` aus. In Rust ist es
`konto_bill::explain_line`.

## Was aufbewahrt wird und wie lange {#what-is-kept-and-for-how-long}

Eine Messreihe zeigt, wann jemand zu Hause war. Sie wird gelesen wie die Rechnung: von den
Sachbearbeitern und dem Portal des Betreibers und der eigenen Sitzung des Kunden, nie von
einem Kurier oder einer anderen Engine. Er ist weder Teil des Rechnungsdokuments noch eines
Events. [Das Löschen eines Kontos](@/docs/kontod.de.md#erasure) entfernt ihn; die Rechnung
und ihr Digest bleiben.

| Grenze | Wert |
|---|---|
| Dokument | 4 MiB |
| Intervalle | 35.136, ein Schaltjahr in Viertelstunden |
| Faktoren | 4 |
