//! Why a bank rejected or returned a SEPA payment: the ISO 20022 reason codes the EPC allows
//! for SDD Core R-transactions [EPC173-14 v8.0, section 3] and for returned credit transfers
//! [EPC135-18 v6.0], with the meaning a clerk and a customer read. `NARR`, the ISO 20022 code
//! for a reason given as text, is the one konto writes when a clerk takes a payment back.

/// The German meaning of a reason code; `None` for a code outside these lists.
#[must_use]
pub fn reason_de(code: &str) -> Option<&'static str> {
    Some(match code {
        "AC01" => "IBAN fehlerhaft",
        "AC03" => "Empfängerkonto fehlerhaft",
        "AC04" => "Konto erloschen",
        "AC06" => "Konto gesperrt",
        "AC13" => "Verbraucherkonto (Firmenlastschrift nicht zulässig)",
        "AG01" => "Lastschrift auf diesem Konto nicht zulässig",
        "AG02" => "Lastschriftart oder Sequenz fehlerhaft",
        "AM04" => "Deckung unzureichend",
        "AM05" => "Doppelte Einreichung",
        "AM09" => "Falscher Betrag",
        "BE05" => "Gläubiger-ID fehlerhaft",
        "CUST" => "Rückruf auf Verlangen des Zahlers",
        "CNOR" => "Bank des Zahlungsempfängers nicht erreichbar",
        "DNOR" => "Bank des Zahlungspflichtigen nicht erreichbar",
        "DUPL" => "Doppelte Zahlung",
        "ED05" => "Verrechnung gescheitert",
        "FF01" => "Dateiformat fehlerhaft",
        "FOCR" => "Rückgabe nach einem Rückruf",
        "FRAD" => "Betrugsverdacht",
        "LEGL" => "Gerichtliche oder behördliche Entscheidung",
        "MD01" => "Kein gültiges Mandat",
        "MD02" => "Mandatsdaten fehlen oder sind fehlerhaft",
        "MD06" => "Erstattung auf Verlangen des Zahlungspflichtigen",
        "MD07" => "Zahlungspflichtiger verstorben",
        "MS02" => "Widerspruch des Zahlungspflichtigen",
        "MS03" => "Grund nicht angegeben",
        "NARR" => "Grund im Text angegeben",
        "RC01" => "BIC fehlerhaft",
        "RR01" => "Konto oder Kennung des Zahlungspflichtigen fehlt",
        "RR02" => "Name oder Anschrift des Zahlungspflichtigen fehlt",
        "RR03" => "Name oder Anschrift des Zahlungsempfängers fehlt",
        "RR04" => "Aufsichtsrechtlicher Grund",
        "SL01" => "Sperre durch die Bank des Zahlungspflichtigen",
        "TECH" => "Technischer Fehler",
        _ => return None,
    })
}

/// Whether a return with this reason ends the mandate: the account or the mandate cannot be
/// debited again (wrong, closed or blocked account, an account that refuses direct debits, no
/// mandate, a deceased payer, a block the payer instructed). Insufficient funds, a refund the
/// payer is entitled to [BGB § 675x Abs. 2 und 4] or an objection to one debit keep it.
#[must_use]
pub fn ends_mandate(code: &str) -> bool {
    matches!(
        code,
        "AC01" | "AC04" | "AC06" | "AG01" | "MD01" | "MD07" | "SL01"
    )
}

/// `"Deckung unzureichend (AM04)"`, or the code alone for a code outside the list.
#[must_use]
pub fn reason_label(code: &str) -> String {
    reason_de(code).map_or_else(
        || format!("Grund {code}"),
        |text| format!("{text} ({code})"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_code_has_a_meaning_and_others_do_not() {
        assert_eq!(reason_label("AM04"), "Deckung unzureichend (AM04)");
        assert_eq!(
            reason_label("FRAD"),
            "Betrugsverdacht (FRAD)",
            "a transfer's return"
        );
        assert_eq!(
            reason_label("NARR"),
            "Grund im Text angegeben (NARR)",
            "a clerk's take-back"
        );
        assert_eq!(reason_label("ZZ99"), "Grund ZZ99", "no listed code");
        assert!(reason_de("am04").is_none(), "codes are upper case");
    }

    #[test]
    fn a_dead_account_ends_the_mandate_and_a_failed_payment_does_not() {
        for code in ["AC01", "AC04", "AC06", "AG01", "MD01", "MD07", "SL01"] {
            assert!(ends_mandate(code), "{code}");
            assert!(reason_de(code).is_some(), "{code} is an SDD code");
        }
        for code in [
            "AM04", "MD06", "MS02", "MS03", "MD02", "AM05", "BE05", "FOCR",
        ] {
            assert!(!ends_mandate(code), "{code}");
        }
    }
}
