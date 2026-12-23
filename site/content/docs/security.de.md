+++
title = "Sicherheit"
description = "Wie konto Mandanten, Geld und personenbezogene Daten schützt, welche Grenzen es offen nennt und wie Sie eine Sicherheitslücke vertraulich melden können."
weight = 130

[extra]
seo_title = "Sicherheit: Mandanten, Cedar und Datenschutz"
topic = "Reference"
+++

konto verarbeitet Geld und personenbezogene Daten für mehrere Rechtsträger zugleich. Diese Seite
beschreibt, wie es sie schützt und wo sein Schutz endet.

## Wer was darf {#who-may-do-what}

kontod entscheidet jede Anfrage mit [Cedar](https://www.cedarpolicy.com/)-Richtlinien, in einer
Datei, die ein Prüfer liest: `services/kontod/policy/konto.cedar`, beim Start gegen ihr Schema
`konto.cedarschema` geprüft. Jede Route fragt die Richtlinie mit dem Aufrufer (Rolle, Gläubiger,
die Engine eines Erzeugers, die Konten eines Kunden), der Aktion der Route und dem, was sie
adressiert (den Gläubiger, ein Konto, die Aufträge einer Engine). Was die Richtlinien nicht
erlauben, wird abgelehnt.

- **Ein Mandant je Gläubiger.** Das `forbid` der Richtlinie lehnt jede Aktion auf den Daten eines
  anderen Gläubigers ab, unabhängig von der Rolle; die Handler nutzen nur den Gläubiger, den sie
  erlaubt hat, und Konto oder Rechnung eines anderen Gläubigers antworten wie eines, das es nicht
  gibt. Ein Test entfernt genau diese Regel und sieht, wie ein Token das Konto eines anderen
  Gläubigers liest. So ist belegt, dass diese Regel die Mandanten trennt.
- **Minimale Rechte.** `producer`, `courier`, `portal`, `adapter`, `subscriber`, `accounting`, `bank`
  und die Session eines Kunden erreichen nur ihre Routen, entschieden bevor der Body gelesen
  wird; ein Erzeuger holt nur die Aufträge seiner eigenen Engine ab und liest nur deren Events,
  ein Bevollmächtigter liest ein Konto, ändert es aber nicht. Tests rufen jede Route mit jeder
  Rolle und mit der Session eines Kunden auf.
- **Konfiguriert werden nur Hashes.** kontod speichert den SHA-256 jedes Tokens und vergleicht
  jeden konfigurierten Hash in konstanter Zeit.

## Kunden {#customers}

- **Passkeys, keine Passwörter.** Kunden melden sich mit einem Passkey an, der eine
  Nutzerverifikation verlangt; konto prüft Origin, Challenge, Signatur und Zähler mit
  webauthn-rs. Der Server hält eine Zeremonie 5 Minuten lang, und sie wird einmal abgeschlossen.
- **Oder der Login des Betreibers, geprüft wie ein Passkey.** Ist ein Provider konfiguriert, ist
  kontod sein vertraulicher Client: Authorization Code mit PKCE und einer Nonce, die Anmeldung
  über ein eigenes Cookie an den Browser gebunden, ID-Tokens nur mit asymmetrischen Signaturen,
  geprüft gegen kontods Uhr. Ein Login wird nur mit einer Einladung mit Konten verknüpft; konto
  speichert Issuer und Subject, kein Profil und kein Token.
- **Geheimnisse nur als Hashes.** Einladungscodes (160 Bit, 14 Tage, einmal nutzbar) und
  Session-Tokens (256 Bit, 8 Stunden) werden nur als SHA-256 gespeichert.
- **Ein Cookie, das kein Skript liest.** Die Session ist ein `__Host-`-Cookie, HttpOnly, Secure
  und SameSite=Strict; Aufrufe, die etwas ändern, brauchen zusätzlich den Anmelde-Origin.
- **Eine frische Anmeldung für Geld.** Mandat oder Versandadresse zu ändern verlangt eine
  Anmeldung innerhalb der letzten 15 Minuten, mit einem Passkey oder einem Provider-Login, dessen
  `auth_time` das belegt; ein Mandat wird mit dem zugestimmten Text gespeichert, beendet und nie
  bearbeitet, und jede Änderung an Inhaber, Zahlung und Versand wird mit Akteur und Zeit
  protokolliert. Kunden sehen die IBAN maskiert.
- **Keine Engine lenkt die Rechnungen einer anderen um.** Eine Engine meldet einen Inhaber nur
  für ihre eigenen Verträge, und die zuerst gemeldete Inhaberkennung führt das Konto: Die
  Meldung einer anderen Engine wird aufbewahrt und nicht verwendet, bis der Betreiber es
  klärt.
- **Bei jeder Anfrage gelesen.** Eine Session liest nur die Konten ihrer aktuellen Freigaben; der
  Widerruf einer Vollmacht oder das Entfernen eines Passkeys oder Logins wirkt ab der nächsten
  Anfrage. Jedes andere Konto und jede andere Rechnung antworten wie eines, das es nicht gibt.
- **Mehrere Unternehmen, weiterhin getrennt.** Eine Person kann Konten bei jedem Gläubiger der
  Anmeldegruppe (`KONTO_SIGNIN_CREDITORS`) haben, verbunden allein über die Person. Jede Anfrage
  erreicht die Freigaben eines Gläubigers; ein Sachbearbeiter sieht nur die Freigaben seines
  Gläubigers und die Namen, die seine eigenen Einladungen vergeben haben.
- **Mitarbeitende als Personen.** Eine an den [Arbeitsplatz](@/docs/desk.de.md) eingeladene
  Kollegin meldet sich wie eine Kundin an und handelt nur beim einladenden Gläubiger als
  `clerk`, als Person festgehalten, sodass vier Augen zwei Menschen sind. Wird ihr Zugang
  beendet, lehnt kontod die nächste Anfrage ihrer Sitzung ab; den letzten Zugang eines
  Gläubigers beendet keine Sitzung. Die Suche behandelt `%` und `_` als Text und antwortet
  mit höchstens 20 Konten.

## Geld {#money}

- **Prüfen, dann bestätigen.** Versiegeln und Verrechnung binden die Wirkung, den Akteur und
  jede gelesene Eingabe mit HMAC-SHA-256; eine gefälschte, fremde, wiederverwendete oder
  veraltete Prüfung wird abgelehnt.
- **Die IBAN kommt nur aus der Konfiguration.** Keine Route kann IBAN oder
  Gläubiger-Identifikationsnummer des Verkäufers ändern, ein gestohlenes Token kann also keine
  Zahlungen umleiten. Beide werden beim Start geprüft.
- **Eine Sperrung ist die Entscheidung eines Menschen, nur für zugeordnete Lieferstellen.**
  Nur eine Freigabe mit Begründung, die Lieferstellen nennt, die dem Konto bei der Engine
  des Vertrags zugeordnet sind, erzeugt einen Sperrauftrag; kein anderer Codepfad kann einen
  erzeugen. Zuordnungen schreiben nur der `adapter` und Sachbearbeiter; eine zugeordnete
  Lieferstelle wird für ein anderes Konto abgelehnt, bis die Zuordnung widerrufen ist, und
  eine Engine liest nur ihre eigenen Lieferstellen. Der Widerruf einer Lieferstelle oder
  eine Zahlung, die den Rückstand ausgleicht, hebt die Sperrung auf, für jede Lieferstelle
  einmal. Die Begründung bleibt in konto; die Engine erhält den Prüfer, das
  Entscheidungsdatum, den Digest der Nachweise und auf Anfrage die Forderungen, über die
  entschieden wurde.
- **Geld hinaus braucht zwei Personen.** Ein Auszahlungskonto erfasst der Inhaber (innerhalb der
  letzten 15 Minuten angemeldet) oder ein Sachbearbeiter, und es wird erst bedient, nachdem ein
  anderer Sachbearbeiter genau diese Revision verifiziert hat; eine Änderung ist wieder
  unverifiziert. Ein Auszahlungslauf wird geprüft, dann bestätigt, und zahlt jedes Guthaben
  einmal; seine Überweisungsdatei wird byte-genau aus dem gespeicherten Lauf neu erzeugt.
- **Die Dateien der Bank werden geprüft, bevor sie buchen.** Eine [Bankdatei](@/docs/bank.de.md)
  eines anderen Kontos als der konfigurierten IBAN des Gläubigers wird abgelehnt, ein Auszug,
  dessen Salden oder Einzelumsätze nicht aufgehen, ganz abgelehnt, und eine Datei wird in
  festen Grenzen gelesen (16 MiB, 10.000 Umsätze). Ein Umsatz bucht nur, wenn genau ein Konto
  passt; alles andere wartet auf einen Sachbearbeiter. Ein Lastschriftlauf zieht nur ein, was
  eine Rechnung unter dem aktuellen Mandat angekündigt hat, und seine Datei entsteht, wie die
  eines Auszahlungslaufs, aus dem gespeicherten Lauf. Eine Übernahme wird auf den Cent
  bewiesen, bevor etwas davon gebucht wird.
- **Das Hauptbuch erhält, was die Bücher enthalten, einmal.** Eine
  [Übergabe](@/docs/general-ledger.de.md) wird nur nach einem Beweis erstellt, dass das Journal
  den Head der vorigen fortsetzt; sie trägt einen Digest über ihren Inhalt, der bei jedem Lesen
  erneut geprüft wird, und enthält weder Namen noch IBAN. Es ist jeweils nur eine offen, von der
  Datenbank erzwungen, sodass gleichzeitige Erstellungen eine ergeben; eine gebuchte Übergabe
  behält die Referenz des Hauptbuchs. Ihre [DATEV-Stapel](@/docs/general-ledger.de.md#datev)
  werden nur aus einer Zeile erzeugt, die ihren Digest noch hat, und kein Feld darin kann eine
  Tabellenformel beginnen.
- **Schreibzugriffe sind auf Wunsch idempotent.** Ein `Idempotency-Key` gehört dem Token oder der
  Session, die ihn gesendet hat; eine Wiederholung erhält die erste Antwort, eine gleichzeitige
  `409`, sodass eine Zahlung nie doppelt gebucht wird.

## Events {#events}

- **Mit dem Schlüssel des Absenders signiert.** Der Event-Eingang akzeptiert nur Signaturen nach
  Standard Webhooks (`v1`, HMAC-SHA-256 über id, Zeitstempel und den exakten Body) mit einem
  Schlüssel, den der Betreiber für diesen Absender konfiguriert hat, in konstanter Zeit
  verglichen, bevor der Body geparst wird, und mit einem Zeitstempel höchstens 5 Minuten von
  kontods Uhr entfernt. Zwei Schlüssel je Absender erlauben eine Rotation ohne Ausfall. Die
  Schlüssel kommen aus der Umgebung und werden nie geloggt.
- **In der Spur des Absenders.** Ein Event wirkt nur für den Gläubiger und die Engine seines
  Absenders: Eine `source` außerhalb des Präfixes des Absenders wird abgelehnt, Bedingungen und
  Abschnitte müssen die Engine des Absenders nennen, und ein Auftragsergebnis ändert nur einen
  Auftrag, den konto dieser Engine übergeben hat.
- **Einmal.** Jedes Event wird je Absender, source und id einmal angewendet; dieselbe id mit
  anderem Inhalt wird mit `422` abgelehnt.
- **Tolerant gelesen, strikt gehalten.** Ein Feld, das konto nicht kennt, wird ignoriert,
  nie gespeichert oder weitergegeben; nur die Spartenerweiterungen eines Produkts oder einer
  Lieferstelle werden in Aufträge übernommen.
- **Mit dem Fakt geschrieben, an die Betroffenen gesendet.** kontos eigene Events werden in der
  Transaktion ihres Fakts geschrieben und tragen IDs, Zustände und Daten, nie einen Namen, eine
  Anschrift, eine IBAN oder einen Betrag. Jedes ist an den Betreiber, eine Engine oder beide
  adressiert: Eine Engine liest und erhält nur Events zu ihren eigenen Verträgen, eine Rechnung
  erreicht nie eine Engine, und kein Event erreicht einen anderen Gläubiger. Gepushte Events sind
  mit dem Schlüssel des Abonnenten signiert, gehen nur an https (oder diesen Rechner) und folgen
  keiner Weiterleitung; Probes und Metriken liegen auf einem eigenen Listener, und kein
  Metrik-Label nennt einen Kunden.

## Dokumente {#documents}

- Die HTML-Rechnung enthält kein Skript, maskiert jeden Text, den sie nicht selbst geschrieben
  hat, und wird mit einer Content-Security-Policy ausgeliefert, die kein Skript, keine fremde
  Ressource und kein Framing erlaubt.
- Das PDF wird in einer Sandbox gesetzt, die nur ihr Template und die Rechnung als Daten sieht;
  kein Text eines Erzeugers wird als Markup ausgewertet.
- Das Kundenportal rendert jeden Servertext als React-Text; seine Prüfungen lassen den Build bei
  jeder HTML- oder Code-Senke scheitern, und ein Browsertest führt es unter einer strikten
  Content-Security-Policy aus.

## Lieferkette {#supply-chain}

Jede Abhängigkeit ist gesperrt, und `cargo deny` prüft Advisories, Lizenzen und Quellen bei
jeder Änderung. Ein Advisory wird nur ignoriert, wenn die Exposition benannt ist und ein Datum
für die nächste Prüfung feststeht. Das Kundenportal pinnt jedes npm-Paket auf eine exakte
Version in einer Lockfile, installiert mit `npm ci` und liefert zur Laufzeit nichts außer React
aus.

## Betreiber und NIS2 {#operators-and-nis2}

Ob ein Betreiber eine besonders wichtige oder wichtige Einrichtung ist, mit ihren Pflichten zu
Risikomanagement, Meldung und Registrierung, ist die Frage des Betreibers: Das BSI-Gesetz richtet
diese Pflichten an die Einrichtung und ihre Geschäftsleitung, und ein Zulieferer kommt über die
Lieferkettenmaßnahmen der Einrichtung ins Spiel [BSIG § 30 Abs. 1, Abs. 2 Satz 2 Nr. 4]. konto
liefert, was solche Maßnahmen von Software verlangen: gesperrte Abhängigkeiten mit geprüften
Advisories, eine erklärte Sicherheitsrichtlinie, die unten genannten Grenzen.

## Bekannte Grenzen {#known-limits}

Gegen Folgendes schützt konto nicht:

- **Ein Digest ist keine Signatur.** Der SHA-256 einer Rechnung belegt, dass sie konsistent ist,
  nicht, wer sie ausgestellt hat. Das PDF ist nicht signiert, ein gefälschtes PDF ließe sich also
  dennoch nachrechnen; maßgeblich ist die Rechnung im Portal des Kunden.
- **Gespeicherte Journal-Heads sind einfache Digests.** Das Replay der gespeicherten Kommandos
  findet ein geändertes oder verlorenes Kommando, aber niemanden mit Schreibzugriff auf die
  Datenbank, der einen Head zusammen mit seinem Kommando umschreibt. Beschränken Sie den
  Datenbankzugriff.
- **Kunden über ein Portal-Token grenzt der Betreiber ein.** Liest das Backend des Betreibers
  kontod mit einem `portal`-Token statt über die [Kundenanmeldung](@/docs/sign-in.de.md),
  entscheidet dieses Backend, welche Konten ein Kunde lesen darf.
- **Der Transport ist Sache des Deployments.** kontod spricht einfaches HTTP hinter Ihrem
  TLS-Terminator; der Kanal des Kuriers (SMTP mit TLS und DKIM, eine Druckerei) befördert die
  Rechnungen.

## Seiten und Header {#pages-and-headers}

Jede Antwort von kontod trägt dieselbe Grundlage, an einer Stelle gesetzt:
`X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`,
`Cross-Origin-Opener-Policy: same-origin`, eine `Permissions-Policy`, die jede
Browserfunktion außer Passkeys abschaltet, und mit einer `https://`-Adresse
`Strict-Transport-Security` für ein Jahr (`KONTO_HSTS` ergänzt `includeSubDomains` und
`preload`). Eine JSON-Antwort ist `Content-Security-Policy: default-src 'none'`; jede
`/v1`-Antwort ist `Cache-Control: no-store`.

- **Das Portal führt kein Skript aus, das es nicht mitbringt.** Seine Seite trägt bei jedem
  Laden eine neue Nonce und eine Richtlinie mit `'strict-dynamic'`, Trusted Types, ohne
  Inline-Stil, ohne Plugins, ohne `<base>`, ohne Einbettung und Formulare nur an sich selbst;
  die Seite selbst wird nie zwischengespeichert.
- **Eine Änderung kommt von kontods eigenen Seiten.** `POST`, `PUT` oder `DELETE` einer
  Sitzung wird mit `403 foreign_origin` abgelehnt, außer `Sec-Fetch-Site` ist, wo gesendet,
  `same-origin` oder `none` und `Origin` ist, wo gesendet, der Anmelde-Ursprung. Mindestens
  eines von beiden muss da sein.
- **Abmelden vergisst alles.** Die Antwort trägt `Clear-Site-Data: "cache", "cookies",
  "storage"`.
- **Zwei Sachbearbeiter überschreiben sich nie.** Rechnungsempfänger und Einstellungen
  tragen einen starken `ETag`; eine Änderung ohne `If-Match` ist `428`, eine veraltete `412`
  ([HTTP-API](@/docs/api.de.md#requests)).

## Eine Sicherheitslücke melden {#report-a-vulnerability}

Melden Sie sie vertraulich wie in
[SECURITY.md](https://github.com/hupe1980/konto/blob/main/SECURITY.md) beschrieben, nicht in
einem öffentlichen Issue.

Ein laufender kontod nennt den Kontakt des Betreibers unter `/.well-known/security.txt`
[RFC 9116].

### security.txt {#security-txt}

Die Datei gehört dem Betreiber und ist von ihm signiert; kontod schreibt nie eine. Entwurf:

```sh
KONTO_PUBLIC_URL=https://konto.example kontod security-txt \
  --contact mailto:security@stadtwerke.example --expires 2027-12-01 \
  --policy https://stadtwerke.example/security --preferred-languages "de, en" > security.txt
gpg --clearsign security.txt   # schreibt security.txt.asc
```

Der Entwurf hat ein `Canonical` je öffentlichem Host (`KONTO_PUBLIC_URL`,
`KONTO_SIGNIN_ORIGIN` oder jedes `--host`) und `Expires` am Ende des genannten Tages,
höchstens ein Jahr voraus [RFC 9116 § 2.5.5]. `--encryption`, `--acknowledgments` und
`--csaf` ergänzen diese Felder. Die signierte Datei steht in `KONTO_SECURITY_TXT`. kontod
liest sie bei jeder Anfrage, eine erneuerte Datei gilt also ohne Neustart, und liefert sie
unverändert aus. `/security.txt` leitet dorthin weiter [RFC 9116 § 3].

Ausgeliefert wird eine Datei nur mit einem `Contact`, genau einem `Expires` höchstens ein
Jahr voraus und einem `Canonical` für kontods eigene Adresse; sonst lautet die Antwort 404,
und `/readyz` sagt, warum. 30 Tage vor `Expires` warnt `/readyz`. Eine abgelaufene Datei wird
weiter ausgeliefert, und `/readyz` sagt es. Nichts davon macht kontod unbereit.
