+++
title = "Erste Schritte"
description = "Starten Sie die konto-Sandbox mit Rechnungen für Haushalt und Energiegemeinschaft, prüfen Sie eine Rechnung im Browser und per Kommandozeile, testen Sie."
weight = 10

[extra]
seo_title = "Erste Schritte mit der Stadtwerke-Abrechnung"
topic = "Start here"
+++

Diese Seite bringt konto in wenigen Minuten auf Ihrem Rechner zum Laufen.

## Bevor Sie beginnen {#before-you-start}

Sie brauchen [Rust](https://rustup.rs) (das Repository legt die Toolchain fest), den
Befehlsausführer [`just`](https://just.systems) und Git. Für die Browser-Teile kommen das
Target `wasm32-unknown-unknown` (`rust-toolchain.toml` installiert es) und Node.js 26 oder
neuer hinzu. Docker brauchen Sie für die [Demo](@/docs/demo.de.md) und die Datenbanktests
auf PostgreSQL. `just doctor` sagt, was fehlt.

```sh
git clone https://github.com/hupe1980/konto
cd konto
```

## Die Kontoansicht ansehen {#see-the-account-screen}

```sh
just portal
```

Die Sandbox baut das Nachrechenmodul, startet kontod mit einer In-Memory-Datenbank,
versiegelt eine Dezember- und eine Januarrechnung für den Beispielhaushalt, eine
Glasfaserrechnung für Dezember von einem zweiten Unternehmen und zwei Monate einer
Energiegemeinschaft, lädt die Inhaberin ein und gibt einen Einladungslink, den
Einladungscode des zweiten Unternehmens und Links mit Lese-Token aus:

```text
konto Sandbox: Stadtwerke Musterstadt (VK-1000123, Dezember und Januar) und Musterstadt Glasfaser (GF-2000777, Dezember)

  Als Kundin:               http://localhost:8080/portal/#invitation=7K3M-Q2XW-…
  Dann „Konto eines weiteren Unternehmens hinzufügen“: 4HZD-…
  Als Kundenportal:         http://localhost:8080/portal/#token=token-of-portal&account=VK-1000123
  Energiegemeinschaft, jede Viertelstunde hergeleitet:
    Mitglied:               http://localhost:8080/portal/#token=token-of-portal&account=VK-4000101
    Anlage (Gutschrift):    http://localhost:8080/portal/#token=token-of-portal&account=VK-4000100
```

Öffnen Sie den ersten. Drücken Sie **Zugang einrichten** und bestätigen Sie mit
Fingerabdruck, Gesicht oder Geräte-PIN: Der Browser legt einen Passkey für `localhost` an,
und Sie sind angemeldet. Das Konto zeigt, was bis wann offen ist, die Januarrechnung mit
den Änderungen gegenüber Dezember und den Verlauf. Drücken Sie auf der Rechnung
**Rechnung nachrechnen**: Ihr Browser rechnet die Rechnung mit dem Code von konto nach und
antwortet „Stimmt auf den Cent.“ Darunter richtet **Bezahlen** eine SEPA-Lastschrift unter
dem Mandatstext ein, **Rechnungen erhalten** wechselt zwischen E-Mail und Post, und
**Zugang teilen** stellt einen Code für eine Vertrauensperson aus. Melden Sie sich ab und
wieder an: ein Tippen, kein Name, kein Passwort. Die anderen Links lesen kontod so, wie es
das Backend eines Betreibers tut, mit einem Lese-Token. Auf der Rechnung des
Gemeinschaftsmitglieds führt **Herleitung** eine Zeile bis zu ihren
[Viertelstunden](@/docs/evidence.de.md).

Die Sandbox lauscht nur auf 127.0.0.1 und läuft im Speicher; ihre Passkeys und ihre
Einladung enden mit ihr. Ihre Tokens sind Test-Tokens; verwenden Sie sie nirgends sonst.
Ist Port 8080 belegt, nimmt `KONTO_SANDBOX_PORT=8090 just portal` einen anderen.

## Eine Rechnung prüfen und rendern {#check-and-render-a-bill}

Die Kommandozeile `konto` prüft, rendert und vergleicht Rechnungen ohne Server:

```sh
cargo install konto                    # or, inside the repository: cargo run -p konto --
konto example > rechnung.json          # a sealed household bill
konto check rechnung.json              # Stimmt auf den Cent.
konto render rechnung.json -o rechnung.pdf        # PDF/A-3b and PDF/UA-1, e-invoice inside
konto render rechnung.json -f cii > rechnung.xml  # XRechnung 3.0 (or: ubl, html)
konto diff older.json newer.json       # Was hat sich geändert?
```

Jeder Befehl liest eine Datei oder `-` für stdin, also prüft sich eine Rechnung aus kontod
in einer Zeile: `curl -s … /v1/bills/R-2027-000001 | konto check -`. `konto check` endet
mit 0, wenn die Rechnung stimmt, und mit 1, wenn sie abweicht. Darauf können sich Skripte
und CI verlassen.

Die Eingaben stehen in `crates/konto-bill/tests/fixtures/household.json`: drei Abschnitte
(Strom, Breitband, Wasser), fünf Positionen und zwei monatliche Abschläge. Die Rechnung kommt
auf 187,71 € brutto, davon sind noch 27,71 € zu zahlen.

## Die Prüfungen ausführen {#run-the-checks}

```sh
just ci        # the gate: format, lint, purity, boundaries, tests, time budgets, WebAssembly, Kundenportal, site, licences, docs
just test-db   # kontod on PostgreSQL in Docker
just test-idp  # customer sign-in against Keycloak in Docker
just portal-check   # the Kundenportal in Chromium against the sandbox, with axe
```

`just ci` ist das Tor: Nichts ist fertig, bevor es durchläuft.

## Wie es weitergeht {#where-to-go-next}

| Sie möchten | Lesen Sie |
|---|---|
| verstehen, was konto führt und was es den Sparten-Engines überlässt | [So funktioniert konto](@/docs/how-konto-works.de.md) |
| das Container-Image mit einer Demo-Gemeinschaft starten | [Demo und Image](@/docs/demo.de.md) |
| kontod mit Ihrer eigenen Konfiguration betreiben | [kontod betreiben](@/docs/kontod.de.md) |
| Positionen aus Ihrem Abrechnungs- oder Bewertungssystem senden | [Positionen liefern](@/docs/charge-inbox.de.md) |
| Kunden ihre Kontoansicht geben | [Kundenportal](@/docs/portal.de.md) |
| Kunden mit Passkeys anmelden und ihr Konto teilen lassen | [Kundenanmeldung](@/docs/sign-in.de.md) |
| Kunden ein SEPA-Lastschriftmandat erteilen und E-Mail wählen lassen | [Zahlung und Versand](@/docs/self-service.de.md) |
| die Crates in Ihrem eigenen Rust-Programm nutzen | [Die Rust-Crates nutzen](@/docs/rust.de.md) |
