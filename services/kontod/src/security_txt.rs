//! security.txt [RFC 9116]: the operator's own file, signed by the operator, served verbatim.
//!
//! The file names whoever runs this deployment, so kontod never writes or completes it. It
//! checks the fields it can without a key: a `Contact`, one `Expires` in the future and at most
//! a year ahead, and a `Canonical` naming kontod's configured public URL; `Host` and
//! `Forwarded` are never read, so no request changes which file is judged. A file that fails
//! is answered 404; one that expired is still served, since a stale contact still beats none.
//! Neither makes kontod unready: readiness only says what to fix. `kontod security-txt` drafts
//! a file for the operator to sign.

use std::path::Path;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use time::format_description::well_known::Rfc3339;
use time::{Date, Duration, OffsetDateTime};

use crate::state::AppState;

/// The route.
pub const PATH: &str = "/.well-known/security.txt";

/// The largest file served; a security.txt is a few hundred bytes.
pub const MAX: u64 = 32 * 1024;

/// How long before `Expires` readiness starts to warn.
const WARN_DAYS: i64 = 30;

/// What kontod makes of the configured file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Served; expires on the day.
    Valid(Date),
    /// Served; expires within 30 days.
    Expiring(Date),
    /// Served though expired on the day: the operator must renew it.
    Expired(Date),
    /// Answered 404, for the reason given in German.
    Refused(String),
}

impl Verdict {
    /// Whether the file is served.
    #[must_use]
    pub const fn served(&self) -> bool {
        !matches!(self, Self::Refused(_))
    }

    /// The readiness warning, if any.
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Valid(_) => None,
            Self::Expiring(on) => Some(format!(
                "security.txt läuft am {} ab; die erneuerte Datei signieren und ablegen.",
                konto_core::format_date_de(*on)
            )),
            Self::Expired(on) => Some(format!(
                "security.txt ist seit {} abgelaufen und wird weiter ausgeliefert; die erneuerte Datei signieren und ablegen.",
                konto_core::format_date_de(*on)
            )),
            Self::Refused(why) => Some(format!("security.txt wird nicht ausgeliefert: {why}")),
        }
    }
}

/// The text a cleartext signature wraps, unescaped [RFC 4880 § 7.1]; an unsigned file as it
/// is.
fn signed_text(file: &str) -> String {
    let mut lines = file.lines();
    if lines.clone().next().map(str::trim_end) != Some("-----BEGIN PGP SIGNED MESSAGE-----") {
        return file.to_owned();
    }
    // The armor headers (`Hash: …`) end at the first empty line.
    for line in lines.by_ref() {
        if line.trim().is_empty() {
            break;
        }
    }
    let mut text = String::new();
    for line in lines {
        if line.trim_end() == "-----BEGIN PGP SIGNATURE-----" {
            break;
        }
        text.push_str(line.strip_prefix("- ").unwrap_or(line));
        text.push('\n');
    }
    text
}

/// The fields of a file, names in lower case, comments and blank lines left out.
fn fields(file: &str) -> Vec<(String, String)> {
    signed_text(file)
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect()
}

/// The judgement of `file` for a kontod reached at `public_url`, `now`.
#[must_use]
pub fn judge(file: &str, public_url: Option<&str>, now: OffsetDateTime) -> Verdict {
    let refused = |why: &str| Verdict::Refused(why.to_owned());
    let Some(public_url) = public_url else {
        return refused(
            "KONTO_PUBLIC_URL fehlt; ohne sie lässt sich die Canonical-Zeile nicht prüfen.",
        );
    };
    let fields = fields(file);
    let all = |name: &'static str| {
        fields
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    if all("contact").next().is_none() {
        return refused("Es fehlt eine Contact-Zeile [RFC 9116 § 2.5.3].");
    }
    let expires: Vec<&str> = all("expires").collect();
    let [expires] = expires.as_slice() else {
        return refused("Expires muss genau einmal vorkommen [RFC 9116 § 2.5.5].");
    };
    let Ok(expires) = OffsetDateTime::parse(expires, &Rfc3339) else {
        return refused("Expires ist kein Zeitpunkt nach RFC 3339, etwa 2027-12-01T00:00:00Z.");
    };
    if expires > now + Duration::days(366) {
        return refused("Expires liegt mehr als ein Jahr in der Zukunft [RFC 9116 § 2.5.5].");
    }
    let canonical = format!("{public_url}{PATH}");
    if !all("canonical").any(|c| c == canonical) {
        return Verdict::Refused(format!(
            "Keine Canonical-Zeile nennt {canonical} [RFC 9116 § 2.5.2]."
        ));
    }
    let day = expires.date();
    if expires <= now {
        Verdict::Expired(day)
    } else if expires - now <= Duration::days(WARN_DAYS) {
        Verdict::Expiring(day)
    } else {
        Verdict::Valid(day)
    }
}

/// The configured file and its verdict, read now.
pub async fn read(state: &AppState) -> (Option<Vec<u8>>, Verdict) {
    let Some(path) = &state.security_txt else {
        return (
            None,
            Verdict::Refused("Keine Datei konfiguriert (KONTO_SECURITY_TXT).".into()),
        );
    };
    match read_file(path).await {
        Ok(bytes) => {
            let verdict = match std::str::from_utf8(&bytes) {
                Ok(text) => judge(text, state.public_url.as_deref(), state.clock.transport()),
                Err(_) => Verdict::Refused("Die Datei ist kein UTF-8.".into()),
            };
            (Some(bytes), verdict)
        }
        Err(why) => (None, Verdict::Refused(why)),
    }
}

async fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let unreadable = |e: std::io::Error| format!("{} ist nicht lesbar: {e}.", path.display());
    let size = tokio::fs::metadata(path).await.map_err(unreadable)?.len();
    if size > MAX {
        return Err(format!(
            "Die Datei ist {size} Bytes groß, erlaubt sind höchstens {MAX}."
        ));
    }
    tokio::fs::read(path).await.map_err(unreadable)
}

/// `GET /.well-known/security.txt`: the operator's file, byte for byte, or 404.
pub(crate) async fn serve(State(state): State<AppState>) -> Response {
    match read(&state).await {
        (Some(bytes), verdict) if verdict.served() => {
            ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], bytes).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /security.txt`: the legacy place points to the one that counts [RFC 9116 § 3].
pub(crate) async fn legacy() -> Redirect {
    Redirect::permanent(PATH)
}

/// What the operator states for a draft.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Draft {
    /// `Contact`, in order of preference: `mailto:` or `https:`.
    pub contacts: Vec<String>,
    /// `Expires`: the last day the file holds.
    pub expires: Option<Date>,
    /// `Encryption`: where the key is.
    pub encryption: Option<String>,
    /// `Acknowledgments`.
    pub acknowledgments: Option<String>,
    /// `Preferred-Languages`, as `de, en`.
    pub languages: Option<String>,
    /// `Policy`.
    pub policy: Option<String>,
    /// `CSAF`: the provider metadata [CSAF 2.0 § 7.1.8].
    pub csaf: Option<String>,
    /// The public origins of the deployment, one `Canonical` each.
    pub hosts: Vec<String>,
}

const USAGE: &str = "kontod security-txt --contact <mailto:|https:>… --expires <JJJJ-MM-TT> \
[--encryption <https:>] [--policy <https:>] [--acknowledgments <https:>] \
[--preferred-languages <de, en>] [--csaf <https:>] [--host <https://…>…]";

impl Draft {
    /// Read the command's arguments; hosts default to the given origins.
    ///
    /// # Errors
    ///
    /// A German sentence with the usage.
    pub fn from_args(
        arguments: impl IntoIterator<Item = String>,
        default_hosts: &[String],
    ) -> Result<Self, String> {
        let mut draft = Self::default();
        let mut arguments = arguments.into_iter();
        while let Some(flag) = arguments.next() {
            let value = arguments
                .next()
                .ok_or_else(|| format!("{flag} braucht einen Wert.\n{USAGE}"))?;
            match flag.as_str() {
                "--contact" => draft.contacts.push(value),
                "--expires" => {
                    draft.expires = Some(konto_core::day::parse(&value).ok_or_else(|| {
                        format!("--expires ist ein Tag wie 2027-12-01, nicht {value}.")
                    })?);
                }
                "--encryption" => draft.encryption = Some(value),
                "--acknowledgments" => draft.acknowledgments = Some(value),
                "--preferred-languages" => draft.languages = Some(value),
                "--policy" => draft.policy = Some(value),
                "--csaf" => draft.csaf = Some(value),
                "--host" => draft.hosts.push(value.trim_end_matches('/').to_owned()),
                other => return Err(format!("Unbekannte Angabe {other}.\n{USAGE}")),
            }
        }
        if draft.hosts.is_empty() {
            draft.hosts = default_hosts.to_vec();
        }
        Ok(draft)
    }

    /// The unsigned file, checked as kontod will check it once signed.
    ///
    /// # Errors
    ///
    /// A German sentence naming what is missing or wrong.
    pub fn render(&self, today: OffsetDateTime) -> Result<String, String> {
        use std::fmt::Write as _;
        let https = |uri: &str| uri.starts_with("https://") && uri.len() > "https://".len();
        if self.contacts.is_empty() {
            return Err(format!("Mindestens ein --contact ist nötig.\n{USAGE}"));
        }
        if let Some(bad) = self
            .contacts
            .iter()
            .find(|c| !(https(c) || c.starts_with("mailto:")))
        {
            return Err(format!(
                "{bad}: ein Kontakt ist eine mailto:- oder https://-Adresse [RFC 9116 § 2.5.3]."
            ));
        }
        for (flag, uri) in [
            ("--encryption", &self.encryption),
            ("--policy", &self.policy),
            ("--acknowledgments", &self.acknowledgments),
            ("--csaf", &self.csaf),
        ] {
            if let Some(uri) = uri
                && !https(uri)
            {
                return Err(format!("{flag} ist eine https://-Adresse, nicht {uri}."));
            }
        }
        let Some(expires) = self.expires else {
            return Err(format!(
                "--expires fehlt: der Tag, bis zu dem die Datei gilt, höchstens ein Jahr ab heute.\n{USAGE}"
            ));
        };
        if self.hosts.is_empty() {
            return Err(
                "Kein --host und weder KONTO_PUBLIC_URL noch KONTO_SIGNIN_ORIGIN: die Datei braucht eine Canonical-Zeile je öffentlicher Adresse."
                    .into(),
            );
        }
        let mut text = String::new();
        for contact in &self.contacts {
            let _ = writeln!(text, "Contact: {contact}");
        }
        let _ = writeln!(
            text,
            "Expires: {}T23:59:59Z",
            konto_core::day::format(expires)
        );
        for (name, value) in [
            ("Encryption", &self.encryption),
            ("Acknowledgments", &self.acknowledgments),
            ("Preferred-Languages", &self.languages),
            ("Policy", &self.policy),
            ("CSAF", &self.csaf),
        ] {
            if let Some(value) = value {
                let _ = writeln!(text, "{name}: {value}");
            }
        }
        for host in &self.hosts {
            let _ = writeln!(text, "Canonical: {host}{PATH}");
        }
        for host in &self.hosts {
            if let Verdict::Refused(why) = judge(&text, Some(host), today) {
                return Err(why);
            }
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://konto.example";

    fn at(day: &str) -> OffsetDateTime {
        OffsetDateTime::parse(&format!("{day}T12:00:00Z"), &Rfc3339).unwrap()
    }

    fn file(expires: &str) -> String {
        format!(
            "Contact: mailto:security@stadtwerke.example\nExpires: {expires}\nCanonical: {URL}{PATH}\n"
        )
    }

    #[test]
    fn a_file_is_judged_by_its_own_fields() {
        let now = at("2026-12-19");
        assert_eq!(
            judge(&file("2027-06-30T00:00:00Z"), Some(URL), now),
            Verdict::Valid(Date::from_calendar_date(2027, time::Month::June, 30).unwrap())
        );
        assert!(matches!(
            judge(&file("2027-01-08T00:00:00Z"), Some(URL), now),
            Verdict::Expiring(_)
        ));
        assert!(matches!(
            judge(&file("2026-12-01T00:00:00Z"), Some(URL), now),
            Verdict::Expired(_)
        ));
        for (bad, why) in [
            (file("2028-06-30T00:00:00Z"), "Jahr"),
            (file("30.06.2027"), "RFC 3339"),
            (
                file("2027-06-30T00:00:00Z").replace("Contact", "# Contact"),
                "Contact",
            ),
            (
                file("2027-06-30T00:00:00Z").replace(URL, "https://other.example"),
                "Canonical",
            ),
            (
                format!(
                    "{}Expires: 2027-01-01T00:00:00Z\n",
                    file("2027-06-30T00:00:00Z")
                ),
                "genau einmal",
            ),
        ] {
            let Verdict::Refused(reason) = judge(&bad, Some(URL), now) else {
                panic!("{bad}");
            };
            assert!(reason.contains(why), "{reason}");
        }
        assert!(!judge(&file("2027-06-30T00:00:00Z"), None, now).served());
    }

    #[test]
    fn a_cleartext_signature_is_read_through() {
        let signed = format!(
            "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA512\n\n{}- -----not a field\n-----BEGIN PGP SIGNATURE-----\n\niQIz…\n-----END PGP SIGNATURE-----\n",
            file("2027-06-30T00:00:00Z")
        );
        assert!(judge(&signed, Some(URL), at("2026-12-19")).served());
        assert!(fields(&signed).iter().all(|(n, _)| !n.contains("pgp")));
    }

    #[test]
    fn a_draft_passes_the_check_or_says_why() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let draft = Draft::from_args(
            args(&[
                "--contact",
                "mailto:security@stadtwerke.example",
                "--expires",
                "2027-11-30",
            ]),
            &[
                URL.to_owned(),
                "https://kunden.stadtwerke.example".to_owned(),
            ],
        )
        .unwrap();
        let text = draft.render(at("2026-12-19")).unwrap();
        assert_eq!(text.matches("Canonical: ").count(), 2, "{text}");
        assert!(judge(&text, Some(URL), at("2026-12-19")).served());
        for (bad, why) in [
            (vec!["--expires", "2027-11-30"], "--contact"),
            (
                vec!["--contact", "tel:+49301234567", "--expires", "2027-11-30"],
                "mailto",
            ),
            (vec!["--contact", "mailto:a@b.example"], "--expires"),
            (
                vec!["--contact", "mailto:a@b.example", "--expires", "2028-12-30"],
                "Jahr",
            ),
        ] {
            let error = Draft::from_args(args(&bad), &[URL.to_owned()])
                .and_then(|d| d.render(at("2026-12-19")))
                .unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }
}
