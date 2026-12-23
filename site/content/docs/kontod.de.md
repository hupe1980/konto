+++
title = "kontod betreiben"
description = "Konfigurieren und betreiben Sie kontod: Datenbank, Prüfschlüssel, Tokens und Rollen, Rechnungsprofil des Gläubigers, Mandanten und Persistenz der Buchungen."
weight = 70

[extra]
seo_title = "kontod betreiben: Konfiguration, Tokens und Rollen"
topic = "Run kontod"
+++

kontod ist konto als HTTP-Dienst: die Rechnung, ihre Dokumente und ihr Versand, das Nebenbuch,
das Mahnwesen und die Kontoansicht, für einen oder mehrere Gläubiger.

## Konfigurieren {#configure}

kontod liest seine Konfiguration aus der Umgebung und verweigert den Start mit einer deutschen
Meldung, wenn etwas fehlt oder ungültig ist.

| Variable | Bedeutung |
|---|---|
| `KONTO_DATABASE_URL` | `sqlite://konto.db?mode=rwc` für die Entwicklung, `postgres://…` in Produktion |
| `KONTO_REVIEW_KEY` | 32 Bytes als 64 Hex-Zeichen; signiert jede Prüfung |
| `KONTO_TOKENS` | JSON-Liste von `{sha256, creditor, actor, role?, engine?}`; konfiguriert wird nur der SHA-256 jedes Tokens; mit `engine` (`mako`) darf ein Erzeuger die Aufträge dieser Engine abholen |
| `KONTO_CREDITORS` | JSON-Map vom Gläubiger auf sein Rechnungsprofil, so wie Rechnungen es zeigen |
| `KONTO_BIND` | Listen-Adresse, Standard `127.0.0.1:8080` |
| `KONTO_YEARS` | die Jahre, die neue Bücher abdecken, Standard `2026-2030` |
| `KONTO_PRENOTIFICATION_DAYS` | wie viele Tage vor dem Einzugstag eine Rechnung gestellt sein muss, damit ein [Lastschriftlauf](@/docs/bank.de.md#direct-debit-runs) sie einzieht, 1 bis 60, Standard 14 |
| `KONTO_SIGNIN_ORIGIN` | der Origin, an dem sich Kunden anmelden, `https://…` (`http://localhost` für die Entwicklung); ohne ihn ist die Kundenanmeldung aus |
| `KONTO_SIGNIN_NAME` | der Name, den der Passkey-Dialog zeigt, Standard „Kundenkonto“ |
| `KONTO_SIGNIN_CREDITORS` | die Gläubiger, deren Kunden sich dort anmelden, kommagetrennt; bei mehreren Gläubigern Pflicht (siehe [mehrere Unternehmen](@/docs/several-creditors.de.md)) |
| `KONTO_SIGNIN_OIDC_ISSUER` | der OpenID-Connect-Provider des Betreibers, `https://…`; Kunden [melden sich mit ihrem Kunden-Login an](@/docs/sign-in.de.md#sign-in-with-your-customer-login) |
| `KONTO_SIGNIN_OIDC_CLIENT_ID`, `KONTO_SIGNIN_OIDC_CLIENT_SECRET` | kontos vertraulicher Client beim Provider; mit dem Issuer Pflicht |
| `KONTO_SIGNIN_OIDC_NAME` | wie das Portal den Login nennt, Standard „Kunden-Login“ |
| `KONTO_PUBLIC_URL` | wo kontod erreichbar ist, etwa `https://konto.example`: die `source` seiner [Events](@/docs/subscribe.de.md) und die Adresse, an der Engines eine Löschung bestätigen; mit Abonnenten Pflicht |
| `KONTO_SECURITY_TXT` | die signierte [security.txt](@/docs/security.de.md#security-txt) des Betreibers, Byte für Byte unter `/.well-known/security.txt` ausgeliefert |
| `KONTO_LEGAL` | ein Verzeichnis mit `impressum.txt`, `datenschutz.txt` und `barrierefreiheit.txt`, den [Pflichttexten](@/docs/portal.de.md#legal-texts), die das Kundenportal zeigt |
| `KONTO_HSTS` | was `Strict-Transport-Security` seinem Jahr hinzufügt: `includeSubDomains` oder `includeSubDomains, preload`; nur mit einer `https://`-Adresse gesendet |
| `KONTO_SENDERS` | JSON-Liste der Engines, deren [signierte Events](@/docs/events.de.md) kontod annimmt: `{name, creditor, engine, source, keys}`, `source` eine https-URL oder eine URN, `keys` ein oder zwei `whsec_`-Schlüssel mit 24 bis 64 Bytes |
| `KONTO_SUBSCRIBERS` | JSON-Liste der Ziele, an die kontod [seine Events pusht](@/docs/subscribe.de.md#have-them-pushed): `{name, creditor, engine?, url, keys, filter?}`, `url` https (http nur zu diesem Rechner) |
| `KONTO_LEDGER` | JSON-Map vom Gläubiger darauf, wo seine Buchungen im [Hauptbuch](@/docs/general-ledger.de.md#map-the-accounts) landen: `{receivables, transit, revenue, expense, vat, accounts_compute_no_tax, datev?}`; `datev` schaltet die [DATEV-Stapel](@/docs/general-ledger.de.md#datev) ein; ohne die Variable ist das Hauptbuch aus |
| `KONTO_OPS_BIND` | der Betriebs-Listener, Standard `127.0.0.1:9090` |
| `RUST_LOG` | welche Logs nach stderr gehen, Standard `info` (z. B. `kontod=debug,warn`) |
| `LOG_FORMAT` | `text` (Standard) oder `json`, ein Objekt je Zeile für einen Log-Sammler |
| `KONTO_PORTAL` | das Verzeichnis des gebauten [Kundenportals](@/docs/portal.de.md#serve-it); kontod liefert es dann unter `/portal/` aus |
| `KONTO_ENVIRONMENT`, `KONTO_CLOCK` | [Entwicklungsmodus und seine Uhr](@/docs/demo.de.md#the-clock); in Produktion beide nicht setzen |

```sh
export KONTO_DATABASE_URL='sqlite://konto.db?mode=rwc'
export KONTO_REVIEW_KEY="$(openssl rand -hex 32)"
TOKEN="$(openssl rand -hex 24)"
hash() { printf %s "$1" | shasum -a 256 | cut -d' ' -f1; }
export KONTO_TOKENS="[{\"sha256\":\"$(hash "$TOKEN")\",\"creditor\":\"stadtwerke-musterstadt\",\"actor\":\"clerk:anna\"}]"
V=crates/konto-bill/tests/fixtures/household.json
export KONTO_CREDITORS="{\"stadtwerke-musterstadt\":$(jq -c .request.seller $V)}"
cargo run -p kontod
```

Jede Variable kann stattdessen aus einer Datei kommen: `KONTO_TOKENS_FILE=/run/secrets/tokens`
liest `KONTO_TOKENS` daraus, für Docker- und Kubernetes-Secrets. Beides zu setzen wird abgelehnt.

## Probes und Metriken {#probes-and-metrics}

Der Betriebs-Listener (`KONTO_OPS_BIND`) ist von der API getrennt, damit Probes und Metriken
nie öffentlich sind. `GET /livez` antwortet, solange der Prozess läuft; `GET /readyz` antwortet
mit 200, solange die Datenbank antwortet, sonst mit 503 und `Retry-After`, ohne Details
(der Grund steht im Log). Ein bereiter kontod ergänzt je eine Zeile `Warnung:` für das, was
der Betreiber beheben muss, ihn aber nicht aufhält: eine security.txt, die fehlt, die Prüfung
nicht besteht, abgelaufen ist oder in 30 Tagen abläuft, oder ein fehlender Pflichttext,
solange das Portal ausgeliefert wird. `GET /metrics` liefert OpenMetrics-Text:

| Metrik | |
|---|---|
| `konto_outbox_head` | die Position des neuesten geschriebenen Events |
| `konto_events_delivered_total` | an Abonnenten gepushte Events |
| `konto_delivery_failures_total` | fehlgeschlagene Push-Versuche |
| `konto_subscriber_lag{subscriber}` | Events, die ein Abonnent noch nicht erhalten hat |

Kein Label nennt einen Kunden, ein Konto oder eine Person. `kontod healthcheck` fragt `/readyz`
ab und endet mit 0, wenn kontod bereit ist, für einen Container ohne Shell. `GET /health` auf
der API antwortet, solange der Prozess läuft, für einen Load Balancer.

`GET /.well-known/security.txt` liefert die eigene, signierte Datei des Betreibers; wie sie
entworfen und signiert wird, steht unter [security.txt](@/docs/security.de.md#security-txt).

## Tokens und Rollen {#tokens-and-roles}

Ein Bearer-Token nennt genau einen Gläubiger, einen Akteur und eine Rolle. Die
[Autorisierungsrichtlinie](@/docs/security.de.md#who-may-do-what) entscheidet jede Anfrage,
bevor ihr Body gelesen wird. Ein Aufrufer erfährt also nichts über die Regeln einer Route, die
er nicht nutzen darf.

| Rolle | Darf |
|---|---|
| `clerk` (Standard) | alles für seinen Gläubiger; ein Auszahlungskonto zu verifizieren braucht einen zweiten Sachbearbeiter |
| `producer` | Positionen mit ihren [Nachweisen](@/docs/evidence.de.md) und Abschnitten liefern, den [Inhaber](@/docs/delivery.de.md#how-a-holder-receives-bills) seiner Verträge melden, eine explizite Rechnungsanfrage in der Vorschau ansehen, die Aufträge seiner Engine und die zugrunde liegenden Forderungen abholen, die Zuordnungen seiner Anlagen und die [Events](@/docs/subscribe.de.md) seiner Engine lesen |
| `courier` | Zustellungen auflisten, PDF und XRechnung einer Rechnung abrufen, Versand oder Fehlschlag melden |
| `portal` | Übersicht, Kontoauszug, Posten sowie JSON, Nachweise, HTML, PDF und XRechnung einer Rechnung lesen |
| `adapter` | [Lieferstellen](@/docs/collections.de.md#sites) Konten zuordnen und die Zuordnung widerrufen, sonst nichts |
| `subscriber` | die [Events](@/docs/subscribe.de.md) des Betreibers lesen, sonst nichts |
| `accounting` | [Übergaben](@/docs/general-ledger.de.md) an das Hauptbuch erstellen, lesen und melden, ihre DATEV-Stapel abrufen und den Monat lesen, sonst nichts |
| `bank` | der [Bankkanal](@/docs/ebicsd.de.md): Läufe aus dem Ausgang zur Bank bringen, ihre Übermittlung melden, die Dateien der Bank einliefern, sonst nichts |

Ein Kunde, der sich [mit einem Passkey anmeldet](@/docs/sign-in.de.md), erhält statt eines
Tokens eine Session mit der Rolle `customer`: dieselben Lesezugriffe, beschränkt auf die Konten
seiner aktuellen Freigaben, und seine eigenen Freigaben an andere. Kein Token kann diese Rolle
haben. Eine an den [Arbeitsplatz](@/docs/desk.de.md) eingeladene Kollegin meldet sich ebenso an
und handelt als `clerk`, in ihrem eigenen Namen.

Die [HTTP-API](@/docs/api.de.md) nennt die Rollen jeder Route. Eine Engine kann ihre Dokumente
auch als [signierte Events](@/docs/events.de.md) senden, statt diese Routen aufzurufen.

## Das Rechnungsprofil {#the-invoicing-profile}

`KONTO_CREDITORS` enthält je Gläubiger, was seine Rechnungen angeben: Name, Anschrift,
Steuernummer oder USt-IdNr., Kontakt, elektronische Adresse, IBAN, Gläubiger-Identifikationsnummer
und den Registereintrag (`register`, etwa `HRB 12345, Amtsgericht Musterstadt`). Eine Aufstellung
nicht umsatzsteuerbarer Entgelte trägt keine USt-IdNr. und nennt den Verkäufer daher über den
Registereintrag; ohne ihn wird sie abgelehnt. IBAN und Gläubiger-Identifikationsnummer werden
beim Start des Dienstes geprüft, und der Gläubiger jedes Tokens braucht ein Profil. Keine Route
kann es ändern, ein gestohlenes Token kann also keine Zahlungen umleiten.

## Mandanten {#tenancy}

Jeder Gläubiger ist ein Mandant mit eigenen Büchern, Nummernkreisen, Eingang und Zustellungen.
Eine Anfrage kann mit `?creditor=` den Gläubiger nennen, an den sie sich richtet; die
Mandantenregel der Richtlinie lehnt jeden Gläubiger außer dem eigenen des Aufrufers ab, und die
Handler lesen und schreiben nur den Gläubiger, den die Richtlinie erlaubt hat. Ein Konto eines
anderen Gläubigers antwortet genau wie eines, das es nicht gibt.

## Persistenz {#persistence}

kontod nutzt portables SQL über `sqlx`: SQLite für Entwicklung und Tests, PostgreSQL in
Produktion. Jede Buchung (Versiegeln, Zahlungseingang, Verrechnung) wird als Kommando zusammen
mit dem Journal-Head danach gespeichert und in einer Transaktion mit allem festgeschrieben, was
sie bewirkt: der Rechnung, dem Fortschritt des Nummernkreises, der verbrauchten Prüfung, den
Positionen, die sie aus dem Eingang nimmt, und der Zustellung der Rechnung. Scheitert der
Commit, werden die Bücher im Speicher aus der Datenbank neu aufgebaut.

Bei der ersten Nutzung werden die Bücher eines Gläubigers neu aufgebaut, indem seine Kommandos
durch dieselben reinen Funktionen wiedergegeben werden (Replay); jeder Journal-Head muss dem
gespeicherten entsprechen, sonst antwortet der Gläubiger mit `503 integrity_failure`. So wird ein
geändertes oder verlorenes Kommando gefunden. Die Heads sind einfache Digests: Wer einen Head
zusammen mit seinem Kommando umschreibt, wird nicht erkannt. Beschränken Sie den Schreibzugriff
auf die Datenbank entsprechend.

Mehrere Instanzen können eine Datenbank teilen: Die Position eines Kommandos ist sein
Primärschlüssel. Eine Instanz, deren Bücher zurückliegen, erhält einen Konflikt, baut neu auf
und kann es erneut versuchen.

## Upgrades {#upgrades}

Beim Start bringt kontod die Datenbank auf sein Schema, jede Migration in einer Transaktion mit
ihrem Eintrag in `schema_migrations`; gleichzeitig startende Instanzen sind sicher. Eine
Datenbank, deren Schema dieses kontod nicht fortführt (eine von vor der aktuellen Baseline oder
eine, die ein neueres kontod migriert hat), wird unverändert mit einer deutschen Meldung
abgelehnt; ein Downgrade gibt es nicht. Sichern Sie die Datenbank, bevor Sie ein neues kontod
starten.

## Löschung {#erasure}

`POST /v1/accounts/{account}/erasure` mit `{"basis":"request","client_reference":"…"}`
löscht die personenbezogenen Daten eines Kontos, die konto nach keinem Gesetz aufbewahren
muss: Inhaber, die Meldungen der Engines dazu und Versandwahl, Mandate, das
Änderungsprotokoll, nicht abgerechnete Positionen, die [Nachweise](@/docs/evidence.de.md)
jeder Position, Einladungen und Freigaben sowie die Anmeldung jeder Person, die danach keine
Freigabe mehr hat. Die versiegelten Rechnungen, ihre Zustellungen, Nummern und Beträge von
[Rechnungen aus anderen Systemen](@/docs/receivables.de.md), die Zahlungen und die Bücher
bleiben. Eine ausgestellte Rechnung gilt als Buchungsbeleg; daher werden Rechnungen acht
Jahre aufbewahrt [AO § 147 Abs. 3 Satz 1, Abs. 1 Nr. 4] [HGB § 257 Abs. 4 Satz 1, Abs. 1 Nr.
4] und die Bücher zehn [AO § 147 Abs. 3 Satz 1, Abs. 1 Nr. 1] [HGB § 257 Abs. 4 Satz 1, Abs.
1 Nr. 1], gerechnet ab dem Ende des Jahres der letzten Rechnung oder Buchung [AO § 147 Abs.
4] [HGB § 257 Abs. 5].

Die Antwort ist das Dokument `erasure@1`, und konto sendet es als `de.konto.account.erased`
an den Betreiber und an jede Engine, die eine Lieferstelle des Kontos hielt oder seinen
Inhaber gemeldet hat: Es nennt jeden Engine-Vertrag des Kontos, was konto aufbewahrt und bis
wann, und mit `KONTO_PUBLIC_URL`, wo die Löschung zu bestätigen ist. Engines bestätigen mit
`POST /v1/erasures/{id}/confirmations`; ein Sachbearbeiter liest die Bestätigungen unter
`GET /v1/erasures/{id}`.

## Eine Uhr, für die eigenen Aktionen des Kunden {#one-clock-for-the-customer-s-own-actions}

Buchungen lesen keine Uhr. Jedes Datum, das sie brauchen, Rechnungs- und Fälligkeitsdatum, der
Tag einer Verrechnung oder Bewertung, kommt mit der Anfrage. Um Mitternacht in Deutschland liegt
das „heute“ eines Servers oft falsch; ein Datum in der Anfrage ist nie mehrdeutig und immer
testbar.

Kunden handeln in ihrer eigenen Zeit: Einladungen, Zeremonien, Sessions und Vollmachten laufen
ab, ein online erteiltes Mandat trägt das heutige Datum, ebenso die Einwilligung in E-Mail, und
jede Änderung an Zugang, Zahlung und Versand wird mit ihrer Zeit protokolliert. Dafür liest
kontod eine Uhr, und für nichts anderes. In der Entwicklung kann sie
[simuliert](@/docs/demo.de.md#the-clock) werden.

## Grenzen {#limits}

| Grenze | Wert |
|---|---|
| Request-Body | 16 MiB, ein Nachweisdokument 4 MiB |
| Positionen je Lieferung | 1.000 |
| Positionen je Rechnung | 10.000 |
| Zustellungen je Liste | 500 |
