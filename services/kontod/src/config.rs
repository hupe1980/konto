//! Configuration from the environment, checked before anything starts.

use std::collections::BTreeMap;
use std::fmt;

use cloudevents_kit::filter::Filters;
use konto_bill::Seller;
use konto_core::{CreditorId, Digest, ReviewKey};
use konto_ledger::handover::Mapping;
use konto_service::delivery::Subscriber;
use konto_service::webhook::Keys;
use serde::Deserialize;

/// Where the operations listener binds unless `KONTO_OPS_BIND` says otherwise.
pub const OPS_BIND: &str = "127.0.0.1:9090";

/// What a token may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything for its creditor.
    #[default]
    Clerk,
    /// Deliver charges and sections, and preview an explicit bill request.
    Producer,
    /// Send sealed bills: list deliveries, fetch their documents, report sent or failed.
    Courier,
    /// Read accounts and bills for the operator's customer site; never writes.
    Portal,
    /// The operator's integration between account administration and the contract
    /// services: binds sites to accounts and revokes them, nothing else.
    Adapter,
    /// One of the operator's systems reading the event feed; nothing else.
    Subscriber,
    /// The operator's general-ledger integration: cuts, reads and reports Übergaben,
    /// nothing else.
    Accounting,
    /// A signed-in customer: their own accounts only. Never configured, only signed in.
    #[serde(skip_deserializing)]
    Customer,
}

/// One credential: the SHA-256 of a bearer token, bound to one creditor and one actor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenEntry {
    /// SHA-256 of the token, 64 hex characters.
    pub sha256: String,
    /// The creditor the token acts for.
    pub creditor: CreditorId,
    /// Who acts (`clerk:anna`, `engine:mako`).
    pub actor: String,
    /// What the token may do; `clerk` when absent.
    #[serde(default)]
    pub role: Role,
    /// The engine a producer token speaks for (`mako`); it pulls that engine's orders.
    #[serde(default)]
    pub engine: Option<String>,
}

/// One configured push subscriber, as `KONTO_SUBSCRIBERS` lists it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubscriberEntry {
    /// Its name: lower-case, unique; the key of its cursor.
    pub name: String,
    /// The creditor whose events it receives.
    pub creditor: CreditorId,
    /// The engine it is, to receive that engine's events; the operator's events when absent.
    #[serde(default)]
    pub engine: Option<String>,
    /// Where events are posted: https, or http to this machine.
    pub url: String,
    /// One or two Standard Webhooks keys it issued (`whsec_` and base64), two while rotating.
    pub keys: Vec<String>,
    /// A Subscriptions API filter list, such as `[{"prefix": {"type": "de.konto.bill."}}]`.
    #[serde(default)]
    pub filter: Option<serde_json::Value>,
}

/// One configured event sender: an engine's webhook, its tenant and its signing keys.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SenderEntry {
    /// The sender's name in konto's records.
    pub name: String,
    /// The creditor whose data its events are.
    pub creditor: CreditorId,
    /// The engine it is (`mako`): the producer named in its terms and its products' engine.
    pub engine: String,
    /// The prefix every event `source` starts with, naming the tenant:
    /// `https://estate.example/tenants/swm/mako`.
    pub source: String,
    /// One or two Standard Webhooks keys (`whsec_` and base64), two while rotating.
    pub keys: Vec<String>,
}

/// A sender with its keys decoded.
#[derive(Clone)]
pub struct Sender {
    /// The name.
    pub name: String,
    /// The creditor.
    pub creditor: CreditorId,
    /// The engine.
    pub engine: String,
    /// The source prefix.
    pub source: String,
    /// Its keys: one, or two while rotating.
    pub keys: Keys,
}

impl fmt::Debug for Sender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender")
            .field("name", &self.name)
            .field("creditor", &self.creditor)
            .field("engine", &self.engine)
            .field("source", &self.source)
            .field("keys", &self.keys)
            .finish()
    }
}

/// A lower-case name: `[a-z][a-z0-9-]*`, at most 64 characters.
pub(crate) fn plain_name(name: &str) -> bool {
    name.len() <= 64
        && name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Sender {
    fn checked(entry: SenderEntry) -> Result<Self, ConfigError> {
        let wrong = |why: String| ConfigError(format!("KONTO_SENDERS, {}: {why}", entry.name));
        if !plain_name(&entry.name) || !plain_name(&entry.engine) {
            return Err(wrong(
                "Name und Erzeuger sind kleingeschrieben: a-z, 0-9 und Bindestrich.".into(),
            ));
        }
        // An event's `source` is an identifier, never fetched: an https URL as the umbrella's
        // conventions show it, or the URN an operator's services use.
        let urn = entry.source.strip_prefix("urn:").is_some_and(|rest| {
            rest.split(':').count() >= 2
                && rest.split(':').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
                })
        });
        let url = || {
            webauthn_rs::prelude::Url::parse(&entry.source)
                .ok()
                .filter(|u| secure_url(u) && u.query().is_none() && u.fragment().is_none())
        };
        if !urn && url().is_none() {
            return Err(wrong(
                "source ist eine https-Adresse (http nur für diesen Rechner) ohne Abfrage, oder eine URN (urn:…)."
                    .into(),
            ));
        }
        // The key itself is never printed.
        let keys = Keys::parse(&entry.keys).map_err(|k| wrong(format!("{k}.")))?;
        Ok(Self {
            name: entry.name,
            creditor: entry.creditor,
            engine: entry.engine,
            source: entry.source,
            keys,
        })
    }
}

/// The service's configuration.
pub struct Config {
    /// `KONTO_DATABASE_URL`: `sqlite://…` or `postgres://…`.
    pub database_url: String,
    /// `KONTO_BIND`, default `127.0.0.1:8080`.
    pub bind: String,
    /// `KONTO_REVIEW_KEY`: 32 bytes as 64 hex characters.
    pub review_key: ReviewKey,
    /// `KONTO_TOKENS`: a JSON list of [`TokenEntry`].
    pub tokens: Vec<(Digest, TokenEntry)>,
    /// `KONTO_YEARS`: the year range new books cover, as `2026-2030`.
    pub years: (i32, i32),
    /// `KONTO_CREDITORS`: each creditor's seller profile, as its invoices show it. Only the
    /// operator sets it; no route changes it, so no token can redirect payments.
    pub sellers: BTreeMap<CreditorId, Seller>,
    /// `KONTO_SIGNIN_ORIGIN`, `KONTO_SIGNIN_NAME` and `KONTO_SIGNIN_CREDITORS`: where and for
    /// which creditors customers sign in with passkeys. Without an origin, sign-in is off.
    pub signin: Option<SigninConfig>,
    /// `KONTO_PUBLIC_URL`: where the contract engines reach kontod, such as
    /// `https://konto.example`; erasures then name where engines confirm.
    pub public_url: Option<String>,
    /// `KONTO_SECURITY_CONTACT` and `KONTO_SECURITY_POLICY`: what `security.txt` names.
    pub security: SecurityTxt,
    /// `KONTO_SENDERS`: the engines whose signed events the inbox accepts.
    pub senders: Vec<Sender>,
    /// `KONTO_SUBSCRIBERS`: where konto posts its events.
    pub subscribers: Vec<Subscriber>,
    /// `KONTO_LEDGER`: per creditor, where its bookings land in the general ledger. Only the
    /// operator sets it; no route changes it, so no token can redirect bookings.
    pub ledgers: BTreeMap<CreditorId, Mapping>,
    /// `KONTO_PRENOTIFICATION_DAYS`, 1 to 60, default 14: how many calendar days before the
    /// collection day the bill, which is the pre-notification, must have been issued. The
    /// SEPA Core rulebook asks for 14 unless creditor and debtor agreed otherwise.
    pub prenotification: u8,
    /// `KONTO_OPS_BIND`, default `127.0.0.1:9090`: `/livez`, `/readyz` and `/metrics`.
    pub ops_bind: String,
    /// `KONTO_PORTAL`: the directory of the built Kundenportal, served at `/portal/`.
    pub portal: Option<std::path::PathBuf>,
    /// `KONTO_ENVIRONMENT=development`: the routes that read and set the clock exist.
    pub development: bool,
    /// `KONTO_CLOCK=simulated:<RFC 3339>`, in development only: the instant the clock starts
    /// at.
    pub clock: Option<time::OffsetDateTime>,
}

/// The environment and the clock; a simulated clock outside development is refused.
fn environment<'a>(
    get: impl Fn(&str) -> Option<&'a str>,
) -> Result<(bool, Option<time::OffsetDateTime>), ConfigError> {
    let development = match get("KONTO_ENVIRONMENT").map(str::trim) {
        None | Some("production") => false,
        Some("development") => true,
        Some(_) => {
            return Err(ConfigError(
                "KONTO_ENVIRONMENT ist production oder development.".into(),
            ));
        }
    };
    let clock = match get("KONTO_CLOCK").map(str::trim) {
        None | Some("system") => None,
        Some(_) if !development => {
            return Err(ConfigError(
                "KONTO_CLOCK gibt es nur mit KONTO_ENVIRONMENT=development.".into(),
            ));
        }
        Some(text) => Some(
            text.strip_prefix("simulated:")
                .and_then(|at| {
                    time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339)
                        .ok()
                })
                .and_then(|at| at.checked_to_offset(time::UtcOffset::UTC))
                .filter(|at| crate::dev::YEARS.contains(&at.year()))
                .ok_or_else(|| {
                    ConfigError("KONTO_CLOCK hat die Form simulated:2026-11-05T08:00:00Z.".into())
                })?,
        ),
    };
    Ok((development, clock))
}

/// The portal's directory; one without its page is refused before anything starts.
fn portal(dir: &str) -> Result<std::path::PathBuf, ConfigError> {
    let dir = std::path::PathBuf::from(dir.trim());
    if dir.join("index.html").is_file() {
        Ok(dir)
    } else {
        Err(ConfigError(
            "In KONTO_PORTAL liegt kein gebautes Kundenportal (index.html fehlt).".into(),
        ))
    }
}

/// Where a vulnerability in this deployment is reported [RFC 9116 § 2.5.3, § 2.5.7].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityTxt {
    /// The `Contact` lines, in order of preference.
    pub contact: Vec<String>,
    /// The `Policy` line.
    pub policy: Option<String>,
}

impl Default for SecurityTxt {
    /// konto's maintainers, for a deployment whose operator names no team of its own.
    fn default() -> Self {
        Self {
            contact: vec!["https://github.com/hupe1980/konto/security/advisories/new".into()],
            policy: Some("https://hupe1980.github.io/konto/docs/security/".into()),
        }
    }
}

impl SecurityTxt {
    fn from_vars(contact: Option<&str>, policy: Option<&str>) -> Result<Self, ConfigError> {
        // A web URI must use https [RFC 9116 § 2.5.3].
        let web = |uri: &str| uri.starts_with("https://") && uri.len() > "https://".len();
        let Some(contact) = contact else {
            return match policy {
                None => Ok(Self::default()),
                Some(_) => Err(ConfigError(
                    "KONTO_SECURITY_POLICY braucht KONTO_SECURITY_CONTACT.".into(),
                )),
            };
        };
        let contact: Vec<String> = contact
            .split(',')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .collect();
        if contact.is_empty()
            || !contact
                .iter()
                .all(|c| web(c) || c.starts_with("mailto:") || c.starts_with("tel:"))
        {
            return Err(ConfigError(
                "KONTO_SECURITY_CONTACT nennt durch Kommas getrennt https://-, mailto:- oder tel:-Adressen."
                    .into(),
            ));
        }
        let policy = policy.map(str::trim).map(str::to_owned);
        if policy.as_deref().is_some_and(|p| !web(p)) {
            return Err(ConfigError(
                "KONTO_SECURITY_POLICY muss eine https://-Adresse sein.".into(),
            ));
        }
        Ok(Self { contact, policy })
    }
}

/// Where customers sign in: the page origin their passkeys are bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigninConfig {
    /// The origin, as `https://kunden.stadtwerke.de`, or `http://localhost:8080`.
    pub origin: webauthn_rs::prelude::Url,
    /// The relying-party id: the origin's host.
    pub rp_id: String,
    /// The name a passkey dialog shows, default „Kundenkonto“.
    pub name: String,
    /// The creditors whose customers sign in here: `KONTO_SIGNIN_CREDITORS`.
    pub creditors: std::collections::BTreeSet<CreditorId>,
    /// The operator's OpenID Connect provider, besides passkeys.
    pub oidc: Option<OidcConfig>,
}

/// The operator's OpenID Connect provider: `KONTO_SIGNIN_OIDC_ISSUER`, `_CLIENT_ID`,
/// `_CLIENT_SECRET` and `_NAME`. kontod is its confidential client.
#[derive(Clone, PartialEq, Eq)]
pub struct OidcConfig {
    /// The issuer exactly as the provider states it, as `https://login.example/realms/kunden`.
    pub issuer: String,
    /// konto's client id at the provider.
    pub client_id: String,
    /// konto's client secret at the provider.
    pub client_secret: String,
    /// What the portal calls the login, default „Kunden-Login“.
    pub name: String,
}

impl fmt::Debug for OidcConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OidcConfig")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("name", &self.name)
            .finish()
    }
}

/// Whether `url` may carry secrets: https, or http to this machine.
#[must_use]
pub fn secure_url(url: &webauthn_rs::prelude::Url) -> bool {
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    url.scheme() == "https" || (url.scheme() == "http" && loopback)
}

impl OidcConfig {
    /// The provider from `get`, when `KONTO_SIGNIN_OIDC_ISSUER` is set.
    fn from_vars<'a>(
        get: impl Fn(&str) -> Option<&'a str>,
        signin: Option<&SigninConfig>,
    ) -> Result<Option<Self>, ConfigError> {
        let Some(issuer) = get("KONTO_SIGNIN_OIDC_ISSUER").map(str::trim) else {
            if let Some(stray) = [
                "KONTO_SIGNIN_OIDC_CLIENT_ID",
                "KONTO_SIGNIN_OIDC_CLIENT_SECRET",
            ]
            .into_iter()
            .find(|v| get(v).is_some())
            {
                return Err(ConfigError(format!(
                    "{stray} ist gesetzt, KONTO_SIGNIN_OIDC_ISSUER fehlt."
                )));
            }
            return Ok(None);
        };
        let wrong = |why: &str| ConfigError(format!("KONTO_SIGNIN_OIDC_ISSUER {why}."));
        let url = webauthn_rs::prelude::Url::parse(issuer).map_err(|_| wrong("ist keine URL"))?;
        if !secure_url(&url) {
            return Err(wrong("muss https verwenden (http nur für diesen Rechner)"));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(wrong("hat weder Abfrage noch Fragment"));
        }
        if signin.is_none() {
            return Err(ConfigError(
                "KONTO_SIGNIN_OIDC_ISSUER braucht KONTO_SIGNIN_ORIGIN, die Seite, auf die der Anbieter zurückleitet."
                    .into(),
            ));
        }
        let need = |name: &str| {
            get(name)
                .map(|v| v.trim().to_owned())
                .ok_or_else(|| missing(name))
        };
        Ok(Some(Self {
            issuer: issuer.to_owned(),
            client_id: need("KONTO_SIGNIN_OIDC_CLIENT_ID")?,
            client_secret: need("KONTO_SIGNIN_OIDC_CLIENT_SECRET")?,
            name: get("KONTO_SIGNIN_OIDC_NAME")
                .map_or("Kunden-Login", str::trim)
                .to_owned(),
        }))
    }
}

impl SigninConfig {
    /// The sign-in origin, checked: https, or http on localhost, and nothing but an origin.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] naming `KONTO_SIGNIN_ORIGIN`.
    pub fn new(origin: &str, name: Option<&str>) -> Result<Self, ConfigError> {
        let wrong = |why: &str| ConfigError(format!("KONTO_SIGNIN_ORIGIN {why}."));
        let url =
            webauthn_rs::prelude::Url::parse(origin.trim()).map_err(|_| wrong("ist keine URL"))?;
        let host = url
            .domain()
            .ok_or_else(|| wrong("braucht einen Namen, keine IP-Adresse"))?;
        // Passkeys and `__Host-` cookies need a secure context; browsers count localhost as one.
        let secure = url.scheme() == "https" || (url.scheme() == "http" && host == "localhost");
        if !secure {
            return Err(wrong("muss https verwenden (http nur für localhost)"));
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err(wrong("ist nur Schema, Name und Port, ohne Pfad"));
        }
        Ok(Self {
            rp_id: host.to_owned(),
            origin: url,
            name: name.unwrap_or("Kundenkonto").to_owned(),
            creditors: std::collections::BTreeSet::new(),
            oidc: None,
        })
    }

    /// Set the sign-in group from `KONTO_SIGNIN_CREDITORS`. Without it, a single configured
    /// creditor is the group; several need the list, because a grid operator must keep its
    /// brand apart from the supply business [EnWG § 7a Abs. 6].
    fn group(
        mut self,
        list: Option<&str>,
        sellers: &BTreeMap<CreditorId, Seller>,
    ) -> Result<Self, ConfigError> {
        self.creditors = match list {
            Some(list) => list
                .split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(|c| {
                    CreditorId::new(c)
                        .ok()
                        .filter(|c| sellers.contains_key(c))
                        .ok_or_else(|| {
                            ConfigError(format!(
                                "KONTO_SIGNIN_CREDITORS nennt {c}, das in KONTO_CREDITORS fehlt."
                            ))
                        })
                })
                .collect::<Result<_, _>>()?,
            None if sellers.len() == 1 => sellers.keys().cloned().collect(),
            None => {
                return Err(ConfigError(
                    "KONTO_SIGNIN_CREDITORS fehlt: bei mehreren Gläubigern die nennen, deren Kunden sich hier anmelden."
                        .into(),
                ));
            }
        };
        if self.creditors.is_empty() {
            return Err(ConfigError("KONTO_SIGNIN_CREDITORS ist leer.".into()));
        }
        Ok(self)
    }

    /// The origin as a browser sends it in `Origin`: without the trailing slash.
    #[must_use]
    pub fn origin_header(&self) -> String {
        self.origin.origin().ascii_serialization()
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("bind", &self.bind)
            .field("tokens", &self.tokens.len())
            .field("years", &self.years)
            .field("prenotification", &self.prenotification)
            .field("sellers", &self.sellers.len())
            .field("signin", &self.signin.as_ref().map(|s| s.origin.as_str()))
            .field("oidc", &self.signin.as_ref().and_then(|s| s.oidc.as_ref()))
            .field("senders", &self.senders)
            .field("subscribers", &self.subscribers)
            .field("ledgers", &self.ledgers)
            .field("ops_bind", &self.ops_bind)
            .field("portal", &self.portal)
            .field("development", &self.development)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

/// Why the service cannot start, in German.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Konfiguration unvollständig: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

fn missing(name: &str) -> ConfigError {
    ConfigError(format!("{name} fehlt."))
}

impl Config {
    /// Read and check the configuration from `vars`.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] naming the first missing or invalid variable.
    pub fn from_vars(vars: &BTreeMap<String, String>) -> Result<Self, ConfigError> {
        let get = |name: &str| {
            vars.get(name)
                .map(String::as_str)
                .filter(|v| !v.trim().is_empty())
        };
        let (development, clock) = environment(get)?;
        let database_url = get("KONTO_DATABASE_URL")
            .ok_or_else(|| missing("KONTO_DATABASE_URL"))?
            .to_owned();
        let bind = get("KONTO_BIND").unwrap_or("127.0.0.1:8080").to_owned();
        let key = get("KONTO_REVIEW_KEY").ok_or_else(|| missing("KONTO_REVIEW_KEY"))?;
        let review_key = Digest::from_hex(key.trim())
            .map(|d| ReviewKey::from_bytes(*d.as_bytes()))
            .ok_or_else(|| {
                ConfigError("KONTO_REVIEW_KEY muss 32 Byte als 64 Hex-Zeichen sein.".into())
            })?;
        let tokens = Self::tokens(get("KONTO_TOKENS"))?;
        let years = match get("KONTO_YEARS") {
            None => (2026, 2030),
            Some(text) => {
                let parsed = text
                    .split_once('-')
                    .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)));
                match parsed {
                    Some((a, b)) if a <= b && b - a <= 50 => (a, b),
                    _ => {
                        return Err(ConfigError(
                            "KONTO_YEARS muss die Form 2026-2030 haben.".into(),
                        ));
                    }
                }
            }
        };
        let sellers = Self::sellers(get("KONTO_CREDITORS"))?;
        let signin = get("KONTO_SIGNIN_ORIGIN")
            .map(|origin| {
                SigninConfig::new(origin, get("KONTO_SIGNIN_NAME"))?
                    .group(get("KONTO_SIGNIN_CREDITORS"), &sellers)
            })
            .transpose()?;
        let oidc = OidcConfig::from_vars(get, signin.as_ref())?;
        let signin = signin.map(|s| SigninConfig { oidc, ..s });
        if let Some((_, missing)) = tokens
            .iter()
            .find(|(_, t)| !sellers.contains_key(&t.creditor))
        {
            return Err(ConfigError(format!(
                "Für {} fehlt das Rechnungssteller-Profil in KONTO_CREDITORS.",
                missing.creditor
            )));
        }
        let senders = Self::senders(get("KONTO_SENDERS"), &sellers)?;
        let public_url = get("KONTO_PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_owned());
        let subscribers = Self::subscribers(get("KONTO_SUBSCRIBERS"), &sellers)?;
        let ledgers = Self::ledgers(get("KONTO_LEDGER"), &sellers)?;
        if !subscribers.is_empty() && public_url.is_none() {
            return Err(ConfigError(
                "KONTO_SUBSCRIBERS braucht KONTO_PUBLIC_URL: sie nennt die Quelle jedes Ereignisses."
                    .into(),
            ));
        }
        let security =
            SecurityTxt::from_vars(get("KONTO_SECURITY_CONTACT"), get("KONTO_SECURITY_POLICY"))?;
        let prenotification = match get("KONTO_PRENOTIFICATION_DAYS") {
            None => 14,
            Some(text) => match text.trim().parse::<u8>() {
                Ok(days @ 1..=60) => days,
                _ => {
                    return Err(ConfigError(
                        "KONTO_PRENOTIFICATION_DAYS muss eine Zahl von 1 bis 60 sein.".into(),
                    ));
                }
            },
        };
        Ok(Self {
            database_url,
            bind,
            prenotification,
            review_key,
            tokens,
            years,
            sellers,
            signin,
            public_url,
            security,
            senders,
            subscribers,
            ledgers,
            ops_bind: get("KONTO_OPS_BIND").unwrap_or(OPS_BIND).to_owned(),
            portal: get("KONTO_PORTAL").map(portal).transpose()?,
            development,
            clock,
        })
    }

    fn tokens(text: Option<&str>) -> Result<Vec<(Digest, TokenEntry)>, ConfigError> {
        let tokens: Vec<TokenEntry> =
            serde_json::from_str(text.ok_or_else(|| missing("KONTO_TOKENS"))?)
                .map_err(|e| ConfigError(format!("KONTO_TOKENS ist keine gültige Liste: {e}.")))?;
        if tokens.is_empty() {
            return Err(ConfigError("KONTO_TOKENS enthält keinen Zugang.".into()));
        }
        let tokens = tokens
            .into_iter()
            .map(|t| {
                Digest::from_hex(&t.sha256)
                    .map(|d| (d, t.clone()))
                    .ok_or_else(|| {
                        ConfigError(format!(
                            "Der Zugang für {} hat keinen SHA-256-Wert.",
                            t.actor
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((_, t)) = tokens
            .iter()
            .find(|(_, t)| t.engine.as_deref().is_some_and(|e| !plain_name(e)))
        {
            return Err(ConfigError(format!(
                "Der Zugang {} nennt keinen gültigen Erzeuger (a-z, 0-9, Bindestrich).",
                t.actor
            )));
        }
        if let Some((_, t)) = tokens
            .iter()
            .find(|(_, t)| t.role == Role::Subscriber && t.engine.is_some())
        {
            return Err(ConfigError(format!(
                "Der Zugang {} ist ein Abonnent und nennt keinen Erzeuger; ein Erzeuger liest seine Ereignisse mit seinem producer-Zugang.",
                t.actor
            )));
        }
        Ok(tokens)
    }

    fn subscribers(
        text: Option<&str>,
        sellers: &BTreeMap<CreditorId, Seller>,
    ) -> Result<Vec<Subscriber>, ConfigError> {
        let Some(text) = text else {
            return Ok(Vec::new());
        };
        // serde's message names the field, never the value: a key does not reach the log.
        let entries: Vec<SubscriberEntry> = serde_json::from_str(text).map_err(|e| {
            ConfigError(format!(
                "KONTO_SUBSCRIBERS ist ungültig (Zeile {}, Spalte {}).",
                e.line(),
                e.column()
            ))
        })?;
        let mut out: Vec<Subscriber> = Vec::with_capacity(entries.len());
        for e in entries {
            let wrong = |why: &str| ConfigError(format!("KONTO_SUBSCRIBERS, {}: {why}", e.name));
            if !plain_name(&e.name) || e.engine.as_deref().is_some_and(|n| !plain_name(n)) {
                return Err(wrong(
                    "Name und Erzeuger sind kleingeschrieben: a-z, 0-9 und Bindestrich.",
                ));
            }
            if out.iter().any(|s| s.name == e.name) {
                return Err(wrong("der Name kommt zweimal vor."));
            }
            if !sellers.contains_key(&e.creditor) {
                return Err(wrong(&format!(
                    "Für {} fehlt das Rechnungssteller-Profil in KONTO_CREDITORS.",
                    e.creditor
                )));
            }
            let url = webauthn_rs::prelude::Url::parse(&e.url)
                .ok()
                .filter(|u| secure_url(u) && u.fragment().is_none() && u.username().is_empty())
                .ok_or_else(|| {
                    wrong("url ist eine https-Adresse (http nur für diesen Rechner) ohne Zugangsdaten.")
                })?;
            let url = reqwest::Url::parse(url.as_str()).map_err(|_| wrong("url ist ungültig."))?;
            let keys = Keys::parse(&e.keys).map_err(|k| wrong(&k.to_string()))?;
            let filter = e
                .filter
                .as_ref()
                .map(|f| {
                    Filters::parse(&f.to_string())
                        .map_err(|why| wrong(&format!("filter ist ungültig: {why}.")))
                })
                .transpose()?;
            out.push(Subscriber {
                audience: e
                    .engine
                    .as_deref()
                    .map_or_else(|| crate::emit::OPERATOR.to_owned(), crate::emit::engine),
                name: e.name,
                tenant: e.creditor.to_string(),
                url,
                keys,
                filter,
            });
        }
        Ok(out)
    }

    fn senders(
        text: Option<&str>,
        sellers: &BTreeMap<CreditorId, Seller>,
    ) -> Result<Vec<Sender>, ConfigError> {
        let Some(text) = text else {
            return Ok(Vec::new());
        };
        // serde's message names the field, never the value: a key does not reach the log.
        let entries: Vec<SenderEntry> = serde_json::from_str(text).map_err(|e| {
            ConfigError(format!(
                "KONTO_SENDERS ist ungültig (Zeile {}, Spalte {}).",
                e.line(),
                e.column()
            ))
        })?;
        let mut senders: Vec<Sender> = Vec::with_capacity(entries.len());
        for entry in entries {
            if !sellers.contains_key(&entry.creditor) {
                return Err(ConfigError(format!(
                    "KONTO_SENDERS, {}: Für {} fehlt das Rechnungssteller-Profil in KONTO_CREDITORS.",
                    entry.name, entry.creditor
                )));
            }
            let sender = Sender::checked(entry)?;
            if senders.iter().any(|s| s.name == sender.name) {
                return Err(ConfigError(format!(
                    "KONTO_SENDERS nennt {} zweimal.",
                    sender.name
                )));
            }
            senders.push(sender);
        }
        Ok(senders)
    }

    fn sellers(text: Option<&str>) -> Result<BTreeMap<CreditorId, Seller>, ConfigError> {
        let text = text.ok_or_else(|| missing("KONTO_CREDITORS"))?;
        let sellers: BTreeMap<CreditorId, Seller> = serde_json::from_str(text)
            .map_err(|e| ConfigError(format!("KONTO_CREDITORS ist ungültig: {e}.")))?;
        for (creditor, seller) in &sellers {
            seller
                .validate()
                .map_err(|r| ConfigError(format!("{creditor}: {}", r.message)))?;
            seller.iban.parse::<sepa::Iban>().map_err(|_| {
                ConfigError(format!(
                    "{creditor}: Die IBAN {} ist ungültig.",
                    seller.iban
                ))
            })?;
            if let Some(id) = &seller.creditor_id {
                id.parse::<sepa::CreditorId>().map_err(|_| {
                    ConfigError(format!("{creditor}: Die Gläubiger-ID {id} ist ungültig."))
                })?;
            }
        }
        Ok(sellers)
    }

    fn ledgers(
        text: Option<&str>,
        sellers: &BTreeMap<CreditorId, Seller>,
    ) -> Result<BTreeMap<CreditorId, Mapping>, ConfigError> {
        let Some(text) = text else {
            return Ok(BTreeMap::new());
        };
        let ledgers: BTreeMap<CreditorId, Mapping> = serde_json::from_str(text)
            .map_err(|e| ConfigError(format!("KONTO_LEDGER ist ungültig: {e}.")))?;
        for (creditor, mapping) in &ledgers {
            if !sellers.contains_key(creditor) {
                return Err(ConfigError(format!(
                    "KONTO_LEDGER nennt {creditor}, das nicht in KONTO_CREDITORS steht."
                )));
            }
            mapping
                .check()
                .map_err(|r| ConfigError(format!("KONTO_LEDGER, {creditor}: {}", r.message)))?;
        }
        Ok(ledgers)
    }

    /// Read and check the configuration from the process environment.
    ///
    /// # Errors
    ///
    /// As [`Config::from_vars`].
    /// Every variable can come from a file instead: `KONTO_TOKENS_FILE` names a file
    /// holding `KONTO_TOKENS`.
    pub fn from_env() -> Result<Self, ConfigError> {
        let vars = konto_service::config::environment("KONTO_").map_err(|e| ConfigError(e.0))?;
        Self::from_vars(&vars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(key: &str, tokens: &str) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("KONTO_DATABASE_URL".into(), "sqlite::memory:".into()),
            ("KONTO_REVIEW_KEY".into(), key.into()),
            ("KONTO_TOKENS".into(), tokens.into()),
            ("KONTO_CREDITORS".into(), SELLERS.into()),
        ])
    }

    const SELLERS: &str = r#"{"sw":{"name":"Stadtwerke","address":{"lines":["Werkstraße 1"],"post_code":"12345","city":"Musterstadt","country":"DE"},"tax_number":"123/456/78901","contact":{"name":"Service","phone":"+49 30 1","email":"s@sw.de"},"electronic_address":"r@sw.de","iban":"DE89370400440532013000","creditor_id":"DE98ZZZ09999999999"}}"#;

    const TOKENS: &str = r#"[{"sha256":"0000000000000000000000000000000000000000000000000000000000000000","creditor":"sw","actor":"clerk:anna"}]"#;

    #[test]
    fn a_ledger_mapping_starts_only_when_valid_and_confirmed() {
        let mapping = |extra: &str, confirmed: bool| {
            format!(
                r#"{{"sw":{{"receivables":"1400","transit":"1360","revenue":{{"strom":"8400"}},"accounts_compute_no_tax":{confirmed}{extra}}}}}"#
            )
        };
        let mut v = vars(&"ab".repeat(32), TOKENS);
        v.insert("KONTO_LEDGER".into(), mapping("", true));
        let config = Config::from_vars(&v).unwrap();
        let sw = CreditorId::new("sw").unwrap();
        assert_eq!(config.ledgers[&sw].revenue["strom"], "8400");
        for bad in [
            mapping("", false),
            mapping(r#","presets":"skr03""#, true),
            mapping(
                r#","datev":{"adviser":5,"client":1,"fiscal_year_start":1,"account_length":4,"lock":"open"}"#,
                true,
            ),
            mapping(
                r#","datev":{"adviser":29098,"client":1,"fiscal_year_start":1,"account_length":4}"#,
                true,
            ),
            r#"{"unbekannt":{"receivables":"1400","transit":"1360","accounts_compute_no_tax":true}}"#
                .to_owned(),
            r#"{"sw":{"receivables":"1400","transit":"1360","revenue":{"strom":"8400","strom":"8401"},"accounts_compute_no_tax":true}}"#
                .to_owned(),
        ] {
            v.insert("KONTO_LEDGER".into(), bad.clone());
            let refused = Config::from_vars(&v).unwrap_err();
            assert!(refused.0.contains("KONTO_LEDGER"), "{bad}: {refused}");
        }
    }

    #[test]
    fn subscribers_are_checked_and_their_keys_never_printed() {
        let key = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let subscriber = |url: &str, filter: &str| {
            format!(r#"[{{"name":"erp","creditor":"sw","url":"{url}","keys":["{key}"]{filter}}}]"#)
        };
        let mut v = vars(&"ab".repeat(32), TOKENS);
        v.insert("KONTO_PUBLIC_URL".into(), "https://konto.example".into());
        for good in [
            "https://erp.example/hook",
            "http://127.0.0.1:8081/hook",
            "http://localhost/h",
        ] {
            v.insert("KONTO_SUBSCRIBERS".into(), subscriber(good, ""));
            let config = Config::from_vars(&v).unwrap();
            assert_eq!(config.subscribers[0].audience, "operator", "{good}");
            assert!(!format!("{config:?}").contains("MfKQ9r8"));
        }
        for (url, filter) in [
            ("http://erp.example/hook", ""),
            ("https://user:pw@erp.example/hook", ""),
            ("ftp://erp.example/hook", ""),
            ("https://erp.example/hook", r#","filter":[{"nonsense":{}}]"#),
        ] {
            v.insert("KONTO_SUBSCRIBERS".into(), subscriber(url, filter));
            let error = Config::from_vars(&v).unwrap_err();
            assert!(
                error.0.starts_with("KONTO_SUBSCRIBERS, erp:"),
                "{url}: {error}"
            );
            assert!(!error.0.contains("MfKQ9r8"));
        }
        v.insert(
            "KONTO_SUBSCRIBERS".into(),
            subscriber("https://erp.example/hook", ""),
        );
        v.remove("KONTO_PUBLIC_URL");
        assert!(
            Config::from_vars(&v)
                .unwrap_err()
                .0
                .contains("KONTO_PUBLIC_URL")
        );
    }

    #[test]
    fn the_operator_names_its_own_security_contact() {
        let mut v = vars(&"ab".repeat(32), TOKENS);
        assert_eq!(
            Config::from_vars(&v).unwrap().security,
            SecurityTxt::default()
        );
        v.insert(
            "KONTO_SECURITY_CONTACT".into(),
            "mailto:security@stadtwerk.example, https://stadtwerk.example/sicherheit".into(),
        );
        let security = Config::from_vars(&v).unwrap().security;
        assert_eq!(security.contact.len(), 2);
        assert_eq!(security.policy, None);
        for bad in [
            "http://stadtwerk.example",
            "security@stadtwerk.example",
            " , ",
        ] {
            v.insert("KONTO_SECURITY_CONTACT".into(), bad.into());
            let error = Config::from_vars(&v).unwrap_err();
            assert!(
                error.0.starts_with("KONTO_SECURITY_CONTACT"),
                "{bad}: {error}"
            );
        }
        v.insert("KONTO_SECURITY_CONTACT".into(), "tel:+49301234567".into());
        v.insert(
            "KONTO_SECURITY_POLICY".into(),
            "http://stadtwerk.example".into(),
        );
        assert!(
            Config::from_vars(&v)
                .unwrap_err()
                .0
                .starts_with("KONTO_SECURITY_POLICY")
        );
        v.remove("KONTO_SECURITY_CONTACT");
        v.insert(
            "KONTO_SECURITY_POLICY".into(),
            "https://stadtwerk.example/p".into(),
        );
        assert!(
            Config::from_vars(&v)
                .unwrap_err()
                .0
                .contains("KONTO_SECURITY_CONTACT")
        );
    }

    #[test]
    fn senders_are_checked_and_their_keys_never_printed() {
        let key = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let mut v = vars(&"ab".repeat(32), TOKENS);
        let sender = |source: &str, key: &str| {
            format!(
                r#"[{{"name":"mako","creditor":"sw","engine":"mako","source":"{source}","keys":["{key}"]}}]"#
            )
        };
        v.insert(
            "KONTO_SENDERS".into(),
            sender("https://estate.example/tenants/sw/mako", key),
        );
        let config = Config::from_vars(&v).unwrap();
        assert_eq!(config.senders[0].keys.count(), 1);
        assert!(!format!("{config:?}").contains("MfKQ9r8"));
        for (source, bad) in [
            ("http://estate.example/x", key),
            ("https://estate.example/x", "whsec_c2hvcnQ="),
            (
                "https://estate.example/x",
                "MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw",
            ),
        ] {
            v.insert("KONTO_SENDERS".into(), sender(source, bad));
            let refused = Config::from_vars(&v).unwrap_err().to_string();
            assert!(
                !refused.contains("MfKQ9r8") && !refused.contains("c2hvcnQ"),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_short_key_or_no_token_does_not_start() {
        let short = "ab".repeat(31);
        let err = Config::from_vars(&vars(&short, TOKENS)).unwrap_err();
        assert!(err.to_string().contains("KONTO_REVIEW_KEY"), "{err}");
        assert!(
            Config::from_vars(&vars(&"ab".repeat(32), "[]"))
                .unwrap_err()
                .to_string()
                .contains("keinen Zugang")
        );
        let mut no_db = vars(&"ab".repeat(32), TOKENS);
        no_db.remove("KONTO_DATABASE_URL");
        assert!(
            Config::from_vars(&no_db)
                .unwrap_err()
                .to_string()
                .contains("KONTO_DATABASE_URL")
        );
        let mut bad_iban = vars(&"ab".repeat(32), TOKENS);
        bad_iban.insert(
            "KONTO_CREDITORS".into(),
            SELLERS.replace("DE89370400440532013000", "DE89370400440532013001"),
        );
        assert!(
            Config::from_vars(&bad_iban)
                .unwrap_err()
                .to_string()
                .contains("IBAN")
        );
        let mut no_tax = vars(&"ab".repeat(32), TOKENS);
        no_tax.insert(
            "KONTO_CREDITORS".into(),
            SELLERS.replace(r#""tax_number":"123/456/78901","#, ""),
        );
        assert!(
            Config::from_vars(&no_tax)
                .unwrap_err()
                .to_string()
                .contains("§ 14 Abs. 4 Nr. 2")
        );
        let mut none = vars(&"ab".repeat(32), TOKENS);
        none.insert("KONTO_CREDITORS".into(), "{}".into());
        assert!(
            Config::from_vars(&none)
                .unwrap_err()
                .to_string()
                .contains("Rechnungssteller-Profil")
        );
        for origin in [
            "http://kunden.example",
            "https://192.0.2.1",
            "https://kunden.example/portal",
            "kunden",
        ] {
            let mut signin = vars(&"ab".repeat(32), TOKENS);
            signin.insert("KONTO_SIGNIN_ORIGIN".into(), origin.into());
            let err = Config::from_vars(&signin).unwrap_err().to_string();
            assert!(err.contains("KONTO_SIGNIN_ORIGIN"), "{origin}: {err}");
        }
        for (origin, rp) in [
            ("https://kunden.example", "kunden.example"),
            ("http://localhost:8080", "localhost"),
        ] {
            let mut signin = vars(&"ab".repeat(32), TOKENS);
            signin.insert("KONTO_SIGNIN_ORIGIN".into(), origin.into());
            let config = Config::from_vars(&signin).unwrap().signin.unwrap();
            assert_eq!(config.rp_id, rp);
            assert_eq!(config.origin_header(), origin);
        }
        let ok = Config::from_vars(&vars(&"ab".repeat(32), TOKENS)).unwrap();
        assert!(ok.signin.is_none(), "sign-in is off without an origin");
    }

    #[test]
    fn a_provider_needs_https_an_origin_a_client_and_its_secret() {
        let with = |pairs: &[(&str, &str)]| {
            let mut v = vars(&"ab".repeat(32), TOKENS);
            v.insert(
                "KONTO_SIGNIN_ORIGIN".into(),
                "https://kunden.example".into(),
            );
            for (k, value) in pairs {
                v.insert((*k).into(), (*value).into());
            }
            Config::from_vars(&v)
        };
        let client = [
            ("KONTO_SIGNIN_OIDC_CLIENT_ID", "konto"),
            ("KONTO_SIGNIN_OIDC_CLIENT_SECRET", "s3cret-value"),
        ];
        for issuer in [
            "http://login.example",
            "https://login.example/?realm=x",
            "login",
        ] {
            let err = with(&[("KONTO_SIGNIN_OIDC_ISSUER", issuer), client[0], client[1]])
                .unwrap_err()
                .to_string();
            assert!(err.contains("KONTO_SIGNIN_OIDC_ISSUER"), "{issuer}: {err}");
        }
        for (pairs, named) in [
            (
                vec![
                    ("KONTO_SIGNIN_OIDC_ISSUER", "https://login.example"),
                    client[0],
                ],
                "KONTO_SIGNIN_OIDC_CLIENT_SECRET",
            ),
            (
                vec![
                    ("KONTO_SIGNIN_OIDC_ISSUER", "https://login.example"),
                    client[1],
                ],
                "KONTO_SIGNIN_OIDC_CLIENT_ID",
            ),
            (vec![client[0]], "KONTO_SIGNIN_OIDC_ISSUER"),
        ] {
            let err = with(&pairs).unwrap_err().to_string();
            assert!(err.contains(named), "{err}");
        }
        let mut no_origin = vars(&"ab".repeat(32), TOKENS);
        no_origin.insert(
            "KONTO_SIGNIN_OIDC_ISSUER".into(),
            "https://login.example".into(),
        );
        assert!(
            Config::from_vars(&no_origin)
                .unwrap_err()
                .to_string()
                .contains("KONTO_SIGNIN_ORIGIN")
        );
        for issuer in [
            "https://login.example/realms/kunden",
            "http://127.0.0.1:9000",
            "http://localhost:9000/idp",
        ] {
            let config =
                with(&[("KONTO_SIGNIN_OIDC_ISSUER", issuer), client[0], client[1]]).unwrap();
            let oidc = config.signin.as_ref().unwrap().oidc.as_ref().unwrap();
            assert_eq!(oidc.issuer, issuer);
            assert_eq!(oidc.name, "Kunden-Login");
            assert!(
                !format!("{config:?}").contains("s3cret-value"),
                "the client secret is redacted"
            );
        }
    }

    #[test]
    fn the_database_url_is_redacted() {
        let ok = Config::from_vars(&vars(&"ab".repeat(32), TOKENS)).unwrap();
        assert_eq!(ok.years, (2026, 2030));
        assert!(
            !format!("{ok:?}").contains("sqlite"),
            "the database URL may carry a password"
        );
    }

    #[test]
    fn several_creditors_name_the_ones_that_share_the_sign_in() {
        let profile = &SELLERS[r#"{"sw":"#.len()..SELLERS.len() - 1];
        let two = format!(r#"{{"gf":{profile},"sw":{profile}}}"#);
        for (list, refused) in [
            (None, true),
            (Some("sw,netz"), true),
            (Some(" "), true),
            (Some("sw"), false),
        ] {
            let mut group = vars(&"ab".repeat(32), TOKENS);
            group.insert("KONTO_CREDITORS".into(), two.clone());
            group.insert(
                "KONTO_SIGNIN_ORIGIN".into(),
                "https://kunden.example".into(),
            );
            if let Some(list) = list {
                group.insert("KONTO_SIGNIN_CREDITORS".into(), list.into());
            }
            let result = Config::from_vars(&group);
            assert_eq!(result.is_err(), refused, "{list:?}");
            if let Err(err) = result {
                assert!(err.to_string().contains("KONTO_SIGNIN_CREDITORS"), "{err}");
            }
        }
        let mut single = vars(&"ab".repeat(32), TOKENS);
        single.insert(
            "KONTO_SIGNIN_ORIGIN".into(),
            "https://kunden.example".into(),
        );
        let group = Config::from_vars(&single)
            .unwrap()
            .signin
            .unwrap()
            .creditors;
        assert_eq!(
            group.into_iter().map(|c| c.to_string()).collect::<Vec<_>>(),
            ["sw"]
        );
    }

    #[test]
    fn a_clock_that_can_be_set_exists_only_in_development() {
        let with = |pairs: &[(&str, &str)]| {
            let mut all = vars(&"ab".repeat(32), TOKENS);
            for (k, v) in pairs {
                all.insert((*k).into(), (*v).into());
            }
            Config::from_vars(&all)
        };
        let clock = ("KONTO_CLOCK", "simulated:2026-11-05T08:00:00Z");
        let development = ("KONTO_ENVIRONMENT", "development");
        let plain = with(&[]).unwrap();
        assert!(!plain.development && plain.clock.is_none());
        let simulated = with(&[development, clock]).unwrap();
        assert_eq!(
            simulated.clock.unwrap().unix_timestamp(),
            1_793_865_600,
            "05.11.2026, 08:00 UTC"
        );
        for refused in [
            &[clock][..],
            &[("KONTO_ENVIRONMENT", "production"), clock],
            &[("KONTO_ENVIRONMENT", "dev")],
            &[development, ("KONTO_CLOCK", "2026-11-05T08:00:00Z")],
            &[("KONTO_PORTAL", "/nirgends")],
        ] {
            assert!(with(refused).is_err(), "{refused:?}");
        }
    }
}
