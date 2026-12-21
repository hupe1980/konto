+++
title = "Mehrere Unternehmen"
description = "Stadtwerk und Glasfasertochter: Jedes Unternehmen behält eigene Rechnungen, Mandat und Bücher; Ihr Kunde meldet sich einmal an und sieht, was wo offen ist."
weight = 88

[extra]
seo_title = "Ein Kundenportal für mehrere Unternehmen"
topic = "Run kontod"
+++

Viele Stadtwerke verkaufen Glasfaser oder Ladestrom über eine Tochter. Eine Tochter ist
eine andere juristische Person, also ein anderer Gläubiger: eigene Gläubiger-ID,
Nummernserie, Lastschriftmandat, Hauptbuch und Zustelldienst. konto hält jeden Gläubiger
getrennt und lässt den Kunden alle an einem Ort sehen.

## Was getrennt bleibt {#what-stays-apart}

Jedes Unternehmen stellt seine eigene Rechnung aus. Eine Rechnung nennt den vollständigen
Namen und die Anschrift des Unternehmens, das die Leistung erbracht hat [UStG § 14 Abs. 4
Satz 1 Nr. 1], und ein SEPA-Mandat nennt einen Gläubiger. Daher führt konto nie Dokumente,
Zahlungen oder Mahnungen über Gläubiger hinweg zusammen. Das Token eines Sachbearbeiters
handelt für einen Gläubiger und sieht nur dessen Konten, Rechnungen und Freigaben. Konto-
und Rechnungsnummern dürfen sich über Gläubiger hinweg wiederholen.

## Was der Kunde teilt {#what-the-customer-shares}

Eine Anmeldung. Der Kunde richtet mit der Einladung des ersten Unternehmens einen Passkey
ein und gibt dann, angemeldet, die Einladung des zweiten Unternehmens unter „Konto eines
weiteren Unternehmens hinzufügen“ ein (`POST /v1/me/invitations`). Nur der Kunde
verknüpft die Konten; kein Sachbearbeiter tut es für ihn.

`GET /v1/me` listet dann jedes Konto mit seinem Unternehmen, was offen ist und wie gezahlt
wird:

```json
{ "person": "…", "name": "Erika Mustermann", "accounts": [
  { "creditor": "musterstadt-glasfaser", "company": "Musterstadt Glasfaser GmbH", "account": "GF-2000777",
    "kind": "holder", "ends": null, "ends_de": null,
    "open": { "amount": "42.83", "text_de": "Offen 42,83 €", "due": "2027-01-18", "hint_de": "fällig am 18.01.2027" },
    "payment_de": "Per Überweisung auf DE12 5001 0517 0648 4898 90, Verwendungszweck: die Rechnungsnummer." },
  { "creditor": "stadtwerke-musterstadt", "company": "Stadtwerke Musterstadt GmbH", "account": "VK-1000123",
    "kind": "holder", "ends": null, "ends_de": null,
    "open": { "amount": "196.65", "text_de": "Offen 196,65 €", "due": "2027-01-18", "hint_de": "fällig am 18.01.2027" },
    "payment_de": "Wird per SEPA-Lastschrift von DE89 … 3000 eingezogen (Mandat VK-1000123-01)." } ] }
```

Die IBAN des Schuldners ist maskiert, und ein Bevollmächtigter sieht nur, dass der Betrag
eingezogen wird. Das [Kundenportal](@/docs/portal.de.md) zeigt diese Liste nach
Unternehmen gruppiert.

## Das Unternehmen benennen {#naming-the-company}

Jede Anfrage einer Sitzung kann ihren Gläubiger mit `?creditor=` benennen:

```text
GET /v1/accounts/VK-1000123/overview?creditor=stadtwerke-musterstadt
GET /v1/bills/R-2027-000001/pdf?creditor=stadtwerke-musterstadt
```

Die Sitzung erreicht dann nur die Konten dieses Gläubigers aus ihren aktuellen Freigaben.
Eine Sitzung, deren Freigaben alle bei einem Gläubiger liegen, kann die Angabe weglassen.
Eine mit Freigaben bei mehreren erhält auf Konto- und Rechnungsrouten
`creditor_required`, weil dieselbe Nummer bei beiden Unternehmen existieren kann. Ein
Gläubiger, bei dem die Person nichts hat, antwortet wie ein unbekanntes Konto. Ein Token,
das einen anderen als seinen eigenen Gläubiger nennt, ebenso.

## Einschalten {#turn-it-on}

Listen Sie die Gläubiger auf, deren Kunden sich am gemeinsamen Origin anmelden:

```sh
export KONTO_SIGNIN_CREDITORS='stadtwerke-musterstadt,musterstadt-glasfaser'
```

Ist ein Gläubiger konfiguriert, gilt standardmäßig dieser. Bei mehreren verweigert kontod
ohne die Liste den Start, damit kein Unternehmen versehentlich dem Portal beitritt. Ein
Netzbetreiber, der Teil eines vertikal integrierten Unternehmens ist, muss in
Kommunikation und Markenpolitik sicherstellen, dass eine Verwechslung mit dem
Vertriebsbereich ausgeschlossen ist [EnWG § 7a Abs. 6]. Lassen Sie ihn aus der Liste
heraus oder betreiben Sie ihn in einer eigenen Installation. Ein Gläubiger außerhalb der
Liste kann keine Einladung ausstellen (`signin_off`), und seine früheren Codes
funktionieren nicht mehr.

Der Anmelde-Origin, der Name im Passkey-Dialog und das Aussehen des Portals sind allen
Gläubigern der Liste gemeinsam.

## Sachbearbeiter und verlorene Geräte {#clerks-and-lost-devices}

Die Zugriffsliste eines Sachbearbeiters zeigt nur die Freigaben seines Gläubigers, jede
mit dem Namen, den ihre Einladung der Person gab. Ein Passkey gehört der Person, nicht
einem Gläubiger. Jeder Gläubiger, bei dem die Person eine Freigabe hat, kann ihn bei
einem verlorenen Gerät entfernen; das beendet jede damit begonnene Sitzung, bei jedem
Unternehmen. Die Person richtet dann mit einer neuen Einladung einen neuen Passkey ein und
fügt die Einladungen der anderen Unternehmen erneut hinzu.
