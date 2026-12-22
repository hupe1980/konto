//! `account-holder@1`: who an engine's contracts are billed to, mapped to konto's [`Buyer`].
//!
//! konto keeps what a bill and its delivery need and the contracts, to have them erased; the
//! phone number and the language are not kept.

use konto_bill::{Address, Buyer};
use konto_core::{Refusal, RefusalKind, day, day_option};
use serde::Deserialize;
use serde_json::Value;
use time::Date;

use super::common::{client_reference, id, owned};

/// The profile name.
pub const ACCOUNT_HOLDER: &str = "account-holder@1";

/// A holder changed how bills reach them in konto's portal: the engine's `account-holder@1`
/// as it stated it, with konto as producer and only the delivery and e-mail address changed.
/// For the engine whose statement leads the account only.
pub const HOLDER_CHANGED: konto_events::EventType = konto_events::EventType {
    name: "de.konto.holder.changed",
    dataschema: "urn:open-utility-stack:account-holder:1",
    classification: konto_events::PERSONAL,
    summary: "A holder changed in konto's portal how bills reach them.",
};

/// The engine's `stated` document with konto's change: `email` to `address`, or `post`, from
/// `on`, under konto's `reference`.
///
/// # Errors
///
/// [`Problem::Internal`] when the stored document is not JSON.
pub(crate) fn changed(
    stated: &str,
    email: Option<&str>,
    on: Date,
    reference: &str,
) -> Result<Value, crate::problem::Problem> {
    let mut doc: Value =
        serde_json::from_str(stated).map_err(|_| crate::problem::Problem::Internal)?;
    doc["producer"] = "konto".into();
    doc["client_reference"] = reference.into();
    doc["valid_from"] = day::format(on).into();
    match email {
        Some(address) => {
            doc["delivery"] =
                serde_json::json!({ "channel": "email", "consented_on": day::format(on) });
            if !doc["contact"].is_object() {
                doc["contact"] = serde_json::json!({});
            }
            doc["contact"]["email"] = address.into();
        }
        None => doc["delivery"] = serde_json::json!({ "channel": "post" }),
    }
    Ok(doc)
}

/// The most contracts one statement names.
const MAX_CONTRACTS: usize = 100;

/// The scheme of a German Leitweg-ID in a PEPPOL participant id.
const LEITWEG: &str = "0204:";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HolderDocument {
    profile: String,
    client_reference: String,
    producer: String,
    holder: String,
    party: Party,
    contracts: Vec<String>,
    postal_address: PostalAddress,
    #[serde(default)]
    billing_address: Option<PostalAddress>,
    #[serde(default)]
    contact: Contact,
    delivery: DeliveryDocument,
    language: String,
    #[serde(with = "day")]
    valid_from: Date,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Party {
    Individual {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        given_name: Option<String>,
        #[serde(default)]
        family_name: Option<String>,
        /// The whole name, for a sender that keeps no parts; never split.
        #[serde(default)]
        full_name: Option<String>,
    },
    Organization {
        name: String,
        #[serde(default)]
        vat_id: Option<String>,
        #[serde(default)]
        attention: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostalAddress {
    street: String,
    #[serde(default)]
    house_number: Option<String>,
    #[serde(default)]
    addition: Option<String>,
    postal_code: String,
    city: String,
    country: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Contact {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    #[expect(dead_code, reason = "a bill has no use for it")]
    phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryDocument {
    channel: Channel,
    #[serde(default)]
    peppol_id: Option<String>,
    #[serde(default, with = "day_option")]
    consented_on: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Post,
    Email,
    Portal,
    Peppol,
}

/// A statement as konto uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stated {
    /// The engine's reference for it.
    pub reference: String,
    /// The holder's id at the engine, `<producer>:holder/<id>`.
    pub holder: String,
    /// The contracts billed to the holder.
    pub contracts: Vec<String>,
    /// Name, address and tax id on the bill; the e-mail address when bills go by e-mail.
    pub buyer: Buyer,
    /// The day it applies from.
    pub valid_from: Date,
    /// The day the holder agreed to electronic bills, as the engine recorded it.
    pub consented_on: Option<Date>,
    /// `sha256:` over the RFC 8785 form of the document as received.
    pub digest: String,
}

fn invalid(why: impl Into<String>) -> Refusal {
    Refusal::new(RefusalKind::DocumentInvalid, why)
}

/// Map an `account-holder@1` document that `engine` sent.
///
/// konto serves post and e-mail. A bill for the portal goes by e-mail where there is an
/// address, as its notice would; one for PEPPOL goes by post and carries the Leitweg-ID.
///
/// # Errors
///
/// [`RefusalKind::ForeignContract`] when the producer, the holder or a contract is not the
/// engine's; otherwise the first member a bill cannot carry.
pub fn receive(document: &Value, engine: &str) -> Result<Stated, Refusal> {
    let doc: HolderDocument = super::parse(document, "Die Angabe zum Inhaber")?;
    if doc.profile != ACCOUNT_HOLDER {
        return Err(invalid(format!("Unbekanntes Profil {}.", doc.profile)));
    }
    client_reference(&doc.client_reference)?;
    if doc.producer != engine {
        return Err(Refusal::new(
            RefusalKind::ForeignContract,
            format!(
                "Die Angabe nennt den Erzeuger {}; geliefert hat {engine}.",
                doc.producer
            ),
        )
        .about(doc.producer));
    }
    id("Die Kennung des Inhabers", &doc.holder, 160)?;
    owned(engine, &doc.holder)?;
    if !doc.holder[engine.len()..].starts_with(":holder/") {
        return Err(invalid(format!(
            "{} ist kein Inhaber der Form {engine}:holder/<Kennung>.",
            doc.holder
        ))
        .about(doc.holder));
    }
    if doc.contracts.is_empty() || doc.contracts.len() > MAX_CONTRACTS {
        return Err(invalid(format!(
            "Eine Angabe zum Inhaber nennt 1 bis {MAX_CONTRACTS} Verträge."
        )));
    }
    for contract in &doc.contracts {
        id("Der Vertrag", contract, 160)?;
        owned(engine, contract)?;
    }
    language(&doc.language)?;
    let buyer = buyer(&doc)?;
    Ok(Stated {
        reference: doc.client_reference,
        holder: doc.holder,
        contracts: doc.contracts,
        buyer,
        consented_on: doc.delivery.consented_on,
        valid_from: doc.valid_from,
        digest: super::digest(document)?,
    })
}

/// A BCP 47 tag of a language and, at most, a region; konto writes German whatever it says.
fn language(tag: &str) -> Result<(), Refusal> {
    let (language, region) = tag
        .split_once('-')
        .map_or((tag, None), |(l, r)| (l, Some(r)));
    let ok = (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()));
    if ok {
        Ok(())
    } else {
        Err(invalid(format!("Keine Sprachangabe: {tag}.")))
    }
}

/// The non-blank `parts`, trimmed and joined by a space.
fn words(parts: &[Option<&String>]) -> String {
    parts
        .iter()
        .flatten()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A person's name in parts or whole, never both; a whole name is taken as given.
fn person(
    title: Option<&String>,
    given_name: Option<&String>,
    family_name: Option<&String>,
    full_name: Option<&String>,
) -> Result<String, Refusal> {
    match (given_name, family_name, full_name) {
        (_, Some(family), None) => {
            id("Der Nachname (party.family_name)", family, 100)?;
            Ok(words(&[title, given_name, Some(family)]))
        }
        (None, None, Some(full)) => {
            id("Der Name (party.full_name)", full, 200)?;
            Ok(words(&[title, Some(full)]))
        }
        (_, None, None) => Err(invalid(
            "party: Es fehlt der Name, in Teilen (family_name) oder ganz (full_name).",
        )),
        (_, _, Some(_)) => Err(invalid(
            "party: Der Name steht in Teilen (given_name, family_name) oder ganz (full_name), nicht beides.",
        )),
    }
}

fn buyer(doc: &HolderDocument) -> Result<Buyer, Refusal> {
    let (name, vat_id, attention, business) = match &doc.party {
        Party::Individual {
            title,
            given_name,
            family_name,
            full_name,
        } => {
            let name = person(
                title.as_ref(),
                given_name.as_ref(),
                family_name.as_ref(),
                full_name.as_ref(),
            )?;
            (name, None, None, false)
        }
        Party::Organization {
            name,
            vat_id,
            attention,
        } => (
            name.trim().to_owned(),
            vat_id.clone(),
            attention.as_ref(),
            true,
        ),
    };
    let to = doc.billing_address.as_ref().unwrap_or(&doc.postal_address);
    id("Die Straße", &to.street, 100)?;
    let mut lines = vec![words(&[Some(&to.street), to.house_number.as_ref()])];
    lines.extend(to.addition.clone());
    lines.extend(attention.map(|a| format!("z. Hd. {a}")));
    let email = doc.contact.email.as_deref();
    // A business in Germany receives an e-invoice, never paper alone [UStG § 14 Abs. 2 Satz 2
    // Nr. 1]: asked for post, it gets it by e-mail, which needs no consent [UStG § 14 Abs. 1
    // Satz 5].
    let domestic_business = business && to.country == "DE";
    let electronic_address = match doc.delivery.channel {
        Channel::Email => Some(email.ok_or_else(|| {
            invalid("Für Rechnungen per E-Mail fehlt die E-Mail-Adresse (contact.email).")
        })?),
        Channel::Portal => email,
        Channel::Post if domestic_business => Some(email.ok_or_else(|| {
            Refusal::new(
                RefusalKind::EinvoiceRouteMissing,
                "Ein Unternehmen erhält eine E-Rechnung, nicht nur Papier: es fehlt die E-Mail-Adresse (contact.email) oder die Zustellung über PEPPOL.",
            )
        })?),
        Channel::Post | Channel::Peppol => None,
    };
    if doc.delivery.consented_on.is_some()
        && matches!(doc.delivery.channel, Channel::Post | Channel::Peppol)
    {
        return Err(invalid(
            "delivery.consented_on: Eine Zustimmung zu elektronischen Rechnungen gehört nur zu email und portal.",
        ));
    }
    let peppol_id = match (doc.delivery.channel, doc.delivery.peppol_id.as_deref()) {
        (Channel::Peppol, Some(participant)) => {
            konto_render::peppol(participant)?;
            Some(participant.to_owned())
        }
        (Channel::Peppol, None) => {
            return Err(invalid(
                "Für die Zustellung über PEPPOL fehlt die Teilnehmerkennung (delivery.peppol_id).",
            ));
        }
        (_, Some(_)) => {
            return Err(invalid(
                "Eine PEPPOL-Teilnehmerkennung gehört nur zur Zustellung über PEPPOL.",
            ));
        }
        (_, None) => None,
    };
    let leitweg_id = peppol_id
        .as_deref()
        .and_then(|p| p.strip_prefix(LEITWEG))
        .map(str::to_owned);
    let buyer = Buyer {
        name,
        address: Address {
            lines,
            post_code: to.postal_code.clone(),
            city: to.city.clone(),
            country: to.country.clone(),
        },
        vat_id,
        electronic_address: electronic_address.map(crate::settings::email).transpose()?,
        leitweg_id,
        peppol_id,
        business,
        mandate: None,
        iban: None,
    };
    buyer.validate()?;
    Ok(buyer)
}
