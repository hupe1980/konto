+++
title = "Rechnungen und Dokumente"
description = "Rechnung nach § 14 UStG: XRechnung 3.0 oder EN 16931 in CII und UBL, eine PDF/A-3b- und PDF/UA-1-Datei mit ZUGFeRD sowie barrierefreies HTML für Ihre Kunden."
weight = 40

[extra]
seo_title = "XRechnung, ZUGFeRD und barrierefreies PDF"
topic = "The bill"
+++

Aus einer versiegelten Rechnung werden vier Dokumente, alle aus derselben Berechnung.
Keines kann daher einen anderen Betrag nennen als die Rechnung.

| Form | Für | kontod-Route |
|---|---|---|
| E-Rechnung (XRechnung 3.0 oder EN 16931), CII oder UBL | Buchhaltungssoftware, öffentliche Auftraggeber | `GET /v1/bills/{number}/xrechnung?syntax=cii` |
| PDF mit eingebetteter E-Rechnung | jeden Kunden: lesen, archivieren, importieren | `GET /v1/bills/{number}/pdf` |
| HTML | die Rechnung im Browser oder in der E-Mail | `GET /v1/bills/{number}/html` |
| JSON mit kontos Urteil | Ihre eigene Darstellung, die Nachberechnung | `GET /v1/bills/{number}` |

## Eine ordnungsgemäße Rechnung {#a-legal-invoice}

Eine Rechnung nennt Leistenden und Leistungsempfänger mit vollständigem Namen und
Anschrift sowie die Steuernummer oder USt-IdNr. des Leistenden [UStG § 14 Abs. 4 Satz 1
Nr. 1, 2]; sie trägt eine einmalige, fortlaufende Nummer [UStG § 14 Abs. 4 Satz 1 Nr. 4].
konto lehnt eine Rechnung ohne diese Angaben ab.

- **Der Verkäufer** stammt ausschließlich aus `KONTO_CREDITORS`
  ([kontod betreiben](@/docs/kontod.de.md#the-invoicing-profile)).
- **Der Käufer** ist der Inhaber des Kontos,
  [gemeldet von der Engine](@/docs/delivery.de.md#how-a-holder-receives-bills), die den
  Vertrag geschlossen hat, oder erfasst von einem Sachbearbeiter. Eine
  versiegelte Rechnung behält den Inhaber, mit dem sie versiegelt wurde; eine spätere
  Adressänderung betrifft nur spätere Rechnungen.

Beide gehen in den Digest der Rechnung ein, daher erkennt die Nachberechnung eine
geänderte Adresse wie einen geänderten Betrag.

## Bereits gezahlte Abschläge {#instalments-already-paid}

Die Summen führen jede erhaltene Zahlung mit ihrem Tag auf, und die darin enthaltene
Umsatzsteuer, wo eine Rechnung über den Abschlag sie ausgewiesen hat (`tax` an der
Zahlung): Die Schlussrechnung zieht den Abschlag und seine Steuer ab [UStG § 14 Abs. 5
Satz 2]. Was eine Rechnung von einer Zahlung offen lässt, geht ohne Steuer auf die nächste
Rechnung, sodass keine Steuer doppelt ausgewiesen wird.

Die E-Rechnung trägt ihre Summe als vorausbezahlten Betrag (BT-113) und nennt jede
einzeln in einer Rechnungsbemerkung (BT-22), denn XRechnung erlaubt nur eine Bemerkung
(`PEPPOL-EN16931-R002`).

## Korrekturen und nicht steuerbare Beträge {#corrections-and-charges-not-subject-to-vat}

- **Eine Korrektur nennt die Rechnung, die sie korrigiert.** Trägt eine Rechnung die
  Korrektur einer Position, die eine frühere Rechnung trug, nennt sie diese mit Nummer
  und Ausstellungsdatum: unter der Überschrift von HTML und PDF („Korrigiert Rechnung
  R-2026-000012 vom 31.12.2026.“) und in der E-Rechnung als Referenz auf die vorausgegangene
  Rechnung (BG-3: BT-25, BT-26). Die Referenz ist Teil der versiegelten Rechnung und ihres
  Digests. CII erlaubt eine vorausgegangene Rechnung, daher trägt eine Rechnung, die
  mehrere korrigiert, dort die erste und alle in UBL sowie in den Dokumenten, die ein
  Mensch liest.
- **Nicht steuerbare Beträge stehen für sich.** Eine „Aufstellung nicht steuerbarer
  Beträge“ trägt nur Positionen der Kategorie `O`, eine einzige Steueraufschlüsselung `O`
  mit dem Grund, keinen Steuersatz an einer Position und keine USt-IdNr. von Verkäufer
  oder Käufer [EN 16931 BR-O-02, BR-O-05, BR-O-10]. Ohne USt-IdNr. nennt sie den Verkäufer
  über seinen Registereintrag (BT-30), den das Profil des Gläubigers dann braucht. Sie ist
  keine Rechnung über eine Leistung, daher benennen HTML, PDF und Benachrichtigung sie als
  das, was sie ist, und zeigen „Nicht umsatzsteuerbar“ statt Umsatzsteuer.

## Die E-Rechnung {#the-e-invoice}

Die E-Rechnung folgt EN 16931. konto erzeugt sie aus demselben `billing`-Dokument, aus dem
es die Rechnung zusammengesetzt hat, über das Crate `en16931`, und prüft sie vor dem
Schreiben gegen jede Regel ihres Profils:

- **XRechnung 3.0**, die deutsche CIUS, wenn der Käufer eine elektronische Adresse hat:
  eine PEPPOL-Teilnehmerkennung, die E-Mail-Adresse, an die Rechnungen gehen, oder die
  Leitweg-ID eines öffentlichen Auftraggebers (Schema `0204`).
- **EN 16931** selbst für einen Haushalt, der seine Rechnungen per Post erhält. XRechnung
  verlangt die elektronische Adresse des Käufers (`PEPPOL-EN16931-R010`), die ein solcher
  Haushalt nicht angegeben hat.

Eine Rechnung, die eine Regel verletzt, wird nicht geschrieben; die Ablehnung
(`einvoice_rejected`) nennt jede Regel, etwa `BR-AE-02` für Reverse Charge ohne USt-IdNr.
des Käufers. Der Download heißt `R-2027-000001-xrechnung.xml` oder
`R-2027-000001-en16931.xml`.

| Feld | Wert |
|---|---|
| Spezifikation (BT-24) | `urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0` oder `urn:cen.eu:en16931:2017` |
| Geschäftsprozess (BT-23) | der Peppol-Abrechnungsprozess (XRechnung) |
| Elektronische Adresse des Käufers (BT-49) | die PEPPOL-Teilnehmerkennung mit ihrem EAS-Schema, sonst die E-Mail-Adresse, sonst die Leitweg-ID |
| Befreiung (BT-120, BT-121) | bei einer steuerbefreiten oder Reverse-Charge-Position: ihr Grund, ihr VATEX-Code oder beides |
| Käuferreferenz (BT-10) | die Leitweg-ID eines öffentlichen Auftraggebers, sonst das Vertragskonto |
| Zahlungsart | 59 SEPA-Lastschrift mit Mandat und Gläubiger-ID oder 58 Überweisung |
| Positionszeitraum (BG-26) | der Leistungszeitraum der Position, wenn er im Rechnungszeitraum liegt |
| Objektkennung der Position (BT-128) | der Vertrag, unter dem die Position bewertet wurde |
| Artikelnummer des Verkäufers (BT-155) | das Produkt des Erzeugers |
| Positionsbemerkung (BT-127) | die Sparte, die Art der Korrektur und die korrigierte Rechnung sowie der Leistungszeitraum einer Position außerhalb des Rechnungszeitraums; höchstens 512 Zeichen |

Jede Position sagt daher ohne das PDF daneben, was sie abrechnet: „Strom aus dem Netz: Neu
berechnet zu Rechnung N-2026-000001 vom 05.11.2026; Leistungszeitraum 01.10.2026 bis
31.10.2026“. Ein Positionszeitraum muss im Rechnungszeitraum liegen (`PEPPOL-EN16931-R110`,
`R111`), daher trägt eine Korrektur eines früheren Monats ihren Zeitraum in der Bemerkung.

Jede Rechnung nennt die E-Rechnung, die sie trägt, im HTML, im PDF und in `GET
/v1/bills/{number}` (`einvoice`): „E-Rechnung nach XRechnung 3.0 (EN 16931), als XML in CII
und UBL; in der PDF eingebettet (ZUGFeRD).“

Zwischen Unternehmen in Deutschland muss eine Rechnung eine elektronische Rechnung in
einem strukturierten Format sein [UStG § 14 Abs. 2 Satz 2 Nr. 1]; XRechnung ist eines.

## Das PDF {#the-pdf}

Eine Datei für Menschen und Maschinen:

- **PDF/A-3b**, damit es für die Aufbewahrungsfrist archiviert werden kann;
- **PDF/UA-1**, getaggt, mit gesetzter Dokumentsprache, damit Screenreader es in der
  richtigen Reihenfolge vorlesen;
- **ZUGFeRD**: Die geprüfte E-Rechnung ist eingebettet, als `xrechnung.xml` (Profil
  XRECHNUNG) oder `factur-x.xml` (Profil EN 16931), sodass Buchhaltungssoftware und auch
  der eigene Assistent eines Haushalts die Rechnung exakt lesen;
- ein **GiroCode** (EPC-QR), wenn der Kunde per Überweisung zahlt: Name, IBAN, Betrag und
  Rechnungsnummer für die Banking-App. Eine Lastschrift oder ein Guthaben erhält keinen.

Das PDF wird von Typst in einer Sandbox gesetzt, die nur ihre Vorlage und die Rechnung als
Daten sieht, daher wird kein Text eines Erzeugers je als Markup ausgewertet. Dieselbe
Rechnung ergibt dieselben Bytes: Die Zeitstempel der Datei sind das Ausstellungsdatum.

## Die HTML-Rechnung {#the-html-bill}

Die Reihenfolge folgt dem, was ein Kunde zuerst fragt: wie viel, bis wann und wie es
bezahlt wird; dann, was sich geändert hat; dann die Sparten, Umsatzsteuer und Summen; und
wie man sie prüft. Sie enthält kein Skript, maskiert jeden Text, den sie nicht selbst
geschrieben hat, und funktioniert bei 320 px, hell und dunkel, mit erzwungenen Farben und
auf A4-Papier. kontod liefert sie mit einer Content-Security-Policy aus, die kein Skript,
keine fremde Ressource und kein Framing erlaubt.

## Auf der Kommandozeile {#on-the-command-line}

```sh
konto render rechnung.json -o rechnung.pdf        # or -f cii, ubl, html
```

Siehe [Kommandozeile](@/docs/cli.de.md).

## In Rust {#in-rust}

```rust
use konto_render::{Syntax, html, pdf, xrechnung};

let xml = xrechnung(&bill, Syntax::Cii)?;      // validated, or refused naming the rules
let file = pdf(&bill, Some(&change))?;         // PDF/A-3b + PDF/UA-1, e-invoice inside
let page = html(&bill, Some(&change));         // „Was hat sich geändert?“ included
```
