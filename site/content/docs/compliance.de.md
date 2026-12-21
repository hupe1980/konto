+++
title = "Rechtliche Anforderungen"
description = "Welche deutschen Vorgaben konto für Rechnung, E-Rechnung, elektronischen Versand, Zahlungszuordnung, Archiv und Barrierefreiheit umsetzt, mit Primärquelle."
weight = 120

[extra]
seo_title = "Rechnungsrecht und E-Rechnungspflicht in konto"
topic = "Reference"
+++

konto setzt die Regeln um, die alle Sparten teilen. Das Spartenrecht (was eine Energie-
oder Telekommunikationsrechnung enthalten muss, wann eine Belieferung gesperrt werden darf)
bleibt bei den Engines. Sie senden es als Rechnungsabschnitte und Mahnbedingungen. Jedes
Zitat nennt den Paragraphen des veröffentlichten Gesetzes; die Texte stehen unter
[gesetze-im-internet.de](https://www.gesetze-im-internet.de).

Diese Seite beschreibt, was die Software tut. Sie ist keine Rechtsberatung.

## Rechnungen {#invoices}

| Anforderung | Quelle | konto |
|---|---|---|
| Vollständiger Name und Anschrift von leistendem Unternehmer und Leistungsempfänger | [UStG § 14 Abs. 4 Satz 1 Nr. 1] | Verkäufer aus der Konfiguration des Betreibers, Käufer als Inhaber des Kontos; beide im Digest der Rechnung |
| Steuernummer oder USt-IdNr. des leistenden Unternehmers | [UStG § 14 Abs. 4 Satz 1 Nr. 2] | ohne sie abgelehnt |
| Eine einmalige, fortlaufende Rechnungsnummer | [UStG § 14 Abs. 4 Satz 1 Nr. 4] | eine lückenlose Folge je Gläubiger; eine Nummer, die nicht die nächste ist, wird abgelehnt |
| Die Steuer ist Teil dessen, was der Empfänger zahlt, und die Rechnung weist sie je Steuersatz aus | [UStG § 10 Abs. 1 Satz 2], [UStG § 14 Abs. 4 Satz 1 Nr. 7, 8] | die Umsatzsteuer in einem [Endpreis](@/docs/charge-inbox.de.md#prices-that-include-vat) wird herausgerechnet, nie aufgeschlagen |
| Elektronische Rechnung in strukturiertem Format zwischen Unternehmen im Inland | [UStG § 14 Abs. 2 Satz 2 Nr. 1] | XRechnung 3.0 (EN 16931) in CII oder UBL, vor dem Schreiben validiert und in jedes PDF eingebettet |
| Übergang: Papier oder andere Formate bis 31.12.2026 zulässig, bei einem Vorjahresumsatz bis 800.000 € bis 31.12.2027 | [UStG § 27 Abs. 38] | dieselbe E-Rechnung für jede Rechnung, daher ist keine Umstellung nötig |
| Eine Endrechnung zieht die vereinnahmten Abschläge und die Steuer darauf ab, soweit Rechnungen sie ausgewiesen haben | [UStG § 14 Abs. 5 Satz 2] | jede Zahlung mit Tag und Steuer in HTML, PDF und E-Rechnung aufgeführt |

## Versand {#delivery}

| Anforderung | Quelle | konto |
|---|---|---|
| Der elektronische Versand einer Rechnung braucht die Zustimmung des Empfängers, außer die B2B-Pflicht greift | [UStG § 14 Abs. 1 Satz 5] | E-Mail nur mit erfasstem Zustimmungsdatum; Standard ist die Post |
| Energielieferanten bieten die unentgeltliche elektronische Übermittlung von Rechnungen an, Papier mindestens einmal jährlich | [EnWG § 40b Abs. 1 Satz 2 Nr. 2, 3] | ein Versandweg je Inhaber; das Angebot macht die Engine |

## Zahlungen {#payments}

| Anforderung | Quelle | konto |
|---|---|---|
| Eine Zahlung tilgt die Schuld, die der Schuldner bestimmt; sonst die fällige, die mit der geringeren Sicherheit, die lästigere, die ältere, gleiche Schulden anteilig | [BGB § 366 Abs. 1, 2] | Zuordnung: Bestimmtes zuerst, von Hand oder über die [Zahlungsreferenz](@/docs/bank.de.md#payments-for-one-contract) eines Vertrags, Fälliges vor nicht Fälligem, Älteres zuerst, gleiche Daten anteilig |
| Eine Teilzahlung auf eine Telekommunikationsrechnung wird anteilig auf ihre Leistungen verteilt | [TKG § 62 Abs. 3] | erfüllt durch den anteiligen Schritt derselben Reihenfolge |

## Gemessene Mengen {#metered-quantities}

| Anforderung | Quelle | konto |
|---|---|---|
| Die am Ende der Sommerzeit doppelte Stunde heißt 2A und 2B | [SoZV § 2 Abs. 2] | die [Viertelstunden](@/docs/evidence.de.md) dieses Tages sind so bezeichnet |

## Archivierung und Barrierefreiheit {#archiving-and-accessibility}

| Anforderung | Quelle | konto |
|---|---|---|
| Buchungsbelege werden 8 Jahre aufbewahrt, Bücher 10 | [AO § 147 Abs. 3], [HGB § 257 Abs. 4] | das PDF ist PDF/A-3b; Rechnungen werden mit ihrem Digest gespeichert |
| Barrierefreiheit von Dienstleistungen für Verbraucher im elektronischen Geschäftsverkehr und in der Telekommunikation | [BFSG § 1 Abs. 3], [BFSG § 2 Nr. 26] | ein mit axe auf WCAG 2.2 AA geprüftes Kundenportal, eine getaggte Rechnung als PDF/UA-1, eine HTML-Rechnung ohne Skript |

## Was bei den Engines bleibt {#left-to-the-engines}

Was die Rechnung einer Sparte enthalten muss, etwa den Vorjahresvergleich bei Energie, die
Schlichtungsstelle oder den Einzelverbindungsnachweis, kommt von der Engine als ihr
Rechnungsabschnitt. Wann und wie eine Belieferung gesperrt werden darf, kommt als ihre
Mahnbedingungen; die Sperrung selbst nimmt die Engine vor.
