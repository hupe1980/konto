//! CloudEvents in structured mode, as the umbrella sends them over signed webhooks.
//!
//! The envelope is checked as the umbrella's conventions require: `dataschema` names a
//! profile exactly (CE-3), `time` is a UTC instant and `partitionkey` orders the events of
//! one entity, `dataclassification` is one of the four values and a regulated event names
//! its category (CE-6), `id` is at most 256 characters (CE-1). Which events
//! konto consumes is the list in [`Profile`].

use konto_core::{Refusal, RefusalKind};
use serde_json::{Map, Value};

/// At most this many events in one batch.
pub const MAX_BATCH: usize = 1_000;

/// A profile konto consumes, by its `dataschema`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// `rated-charge@1`: into the charge inbox.
    RatedCharge,
    /// `bill-section@1`: a contract's bill section.
    BillSection,
    /// `collection-terms@1`: a contract's dunning terms.
    CollectionTerms,
    /// `product-lifecycle@1`: a product's state.
    ProductLifecycle,
    /// `order@1`: the outcome of an order konto handed over.
    Order,
}

impl Profile {
    /// Every consumed profile.
    pub const ALL: [Self; 5] = [
        Self::RatedCharge,
        Self::BillSection,
        Self::CollectionTerms,
        Self::ProductLifecycle,
        Self::Order,
    ];

    /// The `dataschema` an event of this profile carries.
    #[must_use]
    pub const fn dataschema(self) -> &'static str {
        match self {
            Self::RatedCharge => "urn:open-utility-stack:rated-charge:1",
            Self::BillSection => "urn:open-utility-stack:bill-section:1",
            Self::CollectionTerms => "urn:open-utility-stack:collection-terms:1",
            Self::ProductLifecycle => "urn:open-utility-stack:product-lifecycle:1",
            Self::Order => "urn:open-utility-stack:order:1",
        }
    }

    /// What konto does with it, in one sentence.
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::RatedCharge => "A priced charge for an account's next bill.",
            Self::BillSection => "A contract's section of an account's bill.",
            Self::CollectionTerms => "A contract's terms for dunning and suspension.",
            Self::ProductLifecycle => "A product's state, which the account's sites follow.",
            Self::Order => "What became of an order konto handed to the engine.",
        }
    }

    /// The profile of a `dataschema`, matched exactly.
    #[must_use]
    pub fn of(dataschema: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.dataschema() == dataschema)
    }
}

/// One checked event.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// `id`, unique per source.
    pub id: String,
    /// `source`, naming the tenant.
    pub source: String,
    /// `type`.
    pub kind: String,
    /// The profile `dataschema` names.
    pub profile: Profile,
    /// `time`: RFC 3339 in UTC.
    pub time: String,
    /// `data`.
    pub data: Value,
}

fn invalid(index: usize, id: Option<&str>, why: impl Into<String>) -> Refusal {
    let refusal = Refusal::new(
        RefusalKind::EventInvalid,
        format!("Ereignis {}: {}", index + 1, why.into()),
    );
    match id {
        Some(id) => refusal.about(id.to_owned()),
        None => refusal,
    }
}

/// A printable attribute of at most `max` characters, without control characters.
fn text<'a>(
    event: &'a Map<String, Value>,
    name: &str,
    max: usize,
    index: usize,
    id: Option<&str>,
) -> Result<&'a str, Refusal> {
    let value = event
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(index, id, format!("Das Attribut {name} fehlt.")))?;
    if value.is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(invalid(
            index,
            id,
            format!("Das Attribut {name} hat 1 bis {max} Zeichen ohne Steuerzeichen."),
        ));
    }
    Ok(value)
}

/// Check one structured event, the `index`-th of its request.
///
/// # Errors
///
/// [`RefusalKind::EventInvalid`] naming the attribute, or
/// [`RefusalKind::ProfileNotConsumed`] for a `dataschema` konto does not read.
pub fn check(value: Value, index: usize) -> Result<Event, Refusal> {
    let Value::Object(mut event) = value else {
        return Err(invalid(index, None, "Ein Ereignis ist ein JSON-Objekt."));
    };
    let id = text(&event, "id", 256, index, None)?.to_owned();
    let about = Some(id.as_str());
    if event.get("specversion").and_then(Value::as_str) != Some("1.0") {
        return Err(invalid(index, about, "specversion ist nicht 1.0."));
    }
    let source = text(&event, "source", 1024, index, about)?.to_owned();
    let kind = text(&event, "type", 256, index, about)?.to_owned();
    let dataschema = text(&event, "dataschema", 256, index, about)?;
    let profile = Profile::of(dataschema).ok_or_else(|| {
        Refusal::new(
            RefusalKind::ProfileNotConsumed,
            format!(
                "Ereignis {}: konto liest kein Profil {dataschema}.",
                index + 1
            ),
        )
        .about(id.clone())
    })?;
    let classification = event.get("dataclassification").and_then(Value::as_str);
    if !matches!(
        classification,
        Some("public" | "internal" | "confidential" | "restricted")
    ) {
        return Err(invalid(
            index,
            about,
            "dataclassification fehlt oder ist unbekannt.",
        ));
    }
    if event.contains_key("dataregulation")
        && !matches!(
            event.get("datacategory").and_then(Value::as_str),
            Some("standard" | "sensitive" | "special-category")
        )
    {
        return Err(invalid(
            index,
            about,
            "Mit dataregulation ist datacategory nötig.",
        ));
    }
    if let Some(content) = event.get("datacontenttype")
        && content.as_str() != Some("application/json")
    {
        return Err(invalid(index, about, "datacontenttype ist nicht JSON."));
    }
    let time = event
        .get("time")
        .and_then(Value::as_str)
        .filter(|t| instant(t))
        .ok_or_else(|| invalid(index, about, "time fehlt oder ist kein Zeitpunkt in UTC."))?
        .to_owned();
    text(&event, "partitionkey", 256, index, about)?;
    let Some(data @ Value::Object(_)) = event.remove("data") else {
        return Err(invalid(index, about, "data fehlt oder ist kein Objekt."));
    };
    Ok(Event {
        id,
        source,
        kind,
        profile,
        time,
        data,
    })
}

/// An RFC 3339 instant in UTC, as the umbrella writes them: `2026-11-29T10:15:00Z`, with an
/// optional fraction of a second.
#[must_use]
pub fn instant(text: &str) -> bool {
    let Some((date, clock)) = text.split_once('T') else {
        return false;
    };
    let Some(clock) = clock.strip_suffix('Z') else {
        return false;
    };
    let (whole, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let parts: Vec<&str> = whole.split(':').collect();
    let number = |s: &str, max: u32| {
        s.len() == 2
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u32>().is_ok_and(|n| n <= max)
    };
    konto_core::day::parse(date).is_some()
        && parts.len() == 3
        && number(parts[0], 23)
        && number(parts[1], 59)
        && number(parts[2], 60)
        && !fraction.is_empty()
        && fraction.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event() -> Value {
        json!({
            "specversion": "1.0", "id": "e-1", "source": "https://estate.example/tenants/swm/mako",
            "type": "de.mako.product.changed", "dataschema": "urn:open-utility-stack:product-lifecycle:1",
            "dataclassification": "confidential", "dataregulation": "GDPR", "datacategory": "standard",
            "time": "2026-11-29T10:15:00Z", "partitionkey": "p-77",
            "data": { "profile": "product-lifecycle@1" }
        })
    }

    #[test]
    fn instants_are_utc_rfc_3339() {
        for good in ["2026-11-29T10:15:00Z", "2026-11-29T10:15:00.123Z"] {
            assert!(instant(good), "{good}");
        }
        for bad in [
            "2026-11-29T11:15:00+01:00",
            "2026-11-29 10:15:00Z",
            "2026-02-30T10:15:00Z",
            "2026-11-29T24:00:00Z",
            "2026-11-29T10:15Z",
        ] {
            assert!(!instant(bad), "{bad}");
        }
    }

    #[test]
    fn a_complete_event_is_read() {
        let e = check(event(), 0).unwrap();
        assert_eq!(e.profile, Profile::ProductLifecycle);
        assert_eq!(e.time, "2026-11-29T10:15:00Z");
    }

    #[test]
    fn what_the_conventions_forbid_is_refused() {
        let cases: [(&str, Value); 8] = [
            ("specversion", json!("0.3")),
            ("id", json!("x".repeat(257))),
            ("id", json!("a\nb")),
            ("dataclassification", json!("secret")),
            ("datacategory", json!("medium")),
            ("time", json!("2026-11-29T11:15:00+01:00")),
            ("datacontenttype", json!("text/plain")),
            ("data", json!("text")),
        ];
        for (name, value) in cases {
            let mut e = event();
            e[name] = value;
            assert_eq!(
                check(e, 0).unwrap_err().kind,
                RefusalKind::EventInvalid,
                "{name}"
            );
        }
        for missing in ["dataclassification", "time", "partitionkey"] {
            let mut e = event();
            e.as_object_mut().unwrap().remove(missing);
            assert_eq!(
                check(e, 0).unwrap_err().kind,
                RefusalKind::EventInvalid,
                "{missing}"
            );
        }
        let mut e = event();
        e["dataschema"] = json!("urn:open-utility-stack:flex-settlement:1");
        assert_eq!(
            check(e, 0).unwrap_err().kind,
            RefusalKind::ProfileNotConsumed
        );
    }
}
