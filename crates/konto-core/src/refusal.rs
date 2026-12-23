//! Why konto said no: a stable kind for machines and a German message for the clerk.

use core::fmt;

use serde::{Deserialize, Serialize};

/// The stable, machine-readable reason for a refusal. Serialised as its `snake_case` code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefusalKind {
    /// An identifier is empty, too long or contains control characters.
    InvalidId,
    /// A period does not end after it starts, or a date is out of range.
    InvalidPeriod,
    /// A text is too long or contains control characters.
    InvalidText,
    /// Only euro is supported.
    CurrencyNotSupported,
    /// A charge or payment belongs to another contract account or creditor.
    ForeignInput,
    /// An engine names a contract, or a section's producer, of another engine.
    ForeignContract,
    /// An identifier occurs twice.
    DuplicateId,
    /// A charge names a section that was not supplied.
    UnknownSection,
    /// A section was supplied without a charge.
    EmptySection,
    /// No charge is billable: the account has nothing to bill.
    NothingToBill,
    /// A regular charge lies outside the bill period.
    ChargeOutsidePeriod,
    /// The due date lies before the issue date.
    DueBeforeIssue,
    /// A charge not subject to VAT shares a document with taxed charges.
    OutOfScopeMixed,
    /// A VAT treatment or an amount is not valid for an invoice.
    InvalidAmount,
    /// A document exceeds the per-document limits.
    TooLarge,
    /// An amount left the range exact arithmetic can hold.
    Overflow,
    /// The invoice number does not directly follow the previous one.
    NumberNotNext,
    /// Two bills of different accounts or creditors cannot be compared.
    BillsNotComparable,
    /// A review was altered or issued by another deployment.
    ReviewNotIssuedHere,
    /// A review was already confirmed once.
    ReviewAlreadyUsed,
    /// A review belongs to another action, actor or request.
    ReviewForOtherRequest,
    /// Collection terms of an unknown version, field or claim state.
    UnknownTerms,
    /// A public-law fee follows its own enforcement track.
    PublicLawClaim,
    /// The facts changed since the proposal.
    StaleEvidence,
    /// An approval needs a reason.
    ReasonMissing,
    /// A plan length outside the allowed range.
    PlanOutOfRange,
    /// An evaluation date before a recorded letter.
    DateBeforeLetter,
    /// No suspension may be proposed for this contract now.
    NotProposable,
    /// A date outside the years the books define.
    OutsideBooks,
    /// Only a sealed bill is booked.
    NotSealed,
    /// A payment or item that the books do not hold.
    NotBooked,
    /// The ledger refused a booking.
    LedgerRejected,
    /// Stored books do not replay to their recorded state.
    IntegrityFailure,
    /// The caller's role may not do this.
    RoleForbidden,
    /// No account holder is recorded for the account.
    HolderMissing,
    /// The e-invoice breaks a rule of its profile.
    EinvoiceRejected,
    /// A delivery was already reported otherwise, or is not in the state the step needs.
    DeliverySettled,
    /// A run's way to the bank was already reported otherwise, or is not in the state the
    /// step needs.
    TransmissionSettled,
    /// No session, or one that expired or ended.
    NotSignedIn,
    /// An invitation code that is unknown, used, replaced, revoked or expired.
    InvitationInvalid,
    /// A passkey ceremony or a provider login that did not verify. One kind for every cause,
    /// on purpose.
    SigninFailed,
    /// Too many sign-ins are open right now.
    SigninUnavailable,
    /// Customer sign-in is not configured here, or not for this creditor.
    SigninOff,
    /// The customer cancelled the sign-in at the provider.
    SigninCancelled,
    /// A login at the provider that no person is linked to yet, and no invitation.
    SigninUnlinked,
    /// A state-changing call with a session from a page of another origin.
    ForeignOrigin,
    /// A change that needs a recent sign-in, from an older session.
    ReauthRequired,
    /// An agreement or consent the change needs was not given.
    ConsentMissing,
    /// A business in Germany would receive bills on paper alone: it has neither a PEPPOL
    /// participant nor an e-mail address for its e-invoice.
    EinvoiceRouteMissing,
    /// Direct debit needs the creditor's Gläubiger-ID, which is not configured.
    DirectDebitUnavailable,
    /// A session with accounts at several creditors names none on an account or bill route.
    CreditorRequired,
    /// A correction names a charge konto never received for this account, or a correction
    /// instead of the original line.
    CorrectionUnknown,
    /// A correction has another VAT category or rate than the charge it corrects.
    CorrectionVatChanged,
    /// A correction would bill a line twice: it turns the line into its opposite, or bills
    /// it at another price while the line still stands at its own.
    CorrectionUnbalanced,
    /// Another delivery corrected the same line at the same moment; nothing was stored.
    CorrectionConflict,
    /// An event without a valid webhook signature of a configured sender.
    EventSignature,
    /// An event whose envelope CloudEvents or konto's sender rules do not allow.
    EventInvalid,
    /// A profile document with a member its profile does not allow, lacks or types otherwise.
    DocumentInvalid,
    /// An event id seen before from the same sender and source, with other content.
    EventConflict,
    /// An event of a profile konto does not consume.
    ProfileNotConsumed,
    /// No collection terms are stored for the contract.
    TermsMissing,
    /// A site that is not bound to the account at the contract's engine, or not active.
    SiteNotEligible,
    /// An approved suspension names no site.
    SitesRequired,
    /// A site bound to an account with other content; revoke it first.
    SiteBound,
    /// A charge without account that no single feed-in site of its engine resolves to an account.
    AccountUnresolved,
    /// A site whose purpose differs from the account's other active sites.
    SitePurposeMixed,
    /// A Gutschrift without the generator's agreement, tax identification or verified payout account.
    SelfBillingMissing,
    /// A payout to an account no second person has verified, or that changed since.
    PayoutAccountUnverified,
    /// The same person entered and would verify a payout account.
    FourEyes,
    /// An `Idempotency-Key` that is empty, too long or not printable ASCII.
    IdempotencyKeyInvalid,
    /// An `Idempotency-Key` that differs from the body's own reference.
    IdempotencyKeyMismatch,
    /// An `Idempotency-Key` used before for another request.
    IdempotencyKeyReused,
    /// An `Idempotency-Key` whose first request is still running.
    IdempotencyKeyInFlight,
    /// A change of an existing resource without `If-Match` [RFC 6585 § 3].
    PreconditionRequired,
    /// A change whose `If-Match` names a state the resource is no longer in
    /// [RFC 9110 § 13.1.1].
    PreconditionFailed,
    /// Ending the last current staff grant of a creditor from a staff session.
    StaffLast,
    /// A search shorter than 2 or longer than 100 characters.
    QueryTooShort,
    /// An evidence document whose digest is not the one the charge carries.
    EvidenceForeign,
    /// An evidence trace that does not cover the charge's period or add up to its quantity.
    EvidenceInvalid,
    /// The evidence of the charge a correction corrects is not there.
    EvidenceMissing,
    /// The clock is the system's and cannot be set.
    ClockReal,
    /// The creditor hands no books to a general ledger: no mapping is configured.
    LedgerOff,
    /// A booking is on an account the mapping does not name.
    LedgerUnmapped,
    /// The Übergabe's outcome is settled and cannot change this way.
    HandoverSettled,
    /// DATEV would not import the booking batch.
    DatevRefused,
    /// A bank file of an account that is not the creditor's.
    StatementForeign,
    /// A bank statement whose entries do not add up to its balances, or a line without amount or direction.
    StatementUnbalanced,
    /// A bank file whose message id was imported before with other content.
    BankFileChanged,
    /// A collection day that is no TARGET2 business day, or outside the presentation window.
    NotATargetDay,
    /// An import whose items do not add up to an account's balance, or whose balances miss the total.
    ImportUnbalanced,
    /// An import of an account that already holds items, or of an import id used with other content.
    ImportConflict,
    /// A cancellation that is not the exact opposite of an uncancelled invoice from elsewhere.
    CancellationMismatch,
}

impl RefusalKind {
    /// Every kind, for the message catalogue.
    pub const ALL: [Self; 92] = [
        Self::InvalidId,
        Self::InvalidPeriod,
        Self::InvalidText,
        Self::CurrencyNotSupported,
        Self::ForeignInput,
        Self::ForeignContract,
        Self::DuplicateId,
        Self::UnknownSection,
        Self::EmptySection,
        Self::NothingToBill,
        Self::ChargeOutsidePeriod,
        Self::DueBeforeIssue,
        Self::OutOfScopeMixed,
        Self::InvalidAmount,
        Self::TooLarge,
        Self::Overflow,
        Self::NumberNotNext,
        Self::BillsNotComparable,
        Self::ReviewNotIssuedHere,
        Self::ReviewAlreadyUsed,
        Self::ReviewForOtherRequest,
        Self::UnknownTerms,
        Self::PublicLawClaim,
        Self::StaleEvidence,
        Self::ReasonMissing,
        Self::PlanOutOfRange,
        Self::DateBeforeLetter,
        Self::NotProposable,
        Self::OutsideBooks,
        Self::NotSealed,
        Self::NotBooked,
        Self::LedgerRejected,
        Self::IntegrityFailure,
        Self::RoleForbidden,
        Self::HolderMissing,
        Self::EinvoiceRejected,
        Self::DeliverySettled,
        Self::TransmissionSettled,
        Self::NotSignedIn,
        Self::InvitationInvalid,
        Self::SigninFailed,
        Self::SigninUnavailable,
        Self::SigninOff,
        Self::SigninCancelled,
        Self::SigninUnlinked,
        Self::ForeignOrigin,
        Self::ReauthRequired,
        Self::ConsentMissing,
        Self::EinvoiceRouteMissing,
        Self::DirectDebitUnavailable,
        Self::CreditorRequired,
        Self::CorrectionUnknown,
        Self::CorrectionVatChanged,
        Self::CorrectionUnbalanced,
        Self::CorrectionConflict,
        Self::EventSignature,
        Self::EventInvalid,
        Self::DocumentInvalid,
        Self::EventConflict,
        Self::ProfileNotConsumed,
        Self::TermsMissing,
        Self::SiteNotEligible,
        Self::SitesRequired,
        Self::SiteBound,
        Self::AccountUnresolved,
        Self::SitePurposeMixed,
        Self::SelfBillingMissing,
        Self::PayoutAccountUnverified,
        Self::FourEyes,
        Self::IdempotencyKeyInvalid,
        Self::IdempotencyKeyMismatch,
        Self::IdempotencyKeyReused,
        Self::IdempotencyKeyInFlight,
        Self::PreconditionRequired,
        Self::PreconditionFailed,
        Self::StaffLast,
        Self::QueryTooShort,
        Self::EvidenceForeign,
        Self::EvidenceInvalid,
        Self::EvidenceMissing,
        Self::ClockReal,
        Self::LedgerOff,
        Self::LedgerUnmapped,
        Self::HandoverSettled,
        Self::DatevRefused,
        Self::StatementForeign,
        Self::StatementUnbalanced,
        Self::BankFileChanged,
        Self::NotATargetDay,
        Self::ImportUnbalanced,
        Self::ImportConflict,
        Self::CancellationMismatch,
    ];

    /// The stable code, as serialised.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidId => "invalid_id",
            Self::InvalidPeriod => "invalid_period",
            Self::InvalidText => "invalid_text",
            Self::CurrencyNotSupported => "currency_not_supported",
            Self::ForeignInput => "foreign_input",
            Self::ForeignContract => "foreign_contract",
            Self::DuplicateId => "duplicate_id",
            Self::UnknownSection => "unknown_section",
            Self::EmptySection => "empty_section",
            Self::NothingToBill => "nothing_to_bill",
            Self::ChargeOutsidePeriod => "charge_outside_period",
            Self::DueBeforeIssue => "due_before_issue",
            Self::OutOfScopeMixed => "out_of_scope_mixed",
            Self::InvalidAmount => "invalid_amount",
            Self::TooLarge => "too_large",
            Self::Overflow => "overflow",
            Self::NumberNotNext => "number_not_next",
            Self::BillsNotComparable => "bills_not_comparable",
            Self::ReviewNotIssuedHere => "review_not_issued_here",
            Self::ReviewAlreadyUsed => "review_already_used",
            Self::ReviewForOtherRequest => "review_for_other_request",
            Self::UnknownTerms => "unknown_terms",
            Self::PublicLawClaim => "public_law_claim",
            Self::StaleEvidence => "stale_evidence",
            Self::ReasonMissing => "reason_missing",
            Self::PlanOutOfRange => "plan_out_of_range",
            Self::DateBeforeLetter => "date_before_letter",
            Self::NotProposable => "not_proposable",
            Self::OutsideBooks => "outside_books",
            Self::NotSealed => "not_sealed",
            Self::NotBooked => "not_booked",
            Self::LedgerRejected => "ledger_rejected",
            Self::IntegrityFailure => "integrity_failure",
            Self::RoleForbidden => "role_forbidden",
            Self::HolderMissing => "holder_missing",
            Self::EinvoiceRejected => "einvoice_rejected",
            Self::DeliverySettled => "delivery_settled",
            Self::TransmissionSettled => "transmission_settled",
            Self::NotSignedIn => "not_signed_in",
            Self::InvitationInvalid => "invitation_invalid",
            Self::SigninFailed => "signin_failed",
            Self::SigninUnavailable => "signin_unavailable",
            Self::SigninOff => "signin_off",
            Self::SigninCancelled => "signin_cancelled",
            Self::SigninUnlinked => "signin_unlinked",
            Self::ForeignOrigin => "foreign_origin",
            Self::ReauthRequired => "reauth_required",
            Self::ConsentMissing => "consent_missing",
            Self::EinvoiceRouteMissing => "einvoice_route_missing",
            Self::DirectDebitUnavailable => "direct_debit_unavailable",
            Self::CreditorRequired => "creditor_required",
            Self::CorrectionUnknown => "correction_unknown",
            Self::CorrectionVatChanged => "correction_vat_changed",
            Self::CorrectionUnbalanced => "correction_unbalanced",
            Self::CorrectionConflict => "correction_conflict",
            Self::EventSignature => "event_signature",
            Self::EventInvalid => "event_invalid",
            Self::DocumentInvalid => "document_invalid",
            Self::EventConflict => "event_conflict",
            Self::ProfileNotConsumed => "profile_not_consumed",
            Self::TermsMissing => "terms_missing",
            Self::SiteNotEligible => "site_not_eligible",
            Self::SitesRequired => "sites_required",
            Self::SiteBound => "site_bound",
            Self::AccountUnresolved => "account_unresolved",
            Self::SitePurposeMixed => "site_purpose_mixed",
            Self::SelfBillingMissing => "self_billing_missing",
            Self::PayoutAccountUnverified => "payout_account_unverified",
            Self::FourEyes => "four_eyes",
            Self::IdempotencyKeyInvalid => "idempotency_key_invalid",
            Self::IdempotencyKeyMismatch => "idempotency_key_mismatch",
            Self::IdempotencyKeyReused => "idempotency_key_reused",
            Self::IdempotencyKeyInFlight => "idempotency_key_in_flight",
            Self::PreconditionRequired => "precondition_required",
            Self::PreconditionFailed => "precondition_failed",
            Self::StaffLast => "staff_last",
            Self::QueryTooShort => "query_too_short",
            Self::EvidenceForeign => "evidence_foreign",
            Self::EvidenceInvalid => "evidence_invalid",
            Self::EvidenceMissing => "evidence_missing",
            Self::ClockReal => "clock_real",
            Self::LedgerOff => "ledger_off",
            Self::LedgerUnmapped => "ledger_unmapped",
            Self::HandoverSettled => "handover_settled",
            Self::DatevRefused => "datev_refused",
            Self::StatementForeign => "statement_foreign",
            Self::StatementUnbalanced => "statement_unbalanced",
            Self::BankFileChanged => "bank_file_changed",
            Self::NotATargetDay => "not_a_target_day",
            Self::ImportUnbalanced => "import_unbalanced",
            Self::ImportConflict => "import_conflict",
            Self::CancellationMismatch => "cancellation_mismatch",
        }
    }

    /// What a clerk does about it, in German.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "one hint per refusal kind")]
    pub const fn hint_de(self) -> &'static str {
        match self {
            Self::InvalidId => "Kennung prüfen: 1 bis 128 Zeichen, keine Steuerzeichen.",
            Self::InvalidPeriod => "Zeitraum prüfen: Das Ende muss nach dem Beginn liegen.",
            Self::InvalidText => "Text kürzen (höchstens 4.096 Byte) und Steuerzeichen entfernen.",
            Self::CurrencyNotSupported => "Nur Beträge in Euro (EUR) abrechnen.",
            Self::ForeignInput => {
                "Die Position gehört zu einem anderen Vertragskonto oder Gläubiger; aus dieser Rechnung entfernen."
            }
            Self::ForeignContract => {
                "Nur zu eigenen Verträgen liefern: Vertrag und Erzeuger müssen die eigene Sparte nennen."
            }
            Self::DuplicateId => {
                "Jede Kennung nur einmal vergeben; geänderter Inhalt braucht eine neue."
            }
            Self::UnknownSection => "Den fehlenden Abschnitt vom Erzeuger mitliefern lassen.",
            Self::EmptySection => "Den Abschnitt ohne Position weglassen.",
            Self::NothingToBill => {
                "Nichts zu tun, oder mit einem späteren charges_end im Voraus abrechnen."
            }
            Self::ChargeOutsidePeriod => {
                "Die Position einer passenden Rechnung zuordnen oder als Korrektur kennzeichnen."
            }
            Self::DueBeforeIssue => "Das Fälligkeitsdatum auf oder nach das Rechnungsdatum legen.",
            Self::OutOfScopeMixed => {
                "Nicht umsatzsteuerbare Positionen auf einer eigenen Aufstellung abrechnen."
            }
            Self::InvalidAmount => {
                "Betrag oder Umsatzsteuer beim Erzeuger prüfen lassen und neu bewerten."
            }
            Self::TooLarge => "Die Rechnung auf mehrere Rechnungen oder Zeiträume aufteilen.",
            Self::Overflow => "Die Beträge beim Erzeuger prüfen lassen: Sie sind unplausibel groß.",
            Self::NumberNotNext => "Die nächste freie Nummer der Nummernkreis-Reihe verwenden.",
            Self::BillsNotComparable => {
                "Nur Rechnungen desselben Vertragskontos und Gläubigers vergleichen."
            }
            Self::ReviewNotIssuedHere => "Die Prüfung neu anfordern; diese ist ungültig.",
            Self::ReviewAlreadyUsed => {
                "Nichts tun: Die Aktion wurde bereits ausgeführt. Den Beleg aufrufen."
            }
            Self::ReviewForOtherRequest => {
                "Die Prüfung zur richtigen Aktion neu anfordern und erneut bestätigen."
            }
            Self::UnknownTerms => "Die Inkassobedingungen beim Erzeuger in Version 1 anfordern.",
            Self::PublicLawClaim => {
                "Öffentlich-rechtliche Gebühren im Verwaltungsverfahren beitreiben, nicht mahnen."
            }
            Self::StaleEvidence => {
                "Neu prüfen und erneut bestätigen: Seit der Prüfung hat sich eine Eingabe geändert."
            }
            Self::ReasonMissing => "Die Begründung der Entscheidung eintragen.",
            Self::PlanOutOfRange => "Eine Ratenzahl innerhalb des genannten Bereichs wählen.",
            Self::DateBeforeLetter => {
                "Das Bewertungsdatum prüfen: Es liegt vor einem bereits versandten Schreiben."
            }
            Self::NotProposable => "Die genannten Hinderungsgründe zuerst ausräumen.",
            Self::OutsideBooks => "Die Bücher für das Jahr anlegen oder das Datum prüfen.",
            Self::NotSealed => "Die Rechnung zuerst ausstellen; eine Vorschau wird nicht gebucht.",
            Self::NotBooked => "Die Zahlung zuerst buchen.",
            Self::LedgerRejected => {
                "Die Buchung prüfen; der Code nennt die verletzte Regel des Hauptbuchs."
            }
            Self::IntegrityFailure => {
                "Den Betrieb informieren: Die gespeicherten Buchungen stimmen nicht mit ihrer Prüfsumme überein."
            }
            Self::RoleForbidden => "Diesen Schritt mit einem Zugang der Rolle clerk ausführen.",
            Self::HolderMissing => "Den Rechnungsempfänger des Vertragskontos hinterlegen.",
            Self::EinvoiceRejected => {
                "Die genannten Regeln in den Stammdaten von Rechnungssteller oder Empfänger beheben."
            }
            Self::DeliverySettled => {
                "Den Stand der Zustellung lesen; eine gescheiterte Zustellung erneut einreihen."
            }
            Self::TransmissionSettled => {
                "Den Stand der Übermittlung lesen; einen ungewissen Auftrag erst nach Prüfung bei der Bank erneut senden."
            }
            Self::NotSignedIn => "Erneut anmelden, mit dem Passkey oder dem Kunden-Login.",
            Self::InvitationInvalid => {
                "Einen neuen Einladungscode beim Kundenservice oder beim Kontoinhaber anfordern."
            }
            Self::SigninFailed => {
                "Erneut anmelden, mit dem Passkey oder dem Kunden-Login dieses Kontos."
            }
            Self::SigninUnavailable => "In wenigen Minuten erneut versuchen.",
            Self::SigninOff => {
                "Den Kundenservice fragen; die Anmeldung ist hier nicht eingerichtet."
            }
            Self::SigninCancelled => "Erneut anmelden, wenn Sie fortfahren möchten.",
            Self::SigninUnlinked => {
                "Einmalig den Einladungscode aus dem Brief oder der E-Mail eingeben."
            }
            Self::ForeignOrigin => "Die Aktion auf der Seite des Kundenkontos ausführen.",
            Self::ReauthRequired => {
                "Zur Sicherheit erneut anmelden und die Änderung dann bestätigen."
            }
            Self::ConsentMissing => "Die Zustimmung erteilen, um fortzufahren.",
            Self::EinvoiceRouteMissing => {
                "Eine E-Mail-Adresse oder PEPPOL-Teilnehmerkennung für die E-Rechnung angeben."
            }
            Self::DirectDebitUnavailable => {
                "Per Überweisung zahlen; für Lastschriften fehlt die Gläubiger-ID des Unternehmens."
            }
            Self::CreditorRequired => {
                "Das Unternehmen mit ?creditor= nennen; GET /v1/me listet sie."
            }
            Self::CorrectionUnknown => {
                "Die Korrektur muss die ursprüngliche, gelieferte Position desselben Vertragskontos nennen."
            }
            Self::CorrectionVatChanged => {
                "Die Korrektur mit Steuerkategorie und Steuersatz der korrigierten Position liefern."
            }
            Self::CorrectionUnbalanced => {
                "Höchstens bis null korrigieren; einen neuen Preis als Storno und Neuberechnung in einer Lieferung senden."
            }
            Self::CorrectionConflict => "Die Lieferung unverändert erneut senden.",
            Self::EventSignature => {
                "Mit dem Signaturschlüssel des Absenders signieren und die Uhrzeit prüfen."
            }
            Self::EventInvalid => "Den Umschlag des Ereignisses nach CloudEvents korrigieren.",
            Self::DocumentInvalid => {
                "Das Dokument nach seinem Profil korrigieren; die Meldung nennt das Feld."
            }
            Self::EventConflict => {
                "Für geänderten Inhalt eine neue Ereignis-ID verwenden; IDs werden nie wiederverwendet."
            }
            Self::ProfileNotConsumed => {
                "Dieses Profil nicht an konto senden; konto liest es nicht."
            }
            Self::TermsMissing => {
                "Die Inkassobedingungen des Vertrags vom Erzeuger senden lassen oder mitgeben."
            }
            Self::SiteNotEligible => {
                "Nur Lieferstellen nennen, die diesem Vertragskonto beim Erzeuger des Vertrags zugeordnet und aktiv sind."
            }
            Self::SitesRequired => "Bei der Freigabe die zu sperrenden Lieferstellen nennen.",
            Self::SiteBound => "Die Zuordnung der Lieferstelle zuerst aufheben, dann neu zuordnen.",
            Self::AccountUnresolved => {
                "Die Einspeisestelle genau einem Vertragskonto zuordnen (Zweck feed-in) oder das Konto in der Position nennen."
            }
            Self::SitePurposeMixed => "Bezug und Einspeisung auf getrennten Vertragskonten führen.",
            Self::SelfBillingMissing => {
                "Gutschriftsvereinbarung mit Datum, Steuernummer oder USt-IdNr. und ein geprüftes Auszahlungskonto hinterlegen."
            }
            Self::PayoutAccountUnverified => {
                "Das Auszahlungskonto von einer zweiten Person prüfen lassen und neu prüfen."
            }
            Self::FourEyes => "Eine andere Person prüft das Auszahlungskonto.",
            Self::IdempotencyKeyInvalid => {
                "Einen Idempotency-Key aus 1 bis 255 druckbaren ASCII-Zeichen senden."
            }
            Self::IdempotencyKeyMismatch => {
                "Den Idempotency-Key gleich der Referenz im Inhalt (client_reference oder id) setzen."
            }
            Self::IdempotencyKeyReused => {
                "Für eine andere Anfrage einen neuen Idempotency-Key verwenden."
            }
            Self::IdempotencyKeyInFlight => {
                "Kurz warten und dieselbe Anfrage erneut senden; die erste läuft noch."
            }
            Self::PreconditionRequired => {
                "Den Stand zuerst lesen und seinen ETag als If-Match mitsenden."
            }
            Self::PreconditionFailed => {
                "Der Stand wurde inzwischen geändert: neu lesen, prüfen und mit dem neuen ETag erneut senden."
            }
            Self::StaffLast => {
                "Zuerst eine Kollegin oder einen Kollegen einladen; der letzte Zugang am Arbeitsplatz bleibt."
            }
            Self::QueryTooShort => "Mindestens 2 und höchstens 100 Zeichen eingeben.",
            Self::EvidenceForeign => {
                "Genau das Dokument senden, dessen Prüfsumme die Position nennt; nach einer Änderung die Position korrigieren."
            }
            Self::EvidenceInvalid => {
                "Die Reihe muss den Leistungszeitraum lückenlos abdecken und genau die Menge der Position ergeben."
            }
            Self::EvidenceMissing => "Zuerst den Nachweis der korrigierten Position senden.",
            Self::ClockReal => "Eine stellbare Uhr gibt es nur in der Entwicklung (KONTO_CLOCK).",
            Self::LedgerOff => {
                "Die Kontierung für das Hauptbuch in KONTO_LEDGER eintragen und kontod neu starten."
            }
            Self::LedgerUnmapped => {
                "Die genannten Konten in KONTO_LEDGER zuordnen, kontod neu starten und erneut übergeben."
            }
            Self::HandoverSettled => {
                "Eine gebuchte Übergabe behält ihre Belegnummer; eine ersetzte nimmt keine Meldung mehr an."
            }
            Self::DatevRefused => {
                "Den Stapel mit einer Zeile je Buchung abrufen; sonst die genannte Zeile und das Feld prüfen."
            }
            Self::StatementForeign => {
                "Nur Auszüge und Meldungen des eigenen Kontos (IBAN aus der Konfiguration) hochladen."
            }
            Self::StatementUnbalanced => {
                "Die Datei unverändert erneut bei der Bank abrufen; sie ist unvollständig oder verändert."
            }
            Self::BankFileChanged => {
                "Die Datei unverändert hochladen; eine geänderte Datei braucht eine neue Nachrichten-ID der Bank."
            }
            Self::NotATargetDay => {
                "Einen TARGET2-Geschäftstag wählen, frühestens den nächsten und höchstens 14 Tage im Voraus."
            }
            Self::ImportUnbalanced => {
                "Die genannten Konten im Altsystem abstimmen und die Übernahme vollständig erneut senden."
            }
            Self::ImportConflict => {
                "Konten mit Buchungen nicht erneut übernehmen; für eine neue Übernahme eine neue Kennung wählen."
            }
            Self::CancellationMismatch => {
                "Das Storno mit genau den umgekehrten Beträgen der stornierten Rechnung senden, je Rechnung einmal."
            }
        }
    }
}

impl fmt::Display for RefusalKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// A refusal: the kind, a German message naming what is wrong, and the subject it concerns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The stable kind.
    pub kind: RefusalKind,
    /// What is wrong, in German.
    pub message: String,
    /// The identifier the refusal is about, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

impl Refusal {
    /// A refusal of `kind` with a German `message`.
    #[must_use]
    pub fn new(kind: RefusalKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            subject: None,
        }
    }

    /// The same refusal, about `subject`.
    #[must_use]
    pub fn about(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// The overflow refusal, used wherever exact arithmetic would leave its range.
    #[must_use]
    pub fn overflow() -> Self {
        Self::new(
            RefusalKind::Overflow,
            "Ein Betrag ist zu groß für eine exakte Berechnung.",
        )
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.message, self.kind.hint_de())
    }
}

impl core::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_code_and_a_german_hint() {
        let mut codes: Vec<_> = RefusalKind::ALL.iter().map(|k| k.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), RefusalKind::ALL.len(), "codes are unique");
        for kind in RefusalKind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.code()));
            let hint = kind.hint_de();
            assert!(hint.len() > 20 && hint.ends_with('.'), "{kind}: {hint}");
        }
    }
}
