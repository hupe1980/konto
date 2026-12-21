+++
title = "Kundenportal"
description = "Das Kundenportal von konto in React und Tailwind: Konten jedes Unternehmens, selbst nachrechnende Rechnungen, Teilen, Mandat und Versand. So betreiben Sie es."
weight = 90

[extra]
seo_title = "Kundenportal für Stadtwerke in React"
topic = "Embed and integrate"
+++

Das Kundenportal beantwortet die Fragen eines Kunden in der Reihenfolge, in der er sie
stellt: was bis wann offen ist, bei welchem Unternehmen und wie es bezahlt wird; was sich
gegenüber der letzten Rechnung geändert hat; was auf dem Konto geschehen ist. Ein Inhaber
teilt außerdem das Konto, erteilt ein SEPA-Lastschriftmandat und wählt E-Mail oder Post.
Es ist eine React-19-Anwendung, gestaltet mit Tailwind 4 im Design des Open Utility Stack,
wie die anderen Oberflächen des Open Utility Stack. Seine Rechnung sehen Sie auf der
[Startseite](@/_index.de.md), das ganze Portal in der Sandbox (`just portal`).

## Starten {#run-it}

```sh
just portal            # builds web/ and the recompute module, starts the sandbox
```

Die Sandbox gibt einen Einladungslink, den Einladungscode eines zweiten Unternehmens und
einen Link mit Lese-Token aus. Ihr Demo-Login (`/demo-login`) spielt den Anbieter des
Betreibers, sodass „Weiter mit Demo-Login“ die ganze Anmeldung beim Anbieter offline
durchläuft. Um mit Hot Reload an den Oberflächen zu arbeiten, starten Sie die Sandbox und
in `web/` `npm run dev`: Vite leitet `/v1` an sie weiter. Passkeys sind an den Origin der
Sandbox gebunden; melden Sie sich also unter `http://localhost:8080/portal/` an und nutzen
Sie den Dev-Server mit einem `#token=`-Link. `KONTO_SANDBOX_PORT` wählt einen anderen Port.

## Ausliefern {#serve-it}

kontod liefert das Portal selbst aus, wenn `KONTO_PORTAL` sein Verzeichnis nennt, wie im
[Container-Image](@/docs/demo.de.md#the-image): unter `/portal/`, und aus diesem Verzeichnis
nur die Seiten, das Modul und die Assets des Builds. Seine Seite bekommt dann eine strengere
Richtlinie als die unten: bei jedem Laden eine neue Nonce mit `'strict-dynamic'`, und
Trusted Types ([Seiten und Header](@/docs/security.de.md#pages-and-headers)).

Oder Sie liefern es selbst aus. `npm run build` in `web/` schreibt `web/dist/`:
`index.html`, `demo.html` (die Seite, die diese Website einbettet; lassen Sie sie weg) und
gehashte Dateien unter `assets/`. Legen Sie sie auf den Anmelde-Origin
(`KONTO_SIGNIN_ORIGIN`) neben `/v1` von kontod, zum Beispiel hinter Ihren Reverse Proxy,
mit dem Nachrechenmodul neben `index.html`:

```text
https://kunden.stadtwerke-musterstadt.example/          → web/dist/index.html
https://kunden.stadtwerke-musterstadt.example/assets/…  → web/dist/assets/
https://kunden.stadtwerke-musterstadt.example/konto_wasm.wasm
https://kunden.stadtwerke-musterstadt.example/v1/…      → kontod
```

Der Build braucht kein Inline-Skript und keinen Inline-Stil. Senden Sie mindestens diese
Richtlinie:

```text
Content-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self';
  img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none';
  form-action 'none'
```

Das Portal liest kontod als angemeldeter Kunde: Die Sitzung ist ein HttpOnly-Cookie, das
kein Skript lesen kann. Mit `#token=…&account=…` liest es stattdessen ein Konto mit einem
Token der Rolle `portal`, wie es das Backend eines Betreibers tut; dann ändert es nichts.

## Pflichttexte {#legal-texts}

Jede Seite endet mit dem Impressum [DDG § 5 Abs. 1], der Datenschutzerklärung
[DSGVO Art. 13] und der Erklärung zur Barrierefreiheit [BFSG § 14 Abs. 1, Anlage 3] des
Betreibers; jeder Text öffnet sich in einem Dialog. kontod liefert sie unter `GET /v1/legal`
aus dem Verzeichnis, das `KONTO_LEGAL` nennt:

```text
impressum.txt         das Impressum
datenschutz.txt       die Datenschutzerklärung
barrierefreiheit.txt  die Erklärung zur Barrierefreiheit
```

Einfacher UTF-8-Text, je höchstens 64 KiB, gezeigt wie geschrieben, mit seinen
Zeilenumbrüchen. Nach der Erklärung zur Barrierefreiheit folgt die
Marktüberwachungsbehörde, an die sich Kunden wenden können, die MLBF
[BFSG Anlage 3 Nr. 1]. konto schreibt keinen dieser Texte:
Was darin stehen muss, hängt vom Betreiber ab. Ein fehlender Text wird weggelassen, und
`/readyz` warnt, solange das Portal ausgeliefert wird. Die Demo bringt erfundene Texte in
`deploy/demo/legal/` mit.

## Was es zeigt {#what-it-shows}

| Ansicht | Aufgabe |
|---|---|
| Anmelden | zuerst „Weiter mit {Login}“, wo der Login des Betreibers konfiguriert ist, dann „Mit Passkey anmelden“; mit einem Einladungscode oder einem `#invitation=`-Link (der die Adresszeile sofort verlässt) verknüpft es den Login oder richtet einen Passkey ein; eine abgelehnte oder abgebrochene Rückkehr zeigt ihre deutsche Meldung |
| Ihre Konten | jedes Konto bei jedem Unternehmen, nach Unternehmen gruppiert: was offen ist, bis wann, wie es bezahlt wird; fügt die Einladung eines weiteren Unternehmens hinzu ([mehrere Unternehmen](@/docs/several-creditors.de.md)) |
| Ihr Konto | was offen ist, angeführt von einem Hinweis, wenn es einen gibt (Tag und maskierte IBAN einer bestätigten Lastschrift; eine Rücklastschrift, kritisch, mit der Überweisung, die sie ausgleicht), die letzte Rechnung, „Was hat sich geändert?“ und der Verlauf; eine Rechnung im Verlauf öffnet sich daneben |
| Rechnung, Gutschrift | Betrag und Fälligkeit zuerst, „Rechnung nachrechnen“ im Browser, PDF und E-Rechnung, Abschnitte und Summen mit jedem abgezogenen Abschlag; eine Gutschrift aus Sicht des Erzeugers |
| Herleitung | auf einer Zeile mit [Nachweisen](@/docs/evidence.de.md): die Regel, die Tage als Kalender, die Viertelstunden eines Tages mit dem, woraus sie berechnet wurden; bei einer Korrektur vorher und jetzt |
| Bezahlen, Rechnungen erhalten | für den Inhaber: ein SEPA-Lastschriftmandat unter seinem Text oder Überweisung, und warum eine Rücklastschrift das Mandat beendet hat ([Rücklastschriften](@/docs/bank.de.md#returns)); E-Mail mit Zustimmung oder Post ([Zahlung und Versand](@/docs/self-service.de.md)) |
| Zugang teilen | für den Inhaber: lesend bis zu einem Datum teilen, sehen, wer Zugang hat, widerrufen ([Anmeldung](@/docs/sign-in.de.md)) |
| Arbeitsplatz | für Mitarbeitende statt der Konten: Suche, die Arbeitsliste mit ihren Aktionen, ein Konto wie die Kundin es sieht mit „Kunden einladen“, Kollegen ([Arbeitsplatz](@/docs/desk.de.md)) |

Ein Browser ohne Passkeys sieht einen deutschen Hinweis statt einer Schaltfläche, die
nicht funktionieren kann, und den Login des Betreibers, wo es einen gibt. Die JSON-Formen
von WebAuthn (`PublicKeyCredential.parseCreationOptionsFromJSON`, `toJSON()`) gibt es ab
Chrome 129, Safari 18 und Firefox 119.

## Gestaltung {#theme}

Farben, Flächen, Status, Fokus, Symbole und Bewegung sind das Design des Stack
(`web/src/design/stack.css` und `Icon.tsx`, wörtlich kopiert mit ihrem Stempel;
`npm run drift` meldet, wenn sich die des Stack ändern). Jede Farbe ist ein
`light-dark()`-Paar, sodass das Portal dem Erscheinungsbild des Systems folgt; erhöhter
Kontrast und reduzierte Bewegung werden beachtet. Ein Status ist immer Wort, Symbol und
Tönung, nie Farbe allein, und jeder zugängliche Name kommt aus einem Katalog
(`web/src/words.ts`). konto ergänzt in `web/src/design/tokens.css` eine Lesegröße für
Kunden und die Größen für Beträge. Ihre Marke ist der eine Akzent:

```css
:root { --accent: light-dark(#c4161c, #ff8a82); }
```

## Gebaut, um geprüft zu werden {#built-to-be-checked}

`npm run check` in `web/` (und `just web`) führt aus:

- die Typen (TypeScript, strict) und Biome;
- die Schutzregeln: kein `dangerouslySetInnerHTML`, `innerHTML`, `eval` oder
  `new Function` im Quelltext, jede Abhängigkeit in exakter Version, zur Laufzeit nichts
  außer React;
- Vitest mit Testing Library: Geld und Daten, Markup als Text angezeigt, die Kontoliste,
  die Herleitung;
- den Build und sein Budget: JavaScript und CSS des Portals unter 96 KB gzip-komprimiert
  (etwa 85 KB, das meiste davon React);
- die Design-Prüfung: keine rohe Farbe, Dauer oder Schriftgröße außerhalb der Skala und
  kein `aria-label` außerhalb des Katalogs;
- die Abweichung vom Design des Stack.

Jede Komponente steht in jedem Status und in ihren Zuständen Laden, Leer und Fehler auf
einer Seite: das Portal mit `?gallery` öffnen (`&theme=light` oder `dark`).
`just portal-check` prüft sie mit axe in hell und dunkel, jeweils mit normalem und
erhöhtem Kontrast.

`just portal-check` führt jeden Ablauf in Chromium gegen die Sandbox mit Playwright aus:
ein virtueller Authenticator als Telefon des Kunden, die Content-Security-Policy der
Sandbox, axe mit WCAG 2.2 AA auf jeder Ansicht und kein Konsolenfehler.
