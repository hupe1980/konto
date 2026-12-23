+++
title = "Der Bankkanal (ebicsd)"
description = "ebicsd sendet bestätigte SEPA-Lastschrift- und Auszahlungsläufe von konto per EBICS 3.0 an die Bank und holt camt.053, camt.054 und pain.002 zurück. Nie doppelt."
weight = 63

[extra]
seo_title = "EBICS 3.0 für SEPA: pain.008 und pain.001 senden, camt.053 abholen"
topic = "Money"
+++

ebicsd ist der Bankkanal von konto. Alle paar Minuten bringt er die Dateien bestätigter
[Lastschrift-](@/docs/bank.de.md#direct-debit-runs) und
[Auszahlungsläufe](@/docs/payouts.de.md) von kontod per EBICS 3.0 (H005) zur Bank. Er holt
auch die Kontoauszüge (camt.053), Avise (camt.054) und Statusberichte (pain.002) der Bank zu
kontod zurück. ebicsd hält die Bankschlüssel, kontod sieht sie nie. Er beruht auf
[ebics-kit](https://github.com/hupe1980/ebics-kit) und ist experimentell: Erproben Sie ihn
zuerst am Testsystem Ihrer Bank.

## Einrichten

1. **Einmal anmelden** mit dem Befehl `ebics` aus ebics-kit. Er schreibt den Schlüsselbund
   und den Initialisierungsbrief, den Sie unterschreiben und der Bank schicken:

   ```sh
   export EBICS_KEYRING=/keys/bank.ebics
   ebics setup --url https://ebics.bank.example/ebicsweb --host BANKHOST --partner P1 --user U1
   ebics accept        # sobald die Bank freigeschaltet hat: prüft und übernimmt ihre Schlüssel
   ```

2. **ebicsd einen Zugang der Rolle `bank` geben**, in `KONTO_TOKENS` von kontod. Der Zugang
   kann Läufe zur Bank bringen und Bankdateien einliefern, sonst nichts:

   ```json
   { "sha256": "…", "creditor": "stadtwerke-musterstadt", "actor": "bank:ebicsd", "role": "bank" }
   ```

3. **Prüfen, dann starten:**

   ```console
   $ ebicsd check
   ✓ keyring /keys/bank.ebics: BANKHOST at https://ebics.bank.example/ebicsweb, partner P1, user U1
   ✓ bank: upload SDD/-/COR/pain.008
   ✓ bank: upload SCT/-/-/pain.001
   ✓ bank: download camt.053 (EOP/DE/-/ZIP/camt.053)
   ✓ bank: download camt.054 (STM/DE/-/ZIP/camt.054)
   ✓ bank: download pain.002-sdd (REP/DE/SDD/ZIP/pain.002)
   ✓ bank: download pain.002-sct (REP/DE/SCT/ZIP/pain.002)
   ✓ kontod: the outbox answers (0 open)
   $ ebicsd                     # alle 5 Minuten ein Durchlauf, bis SIGTERM
   ```

| Variable | Bedeutung |
|---|---|
| `EBICS_KEYRING` | der Schlüsselbund, den `ebics setup` geschrieben hat |
| `EBICS_PASSPHRASE`, `EBICS_PASSPHRASE_FILE` | seine Passphrase oder eine Datei mit ihr |
| `EBICSD_KONTO_URL` | kontod, etwa `http://127.0.0.1:8080` |
| `EBICSD_TOKEN`, `EBICSD_TOKEN_FILE` | der Zugang der Rolle `bank` oder eine Datei mit ihm |
| `EBICSD_DOWNLOADS` | abzuholende Auftragsarten, mit den Namen aus ebics-kit; Vorgabe `camt.053,camt.054,pain.002-sdd,pain.002-sct` |
| `EBICSD_INTERVAL` | Pause zwischen den Durchläufen: `300`, `30s`, `5m`, `1h`; Vorgabe `5m` |
| `EBICSD_QUARANTINE` | wohin Dateien kommen, die kontod abgelehnt hat; Vorgabe `./quarantine` |
| `RUST_LOG`, `LOG_FORMAT` | wie bei kontod: ein Logfilter, `text` oder `json` |

Das Image ist ein Ziel des Dockerfiles von konto: `docker build --target ebicsd -t ebicsd .`.
`ebicsd once` macht einen Durchlauf und endet mit 1, wenn etwas schiefging, für Cron oder einen
Test.

## Zahlungsdateien gehen hinaus

Ein Lauf, bestätigt, während es für seinen Gläubiger einen Zugang der Rolle `bank` gibt,
wartet im **Ausgang** (`GET /v1/bank/outbox`). ebicsd bringt jeden Lauf in vier Schritten zur
Bank:

1. Er holt die Datei und prüft sie gegen die SHA-256 des Ausgangs.
2. Er übernimmt den Lauf, der damit von `open` auf `sending` geht.
3. Er lädt die Datei hoch: pain.008 als SEPA-Basislastschrift (`SDD`/`COR`), pain.001 als
   SEPA-Überweisung (`SCT`).
4. Er meldet, was die Bank geantwortet hat.

| Stand | Bedeutet | Weiter |
|---|---|---|
| `open` | wartet auf den nächsten Durchlauf | ebicsd übernimmt ihn |
| `sending` | übernommen, die Antwort der Bank noch nicht gemeldet | die Meldung; hielt ebicsd an, macht ihn sein nächster Start `uncertain` |
| `sent` | die Bank hat ihn, unter `order_id` | nichts: endgültig |
| `uncertain` | die Bank hat ihn vielleicht: die Antwort ging verloren | das Kundenprotokoll der Bank klärt ihn; führt es ihn nicht, ein Sachbearbeiter |
| `refused` | die Bank hat ihn abgelehnt, mit Grund (`reason`) | ein Sachbearbeiter legt ihn zurück, sobald die Ursache behoben ist |

**Nichts geht doppelt.** Ein Lauf wird übernommen, bevor sein erstes Byte hinausgeht, und nur
einmal. Scheitert die Verbindung, bevor die Bank etwas erhalten hat, steht der Lauf wieder auf
`open`. Jeder andere Zweifel macht ihn `uncertain`. Jeder Durchlauf liest dann das
Kundenprotokoll der Bank (HAC) der letzten 14 Tage und findet den Lauf am SHA-256 seiner
Datei: ein Auftrag, den die Bank hat, macht ihn `sent`, einer, den sie abgelehnt oder
storniert hat, `refused`. ebicsd sendet einen `uncertain` Lauf nie erneut. Führt das Protokoll
ihn nicht, zeigt ihn der [Arbeitsplatz](@/docs/desk.de.md): prüfen Sie mit
`ebics orders <Datei>` oder im Online-Banking, dann wählen Sie „Die Bank hat den Auftrag“ oder
„Nicht bei der Bank: erneut senden“.

`GET /v1/debit-runs/{run}` und `GET /v1/payout-runs/{run}` zeigen die Übermittlung
(`transmission`) des Laufs, etwa „am 02.03.2027 an die Bank übermittelt, Auftrag N0A1“.

**Läufe von vor dem Bankkanal bleiben bei Ihnen.** Ein Lauf, bestätigt, als es keinen Zugang
der Rolle `bank` gab, kommt nie von selbst in den Ausgang, denn er ging vielleicht schon von
Hand hinaus. `POST /v1/bank/outbox/{run}/requeue` legt ihn in den Ausgang, und
`POST /v1/bank/outbox/{run}/sent` mit Grund (`reason`) hält fest, dass er von Hand ging.

## Bankdateien kommen herein

Jeder Durchlauf holt, was die Bank noch nicht geliefert hat, für jede Auftragsart in
`EBICSD_DOWNLOADS`. Jede Datei, auch jede in einem ZIP, geht an `POST /v1/bank/files` und bucht
wie in der [Bank-Anleitung](@/docs/bank.de.md#bank-files) beschrieben. ebicsd bestätigt der
Bank den Empfang erst, wenn kontod jede Datei beantwortet hat:

- **kontod nicht erreichbar:** nicht quittiert. Die Bank liefert die Dateien beim nächsten Mal
  erneut, und kontod bucht nichts doppelt.
- **Eine Datei, die kontod ablehnt** (der Auszug eines anderen Kontos, ein unausgeglichener),
  kommt in die Quarantäne als `<Zeit>-<Auftragsart>-<n>.xml`, mit der Antwort von kontod
  daneben als `.json`. Das Verzeichnis hat Modus 0700, die Dateien 0600. Der Abruf wird dann
  quittiert, damit eine schlechte Datei den Rest nicht aufhält.
- **Ein ZIP**, das beschädigt ist, mehr als 1.000 Dateien enthält oder entpackt mehr als
  256 MiB ergibt, kommt ganz in die Quarantäne. Jeder Eintrag wird geprüft, bevor der erste an
  kontod geht.

## Sicher betreiben

- **Ein ebicsd je Bankteilnehmer,** unter eigenem Benutzer, getrennt von kontod. Sein
  Schlüsselbund unterschreibt Zahlungsaufträge.
- **SIGTERM** hält ihn nach dem laufenden Schritt an. Wird er während eines Uploads beendet,
  ist der Lauf beim nächsten Start `uncertain` und wird nie von selbst erneut gesendet.
- **Schlüssel wechseln** Sie jährlich mit `ebics change-keys`, während ebicsd steht.
- **Die Logs** nennen jeden Lauf, jede Auftragsnummer und jede abgelehnte Datei, nie die
  Passphrase oder den Zugang.
