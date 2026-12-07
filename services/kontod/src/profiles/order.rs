//! `order@1`: the suspension konto hands an engine, and the outcomes the engine reports.
//!
//! konto decides on the profile's `reason.code` list only, never on an engine's own text, and
//! correlates on `data.client_reference` (REF-2). An order is finished only in `completed`,
//! `partial`, `failed`, `rejected` or `cancelled`; it stays open while items are.

use konto_collect::SuspendOrder;
use konto_core::{Refusal, day};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::common::{Reason, ZonedDate, client_reference, extensions, id, invalid};

/// The profile name.
pub const ORDER: &str = "order@1";

/// One bound site of a suspension, as konto's binding records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// The engine's product the order names.
    pub product: String,
    /// The engine's id of the site within the contract.
    pub component: String,
    /// The contract, `<producer>:<kind>/<id>`.
    pub contract: String,
    /// The binding's sector extensions as JSON (an object of namespaces), echoed unread.
    pub extensions: Option<String>,
}

impl Site {
    /// The binding's own extensions, echoed unread.
    fn extensions(&self) -> Result<Option<Value>, Refusal> {
        self.extensions
            .as_deref()
            .map(|text| {
                serde_json::from_str::<Map<String, Value>>(text)
                    .map(Value::Object)
                    .map_err(|_| invalid("Die gespeicherten Erweiterungen sind unlesbar."))
            })
            .transpose()
    }
}

/// The `order@1` request for an approved suspension: one `suspend` item per site, named in
/// the profile's own `site`, the earliest day in `zone`. The reviewer's reason is not part
/// of a [`SuspendOrder`] and so cannot reach the engine.
///
/// # Errors
///
/// A refusal for stored extensions that are no longer JSON.
pub fn request(
    order: &SuspendOrder,
    client_reference: &str,
    sites: &[Site],
    zone: &str,
) -> Result<Value, Refusal> {
    let mut items = Vec::with_capacity(sites.len());
    for (n, site) in (1..).zip(sites) {
        let mut item = json!({
            "id": n.to_string(),
            "action": "suspend",
            "product": { "id": site.product },
            "site": { "component": site.component, "contract": site.contract },
            "suspension": {
                "earliest": { "date": day::format(order.earliest()), "zone": zone },
                "reviewer": order.reviewer().as_str(),
                "decided_on": day::format(order.decided_on()),
                "evidence_digest": format!("sha256:{}", order.evidence()),
            },
        });
        if let Some(extensions) = site.extensions()? {
            item["extensions"] = extensions;
        }
        items.push(item);
    }
    Ok(json!({
        "profile": ORDER,
        "client_reference": client_reference,
        "account": order.account().as_str(),
        "creditor": order.creditor().as_str(),
        "items": items,
    }))
}

/// The `order@1` request lifting `items` (by id) of the `suspend` order: a `resume` item for
/// each, with the same product, site and extensions, naming the order and item it lifts
/// under konto's extension, since the profile has no field for it. Before the interruption
/// the engine withdraws the suspension, after it restores the supply.
///
/// # Errors
///
/// A refusal for a stored order that is not konto's request.
pub fn resume(suspend: &Value, client_reference: &str, lift: &[String]) -> Result<Value, Refusal> {
    let broken = || invalid("Der gespeicherte Sperrauftrag ist unlesbar.");
    let original = suspend["client_reference"].as_str().ok_or_else(broken)?;
    let mut items = Vec::new();
    for item in suspend["items"].as_array().ok_or_else(broken)? {
        let id = item["id"].as_str().ok_or_else(broken)?;
        if !lift.iter().any(|l| l == id) {
            continue;
        }
        let mut extensions = item["extensions"].as_object().cloned().unwrap_or_default();
        extensions.insert(
            KONTO.into(),
            json!({ "lifts": { "client_reference": original, "item": id } }),
        );
        items.push(json!({
            "id": (items.len() + 1).to_string(),
            "action": "resume",
            "product": item["product"],
            "site": item["site"],
            "extensions": extensions,
        }));
    }
    Ok(json!({
        "profile": ORDER,
        "client_reference": client_reference,
        "account": suspend["account"],
        "creditor": suspend["creditor"],
        "items": items,
    }))
}

/// The item ids of a `resume` order's lifts of `suspend_reference`.
#[must_use]
pub fn lifted(resume: &Value, suspend_reference: &str) -> Vec<String> {
    resume["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let lifts = &item["extensions"][KONTO]["lifts"];
            (lifts["client_reference"].as_str() == Some(suspend_reference))
                .then(|| lifts["item"].as_str().map(str::to_owned))
                .flatten()
        })
        .collect()
}

/// The ids of the `suspend` order's items at `component`.
#[must_use]
pub fn items_at(suspend: &Value, component: &str) -> Vec<String> {
    suspend["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["site"]["component"].as_str() == Some(component))
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect()
}

/// The engine's site components of `items` of an order, each once, in order.
#[must_use]
pub fn components(order: &Value, items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in order["items"].as_array().into_iter().flatten() {
        let named = item["id"]
            .as_str()
            .is_some_and(|id| items.iter().any(|i| i == id));
        if let (true, Some(component)) = (named, item["site"]["component"].as_str())
            && !out.iter().any(|c| c == component)
        {
            out.push(component.to_owned());
        }
    }
    out
}

/// The ids of every item of an order.
#[must_use]
pub fn item_ids(order: &Value) -> Vec<String> {
    order["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect()
}

/// konto's namespace under an item's `extensions`.
const KONTO: &str = "de.konto";

/// The reason codes the profile allows.
pub const REASONS: [&str; 11] = [
    "order.invalid",
    "order.refused",
    "market.rejected",
    "withdrawn",
    "suspension.too-early",
    "suspension.protected",
    "suspension.below-minimum",
    "suspension.disputed",
    "suspension.not-active",
    "suspension.unknown-product",
    "other",
];

/// A reason code in German, for the clerk.
#[must_use]
pub fn reason_de(code: &str) -> &'static str {
    match code {
        "order.invalid" => "Der Auftrag war formal oder inhaltlich fehlerhaft.",
        "order.refused" => "Der Betreiber des Vertragssystems hat den Auftrag abgelehnt.",
        "market.rejected" => "Ein Marktpartner hat den Auftrag abgelehnt.",
        "withdrawn" => "Der Kunde hat widerrufen.",
        "suspension.too-early" => "Zu früh: Die Fristen sind noch nicht abgelaufen.",
        "suspension.protected" => {
            "Das Recht des Erzeugers schließt die Sperrung für diesen Kunden aus."
        }
        "suspension.below-minimum" => "Der Rückstand liegt unter der Mindesthöhe.",
        "suspension.disputed" => "Die Forderung ist beim Erzeuger bestritten.",
        "suspension.not-active" => "Das Produkt ist nicht aktiv.",
        "suspension.unknown-product" => "Das Produkt ist dem Erzeuger unbekannt.",
        _ => "Sonstiger Grund.",
    }
}

/// TMF622 `ProductOrderStateType`.
const STATES: [&str; 9] = [
    "acknowledged",
    "rejected",
    "inProgress",
    "held",
    "pending",
    "completed",
    "partial",
    "failed",
    "cancelled",
];
const ITEM_STATES: [&str; 8] = [
    "acknowledged",
    "rejected",
    "inProgress",
    "held",
    "pending",
    "completed",
    "failed",
    "cancelled",
];
const ACTIONS: [&str; 6] = ["add", "modify", "suspend", "resume", "delete", "noChange"];

/// Whether an order in `state` is finished.
#[must_use]
pub fn finished(state: &str) -> bool {
    matches!(
        state,
        "completed" | "partial" | "failed" | "rejected" | "cancelled"
    )
}

/// A state in German.
#[must_use]
pub fn state_de(state: &str) -> &'static str {
    match state {
        "issued" => "beauftragt, noch nicht abgeholt",
        "acknowledged" => "beim Erzeuger eingegangen",
        "inProgress" => "in Ausführung",
        "held" => "angehalten",
        "pending" => "wartet",
        "completed" => "ausgeführt",
        "partial" => "teilweise ausgeführt",
        "failed" => "nicht ausgeführt",
        "rejected" => "abgelehnt",
        "cancelled" => "zurückgezogen",
        _ => "unbekannt",
    }
}

#[derive(Debug, Deserialize)]
struct OrderId {
    id: String,
}

#[derive(Debug, Deserialize)]
struct ProductRef {
    id: String,
}

#[derive(Debug, Deserialize)]
struct Suspension {
    earliest: ZonedDate,
    reviewer: String,
    decided_on: String,
    evidence_digest: String,
}

#[derive(Debug, Deserialize)]
struct Item {
    id: String,
    action: String,
    state: String,
    #[serde(default)]
    product: Option<ProductRef>,
    #[serde(default)]
    reason: Option<Reason>,
    #[serde(default)]
    suspension: Option<Suspension>,
    #[serde(default)]
    effective: Option<ZonedDate>,
}

#[derive(Debug, Deserialize)]
struct Document {
    profile: String,
    client_reference: String,
    #[serde(default)]
    order: Option<OrderId>,
    state: String,
    #[serde(default)]
    items: Option<Vec<Item>>,
    #[serde(default)]
    reason: Option<Reason>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    extensions: Option<Map<String, Value>>,
}

/// One item's outcome.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ItemOutcome {
    /// The item id from the hand-over.
    pub id: String,
    /// Its state.
    pub state: String,
    /// The product, where reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// The profile's reason code, where given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
}

/// What an `order@1` event reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The hand-over's reference.
    pub client_reference: String,
    /// The order's state.
    pub state: String,
    /// The profile's reason code, where given.
    pub reason_code: Option<String>,
    /// The items reported.
    pub items: Vec<ItemOutcome>,
}

fn reason(reason: Option<&Reason>) -> Result<Option<String>, Refusal> {
    let Some(reason) = reason else {
        return Ok(None);
    };
    reason.check()?;
    if !REASONS.contains(&reason.code.as_str()) {
        return Err(invalid(format!(
            "Der Grund {} steht nicht in der Liste des Profils.",
            reason.code
        )));
    }
    Ok(Some(reason.code.clone()))
}

/// Read an `order@1` event.
///
/// # Errors
///
/// [`konto_core::RefusalKind::EventInvalid`] for anything the profile does not allow.
pub fn outcome(data: &Value) -> Result<Outcome, Refusal> {
    let d = Document::deserialize(data)
        .map_err(|e| invalid(format!("Das Dokument entspricht nicht dem Profil: {e}.")))?;
    if d.profile != ORDER {
        return Err(invalid(format!("Unbekanntes Profil {}.", d.profile)));
    }
    client_reference(&d.client_reference)?;
    if let Some(order) = &d.order {
        id("Die Auftrags-ID", &order.id, 128)?;
    }
    if !STATES.contains(&d.state.as_str()) {
        return Err(invalid(format!("Unbekannter Auftragsstand {}.", d.state)));
    }
    let needs_reason = matches!(
        d.state.as_str(),
        "rejected" | "failed" | "partial" | "cancelled" | "held"
    );
    if needs_reason && d.reason.is_none() {
        return Err(invalid(format!(
            "Der Stand {} braucht einen Grund.",
            d.state
        )));
    }
    let reason_code = reason(d.reason.as_ref())?;
    if let Some(at) = &d.at
        && !super::event::instant(at)
    {
        return Err(invalid("at ist kein Zeitpunkt in UTC."));
    }
    extensions(d.extensions.as_ref())?;
    let items = d.items.unwrap_or_default();
    if data.get("items").is_some() && items.is_empty() {
        return Err(invalid("Eine Positionsliste ist nicht leer."));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        id("Die Positions-ID", &item.id, 64)?;
        if !ACTIONS.contains(&item.action.as_str()) {
            return Err(invalid(format!("Unbekannte Aktion {}.", item.action)));
        }
        if !ITEM_STATES.contains(&item.state.as_str()) {
            return Err(invalid(format!(
                "Unbekannter Positionsstand {}.",
                item.state
            )));
        }
        if let Some(product) = &item.product {
            id("Die Produkt-ID", &product.id, 128)?;
        }
        if let Some(s) = &item.suspension {
            s.earliest.check()?;
            id("Der Prüfer", &s.reviewer, 128)?;
            day::parse(&s.decided_on).ok_or_else(|| invalid("decided_on ist kein Datum."))?;
            let digest_ok = s.evidence_digest.strip_prefix("sha256:").is_some_and(|h| {
                h.len() == 64
                    && h.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            });
            if !digest_ok {
                return Err(invalid("evidence_digest ist kein sha256-Wert."));
            }
        }
        if let Some(effective) = &item.effective {
            effective.check()?;
        }
        out.push(ItemOutcome {
            id: item.id,
            state: item.state,
            product: item.product.map(|p| p.id),
            reason_code: reason(item.reason.as_ref())?,
        });
    }
    Ok(Outcome {
        client_reference: d.client_reference,
        state: d.state,
        reason_code,
        items: out,
    })
}
