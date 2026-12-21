//! Identifiers. Opaque strings, checked once at the boundary.

use core::fmt;

use serde::{Deserialize, Serialize};

use crate::refusal::{Refusal, RefusalKind};

/// The longest identifier konto accepts, in bytes.
pub const MAX_ID_LEN: usize = 128;

/// The longest [`ChargeId`], in bytes: a producer's name, a colon and its reference.
pub const MAX_CHARGE_ID_LEN: usize = 64 + 1 + MAX_ID_LEN;

fn check(what: &str, value: &str, max: usize) -> Result<(), Refusal> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(Refusal::new(
            RefusalKind::InvalidId,
            format!("Die Kennung „{what}“ ist leer, zu lang oder enthält Steuerzeichen."),
        )
        .about(value.chars().take(max).collect::<String>()));
    }
    Ok(())
}

macro_rules! id {
    ($(#[$doc:meta])* $name:ident, $label:literal) => {
        id!($(#[$doc])* $name, $label, MAX_ID_LEN);
    };
    ($(#[$doc:meta])* $name:ident, $label:literal, $max:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// A checked identifier.
            ///
            /// # Errors
            ///
            /// [`RefusalKind::InvalidId`] if it is empty, contains a control character or is
            #[doc = concat!("longer than [`", stringify!($max), "`] bytes.")]
            pub fn new(value: impl Into<String>) -> Result<Self, Refusal> {
                let value = value.into();
                check($label, &value, $max)?;
                Ok(Self(value))
            }

            /// The identifier as text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = Refusal;
            fn try_from(value: String) -> Result<Self, Refusal> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id!(
    /// A contract account: the billing account of one party with one creditor.
    AccountId,
    "Vertragskonto"
);
id!(
    /// A creditor: the legal entity a claim is owed to.
    CreditorId,
    "Gläubiger"
);
id!(
    /// A rated charge, unique per creditor. A caller that takes charges from several
    /// producers puts the producer's name in front of its reference: `mako:strom/2027-01`.
    ChargeId,
    "Position",
    MAX_CHARGE_ID_LEN
);
id!(
    /// A bill section, as its producer names it.
    SectionKey,
    "Abschnitt"
);
id!(
    /// A payment received.
    PaymentId,
    "Zahlung"
);
id!(
    /// A site of a contract (a supply point, a line, a charge point) as konto records its
    /// binding to an account.
    SiteId,
    "Lieferstelle"
);
id!(
    /// A review, unique per deployment; the caller records its use.
    ReviewId,
    "Prüfung"
);
id!(
    /// An open claim (Forderung) on a contract account.
    ClaimId,
    "Forderung"
);
id!(
    /// A sector contract, as its producer identifies it; konto never sees its content.
    ContractRef,
    "Vertrag"
);
id!(
    /// The person who decides, as the deployment's identity provider names them.
    ReviewerId,
    "Entscheider"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_long_and_control() {
        assert!(ChargeId::new("").is_err());
        assert!(ChargeId::new("a".repeat(194)).is_err());
        assert!(AccountId::new("a".repeat(129)).is_err());
        assert!(ChargeId::new("a\nb").is_err());
        assert_eq!(
            ChargeId::new("strom-2027-01").unwrap().as_str(),
            "strom-2027-01"
        );
    }

    #[test]
    fn deserialising_checks_too() {
        let err = serde_json::from_str::<AccountId>("\"\"").unwrap_err();
        assert!(err.to_string().contains("Vertragskonto"));
    }
}
