//! ebicsd's configuration, from the environment. The keyring and its passphrase are named as
//! the `ebics` command names them, so the keyring onboarded with it is used as it is.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use ebics_kit::Btf;

/// The order types downloaded when `EBICSD_DOWNLOADS` names none: statements,
/// notifications and the status reports of direct debits and credit transfers.
pub const DOWNLOADS: &str = "camt.053,camt.054,pain.002-sdd,pain.002-sct";

/// How long a pass waits for the next when `EBICSD_INTERVAL` says nothing.
pub const INTERVAL: Duration = Duration::from_secs(300);

/// A value that is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The value, for the one place that uses it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("…")
    }
}

/// What ebicsd needs.
#[derive(Debug, Clone)]
pub struct Config {
    /// The keyring file the `ebics` command wrote (`EBICS_KEYRING`).
    pub keyring: PathBuf,
    /// Its passphrase (`EBICS_PASSPHRASE` or `EBICS_PASSPHRASE_FILE`).
    pub passphrase: Secret,
    /// kontod's address (`EBICSD_KONTO_URL`), without a trailing slash.
    pub konto: String,
    /// A kontod token of role `bank` (`EBICSD_TOKEN` or `EBICSD_TOKEN_FILE`).
    pub token: Secret,
    /// The order types to download (`EBICSD_DOWNLOADS`), by ebics-kit's preset names.
    pub downloads: Vec<(String, Btf)>,
    /// The pause between passes (`EBICSD_INTERVAL`: `300`, `30s`, `5m`, `1h`).
    pub interval: Duration,
    /// Where files kontod refused are kept (`EBICSD_QUARANTINE`).
    pub quarantine: PathBuf,
}

/// A configuration ebicsd cannot run with; the message names the variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

fn duration(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (number, unit) = match text.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => text.split_at(i),
        None => (text, "s"),
    };
    let n: u64 = number.parse().ok()?;
    let seconds = match unit {
        "s" => n,
        "m" => n.checked_mul(60)?,
        "h" => n.checked_mul(3600)?,
        _ => return None,
    };
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

impl Config {
    /// The configuration from `vars`; a `…_FILE` variable names a file holding the value.
    ///
    /// # Errors
    ///
    /// A missing or unusable variable, named.
    pub fn from_vars(vars: &BTreeMap<String, String>) -> Result<Self, ConfigError> {
        let plain = |name: &str| {
            vars.get(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let secret = |name: &str| -> Result<String, ConfigError> {
            if let Some(v) = vars.get(name).filter(|v| !v.is_empty()) {
                return Ok(v.clone());
            }
            let file = plain(&format!("{name}_FILE"))
                .ok_or_else(|| ConfigError(format!("{name} or {name}_FILE is missing.")))?;
            let text = std::fs::read_to_string(&file)
                .map_err(|e| ConfigError(format!("{name}_FILE {file}: {e}.")))?;
            Ok(text.trim_end_matches(['\r', '\n']).to_owned())
        };
        let keyring = plain("EBICS_KEYRING").map(PathBuf::from).ok_or_else(|| {
            ConfigError("EBICS_KEYRING is missing: the keyring file `ebics setup` wrote.".into())
        })?;
        let konto = plain("EBICSD_KONTO_URL")
            .ok_or_else(|| ConfigError("EBICSD_KONTO_URL is missing: kontod's address.".into()))?;
        if !(konto.starts_with("https://") || konto.starts_with("http://")) {
            return Err(ConfigError(format!(
                "EBICSD_KONTO_URL {konto} is not an http or https address."
            )));
        }
        let downloads = plain("EBICSD_DOWNLOADS")
            .unwrap_or_else(|| DOWNLOADS.to_owned())
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|name| {
                ebics_kit::btf::preset(name)
                    .map(|btf| (name.to_owned(), btf))
                    .ok_or_else(|| ConfigError(format!("EBICSD_DOWNLOADS: {name} is not an order type ebics-kit knows (such as camt.053).")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let interval = match plain("EBICSD_INTERVAL") {
            None => INTERVAL,
            Some(text) => duration(&text).ok_or_else(|| {
                ConfigError(format!(
                    "EBICSD_INTERVAL {text}: seconds, or a number with s, m or h, such as 5m."
                ))
            })?,
        };
        Ok(Self {
            keyring,
            passphrase: Secret(secret("EBICS_PASSPHRASE")?),
            konto: konto.trim_end_matches('/').to_owned(),
            token: Secret(secret("EBICSD_TOKEN")?),
            downloads,
            interval,
            quarantine: plain("EBICSD_QUARANTINE")
                .map_or_else(|| PathBuf::from("quarantine"), PathBuf::from),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut v: BTreeMap<String, String> = [
            ("EBICS_KEYRING", "/keys/bank.ebics"),
            ("EBICS_PASSPHRASE", "correct horse battery staple"),
            ("EBICSD_KONTO_URL", "http://127.0.0.1:8080/"),
            ("EBICSD_TOKEN", "token-of-ebicsd"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        for (k, val) in extra {
            v.insert((*k).to_owned(), (*val).to_owned());
        }
        v
    }

    #[test]
    fn the_defaults_download_statements_and_reports_every_five_minutes() {
        let c = Config::from_vars(&vars(&[])).unwrap();
        assert_eq!(c.konto, "http://127.0.0.1:8080");
        assert_eq!(c.interval, Duration::from_secs(300));
        let names: Vec<&str> = c.downloads.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["camt.053", "camt.054", "pain.002-sdd", "pain.002-sct"]
        );
        assert_eq!(c.downloads[0].1, ebics_kit::btf::de::CAMT_053);
    }

    #[test]
    fn secrets_never_print() {
        let c = Config::from_vars(&vars(&[])).unwrap();
        let shown = format!("{c:?}");
        assert!(
            !shown.contains("correct horse") && !shown.contains("token-of-ebicsd"),
            "{shown}"
        );
    }

    #[test]
    fn a_secret_comes_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("token");
        std::fs::write(&file, "from-a-file\n").unwrap();
        let mut v = vars(&[("EBICSD_TOKEN_FILE", file.to_str().unwrap())]);
        v.remove("EBICSD_TOKEN");
        assert_eq!(Config::from_vars(&v).unwrap().token.expose(), "from-a-file");
        v.remove("EBICSD_TOKEN_FILE");
        assert!(
            Config::from_vars(&v)
                .unwrap_err()
                .0
                .contains("EBICSD_TOKEN")
        );
    }

    #[test]
    fn a_wrong_value_is_named() {
        for (name, value) in [
            ("EBICSD_INTERVAL", "5 minutes"),
            ("EBICSD_INTERVAL", "0"),
            ("EBICSD_DOWNLOADS", "camt.053,mt940"),
            ("EBICSD_KONTO_URL", "kontod:8080"),
        ] {
            let e = Config::from_vars(&vars(&[(name, value)])).unwrap_err();
            assert!(e.0.contains(name), "{e}");
        }
        let c = Config::from_vars(&vars(&[
            ("EBICSD_INTERVAL", "90s"),
            ("EBICSD_DOWNLOADS", "c53"),
        ]))
        .unwrap();
        assert_eq!(
            (c.interval, c.downloads.len()),
            (Duration::from_secs(90), 1)
        );
        assert_eq!(duration("2h"), Some(Duration::from_secs(7200)));
    }
}
