//! Configuration from the environment, with every value also readable from a file:
//! `NAME_FILE` names a file whose content is `NAME`, so a secret can come from a mounted
//! volume (Docker and Kubernetes secrets) instead of the process environment.

use std::collections::BTreeMap;
use std::fmt;

/// A configuration the service cannot start with; the message names the variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// The variables starting with `prefix`, each `NAME_FILE` replaced by `NAME` with the file's
/// content (one trailing newline removed).
///
/// # Errors
/// A [`ConfigError`] when both `NAME` and `NAME_FILE` are set, or the file cannot be read.
#[expect(
    clippy::disallowed_methods,
    reason = "the shell reads its configuration from the environment and secret files"
)]
pub fn environment(prefix: &str) -> Result<BTreeMap<String, String>, ConfigError> {
    resolve(
        std::env::vars().filter(|(k, _)| k.starts_with(prefix)),
        |path| std::fs::read_to_string(path),
    )
}

/// [`environment`] over given variables and a given file reader.
///
/// # Errors
/// As [`environment`].
pub fn resolve(
    vars: impl IntoIterator<Item = (String, String)>,
    read: impl Fn(&str) -> std::io::Result<String>,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let mut out = BTreeMap::new();
    let mut files = Vec::new();
    for (key, value) in vars {
        match key.strip_suffix("_FILE") {
            Some(name) => files.push((name.to_owned(), value)),
            None => {
                out.insert(key, value);
            }
        }
    }
    for (name, path) in files {
        if out.contains_key(&name) {
            return Err(ConfigError(format!(
                "{name} und {name}_FILE sind beide gesetzt; bitte nur eines."
            )));
        }
        let content = read(&path)
            .map_err(|e| ConfigError(format!("{name}_FILE ({path}) ist nicht lesbar: {e}")))?;
        let content = content.strip_suffix('\n').unwrap_or(&content);
        out.insert(
            name,
            content.strip_suffix('\r').unwrap_or(content).to_owned(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &str) -> std::io::Result<String> {
        match path {
            "/run/secrets/key" => Ok("whsec_abc\n".into()),
            _ => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        }
    }

    #[test]
    fn a_file_stands_in_for_its_variable() {
        let vars = [
            ("K_KEY_FILE".to_owned(), "/run/secrets/key".to_owned()),
            ("K_A".into(), "1".into()),
        ];
        let got = resolve(vars, read).unwrap();
        assert_eq!(got["K_KEY"], "whsec_abc");
        assert_eq!(got["K_A"], "1");
    }

    #[test]
    fn both_or_an_unreadable_file_is_refused_by_name() {
        let both = [
            ("K_KEY".to_owned(), "x".to_owned()),
            ("K_KEY_FILE".into(), "/run/secrets/key".into()),
        ];
        assert!(
            resolve(both, read)
                .unwrap_err()
                .0
                .contains("K_KEY und K_KEY_FILE")
        );
        let gone = [("K_KEY_FILE".to_owned(), "/nowhere".to_owned())];
        assert!(
            resolve(gone, read)
                .unwrap_err()
                .0
                .starts_with("K_KEY_FILE (/nowhere)")
        );
    }
}
