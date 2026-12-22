+++
title = "Zahlung und Versand"
description = "Ihre Kunden erteilen im Portal das SEPA-Lastschriftmandat und wählen E-Mail oder Post; Ihre Sachbearbeiter erfassen Papiermandate. Alles wird protokolliert."
weight = 87

[extra]
seo_title = "SEPA-Mandat und E-Mail-Rechnung im Portal"
topic = "Run kontod"
+++

Ein Konto, ein Mandat. konto erteilt und verwahrt das SEPA-Lastschriftmandat selbst, mit dem
Text, dem der Kunde zugestimmt hat, und beendet es, wenn der Kunde seine IBAN ändert oder per
Überweisung zahlt. Jede Rechnung übernimmt das beim Versiegeln gültige Mandat und nennt,
wann und von welchem Konto abgebucht wird. Ebenso wählt der Inhaber des Kontos zwischen
Rechnungen per E-Mail und per Post.

## Wer es ändern darf {#who-may-change-it}

| Aufrufer | Darf |
|---|---|
| der Inhaber des Kontos, [angemeldet](@/docs/sign-in.de.md) | das Mandat lesen, erteilen oder beenden, E-Mail oder Post wählen |
| ein Sachbearbeiter | dasselbe, und ein Papiermandat mit Unterschriftsdatum erfassen; sieht die ganze IBAN und jede Änderung |
| ein Bevollmächtigter, ein `portal`-Token | hier nichts: `role_forbidden` |

Die Änderung eines Kunden braucht eine Anmeldung innerhalb der letzten 15 Minuten; eine
ältere Sitzung erhält `403 reauth_required`. Das [Kundenportal](@/docs/portal.de.md) fragt
dann nach dem Passkey und speichert; ein Kunde, der mit dem
[Login des Betreibers](@/docs/sign-in.de.md#sign-in-with-your-customer-login) angemeldet ist,
meldet sich dort erneut an, bevor sich das Formular öffnet. Wer an einer unbeaufsichtigten
oder gestohlenen Sitzung sitzt, kann die Abbuchungen ohne Fingerabdruck, Gesicht, PIN oder
Login des Kunden nicht auf ein anderes Konto umleiten.

## Die Einstellungen lesen {#read-the-settings}

`GET /v1/accounts/{account}/settings`:

```json
{
  "account": "VK-1000123",
  "holder": "Erika Mustermann",
  "payment": { "method": "direct_debit", "mandate": "VK-1000123-01", "iban": "DE89 … 3000",
               "account_holder": "Erika Mustermann", "signed": "2027-03-01", "signed_de": "01.03.2027",
               "channel": "online" },
  "delivery": { "channel": "email", "address": "erika@example.de", "consent": "2027-03-01", "consent_de": "01.03.2027" },
  "creditor": { "name": "Stadtwerke Musterstadt GmbH", "creditor_id": "DE98ZZZ09999999999" },
  "direct_debit_offered": true,
  "next_mandate": "VK-1000123-02",
  "mandate_text": "SEPA-Lastschriftmandat\nZahlungsempfänger: …"
}
```

Ein Kunde sieht die IBAN maskiert; ein Sachbearbeiter sieht sie ganz und zusätzlich
`changes`, die neueste zuerst, jeweils mit Zeit, Handelndem, Art (`holder`, `payment`,
`delivery`) und dem, was gesetzt wurde.

## Ein Mandat erteilen {#grant-a-mandate}

```json
PUT /v1/accounts/VK-1000123/payment
{ "method": "direct_debit", "iban": "DE89 3704 0044 0532 0130 00", "account_holder": "Erika Mustermann", "agree": true }
```

- Die IBAN wird normalisiert (Leerzeichen, Groß- und Kleinschreibung) und muss eine
  gültige IBAN eines SEPA-Landes sein.
- Ein Kunde muss `mandate_text` zustimmen (`"agree": true`). Der Text nennt den Gläubiger,
  seine Gläubiger-ID und die Mandatsreferenz, die das Mandat erhält. Genau dieser Text wird
  mit dem Mandat gespeichert.
- Ein Sachbearbeiter erfasst stattdessen ein Papiermandat mit `"signed": "2026-11-02"`,
  dem Tag der Unterschrift; er darf nicht in der Zukunft liegen.
- konto vergibt die Referenz `{account}-{nn}`, fortlaufend über die Mandate des Kontos, und
  beendet das aktuelle. Dieselbe IBAN und derselbe Name noch einmal ändern nichts.
- Ohne Gläubiger-ID in `KONTO_CREDITORS` wird keine Lastschrift angeboten:
  `direct_debit_unavailable`.

`{ "method": "transfer" }` beendet das Mandat; die nächste Rechnung bittet um Überweisung
mit der IBAN des Verkäufers und einem GiroCode. Ein beendetes Mandat bleibt erhalten, mit
dem, der es beendet hat, und dem Zeitpunkt.

Der Mandatstext ist der Standardwortlaut der Kreditwirtschaft für die
SEPA-Basislastschrift. Die darin genannte Erstattung binnen acht Wochen ist ein Recht des
Zahlers [BGB § 675x Abs. 2, 4].

## Was ein online erteiltes Mandat bedeutet {#what-a-mandate-given-online-means}

Ein Zahlungsvorgang ist gegenüber dem Zahler nur wirksam, wenn er ihn autorisiert hat
[BGB § 675j Abs. 1 Satz 1]. Ein im Portal erteiltes Mandat trägt keine handschriftliche
Unterschrift: konto hält fest, dass der Inhaber, innerhalb von 15 Minuten mit Passkey und
Nutzerverifikation oder mit dem Login des Betreibers angemeldet, an diesem Tag dem
gespeicherten Text zugestimmt hat. Ein Schuldner kann eine Lastschrift dennoch binnen
13 Monaten als nicht autorisiert beanstanden [BGB § 676b Abs. 2 Satz 1]; dieses Risiko
trägt der Gläubiger, wie bei jedem Online-Mandat. Das Änderungsprotokoll und der
gespeicherte Text sind das, was Sie in einem solchen Streit vorlegen.

## E-Mail oder Post wählen {#choose-e-mail-or-post}

```json
PUT /v1/accounts/VK-1000123/delivery
{ "channel": "email", "address": "erika@example.de", "consent": true }
```

Der elektronische Versand einer Rechnung braucht die Zustimmung des Empfängers
[UStG § 14 Abs. 1 Satz 5]; konto erfasst den heutigen Tag als Zustimmungsdatum.
`{ "channel": "post" }` kehrt zum Papier zurück. Ein Unternehmen im Inland braucht keine
Zustimmung und kann nicht zum Papier zurück (`422 einvoice_route_missing`): es erhält eine
E-Rechnung [UStG § 14 Abs. 2 Satz 2 Nr. 1]. Die Adresse wird nicht per Nachricht bestätigt:
Eine Rechnung, die nicht zugestellt werden kann, meldet der Kurier als `failed`, und sie geht
erneut hinaus, an einen Haushalt per Post ([Rechnungen versenden](@/docs/delivery.de.md)). Die
Engine, deren Meldung das Konto führt, erfährt von der Änderung.

## Die Rechnung {#the-bill}

Eine Rechnung wird mit dem beim Versiegeln gültigen Mandat zusammengestellt. Ihr
Zahlungsblock lautet dann
„Wir ziehen den Betrag frühestens am 17.02.2027 per SEPA-Lastschrift von Ihrem Konto mit der
IBAN-Endung 3000 ein (Mandat VK-1000123-01, Gläubiger-ID …)“. Das ist die
Vorabankündigung (Pre-Notification), die eine SEPA-Lastschrift braucht. Die XRechnung
trägt die Zahlungsart 59 mit Mandatsreferenz, Gläubiger-ID und belastetem Konto. Eine
versiegelte Rechnung behält ihr Mandat, was sich später auch ändert.

konto zieht mit diesem Mandat in einem [Lastschriftlauf](@/docs/bank.de.md#direct-debit-runs)
ein: Eine Sachbearbeiterin prüft und bestätigt ihn, und er schreibt eine SEPA-Einzugsdatei
(pain.008) für die Bank.
