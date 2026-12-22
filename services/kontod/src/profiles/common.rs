//! The umbrella's shared definitions (`common/reference`, `common/time`) as konto checks them.

use konto_core::{ChargeId, MAX_ID_LEN, Refusal, RefusalKind, day};
use serde::Deserialize;
use serde_json::{Map, Value};

pub(crate) fn invalid(why: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::DocumentInvalid, why)
}

/// `ClientReference`: 1 to 128 printable ASCII characters, no space at either end.
pub(crate) fn client_reference(value: &str) -> Result<(), Refusal> {
    let printable = value.bytes().all(|b| (b' '..=b'~').contains(&b));
    if value.is_empty()
        || value.len() > 128
        || !printable
        || value.starts_with(' ')
        || value.ends_with(' ')
    {
        return Err(invalid(
            "Eine client_reference hat 1 bis 128 druckbare ASCII-Zeichen ohne Leerzeichen am Rand.",
        ));
    }
    Ok(())
}

/// An id of 1 to `max` characters with at least one that is not blank.
pub(crate) fn id(what: &str, value: &str, max: usize) -> Result<(), Refusal> {
    if value.trim().is_empty() || value.chars().count() > max || value.chars().any(char::is_control)
    {
        return Err(invalid(format!(
            "{what} hat 1 bis {max} Zeichen ohne Steuerzeichen."
        )));
    }
    Ok(())
}

/// The engine a contract reference belongs to: `mako` for `mako:vertrag/V-77`, the profiles'
/// form `<producer>:<kind>/<id>`. `None` for any other reference (a supply point, a dispatch).
#[must_use]
pub(crate) fn contract_owner(reference: &str) -> Option<&str> {
    let name = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_lowercase())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let (owner, rest) = reference.split_once(':')?;
    let (kind, id) = rest.split_once('/')?;
    let id_ok = !id.is_empty() && !id.chars().any(char::is_whitespace);
    (name(owner) && name(kind) && id_ok).then_some(owner)
}

/// Refuse `reference` unless it is a contract of `engine`: an engine names its own contracts
/// only, so it can neither replace nor bill under another engine's.
///
/// # Errors
///
/// [`RefusalKind::ForeignContract`] naming the reference.
pub(crate) fn owned(engine: &str, reference: &str) -> Result<(), Refusal> {
    match contract_owner(reference) {
        Some(owner) if owner == engine => Ok(()),
        Some(owner) => Err(Refusal::new(
            RefusalKind::ForeignContract,
            format!("Der Vertrag {reference} gehört zu {owner}, nicht zu {engine}."),
        )
        .about(reference.to_owned())),
        None => Err(Refusal::new(
            RefusalKind::ForeignContract,
            format!("{reference} ist kein Vertrag der Form {engine}:<Art>/<Kennung>."),
        )
        .about(reference.to_owned())),
    }
}

/// konto's id of a producer's line: `mako:strom/2027-01`. Producers choose their references
/// independently, so the reference alone names no line.
///
/// # Errors
///
/// [`RefusalKind::InvalidId`] when the reference is empty, too long or has control characters.
pub(crate) fn line_id(producer: Option<&str>, reference: &str) -> Result<ChargeId, Refusal> {
    if reference.is_empty() || reference.len() > MAX_ID_LEN {
        return Err(Refusal::new(
            RefusalKind::InvalidId,
            format!("Die Referenz einer Position hat 1 bis {MAX_ID_LEN} Zeichen."),
        )
        .about(reference.chars().take(MAX_ID_LEN).collect::<String>()));
    }
    match producer {
        Some(producer) => ChargeId::new(format!("{producer}:{reference}")),
        None => ChargeId::new(reference),
    }
}

/// The reference `producer` gave the line `id`, as it reads it back.
pub(crate) fn own_reference<'a>(producer: &str, id: &'a str) -> &'a str {
    id.strip_prefix(producer)
        .and_then(|rest| rest.strip_prefix(':'))
        .unwrap_or(id)
}

/// `refusal` as `producer` can match it: about its own reference.
pub(crate) fn to_producer(producer: Option<&str>, mut refusal: Refusal) -> Refusal {
    if let (Some(producer), Some(subject)) = (producer, &refusal.subject) {
        refusal.subject = Some(own_reference(producer, subject).to_owned());
    }
    refusal
}

/// `ZonedDate`: a business date and its zone.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ZonedDate {
    pub date: String,
    pub zone: String,
}

impl ZonedDate {
    pub(crate) fn check(&self) -> Result<(), Refusal> {
        day::parse(&self.date).ok_or_else(|| invalid(format!("Kein Datum: {}.", self.date)))?;
        id("Die Zeitzone", &self.zone, 64)
    }
}

/// `Reason`: a code a machine decides by, and a sentence a person reads.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Reason {
    pub code: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub codelist: Option<String>,
}

impl Reason {
    /// The code as the profile writes it: lower-case words joined by `.`, `_` or `-`.
    pub(crate) fn check(&self) -> Result<(), Refusal> {
        let words_ok = self.code.len() <= 64
            && self.code.split(['.', '_', '-']).all(|w| {
                !w.is_empty()
                    && w.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            });
        if !words_ok {
            return Err(invalid(format!("Kein Grund-Code: {}.", self.code)));
        }
        if let Some(text) = &self.text {
            id("Der Grundtext", text, 200)?;
        }
        if let Some(list) = &self.codelist {
            id("Die Codeliste", list, 64)?;
        }
        Ok(())
    }
}

/// `extensions`: one object per lower-case, dotted namespace.
pub(crate) fn extensions(value: Option<&Map<String, Value>>) -> Result<(), Refusal> {
    for (name, ext) in value.into_iter().flatten() {
        let ok = name.split('.').all(|part| {
            part.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
        if !ok || !ext.is_object() {
            return Err(invalid(format!(
                "Die Erweiterung {name} ist kein Objekt unter einem kleingeschriebenen Namensraum."
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{contract_owner, line_id, own_reference, owned};

    #[test]
    fn a_contract_names_its_engine() {
        assert_eq!(contract_owner("mako:vertrag/V-77"), Some("mako"));
        assert_eq!(contract_owner("telco:subscription/S-9"), Some("telco"));
        for other in [
            "51238696781",
            "urn:de:mako:malo/1",
            "Mako:vertrag/V-1",
            "mako:vertrag/",
            "mako:vertrag/V 1",
            "mako/vertrag/V-1",
            ":vertrag/V-1",
        ] {
            assert_eq!(contract_owner(other), None, "{other}");
        }
    }

    #[test]
    fn a_line_is_its_producers_reference() {
        let id = line_id(Some("mako"), "strom:2027-01").unwrap();
        assert_eq!(id.as_str(), "mako:strom:2027-01");
        assert_eq!(own_reference("mako", id.as_str()), "strom:2027-01");
        assert_eq!(own_reference("mak", id.as_str()), id.as_str());
        assert!(line_id(Some("mako"), &"a".repeat(128)).is_ok());
        assert!(line_id(Some("mako"), &"a".repeat(129)).is_err());
        assert!(line_id(Some("mako"), "").is_err());
    }

    #[test]
    fn an_engine_owns_only_its_contracts() {
        assert!(owned("mako", "mako:vertrag/V-77").is_ok());
        let foreign = owned("telco", "mako:vertrag/V-77").unwrap_err();
        assert_eq!(foreign.kind, konto_core::RefusalKind::ForeignContract);
        assert!(
            foreign.message.contains("gehört zu mako"),
            "{}",
            foreign.message
        );
        assert!(
            owned("telco", "51238696781").is_err(),
            "a section needs a contract"
        );
    }
}
