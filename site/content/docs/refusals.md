+++
title = "Refusal codes"
description = "Every refusal konto gives: its stable code, HTTP status, when it happens and what a clerk does about it."
weight = 110

[extra]
seo_title = "Refusal codes: errors, HTTP status and remedy"
topic = "Reference"
+++

When konto cannot do what was asked, it refuses with a stable code, a German message
that names what is wrong, and a German hint that says what to do. The crates return a
`Refusal`; kontod answers with an RFC 9457 problem document:

```json
{
  "type": "urn:konto:refusal:holder_missing",
  "title": "Den Rechnungsempfänger des Vertragskontos hinterlegen.",
  "status": 422,
  "detail": "Für VK-1000123 ist kein Rechnungsempfänger hinterlegt (PUT /v1/accounts/VK-1000123/holder)."
}
```

`type` carries the code, `title` the hint and `detail` the message. Match on the code;
the texts are for people and may be reworded. A test keeps this table equal to the code.

| Code | Status | When | Hint |
|---|---|---|---|
| `invalid_id` | 422 | An identifier is empty, too long or contains control characters. | Kennung prüfen: 1 bis 128 Zeichen, keine Steuerzeichen. |
| `invalid_period` | 422 | A period does not end after it starts, or a date is out of range. | Zeitraum prüfen: Das Ende muss nach dem Beginn liegen. |
| `invalid_text` | 422 | A text is too long or contains control characters. | Text kürzen (höchstens 4.096 Byte) und Steuerzeichen entfernen. |
| `currency_not_supported` | 422 | Only euro is supported. | Nur Beträge in Euro (EUR) abrechnen. |
| `foreign_input` | 403 | A charge or payment belongs to another contract account or creditor. | Die Position gehört zu einem anderen Vertragskonto oder Gläubiger; aus dieser Rechnung entfernen. |
| `foreign_contract` | 403 | An engine names a contract, or a section's producer, of another engine. | Nur zu eigenen Verträgen liefern: Vertrag und Erzeuger müssen die eigene Sparte nennen. |
| `duplicate_id` | 422 | An identifier occurs twice in one request, or already names other content. | Jede Kennung nur einmal vergeben; geänderter Inhalt braucht eine neue. |
| `cancellation_mismatch` | 422 | A cancellation is not the exact opposite of the invoice it names, comes second, or names a bill konto made. | Das Storno mit genau den umgekehrten Beträgen der stornierten Rechnung senden, je Rechnung einmal. |
| `unknown_section` | 422 | A charge names a section that was not supplied. | Den fehlenden Abschnitt vom Erzeuger mitliefern lassen. |
| `empty_section` | 422 | A section was supplied without a charge. | Den Abschnitt ohne Position weglassen. |
| `nothing_to_bill` | 422 | No open charge ends in the period. | Nichts zu tun, oder mit einem späteren charges_end im Voraus abrechnen. |
| `charge_outside_period` | 422 | A regular charge lies outside the bill period. | Die Position einer passenden Rechnung zuordnen oder als Korrektur kennzeichnen. |
| `due_before_issue` | 422 | The due date lies before the issue date. | Das Fälligkeitsdatum auf oder nach das Rechnungsdatum legen. |
| `out_of_scope_mixed` | 422 | A charge not subject to VAT shares a document with taxed charges. | Nicht umsatzsteuerbare Positionen auf einer eigenen Aufstellung abrechnen. |
| `invalid_amount` | 422 | A VAT treatment or an amount is not valid for an invoice. | Betrag oder Umsatzsteuer beim Erzeuger prüfen lassen und neu bewerten. |
| `too_large` | 413 | A document exceeds the per-document limits. | Die Rechnung auf mehrere Rechnungen oder Zeiträume aufteilen. |
| `overflow` | 422 | An amount left the range exact arithmetic can hold. | Die Beträge beim Erzeuger prüfen lassen: Sie sind unplausibel groß. |
| `number_not_next` | 409 | The invoice number does not directly follow the previous one. | Die nächste freie Nummer der Nummernkreis-Reihe verwenden. |
| `bills_not_comparable` | 422 | Two bills of different accounts or creditors cannot be compared. | Nur Rechnungen desselben Vertragskontos und Gläubigers vergleichen. |
| `review_not_issued_here` | 422 | A review was altered or issued by another deployment. | Die Prüfung neu anfordern; diese ist ungültig. |
| `review_already_used` | 409 | A review was already confirmed once. | Nichts tun: Die Aktion wurde bereits ausgeführt. Den Beleg aufrufen. |
| `review_for_other_request` | 422 | A review belongs to another action, actor or request. | Die Prüfung zur richtigen Aktion neu anfordern und erneut bestätigen. |
| `unknown_terms` | 422 | Collection terms of an unknown version, field or claim state. | Die Inkassobedingungen beim Erzeuger in Version 1 anfordern. |
| `public_law_claim` | 422 | A public-law fee follows its own enforcement track. | Öffentlich-rechtliche Gebühren im Verwaltungsverfahren beitreiben, nicht mahnen. |
| `stale_evidence` | 409 | The facts changed since the proposal. | Neu prüfen und erneut bestätigen: Seit der Prüfung hat sich eine Eingabe geändert. |
| `reason_missing` | 422 | An approval needs a reason. | Die Begründung der Entscheidung eintragen. |
| `plan_out_of_range` | 422 | A plan length outside the allowed range. | Eine Ratenzahl innerhalb des genannten Bereichs wählen. |
| `date_before_letter` | 422 | An evaluation date before a recorded letter. | Das Bewertungsdatum prüfen: Es liegt vor einem bereits versandten Schreiben. |
| `not_proposable` | 422 | No suspension may be proposed for this contract now. | Die genannten Hinderungsgründe zuerst ausräumen. |
| `outside_books` | 422 | A date outside the years the books define. | Die Bücher für das Jahr anlegen oder das Datum prüfen. |
| `not_sealed` | 422 | Only a sealed bill is booked. | Die Rechnung zuerst ausstellen; eine Vorschau wird nicht gebucht. |
| `not_booked` | 404 | A payment or item that the books do not hold. | Die Zahlung zuerst buchen. |
| `ledger_rejected` | 422 | The ledger refused a booking. | Die Buchung prüfen; der Code nennt die verletzte Regel des Hauptbuchs. |
| `integrity_failure` | 503 | Stored books do not replay to their recorded state. | Den Betrieb informieren: Die gespeicherten Buchungen stimmen nicht mit ihrer Prüfsumme überein. |
| `role_forbidden` | 403 | The caller's role may not do this. | Diesen Schritt mit einem Zugang der Rolle clerk ausführen. |
| `holder_missing` | 422 | No account holder is recorded for the account. | Den Rechnungsempfänger des Vertragskontos hinterlegen. |
| `einvoice_rejected` | 422 | The e-invoice breaks a rule of its profile. | Die genannten Regeln in den Stammdaten von Rechnungssteller oder Empfänger beheben. |
| `delivery_settled` | 409 | A delivery was already reported otherwise, or is not in the state the step needs. | Den Stand der Zustellung lesen; eine gescheiterte Zustellung erneut einreihen. |
| `transmission_settled` | 409 | A run's way to the bank was already reported otherwise, or is not in the state the step needs. | Den Stand der Übermittlung lesen; einen ungewissen Auftrag erst nach Prüfung bei der Bank erneut senden. |
| `not_signed_in` | 401 | No session, or one that expired or ended. | Erneut anmelden, mit dem Passkey oder dem Kunden-Login. |
| `invitation_invalid` | 422 | An invitation code that is unknown, used, replaced, revoked or expired. | Einen neuen Einladungscode beim Kundenservice oder beim Kontoinhaber anfordern. |
| `signin_failed` | 401 | A passkey ceremony or a provider login that did not verify; one code for every cause, on purpose. | Erneut anmelden, mit dem Passkey oder dem Kunden-Login dieses Kontos. |
| `signin_unavailable` | 503 | Too many sign-ins are open right now, or the sign-in provider cannot be reached. | In wenigen Minuten erneut versuchen. |
| `signin_off` | 422 | Customer sign-in is not configured here, or not for this creditor. | Den Kundenservice fragen; die Anmeldung ist hier nicht eingerichtet. |
| `signin_cancelled` | 401 | The customer cancelled at the sign-in provider; in the portal's address only. | Erneut anmelden, wenn Sie fortfahren möchten. |
| `signin_unlinked` | 401 | A provider login no person is linked to yet, and no invitation; in the portal's address only. | Einmalig den Einladungscode aus dem Brief oder der E-Mail eingeben. |
| `foreign_origin` | 403 | A call with a customer's session from a page of another origin. | Die Aktion auf der Seite des Kundenkontos ausführen. |
| `reauth_required` | 403 | A change that needs a sign-in within the last 15 minutes, from an older session. | Zur Sicherheit erneut anmelden und die Änderung dann bestätigen. |
| `consent_missing` | 422 | An agreement the change needs, to the mandate text or to bills by e-mail, was not given. | Die Zustimmung erteilen, um fortzufahren. |
| `einvoice_route_missing` | 422 | A business in Germany would receive bills on paper alone: no PEPPOL participant and no e-mail address for its e-invoice [UStG § 14 Abs. 2 Satz 2 Nr. 1]. | Eine E-Mail-Adresse oder PEPPOL-Teilnehmerkennung für die E-Rechnung angeben. |
| `direct_debit_unavailable` | 422 | Direct debit needs the creditor's Gläubiger-ID, which is not configured. | Per Überweisung zahlen; für Lastschriften fehlt die Gläubiger-ID des Unternehmens. |
| `creditor_required` | 422 | A session with accounts at several creditors names none on an account or bill route. | Das Unternehmen mit ?creditor= nennen; GET /v1/me listet sie. |
| `correction_unknown` | 422 | A correction names a charge konto never received for this account, or a correction instead of the original line. | Die Korrektur muss die ursprüngliche, gelieferte Position desselben Vertragskontos nennen. |
| `correction_vat_changed` | 422 | A correction has another VAT category or rate than the charge it corrects. | Die Korrektur mit Steuerkategorie und Steuersatz der korrigierten Position liefern. |
| `correction_unbalanced` | 422 | A correction would bill a line twice: it takes the line past zero, or bills it at another unit or price while the line still stands at its own. | Höchstens bis null korrigieren; einen neuen Preis als Storno und Neuberechnung in einer Lieferung senden. |
| `correction_conflict` | 409 | Another delivery corrected the same line at the same moment; nothing was stored. | Die Lieferung unverändert erneut senden. |
| `event_signature` | 401 | An event without a valid webhook signature of a configured sender. | Mit dem Signaturschlüssel des Absenders signieren und die Uhrzeit prüfen. |
| `event_invalid` | 422 | An event whose envelope CloudEvents or konto's sender rules do not allow. | Den Umschlag des Ereignisses nach CloudEvents korrigieren. |
| `document_invalid` | 422 | A profile document with a member its profile does not allow, lacks or types otherwise. The detail names the member's path, such as `party: unknown field nickname`. | Das Dokument nach seinem Profil korrigieren; die Meldung nennt das Feld. |
| `event_conflict` | 422 | An event id seen before from the same sender and source, with other content. | Für geänderten Inhalt eine neue Ereignis-ID verwenden; IDs werden nie wiederverwendet. |
| `profile_not_consumed` | 422 | An event of a profile konto does not consume. | Dieses Profil nicht an konto senden; konto liest es nicht. |
| `terms_missing` | 422 | No collection terms are stored for the contract. | Die Inkassobedingungen des Vertrags vom Erzeuger senden lassen oder mitgeben. |
| `site_not_eligible` | 422 | A site that is not bound to the account at the contract's engine, or not active. | Nur Lieferstellen nennen, die diesem Vertragskonto beim Erzeuger des Vertrags zugeordnet und aktiv sind. |
| `sites_required` | 422 | An approved suspension names no site. | Bei der Freigabe die zu sperrenden Lieferstellen nennen. |
| `site_bound` | 409 | A site bound to an account with other content; revoke it first. | Die Zuordnung der Lieferstelle zuerst aufheben, dann neu zuordnen. |
| `account_unresolved` | 422 | A charge without account that no single feed-in site of its engine resolves to an account. | Die Einspeisestelle genau einem Vertragskonto zuordnen (Zweck feed-in) oder das Konto in der Position nennen. |
| `site_purpose_mixed` | 409 | A site whose purpose differs from the account's other active sites. | Bezug und Einspeisung auf getrennten Vertragskonten führen. |
| `self_billing_missing` | 422 | A Gutschrift without the generator's agreement, tax identification or verified payout account. | Gutschriftsvereinbarung mit Datum, Steuernummer oder USt-IdNr. und ein geprüftes Auszahlungskonto hinterlegen. |
| `payout_account_unverified` | 409 | A payout to an account no second person has verified, or that changed since. | Das Auszahlungskonto von einer zweiten Person prüfen lassen und neu prüfen. |
| `four_eyes` | 409 | The same person entered and would verify a payout account. | Eine andere Person prüft das Auszahlungskonto. |
| `staff_last` | 409 | A staff member would end the last current staff grant of the company. | Zuerst eine Kollegin oder einen Kollegen einladen; der letzte Zugang am Arbeitsplatz bleibt. |
| `query_too_short` | 422 | A search under 2 or over 100 characters. | Mindestens 2 und höchstens 100 Zeichen eingeben. |
| `idempotency_key_invalid` | 400 | An `Idempotency-Key` that is empty, too long or not printable ASCII. | Einen Idempotency-Key aus 1 bis 255 druckbaren ASCII-Zeichen senden. |
| `idempotency_key_mismatch` | 400 | An `Idempotency-Key` that differs from the body's own reference. | Den Idempotency-Key gleich der Referenz im Inhalt (client_reference oder id) setzen. |
| `idempotency_key_reused` | 422 | An `Idempotency-Key` used before for another request. | Für eine andere Anfrage einen neuen Idempotency-Key verwenden. |
| `idempotency_key_in_flight` | 409 | An `Idempotency-Key` whose first request is still running. | Kurz warten und dieselbe Anfrage erneut senden; die erste läuft noch. |
| `precondition_required` | 428 | A change of an existing resource without `If-Match` [RFC 6585 § 3]. | Den Stand zuerst lesen und seinen ETag als If-Match mitsenden. |
| `precondition_failed` | 412 | A change whose `If-Match` names a state the resource is no longer in [RFC 9110 § 13.1.1]. | Der Stand wurde inzwischen geändert: neu lesen, prüfen und mit dem neuen ETag erneut senden. |
| `evidence_foreign` | 422 | An evidence document whose digest is not the one the charge carries. | Genau das Dokument senden, dessen Prüfsumme die Position nennt; nach einer Änderung die Position korrigieren. |
| `evidence_invalid` | 422 | An evidence trace that does not cover the charge's period or add up to its quantity. | Die Reihe muss den Leistungszeitraum lückenlos abdecken und genau die Menge der Position ergeben. |
| `evidence_missing` | 409 | The evidence of the charge a correction corrects is not there. | Zuerst den Nachweis der korrigierten Position senden. |
| `clock_real` | 409 | The clock is the system's and cannot be set. | Eine stellbare Uhr gibt es nur in der Entwicklung (KONTO_CLOCK). |
| `ledger_off` | 409 | No general ledger mapping is configured for the creditor. | Die Kontierung für das Hauptbuch in KONTO_LEDGER eintragen und kontod neu starten. |
| `ledger_unmapped` | 422 | A booking is on an account the mapping does not name; the detail names every path, since when and an example. | Die genannten Konten in KONTO_LEDGER zuordnen, kontod neu starten und erneut übergeben. |
| `handover_settled` | 409 | An Übergabe whose outcome cannot change this way: posted keeps its reference, a superseded one takes no report. | Eine gebuchte Übergabe behält ihre Belegnummer; eine ersetzte nimmt keine Meldung mehr an. |
| `datev_refused` | 422 | DATEV would not import the booking batch; the detail names the line and field, never the value. | Den Stapel mit einer Zeile je Buchung abrufen; sonst die genannte Zeile und das Feld prüfen. |
| `statement_foreign` | 403 | The bank file belongs to another account than the creditor's own, or a status report names no run of konto. | Nur Auszüge und Meldungen des eigenen Kontos (IBAN aus der Konfiguration) hochladen. |
| `statement_unbalanced` | 422 | The bank file cannot be read, or its balances or batch details do not add up. | Die Datei unverändert erneut bei der Bank abrufen; sie ist unvollständig oder verändert. |
| `bank_file_changed` | 422 | Another file was read under the same message id of the bank. | Die Datei unverändert hochladen; eine geänderte Datei braucht eine neue Nachrichten-ID der Bank. |
| `not_a_target_day` | 422 | The collection day is no TARGET business day after the run's day within 14 days; the subject names the next possible day. | Einen TARGET2-Geschäftstag wählen, frühestens den nächsten und höchstens 14 Tage im Voraus. |
| `import_unbalanced` | 422 | An imported account's items do not add up to its balance, or the balances not to the total; the subject lists every account that differs. | Die genannten Konten im Altsystem abstimmen und die Übernahme vollständig erneut senden. |
| `import_conflict` | 409 | An imported account already has bookings or a mandate in konto, or the import id was used for other data. | Konten mit Buchungen nicht erneut übernehmen; für eine neue Übernahme eine neue Kennung wählen. |

kontod also answers without a refusal code in four cases: `400 bad_request` for a body
that is not JSON, `422 unprocessable_body` for an unknown or invalid field (named in the
detail), `404 not_found` for an unknown bill or delivery, and `401` without a body for a
missing or unknown token.
