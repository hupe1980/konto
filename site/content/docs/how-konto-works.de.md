+++
title = "So funktioniert konto"
description = "Konten statt Verträge: was konto für jede Sparte führt, was es den Sparten-Engines überlässt und wie Crates und Dienst zusammenspielen, kurz für Sie erklärt."
weight = 20

[extra]
seo_title = "Ein Kundenkonto für alle Sparten: so geht es"
topic = "Start here"
+++

Ein deutsches Stadtwerk verkauft Strom, Gas, Wasser, Breitband und Laden, jede Sparte nach
eigenem Recht und meist in eigenem System. Der Kunde erwartet trotzdem ein Konto, eine
Rechnung und eine Lastschrift. konto ist dieses Konto.

## Konten statt Verträge {#accounts-not-contracts}

konto führt, was alle Sparten teilen:

- den Geschäftspartner, den Haushalt und die Lieferstelle;
- das Vertragskonto, das SEPA-Lastschriftmandat und die Zuordnung von Zahlungen;
- das Hauptbuch: Forderungen, Abschläge, Guthaben;
- die Rechnung, ihre Dokumente und ihren Versand;
- das Mahnwesen, bis zu einer *vorgeschlagenen* Sperrung, über die ein Mensch entscheidet.

Der Spartenvertrag, seine Bewertung und sein Recht bleiben in den **Engines**: Eine
Energie-Engine bewertet Strom nach dem Energiewirtschaftsgesetz, eine Telekommunikations-Engine
Breitband nach dem Telekommunikationsgesetz, eine Lade-Engine Ladevorgänge. Eine Engine
sendet konto bewertete Positionen und den Rechnungsabschnitt, den ihr Recht verlangt. konto
platziert diesen Abschnitt und ändert ihn nie. So muss es nie wissen, was eine
Konzessionsabgabe oder eine Sperrandrohung ist.

## Die Verträge zwischen Engine und konto {#the-contracts-between-engine-and-konto}

konto trifft die Engines nur über die Profile des Open Utility Stack:

| Profil | Richtung | Enthält |
|---|---|---|
| `rated-charge@1` | Engine → konto | eine bepreiste Zeile: Vertrag, Produkt, Leistungszeitraum mit Zeitzone, Nettobetrag, Menge und Einzelpreis, Umsatzsteuerkategorie, Satz und Befreiung, die korrigierte Zeile, Digest der Nachweise |
| `bill-section@1` | Engine → konto | je Vertrag: Titel des Abschnitts, die umgesetzten Normen, Pflichtangaben und -texte |
| `collection-terms@1` | Engine → konto | je Vertrag: Mindestrückstand, Ausschlüsse, Fristen, ob gesperrt wird, Spannen für Ratenpläne, Brieftexte, Rechtsgrundlage |
| `bill@1` | konto → alle | die versiegelte Rechnung mit ihrem Digest |
| `erasure@1` | konto → Engines | ein gelöschtes Konto mit jedem Engine-Vertrag, den es hatte |

Die veröffentlichten Crates kennen nur die eigenen Typen von konto; kontod bildet die Profile darauf ab.
Weil die Profile die einzige Kopplung sind, lässt sich jede Seite ersetzen: Ein Versorger kann sein bestehendes Abrechnungssystem behalten und dieselben Positionen senden.

## Die Bausteine {#the-pieces}

| Baustein | Aufgabe |
|---|---|
| `konto-core` | gemeinsames Vokabular: Kennungen, Zeiträume, deutsches Geld, Ablehnungen, der kanonische Digest, Prüfen und Bestätigen |
| `konto-bill` | stellt die Rechnung zusammen, versiegelt und rechnet sie nach; erklärt die Änderung zwischen zwei Rechnungen und eine Zeile bis zu ihren Viertelstunden |
| `konto-ledger` | die Bücher: offene Posten, Zahlungen, Zuordnung, der Kontoauszug, Ansprüche |
| `konto-collect` | wertet Mahnbedingungen aus, schlägt vor und entscheidet, plant Raten |
| `konto-render` | XRechnung, das PDF, die HTML-Rechnung und die Versandmitteilung |
| `konto-events`, `konto-service` | die Event-Typen von konto und der Rahmen für [einen eigenen Dienst](@/docs/build-a-service.de.md) |
| `konto` | die Kommandozeile: Rechnungen offline prüfen, rendern und vergleichen (`cargo install konto`) |
| `kontod` | der HTTP-Dienst: Mandanten, Persistenz, Rollen, Kundenanmeldung, der Positionseingang, Versand, Löschung und die auf die Typen von konto abgebildeten Profile |
| `web/` | das Kundenportal (React, Tailwind) und das Nachrechenmodul für den Browser |

Die Crates sind **pur**: keine Uhr, kein Netzwerk, keine Dateien, kein Zufall und keine
Gleitkommazahlen. Daten, Schlüssel und Kennungen kommen als Argumente herein. Das macht sie
deterministisch, auf den Cent testbar und portabel: `konto-core`, `konto-bill` und
`konto-collect` bauen für WebAssembly. So rechnet der Browser eine Rechnung mit dem Code
nach, der sie versiegelt hat.

## Ein Monat im Leben eines Kontos {#a-month-in-the-life-of-an-account}

1. Die Engines liefern ihre Positionen für Januar und ihre Abschnitte.
2. Ein Sachbearbeiter fordert eine Vorschau der nächsten Rechnung an, prüft und bestätigt
   sie. Das Bestätigen versiegelt die Rechnung mit der nächsten Nummer, bucht sie, nimmt
   ihre Positionen aus dem Eingang und reiht ihren Versand ein, in einer Transaktion.
3. Der Kurier sendet das PDF mit der E-Rechnung darin per E-Mail oder Post.
4. Zahlungen gehen ein und werden den offenen Posten in der gesetzlichen Reihenfolge
   zugeordnet.
5. Gerät ein Vertrag in Rückstand, bewertet konto ihn nach den Bedingungen der Engine:
   eine Erinnerung, eine Androhung, ein Vorschlag, ein Plan. Über eine Sperrung entscheidet
   ein Mensch, ausgeführt wird sie von der Engine.

## Prüfen, dann bestätigen {#review-then-confirm}

Jede Aktion mit finanzieller oder rechtlicher Wirkung besteht aus zwei Aufrufen.
**Prüfen** (Review) berechnet die Wirkung, ohne sie auszuführen, und bindet sie mit
HMAC-SHA-256 unter dem Schlüssel der Installation an den Handelnden, die Aktion, die
Anfrage, die Revision jeder gelesenen Eingabe und das Ergebnis. **Bestätigen** (Confirm)
rechnet neu und nimmt nur an, wenn die Prüfung von dieser Installation stammt, noch nicht
verwendet wurde und sich nichts Gelesenes geändert hat. Sonst ist sie veraltet, und der
Aufrufer prüft erneut. Dasselbe Primitiv trägt die Vorschau eines Sachbearbeiters, die
Kontrollseite eines Kunden vor dem Absenden und die Quittung.

## Geld ist exakt {#money-is-exact}

Beträge sind Dezimalzahlen, nie binäre Gleitkommazahlen, und reisen in JSON als Strings
(`"27.71"`). Eine JSON-Zahl für Geld wird abgelehnt. Die Umsatzsteuer wird einmal je
Steuergruppe ermittelt, und jeder Betrag wird einmal gerundet, kaufmännisch (halb von null
weg), durch das Crate `billing`.
