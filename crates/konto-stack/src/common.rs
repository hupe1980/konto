//! The stack's shared definitions (`common/reference`, `common/time`) as konto checks them.

use konto_core::{Refusal, RefusalKind, day};
use serde::Deserialize;
use serde_json::{Map, Value};

pub(crate) fn invalid(why: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::EventInvalid, why)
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

/// `ZonedDate`: a business date and its zone.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
