+++
title = "Ablehnungscodes"
description = "Alle Ablehnungen von konto mit stabilem Code, HTTP-Status, Auslöser und Hinweis, was Sie als Sachbearbeiter dagegen tun, für Integration und Betrieb."
weight = 110

[extra]
seo_title = "Ablehnungscodes: Fehler, HTTP-Status, Abhilfe"
topic = "Reference"
+++

Kann konto nicht tun, was verlangt wurde, lehnt es mit einem stabilen Code ab, einer
deutschen Meldung, die benennt, was falsch ist, und einem deutschen Hinweis, was zu tun ist.
Die Crates liefern eine `Refusal`; kontod antwortet mit einem Problem-Dokument nach RFC
9457:

```json
{
  "type": "urn:konto:refusal:holder_missing",
  "title": "Den Rechnungsempfänger des Vertragskontos hinterlegen.",
  "status": 422,
  "detail": "Für VK-1000123 ist kein Rechnungsempfänger hinterlegt (PUT /v1/accounts/VK-1000123/holder)."
}
```

`type` trägt den Code, `title` den Hinweis und `detail` die Meldung. Werten Sie den Code aus;
die Texte sind für Menschen und können umformuliert werden. Ein Test hält diese Tabelle
gleich mit dem Code.

| Code | Status | Wann | Hinweis |
|---|---|---|---|
| `invalid_id` | 422 | Eine Kennung ist leer, zu lang oder enthält Steuerzeichen. | Kennung prüfen: 1 bis 128 Zeichen, keine Steuerzeichen. |
| `invalid_period` | 422 | Ein Zeitraum endet nicht nach seinem Beginn, oder ein Datum liegt außerhalb des gültigen Bereichs. | Zeitraum prüfen: Das Ende muss nach dem Beginn liegen. |
| `invalid_text` | 422 | Ein Text ist zu lang oder enthält Steuerzeichen. | Text kürzen (höchstens 4.096 Byte) und Steuerzeichen entfernen. |
| `currency_not_supported` | 422 | Nur Euro wird unterstützt. | Nur Beträge in Euro (EUR) abrechnen. |
| `foreign_input` | 403 | Eine Position oder Zahlung gehört zu einem anderen Vertragskonto oder Gläubiger. | Die Position gehört zu einem anderen Vertragskonto oder Gläubiger; aus dieser Rechnung entfernen. |
| `foreign_contract` | 403 | Eine Engine nennt einen Vertrag oder den Erzeuger eines Abschnitts einer anderen Engine. | Nur zu eigenen Verträgen liefern: Vertrag und Erzeuger müssen die eigene Sparte nennen. |
| `duplicate_id` | 422 | Eine Kennung kommt in einer Anfrage doppelt vor oder benennt schon anderen Inhalt. | Jede Kennung nur einmal vergeben; geänderter Inhalt braucht eine neue. |
| `cancellation_mismatch` | 422 | Ein Storno ist nicht genau das Gegenteil der genannten Rechnung, ist das zweite oder nennt eine von konto erstellte Rechnung. | Das Storno mit genau den umgekehrten Beträgen der stornierten Rechnung senden, je Rechnung einmal. |
| `unknown_section` | 422 | Eine Position nennt einen Abschnitt, der nicht geliefert wurde. | Den fehlenden Abschnitt vom Erzeuger mitliefern lassen. |
| `empty_section` | 422 | Ein Abschnitt wurde ohne Position geliefert. | Den Abschnitt ohne Position weglassen. |
| `nothing_to_bill` | 422 | Keine offene Position endet im Zeitraum. | Nichts zu tun, oder mit einem späteren charges_end im Voraus abrechnen. |
| `charge_outside_period` | 422 | Eine reguläre Position liegt außerhalb des Rechnungszeitraums. | Die Position einer passenden Rechnung zuordnen oder als Korrektur kennzeichnen. |
| `due_before_issue` | 422 | Das Fälligkeitsdatum liegt vor dem Rechnungsdatum. | Das Fälligkeitsdatum auf oder nach das Rechnungsdatum legen. |
| `out_of_scope_mixed` | 422 | Eine nicht umsatzsteuerbare Position teilt einen Beleg mit besteuerten Positionen. | Nicht umsatzsteuerbare Positionen auf einer eigenen Aufstellung abrechnen. |
| `invalid_amount` | 422 | Eine Umsatzsteuerbehandlung oder ein Betrag ist für eine Rechnung nicht gültig. | Betrag oder Umsatzsteuer beim Erzeuger prüfen lassen und neu bewerten. |
| `too_large` | 413 | Ein Beleg überschreitet die Grenzen je Beleg. | Die Rechnung auf mehrere Rechnungen oder Zeiträume aufteilen. |
| `overflow` | 422 | Ein Betrag hat den Bereich verlassen, den exakte Arithmetik fassen kann. | Die Beträge beim Erzeuger prüfen lassen: Sie sind unplausibel groß. |
| `number_not_next` | 409 | Die Rechnungsnummer folgt nicht unmittelbar auf die vorige. | Die nächste freie Nummer der Nummernkreis-Reihe verwenden. |
| `bills_not_comparable` | 422 | Zwei Rechnungen verschiedener Konten oder Gläubiger lassen sich nicht vergleichen. | Nur Rechnungen desselben Vertragskontos und Gläubigers vergleichen. |
| `review_not_issued_here` | 422 | Eine Prüfung wurde verändert oder von einer anderen Installation ausgestellt. | Die Prüfung neu anfordern; diese ist ungültig. |
| `review_already_used` | 409 | Eine Prüfung wurde bereits einmal bestätigt. | Nichts tun: Die Aktion wurde bereits ausgeführt. Den Beleg aufrufen. |
| `review_for_other_request` | 422 | Eine Prüfung gehört zu einer anderen Aktion, einem anderen Akteur oder einer anderen Anfrage. | Die Prüfung zur richtigen Aktion neu anfordern und erneut bestätigen. |
| `unknown_terms` | 422 | Inkassobedingungen mit unbekannter Version, unbekanntem Feld oder Forderungsstand. | Die Inkassobedingungen beim Erzeuger in Version 1 anfordern. |
| `public_law_claim` | 422 | Eine öffentlich-rechtliche Gebühr folgt ihrem eigenen Vollstreckungsweg. | Öffentlich-rechtliche Gebühren im Verwaltungsverfahren beitreiben, nicht mahnen. |
| `stale_evidence` | 409 | Die Fakten haben sich seit dem Vorschlag geändert. | Neu prüfen und erneut bestätigen: Seit der Prüfung hat sich eine Eingabe geändert. |
| `reason_missing` | 422 | Eine Freigabe braucht eine Begründung. | Die Begründung der Entscheidung eintragen. |
| `plan_out_of_range` | 422 | Eine Ratenzahl außerhalb des zulässigen Bereichs. | Eine Ratenzahl innerhalb des genannten Bereichs wählen. |
| `date_before_letter` | 422 | Ein Bewertungsdatum vor einem aufgezeichneten Schreiben. | Das Bewertungsdatum prüfen: Es liegt vor einem bereits versandten Schreiben. |
| `not_proposable` | 422 | Für diesen Vertrag darf jetzt keine Sperrung vorgeschlagen werden. | Die genannten Hinderungsgründe zuerst ausräumen. |
| `outside_books` | 422 | Ein Datum außerhalb der Jahre, die die Bücher definieren. | Die Bücher für das Jahr anlegen oder das Datum prüfen. |
| `not_sealed` | 422 | Nur eine besiegelte Rechnung wird gebucht. | Die Rechnung zuerst ausstellen; eine Vorschau wird nicht gebucht. |
| `not_booked` | 404 | Eine Zahlung oder ein Posten, den die Bücher nicht führen. | Die Zahlung zuerst buchen. |
| `ledger_rejected` | 422 | Das Hauptbuch hat eine Buchung abgelehnt. | Die Buchung prüfen; der Code nennt die verletzte Regel des Hauptbuchs. |
| `integrity_failure` | 503 | Gespeicherte Bücher ergeben beim Replay nicht ihren aufgezeichneten Stand. | Den Betrieb informieren: Die gespeicherten Buchungen stimmen nicht mit ihrer Prüfsumme überein. |
| `role_forbidden` | 403 | Die Rolle des Aufrufers darf dies nicht. | Diesen Schritt mit einem Zugang der Rolle clerk ausführen. |
| `holder_missing` | 422 | Für das Konto ist kein Kontoinhaber hinterlegt. | Den Rechnungsempfänger des Vertragskontos hinterlegen. |
| `einvoice_rejected` | 422 | Die E-Rechnung verletzt eine Regel ihres Profils. | Die genannten Regeln in den Stammdaten von Rechnungssteller oder Empfänger beheben. |
| `delivery_settled` | 409 | Eine Zustellung wurde bereits anders gemeldet oder ist nicht in dem Zustand, den der Schritt braucht. | Den Stand der Zustellung lesen; eine gescheiterte Zustellung erneut einreihen. |
| `transmission_settled` | 409 | Die Übermittlung eines Laufs an die Bank wurde bereits anders gemeldet oder ist nicht in dem Zustand, den der Schritt braucht. | Den Stand der Übermittlung lesen; einen ungewissen Auftrag erst nach Prüfung bei der Bank erneut senden. |
| `not_signed_in` | 401 | Keine Sitzung, oder eine abgelaufene oder beendete. | Erneut anmelden, mit dem Passkey oder dem Kunden-Login. |
| `invitation_invalid` | 422 | Ein Einladungscode, der unbekannt, verwendet, ersetzt, widerrufen oder abgelaufen ist. | Einen neuen Einladungscode beim Kundenservice oder beim Kontoinhaber anfordern. |
| `signin_failed` | 401 | Eine Passkey-Zeremonie oder ein Provider-Login, die nicht verifiziert wurden; bewusst ein Code für jede Ursache. | Erneut anmelden, mit dem Passkey oder dem Kunden-Login dieses Kontos. |
| `signin_unavailable` | 503 | Gerade sind zu viele Anmeldungen offen, oder der Anmelde-Provider ist nicht erreichbar. | In wenigen Minuten erneut versuchen. |
| `signin_off` | 422 | Die Kundenanmeldung ist hier nicht eingerichtet oder nicht für diesen Gläubiger. | Den Kundenservice fragen; die Anmeldung ist hier nicht eingerichtet. |
| `signin_cancelled` | 401 | Der Kunde hat beim Anmelde-Provider abgebrochen; nur in der Adresse des Portals. | Erneut anmelden, wenn Sie fortfahren möchten. |
| `signin_unlinked` | 401 | Ein Provider-Login, mit dem noch keine Person verknüpft ist, und keine Einladung; nur in der Adresse des Portals. | Einmalig den Einladungscode aus dem Brief oder der E-Mail eingeben. |
| `foreign_origin` | 403 | Ein Aufruf mit der Sitzung eines Kunden von einer Seite eines anderen Ursprungs. | Die Aktion auf der Seite des Kundenkontos ausführen. |
| `reauth_required` | 403 | Eine Änderung, die eine Anmeldung innerhalb der letzten 15 Minuten braucht, aus einer älteren Sitzung. | Zur Sicherheit erneut anmelden und die Änderung dann bestätigen. |
| `consent_missing` | 422 | Eine Zustimmung, die die Änderung braucht, zum Mandatstext oder zu Rechnungen per E-Mail, wurde nicht erteilt. | Die Zustimmung erteilen, um fortzufahren. |
| `einvoice_route_missing` | 422 | Ein Unternehmen im Inland erhielte Rechnungen nur auf Papier: ohne PEPPOL-Teilnehmerkennung und ohne E-Mail-Adresse für die E-Rechnung [UStG § 14 Abs. 2 Satz 2 Nr. 1]. | Eine E-Mail-Adresse oder PEPPOL-Teilnehmerkennung für die E-Rechnung angeben. |
| `direct_debit_unavailable` | 422 | Die Lastschrift braucht die Gläubiger-ID des Gläubigers, die nicht konfiguriert ist. | Per Überweisung zahlen; für Lastschriften fehlt die Gläubiger-ID des Unternehmens. |
| `creditor_required` | 422 | Eine Sitzung mit Konten bei mehreren Gläubigern nennt auf einer Konto- oder Rechnungsroute keinen. | Das Unternehmen mit ?creditor= nennen; GET /v1/me listet sie. |
| `correction_unknown` | 422 | Eine Korrektur nennt eine Position, die konto für dieses Konto nie erhalten hat, oder eine Korrektur statt der ursprünglichen Position. | Die Korrektur muss die ursprüngliche, gelieferte Position desselben Vertragskontos nennen. |
| `correction_vat_changed` | 422 | Eine Korrektur hat eine andere Steuerkategorie oder einen anderen Steuersatz als die korrigierte Position. | Die Korrektur mit Steuerkategorie und Steuersatz der korrigierten Position liefern. |
| `correction_unbalanced` | 422 | Eine Korrektur würde eine Position doppelt abrechnen: Sie führt sie über null hinaus oder rechnet sie zu einer anderen Einheit oder einem anderen Preis ab, während sie noch zum bisherigen steht. | Höchstens bis null korrigieren; einen neuen Preis als Storno und Neuberechnung in einer Lieferung senden. |
| `correction_conflict` | 409 | Eine andere Lieferung hat dieselbe Position im selben Moment korrigiert; nichts wurde gespeichert. | Die Lieferung unverändert erneut senden. |
| `event_signature` | 401 | Ein Event ohne gültige Webhook-Signatur eines konfigurierten Absenders. | Mit dem Signaturschlüssel des Absenders signieren und die Uhrzeit prüfen. |
| `event_invalid` | 422 | Ein Event, dessen Umschlag CloudEvents oder die Absenderregeln von konto nicht zulassen. | Den Umschlag des Ereignisses nach CloudEvents korrigieren. |
| `document_invalid` | 422 | Ein Profildokument mit einem Feld, das sein Profil nicht zulässt, das fehlt oder einen anderen Typ hat. Das Detail nennt den Pfad des Felds, etwa `party: unknown field nickname`. | Das Dokument nach seinem Profil korrigieren; die Meldung nennt das Feld. |
| `event_conflict` | 422 | Eine Event-ID, die zuvor vom selben Absender und derselben Quelle mit anderem Inhalt gesehen wurde. | Für geänderten Inhalt eine neue Ereignis-ID verwenden; IDs werden nie wiederverwendet. |
| `profile_not_consumed` | 422 | Ein Event eines Profils, das konto nicht verarbeitet. | Dieses Profil nicht an konto senden; konto liest es nicht. |
| `terms_missing` | 422 | Für den Vertrag sind keine Inkassobedingungen gespeichert. | Die Inkassobedingungen des Vertrags vom Erzeuger senden lassen oder mitgeben. |
| `site_not_eligible` | 422 | Eine Lieferstelle, die dem Konto bei der Engine des Vertrags nicht zugeordnet oder nicht aktiv ist. | Nur Lieferstellen nennen, die diesem Vertragskonto beim Erzeuger des Vertrags zugeordnet und aktiv sind. |
| `sites_required` | 422 | Eine freigegebene Sperrung nennt keine Lieferstelle. | Bei der Freigabe die zu sperrenden Lieferstellen nennen. |
| `site_bound` | 409 | Eine Lieferstelle, die mit anderem Inhalt einem Konto zugeordnet ist; zuerst die Zuordnung aufheben. | Die Zuordnung der Lieferstelle zuerst aufheben, dann neu zuordnen. |
| `account_unresolved` | 422 | Eine Position ohne Konto, die keine einzelne Einspeisestelle ihrer Engine einem Konto zuordnet. | Die Einspeisestelle genau einem Vertragskonto zuordnen (Zweck feed-in) oder das Konto in der Position nennen. |
| `site_purpose_mixed` | 409 | Eine Lieferstelle, deren Zweck von den übrigen aktiven Lieferstellen des Kontos abweicht. | Bezug und Einspeisung auf getrennten Vertragskonten führen. |
| `self_billing_missing` | 422 | Eine Gutschrift ohne die Vereinbarung des Erzeugers, seine Steueridentifikation oder ein geprüftes Auszahlungskonto. | Gutschriftsvereinbarung mit Datum, Steuernummer oder USt-IdNr. und ein geprüftes Auszahlungskonto hinterlegen. |
| `payout_account_unverified` | 409 | Eine Auszahlung auf ein Konto, das keine zweite Person geprüft hat oder das sich seitdem geändert hat. | Das Auszahlungskonto von einer zweiten Person prüfen lassen und neu prüfen. |
| `four_eyes` | 409 | Dieselbe Person hat ein Auszahlungskonto erfasst und würde es prüfen. | Eine andere Person prüft das Auszahlungskonto. |
| `staff_last` | 409 | Eine Mitarbeiterin oder ein Mitarbeiter würde den letzten aktuellen Zugang am Arbeitsplatz des Unternehmens beenden. | Zuerst eine Kollegin oder einen Kollegen einladen; der letzte Zugang am Arbeitsplatz bleibt. |
| `query_too_short` | 422 | Eine Suche mit weniger als 2 oder mehr als 100 Zeichen. | Mindestens 2 und höchstens 100 Zeichen eingeben. |
| `idempotency_key_invalid` | 400 | Ein `Idempotency-Key`, der leer, zu lang oder kein druckbares ASCII ist. | Einen Idempotency-Key aus 1 bis 255 druckbaren ASCII-Zeichen senden. |
| `idempotency_key_mismatch` | 400 | Ein `Idempotency-Key`, der von der eigenen Referenz im Body abweicht. | Den Idempotency-Key gleich der Referenz im Inhalt (client_reference oder id) setzen. |
| `idempotency_key_reused` | 422 | Ein `Idempotency-Key`, der zuvor für eine andere Anfrage verwendet wurde. | Für eine andere Anfrage einen neuen Idempotency-Key verwenden. |
| `idempotency_key_in_flight` | 409 | Ein `Idempotency-Key`, dessen erste Anfrage noch läuft. | Kurz warten und dieselbe Anfrage erneut senden; die erste läuft noch. |
| `precondition_required` | 428 | Eine Änderung einer bestehenden Ressource ohne `If-Match` [RFC 6585 § 3]. | Den Stand zuerst lesen und seinen ETag als If-Match mitsenden. |
| `precondition_failed` | 412 | Eine Änderung, deren `If-Match` einen Stand nennt, den die Ressource nicht mehr hat [RFC 9110 § 13.1.1]. | Der Stand wurde inzwischen geändert: neu lesen, prüfen und mit dem neuen ETag erneut senden. |
| `evidence_foreign` | 422 | Ein Nachweisdokument, dessen Digest nicht der ist, den die Position trägt. | Genau das Dokument senden, dessen Prüfsumme die Position nennt; nach einer Änderung die Position korrigieren. |
| `evidence_invalid` | 422 | Eine Nachweisreihe, die den Zeitraum der Position nicht abdeckt oder nicht ihre Menge ergibt. | Die Reihe muss den Leistungszeitraum lückenlos abdecken und genau die Menge der Position ergeben. |
| `evidence_missing` | 409 | Der Nachweis der Position, die eine Korrektur korrigiert, liegt nicht vor. | Zuerst den Nachweis der korrigierten Position senden. |
| `clock_real` | 409 | Die Uhr ist die des Systems und lässt sich nicht stellen. | Eine stellbare Uhr gibt es nur in der Entwicklung (KONTO_CLOCK). |
| `ledger_off` | 409 | Für den Gläubiger ist keine Kontierung für das Hauptbuch konfiguriert. | Die Kontierung für das Hauptbuch in KONTO_LEDGER eintragen und kontod neu starten. |
| `ledger_unmapped` | 422 | Eine Buchung liegt auf einem Konto, das die Kontierung nicht nennt; das Detail nennt jeden Pfad, seit wann und ein Beispiel. | Die genannten Konten in KONTO_LEDGER zuordnen, kontod neu starten und erneut übergeben. |
| `handover_settled` | 409 | Eine Übergabe, deren Ergebnis sich so nicht ändern kann: gebucht behält ihre Referenz, eine ersetzte nimmt keine Meldung an. | Eine gebuchte Übergabe behält ihre Belegnummer; eine ersetzte nimmt keine Meldung mehr an. |
| `datev_refused` | 422 | DATEV würde den Buchungsstapel nicht importieren; das Detail nennt Zeile und Feld, nie den Wert. | Den Stapel mit einer Zeile je Buchung abrufen; sonst die genannte Zeile und das Feld prüfen. |
| `statement_foreign` | 403 | Die Bankdatei gehört zu einem anderen Konto als dem eigenen, oder ein Statusbericht nennt keinen Lauf von konto. | Nur Auszüge und Meldungen des eigenen Kontos (IBAN aus der Konfiguration) hochladen. |
| `statement_unbalanced` | 422 | Die Bankdatei ist nicht lesbar, oder ihre Salden oder Einzelumsätze gehen nicht auf. | Die Datei unverändert erneut bei der Bank abrufen; sie ist unvollständig oder verändert. |
| `bank_file_changed` | 422 | Unter derselben Nachrichten-ID der Bank wurde eine andere Datei gelesen. | Die Datei unverändert hochladen; eine geänderte Datei braucht eine neue Nachrichten-ID der Bank. |
| `not_a_target_day` | 422 | Der Einzugstag ist kein TARGET-Geschäftstag nach dem Tag des Laufs innerhalb von 14 Tagen; der Betreff nennt den nächsten möglichen Tag. | Einen TARGET2-Geschäftstag wählen, frühestens den nächsten und höchstens 14 Tage im Voraus. |
| `import_unbalanced` | 422 | Die Posten eines übernommenen Kontos ergeben nicht seinen Saldo oder die Salden nicht die Summe; der Betreff nennt jedes abweichende Konto. | Die genannten Konten im Altsystem abstimmen und die Übernahme vollständig erneut senden. |
| `import_conflict` | 409 | Ein übernommenes Konto hat in konto bereits Buchungen oder ein Mandat, oder die Kennung der Übernahme wurde für andere Daten verwendet. | Konten mit Buchungen nicht erneut übernehmen; für eine neue Übernahme eine neue Kennung wählen. |

kontod antwortet außerdem in vier Fällen ohne Ablehnungscode: `400 bad_request` für einen
Body, der kein JSON ist, `422 unprocessable_body` für ein unbekanntes oder ungültiges Feld
(im Detail benannt), `404 not_found` für eine unbekannte Rechnung oder Zustellung und `401`
ohne Body für ein fehlendes oder unbekanntes Token.
