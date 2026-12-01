//! Identifiers. Opaque strings, checked once at the boundary.

use core::fmt;

use serde::{Deserialize, Serialize};

use crate::refusal::{Refusal, RefusalKind};

/// The longest identifier konto accepts, in bytes.
pub const MAX_ID_LEN: usize = 128;

fn check(what: &str, value: &str) -> Result<(), Refusal> {
    if value.is_empty() || value.len() > MAX_ID_LEN || value.chars().any(char::is_control) {
        return Err(Refusal::new(
            RefusalKind::InvalidId,
            format!("Die Kennung „{what}“ ist leer, zu lang oder enthält Steuerzeichen."),
        )
        .about(value.chars().take(MAX_ID_LEN).collect::<String>()));
    }
    Ok(())
}

macro_rules! id {
    ($(#[$doc:meta])* $name:ident, $label:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// A checked identifier.
            ///
            /// # Errors
            ///
            /// [`RefusalKind::InvalidId`] if it is empty, longer than [`MAX_ID_LEN`] bytes
            /// or contains a control character.
            pub fn new(value: impl Into<String>) -> Result<Self, Refusal> {
                let value = value.into();
                check($label, &value)?;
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
    /// A rated charge, as its producer identifies it.
    ChargeId,
    "Position"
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
    /// A product at an engine (a supply contract at one site, a line): the id its
    /// `product-lifecycle@1` events carry.
    ProductId,
    "Produkt"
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
        assert!(ChargeId::new("a".repeat(129)).is_err());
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
