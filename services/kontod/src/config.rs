//! Configuration from the environment, checked before anything starts.

use std::collections::BTreeMap;
use std::fmt;

use konto_bill::Seller;
use konto_core::{CreditorId, Digest, ReviewKey};
use serde::Deserialize;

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
            .field("sellers", &self.sellers.len())
            .field("signin", &self.signin.as_ref().map(|s| s.origin.as_str()))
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
        let tokens: Vec<TokenEntry> =
            serde_json::from_str(get("KONTO_TOKENS").ok_or_else(|| missing("KONTO_TOKENS"))?)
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
        if let Some((_, missing)) = tokens
            .iter()
            .find(|(_, t)| !sellers.contains_key(&t.creditor))
        {
            return Err(ConfigError(format!(
                "Für {} fehlt das Rechnungssteller-Profil in KONTO_CREDITORS.",
                missing.creditor
            )));
        }
        Ok(Self {
            database_url,
            bind,
            review_key,
            tokens,
            years,
            sellers,
            signin,
            public_url: get("KONTO_PUBLIC_URL").map(|u| u.trim().trim_end_matches('/').to_owned()),
        })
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

    /// Read and check the configuration from the process environment.
    ///
    /// # Errors
    ///
    /// As [`Config::from_vars`].
    #[expect(
        clippy::disallowed_methods,
        reason = "the shell reads its configuration from the environment"
    )]
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(
            &std::env::vars()
                .filter(|(k, _)| k.starts_with("KONTO_"))
                .collect(),
        )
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
}
