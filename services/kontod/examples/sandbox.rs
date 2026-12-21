//! The konto sandbox: kontod in memory with the household's December and January and two
//! months of an energy community sealed, and the built Kundenportal at `/portal/`. One command from clone to account screen:
//!
//! ```bash
//! just portal      # builds the recompute module and the portal, then runs this
//! ```
//!
//! Two companies share the sign-in: Stadtwerke Musterstadt and its fibre subsidiary,
//! Musterstadt Glasfaser, each with its own bill for Erika Muster.
//!
//! It listens on 127.0.0.1 only and prints links and a code: a holder's invitation, so
//! the customer connects the demo login or sets up a passkey and signs in; the subsidiary's
//! invitation, to add its account; a colleague's invitation to the Desk, whose worklist holds
//! an unplaced transfer, a payout account to verify and an undelivered bill; and a read-only
//! portal token, as an operator's backend reads kontod; the books are handed to the general ledger as Übergabe 1, which the
//! accounting token reads and reports. The demo login at `/demo-login` plays the operator's provider. Passkeys
//! need a name, not an address, so the links say `localhost`. The tokens are the test
//! suite's: never use them anywhere else.

#[path = "../tests/common/mod.rs"]
mod common;

use axum::Router;
use serde_json::json;

/// The sandbox's addresses at `port` (`KONTO_SANDBOX_PORT`, default 8080).
struct Addresses {
    /// Where it listens: this machine only.
    listen: String,
    /// Where the page is opened: a passkey binds to a host name, and browsers treat localhost
    /// as a secure context.
    origin: String,
    /// The demo login, on another site than the portal, as a real provider is.
    login: String,
}

impl Addresses {
    fn at(port: u16) -> Self {
        Self {
            listen: format!("127.0.0.1:{port}"),
            origin: format!("http://localhost:{port}"),
            login: format!("http://127.0.0.1:{port}/demo-login"),
        }
    }
}

/// The built portal and the recompute module, as `just portal` puts them together.
const PORTAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/dist");
/// The demo's invented imprint, privacy notice and accessibility statement.
const LEGAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../deploy/demo/legal");

/// The fibre subsidiary: the test suite's second creditor, under its own name and IBAN.
const FIBRE: &str = "andere-gmbh";
const FIBRE_ACCOUNT: &str = "GF-2000777";

/// The subsidiary's December fibre bill for Erika, by post and transfer.
async fn seal_fibre(api: &Router) {
    let mut buyer = common::request()["buyer"].clone();
    for field in ["mandate", "iban", "electronic_address"] {
        buyer.as_object_mut().map(|b| b.remove(field));
    }
    let account = format!("/v1/accounts/{FIBRE_ACCOUNT}");
    let b = common::TOKEN_B;
    common::as_(
        api,
        b,
        "PUT",
        &format!("{account}/holder"),
        Some(&json!({ "buyer": buyer })),
    )
    .await;
    let charges: Vec<serde_json::Value> = common::december_charges()
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["section"] == "glasfaser")
        .cloned()
        .collect();
    common::as_(
        api,
        b,
        "POST",
        "/v1/charges",
        Some(&json!({ "account": FIBRE_ACCOUNT, "charges": charges })),
    )
    .await;
    let sections: Vec<serde_json::Value> = common::sections()
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["key"] == "glasfaser")
        .cloned()
        .collect();
    common::as_(
        api,
        b,
        "POST",
        "/v1/sections",
        Some(&json!({ "sections": sections })),
    )
    .await;
    let period = common::with(&common::december(), &json!({ "series": "G-2026" }));
    let review = common::as_(
        api,
        b,
        "POST",
        &format!("{account}/bills/review"),
        Some(&period),
    )
    .await;
    let confirm = common::with(
        &period,
        &json!({ "number": review["number"], "review": review["review"] }),
    );
    common::as_(
        api,
        b,
        "POST",
        &format!("{account}/bills/confirm"),
        Some(&confirm),
    )
    .await;
}

/// The household's move, announced by the contract system for the month after next.
async fn move_ahead(api: &Router) {
    let today = time::OffsetDateTime::now_utc().date();
    let next = |d: time::Date| {
        d.replace_day(28)
            .map_or(d, |d| d + time::Duration::days(4))
            .replace_day(1)
            .unwrap_or(d)
    };
    let from = konto_core::day::format(next(next(today)));
    let mut buyer = common::request()["buyer"].clone();
    buyer["address"]["lines"] = json!(["Neue Gasse 9"]);
    let doc = common::stated("mako:holder/H-4711", &["mako:vertrag/V-77"], &buyer, &from);
    let path = format!("/v1/accounts/{}/holder", common::ACCOUNT);
    common::as_(api, common::TOKEN_P, "POST", &path, Some(&doc)).await;
}

/// February's fibre, delivered before its month is over: it waits for a later bill.
async fn february(api: &Router) {
    let mut charges = common::january_charges();
    let fibre = charges
        .as_array_mut()
        .into_iter()
        .flatten()
        .find(|c| c["section"] == "glasfaser")
        .map(serde_json::Value::take)
        .unwrap_or_default();
    let fibre = common::with(
        &fibre,
        &json!({
            "client_reference": "glasfaser-2027-02",
            "description": "Glasfaser 500 Mbit/s, Februar",
            "service_period": { "from": "2027-02-01", "to": "2027-02-28", "zone": "Europe/Berlin" },
        }),
    );
    common::deliver_rated(api, common::ACCOUNT, &json!([fibre])).await;
}

/// Erika's prepaid mobile contract: a reference to top it up under, and 25 € paid in under it.
/// February's price waits as the end price she signed.
async fn prepaid(api: &Router) {
    let contract = "telco:vertrag/M-9";
    let telco = common::TOKEN_TELCO;
    let section = json!({ "sections": [{
        "profile": "bill-section@1", "key": "mobil", "producer": "telco", "contract": contract,
        "ordinal": 40, "title": "Mobilfunk Prepaid", "legal_basis": ["§ 65 TKG"], "blocks": [],
    }] });
    common::as_(api, telco, "POST", "/v1/sections", Some(&section)).await;
    let reference = json!({ "account": common::ACCOUNT, "contract": contract });
    let path = "/v1/payment-references/RF18539007547034";
    common::as_(api, telco, "PUT", path, Some(&reference)).await;
    let payment = json!({
        "id": "aufladung-1", "account": common::ACCOUNT, "creditor": common::A,
        "date": "2027-02-20", "description": "Aufladung Mobilfunk", "amount": "25.00",
        "contract": contract,
    });
    common::ok(api, "POST", "/v1/payments", Some(&payment)).await;
    let price = json!([{
        "profile": "rated-charge@1", "client_reference": "mobil-2027-02",
        "source_reference": contract, "product": "mobil-s", "section": "mobil",
        "service_period": { "from": "2027-02-01", "to": "2027-02-28", "zone": "Europe/Berlin" },
        "gross_amount": { "currency": "EUR", "value": "9.99", "scale": 2 },
        "tax_category": "S", "tax_rate": "0.19", "description": "Mobil S, Februar",
        "rating_evidence_digest": format!("sha256:{}", "5a".repeat(32)),
    }]);
    common::deliver_rated(api, common::ACCOUNT, &price).await;
}

/// The household's months, February's fibre waiting, the fibre account, the community, an open Übergabe and what
/// waits at the Desk; the codes of the customer's, the fibre account's and Anna's invitations.
async fn seed(api: &Router) -> [String; 3] {
    common::seal_december(api).await;
    common::seal_january(api).await;
    february(api).await;
    prepaid(api).await;
    move_ahead(api).await;
    seal_fibre(api).await;
    common::community::months(api).await;
    // The books so far, handed to the general ledger: one open Übergabe to read and report.
    common::call(
        api,
        "POST",
        "/v1/ledger/handovers",
        Some(common::TOKEN_ACCOUNTING),
        None,
    )
    .await;
    // What waits at the Desk, and a colleague's invitation to it.
    common::desk::worklist(api).await;
    let staff = common::desk::staff_invitation(api, "Anna Beispiel").await;
    let (_, second, _) = common::call(
        api,
        "POST",
        &format!("/v1/accounts/{FIBRE_ACCOUNT}/invitations"),
        Some(common::TOKEN_B),
        Some(&json!({})),
    )
    .await;
    let (_, invitation, _) = common::call(
        api,
        "POST",
        &format!("/v1/accounts/{}/invitations", common::ACCOUNT),
        Some(common::TOKEN_A),
        Some(&json!({})),
    )
    .await;
    [invitation, second, staff].map(|issued| issued["code"].as_str().unwrap_or_default().to_owned())
}

#[expect(clippy::disallowed_methods, reason = "a program reads its environment")]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    kontod::logging(
        std::env::var("RUST_LOG").ok().as_deref(),
        std::env::var("LOG_FORMAT").ok().as_deref(),
    )?;
    let port = match std::env::var("KONTO_SANDBOX_PORT") {
        Ok(port) => port.parse()?,
        Err(_) => 8080,
    };
    let Addresses {
        listen,
        origin,
        login,
    } = Addresses::at(port);
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| format!("{listen}: {e}; KONTO_SANDBOX_PORT chooses another port"))?;
    let mut fibre = common::request()["seller"].clone();
    fibre["name"] = json!("Musterstadt Glasfaser GmbH");
    fibre["iban"] = json!("DE12500105170648489890");
    let creditors = json!({
        common::A: common::request()["seller"],
        FIBRE: fibre,
        common::NORD: common::nord_seller(),
    })
    .to_string();
    let group = format!("{},{FIBRE}", common::A);
    let ledger = json!({ common::A: common::ledger_mapping() }).to_string();
    let (api, _) = common::service_on(
        "sqlite::memory:",
        &[
            ("KONTO_PORTAL", PORTAL),
            ("KONTO_LEGAL", LEGAL),
            ("KONTO_SIGNIN_ORIGIN", &origin),
            ("KONTO_SIGNIN_CREDITORS", &group),
            ("KONTO_CREDITORS", &creditors),
            ("KONTO_SIGNIN_OIDC_ISSUER", &login),
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", common::idp::CLIENT_ID),
            (
                "KONTO_SIGNIN_OIDC_CLIENT_SECRET",
                common::idp::CLIENT_SECRET,
            ),
            ("KONTO_SIGNIN_OIDC_NAME", "Demo-Login"),
            ("KONTO_LEDGER", &ledger),
        ],
        std::sync::Arc::new(kontod::state::SystemClock),
    )
    .await;
    let [invitation, second, staff] = seed(&api).await;
    let app = Router::new()
        .nest(
            "/demo-login",
            common::idp::router(common::idp::Shared::new(
                login,
                std::sync::Arc::new(kontod::state::SystemClock),
                vec![("erika".to_owned(), "Erika Muster".to_owned())],
            )),
        )
        .merge(api);
    println!(
        "konto Sandbox: Stadtwerke Musterstadt (VK-1000123, Dezember und Januar) und Musterstadt Glasfaser ({FIBRE_ACCOUNT}, Dezember)\n\n  Als Kundin:               {origin}/portal/#invitation={}\n  Dann „Konto eines weiteren Unternehmens hinzufügen“: {}\n  Am Arbeitsplatz:          {origin}/portal/#invitation={}\n  Als Kundenportal:         {origin}/portal/#token={token}&account=VK-1000123\n  Energiegemeinschaft, jede Viertelstunde hergeleitet:\n    Mitglied:               {origin}/portal/#token={token}&account={}\n    Anlage (Gutschrift):    {origin}/portal/#token={token}&account={}\n    Reststrom (Musterwerke Nord): {origin}/portal/#token={nord}&account={}\n  Hauptbuch (Übergabe 1):   curl -H 'Authorization: Bearer {accounting}' {origin}/v1/ledger/months/2027-01\n  DATEV-Stapel Januar:      curl -OJ -H 'Authorization: Bearer {accounting}' {origin}/v1/ledger/handovers/1/datev/2027-01\n",
        invitation,
        second,
        staff,
        common::community::CORRECTED,
        common::community::PLANT,
        common::community::CORRECTED_RESIDUAL,
        token = common::TOKEN_PORTAL,
        nord = common::TOKEN_NORD_PORTAL,
        accounting = common::TOKEN_ACCOUNTING,
    );
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_on_this_machine() {
        let a = Addresses::at(8080);
        assert_eq!(a.listen, "127.0.0.1:8080");
        assert_eq!(a.origin, "http://localhost:8080", "a passkey needs a name");
    }
}
