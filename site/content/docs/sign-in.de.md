+++
title = "Kundenanmeldung"
description = "Ihre Kunden melden sich per Passkey oder mit Ihrem OpenID-Connect-Login an und geben ihr Vertragskonto bis zu einem Datum lesend für Vertrauenspersonen frei."
weight = 85

[extra]
seo_title = "Kundenanmeldung mit Passkey und OpenID Connect"
topic = "Run kontod"
+++

konto meldet Kunden selbst an, mit Passkeys: Der Kunde bestätigt mit Fingerabdruck,
Gesicht oder der Geräte-PIN und tippt weder Passwort noch Kundennummer. Ein Betreiber,
dessen Kunden bereits einen Login haben (sein Portal, seine App), lässt sie stattdessen
[damit anmelden](#sign-in-with-your-customer-login). Ein Kunde kann ein Konto lesend mit
einer Vertrauensperson teilen, bis zu einem Datum, und es jederzeit zurücknehmen. Ein
Sachbearbeiter sieht, wer Zugang hat, und sperrt ein verlorenes Gerät aus.

## Einschalten {#turn-it-on}

Setzen Sie den Origin der Seite, die Ihre Kunden öffnen:

```sh
export KONTO_SIGNIN_ORIGIN='https://kunden.stadtwerke-musterstadt.example'
export KONTO_SIGNIN_NAME='Stadtwerke Musterstadt'   # shown in the passkey dialog
export KONTO_SIGNIN_CREDITORS='stadtwerke-musterstadt'   # required with several creditors
```

Ein Passkey ist an diesen Hostnamen gebunden, wählen Sie ihn also einmal: Ein Umzug auf
einen anderen Host bedeutet, Passkeys neu einzurichten. kontod startet nicht mit einem
Origin, der nicht `https` ist (reines `http` nur für `localhost`), einer IP-Adresse oder
einem Pfad. Stellen Sie die `/v1`-Routen von kontod unter diesem Origin bereit, etwa
hinter Ihrem Reverse Proxy, damit der Browser das Session-Cookie mit jeder Anfrage sendet.
Ohne Origin ist die Kundenanmeldung aus (`signin_off`), und Tokens sind nicht betroffen.
`KONTO_SIGNIN_CREDITORS` nennt die Gläubiger, deren Kunden sich dort anmelden; für eine
Unternehmensgruppe siehe [mehrere Unternehmen](@/docs/several-creditors.de.md).

## Den Inhaber einladen {#invite-the-holder}

Ein Sachbearbeiter stellt eine Einladung für den Inhaber des Kontos aus:

```sh
curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{}' https://konto.example/v1/accounts/VK-1000123/invitations
```

```json
{ "id": "…", "account": "VK-1000123", "kind": "holder", "name": "Erika Mustermann",
  "code": "7K3M-Q2XW-…-HJ4P", "expires": "2027-03-15T09:00:00Z" }
```

Der Name ist der des erfassten Inhabers, sofern Sie keinen mitsenden; ihn sehen Ihre
Sachbearbeiter für die Person. Der Code erscheint nur in dieser Antwort: konto speichert
seinen SHA-256, nie den Code. Er gilt einmal und 14 Tage lang, und eine neuere
Inhaber-Einladung für das Konto beendet die ältere. Die Zustellung liegt bei Ihnen:
Drucken Sie ihn in den Begrüßungsbrief oder senden Sie einen Link
`https://kunden…/#invitation=7K3M-…`. Das Fragment erreicht nie einen Server, und das
Portal entfernt es aus der Adresszeile.

Ein Code hat 160 Zufallsbits, in 32 Zeichen aus Crockfords Alphabet (ohne I, L, O und U).
Bei der Eingabe werden Groß- und Kleinschreibung, Leerzeichen und Bindestriche ignoriert,
O wird als 0 und I oder L als 1 gelesen.

## Passkey einrichten und anmelden {#set-up-a-passkey-and-sign-in}

Das [Kundenportal](@/docs/portal.de.md) führt beide Abläufe im Browser aus; das ruft es auf:

| Schritt | Aufruf |
|---|---|
| Einrichten: Start | `POST /v1/signin/register` mit `{invitation}` → `{ceremony, options}` |
| Einrichten: Der Browser erzeugt einen Passkey | `navigator.credentials.create` mit den Optionen |
| Einrichten: Abschluss | `POST /v1/signin/register/finish` mit `{ceremony, credential}` |
| Anmelden: Start | `POST /v1/signin` → `{ceremony, options}` |
| Anmelden: Der Browser fragt nach einem Passkey | `navigator.credentials.get` mit den Optionen |
| Anmelden: Abschluss | `POST /v1/signin/finish` mit `{ceremony, credential}` |

Die Anmeldung nennt keinen Benutzer: Der Passkey sagt, wer die Person ist. Ein Passkey
verlangt Benutzerverifikation und ist ein Resident Key, meldet also allein vom Gerät aus
an. kontod prüft Origin, Challenge, Signatur, Benutzerverifikation und Signaturzähler mit
[webauthn-rs](https://github.com/kanidm/webauthn-rs). Ein Ablauf wartet 5 Minuten auf dem
Server und wird einmal abgeschlossen; jeder Fehler ergibt dasselbe `signin_failed`.
Höchstens 10.000 Abläufe sind in der gesamten Installation gleichzeitig offen; darüber
hinaus antwortet ein Start mit `signin_unavailable`, und die Kapazität kehrt zurück, wenn
sie ablaufen. Begrenzen Sie die Start-Routen zusätzlich je Adresse an Ihrem Proxy.

Ein Abschluss startet eine Session und setzt ein Cookie:

```text
Set-Cookie: __Host-konto=…; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=28800
```

Kein Skript auf der Seite kann es lesen. Die Session dauert 8 Stunden ab der Anmeldung und
endet mit `POST /v1/signout`. konto speichert nur ihren SHA-256. Aufrufe, die etwas ändern
(teilen, widerrufen, abmelden), müssen zudem einen `Origin` gleich `KONTO_SIGNIN_ORIGIN`
tragen; der Browser fügt ihn hinzu, eine Seite eines anderen Origins kann es nicht.

## Mit Ihrem Kunden-Login anmelden {#sign-in-with-your-customer-login}

kontod ist ein OpenID-Connect-Client des Providers des Betreibers (Keycloak, Microsoft
Entra External ID, cidaas, Auth0 und andere). Registrieren Sie ihn dort als vertraulichen
Client mit der Redirect-Adresse `{KONTO_SIGNIN_ORIGIN}/v1/signin/oidc/callback` und für
die Abmeldung `{KONTO_SIGNIN_ORIGIN}/` als Adresse nach dem Logout. Dann:

```sh
export KONTO_SIGNIN_OIDC_ISSUER='https://login.stadtwerke-musterstadt.example/realms/kunden'
export KONTO_SIGNIN_OIDC_CLIENT_ID='konto'
export KONTO_SIGNIN_OIDC_CLIENT_SECRET='…'
export KONTO_SIGNIN_OIDC_NAME='Stadtwerke-Login'   # „Weiter mit Stadtwerke-Login“
```

Der Issuer muss `https` sein (reines `http` nur auf diesem Rechner) und Zeichen für
Zeichen dem `issuer` im Discovery-Dokument des Providers entsprechen. Passkeys bleiben an;
das Portal bietet den Login zuerst an.

| Schritt | Aufruf |
|---|---|
| Start | `POST /v1/signin/oidc` mit `{invitation?, path?, fresh?}` → `{url}`; der Browser geht dorthin |
| Zurück | der Provider schickt den Browser zu `GET /v1/signin/oidc/callback`, das weiter zu `{origin}{path}` leitet |
| Fehlschlag | dieselbe Weiterleitung mit `#signin_error=signin_failed`, `signin_cancelled`, `signin_unlinked` oder `invitation_invalid` |

konto fordert nur den Scope `openid` an und behält von einem Login dessen Issuer und
Subject; keine E-Mail-Adresse, keinen Namen, keinen Token. Die erste Anmeldung verknüpft
den Login mit einem Einladungscode, wie bei einem Passkey; ohne einen fragt das Portal
nach dem Code (`signin_unlinked`). Kein Claim des Providers entscheidet über ein Konto.

Jede Anmeldung nutzt den Authorization Code Flow mit PKCE (S256) und einer Nonce, wie
RFC 9700 empfiehlt. Ein zweiter Zufallswert im Cookie `__Host-konto-oidc`
(HttpOnly, Secure, SameSite=Lax, 5 Minuten) bindet die Anmeldung an den Browser, der sie
begonnen hat. kontod tauscht den Code mit seinem Client-Secret ein und prüft den ID-Token
nach seiner eigenen Uhr. Es akzeptiert nur asymmetrische Signaturen (RS, PS, ES oder
EdDSA) mit einem Schlüssel, den der Provider veröffentlicht, und prüft Issuer, Audience
und Authorized Party, Ablauf (60 Sekunden Toleranz) und Nonce. Es prüft außerdem `iss` in
der Antwort, wo der Provider es ankündigt [RFC 9207]. Discovery-Dokument und Schlüssel
werden eine Stunde vorgehalten; Schlüssel für eine unbekannte Key-ID werden höchstens
einmal pro Minute neu gelesen.

Eine Änderung von Zahlung oder Zustellung verlangt einen Login innerhalb der letzten
15 Minuten. Das Portal schickt den Kunden dann mit `prompt=login` und `max_age=0` zum
Provider, und kontod akzeptiert nur einen ID-Token, dessen `auth_time` nicht älter als
diese Anfrage ist. Ein Provider, der kein `auth_time` sendet, kann keine Änderungen
bestätigen; in Microsoft Entra fügen Sie es als optionalen Claim hinzu. Die Abmeldung
liefert die Logout-Adresse des Providers (`{"end_session": "https://…"}`), sodass ein
geteiltes Gerät die nächste Person nicht über die eigene Session des Providers anmeldet.

## Was ein Kunde liest {#what-a-customer-reads}

Eine Session erreicht die Konten der aktuellen Berechtigungen der Person: Übersicht,
Kontoauszug, Posten und die Rechnungen dieser Konten mit HTML, PDF und XRechnung, dazu
`GET /v1/me`. Jedes andere Konto und jede andere Rechnung antwortet wie eine, die nicht
existiert. Ein Inhaber verwaltet außerdem [Zahlung und Zustellung](@/docs/self-service.de.md)
des Kontos. Berechtigungen werden bei jeder Anfrage gelesen, sodass ein widerrufener
Zugang sofort endet.

```json
{ "person": "…", "name": "Erika Mustermann",
  "signin": { "method": "passkey", "confirmed_until": "2027-03-01T09:15:00Z" },
  "accounts": [{ "creditor": "stadtwerke-musterstadt", "company": "Stadtwerke Musterstadt GmbH",
    "account": "VK-1000123", "kind": "holder", "ends": null, "ends_de": null,
    "open": { "amount": "196.65", "text_de": "Offen 196,65 €", "due": "2027-01-18", "hint_de": "fällig am 18.01.2027" },
    "payment_de": "Wird per SEPA-Lastschrift von DE89 … 3000 eingezogen (Mandat VK-1000123-01)." }] }
```

Eine Person mit zwei Konten nutzt einen Passkey: Eine weitere Einladung, die angemeldet
eingelöst wird (`POST /v1/me/invitations`), fügt ihr Konto hinzu, auch eines eines anderen
Unternehmens der Anmeldegruppe. Jedes Konto in `GET /v1/me` nennt seinen `creditor` und
seine `company`, was `open` ist und wie es bezahlt wird (`payment_de`); eine Session mit
Konten bei mehreren Unternehmen benennt eines mit `?creditor=` auf Konto- und
Rechnungsrouten.

## Ein Konto teilen {#share-an-account}

Ein Inhaber teilt ein Konto lesend mit einer anderen Person, bis zu einem Datum höchstens
366 Tage im Voraus:

| Aufruf | Tut |
|---|---|
| `POST /v1/me/delegations` mit `{account, name, ends}` | stellt die Einladung der bevollmächtigten Person aus, einmal angezeigt |
| `GET /v1/me/delegations` | ausstehende und aktive Freigaben der Konten, die die Person innehat |
| `DELETE /v1/me/delegations/{id}` | widerruft eine, ausstehend oder aktiv |

Die bevollmächtigte Person richtet mit dem Code ihren eigenen Passkey ein und liest nur
dieses Konto, wie dessen Inhaber. Sie kann nicht weiter teilen. Der Zugang endet nach dem
letzten Tag (UTC) oder wenn der Inhaber ihn widerruft, auch in einer offenen Session. Zum
Verlängern teilt der Inhaber erneut. Das Kundenportal bietet all das unter „Zugang
teilen“.

## Zugang sperren {#lock-access}

Ein verlorenes Telefon ist ein Fall für den Sachbearbeiter:

| Aufruf | Tut |
|---|---|
| `GET /v1/accounts/{account}/access` | Personen mit Art und Enddatum, ihre Passkeys und Provider-Logins mit Erstellung und letzter Nutzung, ausstehende Einladungen |
| `DELETE /v1/passkeys/{id}` | entfernt einen Passkey und beendet jede damit begonnene Session |
| `DELETE /v1/identities/{id}` | entfernt die Verknüpfung eines Provider-Logins und beendet seine Sessions; der Login braucht dann eine neue Einladung |
| `DELETE /v1/accounts/{account}/access/{id}` | widerruft eine Berechtigung oder beendet eine ausstehende Einladung |

Stellen Sie dann eine neue Inhaber-Einladung aus. Eine widerrufene Berechtigung und eine
beendete Einladung behalten ihre Zeilen samt Urheber und Zeitpunkt.

## Was konto speichert {#what-konto-stores}

Für jede Person: einen Namen, ihre Passkeys (Credential-ID, öffentlicher Schlüssel,
Zähler, Erstellung und letzte Nutzung) und ihre Provider-Logins (Issuer und Subject,
Verknüpfung und letzte Nutzung). Für jede Berechtigung und Einladung: den Gläubiger, das
Konto, die Art, den Namen aus der Einladung, das Enddatum und wer sie ausgestellt und
beendet hat. Codes und Session-Tokens nur als SHA-256. Kein Passwort, keine
E-Mail-Adresse, kein Token des Providers und keine Gerätedaten. Das Löschen eines Kontos
entfernt die Passkeys und Logins jeder Person, die danach keinen Zugang mehr hat.

## Uhr {#clock}

Abläufe lesen die eine Uhr von kontod; Buchungsdaten kommen mit jeder Anfrage
([kontod betreiben](@/docs/kontod.de.md#one-clock-for-the-customer-s-own-actions)).
