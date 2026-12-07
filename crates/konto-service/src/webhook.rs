//! Standard Webhooks: signing what a service sends and verifying what it receives, through
//! the `standardwebhooks` crate. A party holds one or two keys (two while it rotates); a
//! message verifies with either, its timestamp within five minutes of the receiver's clock.

use std::fmt;

use http::{HeaderMap, HeaderValue};
use standardwebhooks::{
    HEADER_WEBHOOK_ID, HEADER_WEBHOOK_SIGNATURE, HEADER_WEBHOOK_TIMESTAMP, Webhook,
};

/// Why keys were refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// Neither one nor two keys.
    Count,
    /// The key at this position (from 1) is not `whsec_` and 24 to 64 bytes in base64.
    Malformed(usize),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count => f.write_str("ein oder zwei Schlüssel (zwei beim Wechsel)"),
            Self::Malformed(n) => write!(
                f,
                "Schlüssel {n} ist kein whsec_-Schlüssel von 24 bis 64 Byte"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

/// A party's signing keys, the first one used to sign. Never printed.
#[derive(Clone)]
pub struct Keys(Vec<Webhook>);

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Keys(<{} redacted>)", self.0.len())
    }
}

impl Keys {
    /// Keys from `whsec_` secrets.
    ///
    /// # Errors
    /// A [`KeyError`] naming the first unusable key; the key itself is never in it.
    pub fn parse(secrets: &[impl AsRef<str>]) -> Result<Self, KeyError> {
        use base64::Engine as _;
        if secrets.is_empty() || secrets.len() > 2 {
            return Err(KeyError::Count);
        }
        secrets
            .iter()
            .enumerate()
            .map(|(i, s)| {
                s.as_ref()
                    .strip_prefix("whsec_")
                    .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
                    .filter(|bytes| (24..=64).contains(&bytes.len()))
                    .and_then(|bytes| Webhook::from_bytes(bytes).ok())
                    .ok_or(KeyError::Malformed(i + 1))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// How many keys: one, or two while rotating.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Whether `body` with these headers was signed with one of the keys within five
    /// minutes of `now` (Unix seconds).
    #[must_use]
    pub fn verify(&self, headers: &HeaderMap, body: &[u8], now: i64) -> bool {
        self.0
            .iter()
            .any(|key| key.verify_with_timestamp(body, headers, now).is_ok())
    }

    /// The three Standard Webhooks headers for sending `body` as message `id` at `at`;
    /// `None` when `id` cannot be a header value.
    #[must_use]
    pub fn headers(&self, id: &str, at: i64, body: &[u8]) -> Option<HeaderMap> {
        let signature = self.0.first()?.sign(id, at, body).ok()?;
        let mut headers = HeaderMap::new();
        headers.insert(HEADER_WEBHOOK_ID, HeaderValue::from_str(id).ok()?);
        headers.insert(HEADER_WEBHOOK_TIMESTAMP, HeaderValue::from(at));
        headers.insert(
            HEADER_WEBHOOK_SIGNATURE,
            HeaderValue::from_str(&signature).ok()?,
        );
        Some(headers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
    const B: &str = "whsec_C2FVsBQIhrscChlQIMV+b5sSYspob7oD";

    #[test]
    fn a_message_verifies_with_either_key_while_it_is_fresh() {
        let sender = Keys::parse(&[B]).unwrap();
        let receiver = Keys::parse(&[A, B]).unwrap();
        let headers = sender.headers("msg-1", 1_000, b"{}").unwrap();
        assert!(receiver.verify(&headers, b"{}", 1_200));
        assert!(!receiver.verify(&headers, b"{}", 1_301), "stale");
        assert!(!receiver.verify(&headers, b"{ }", 1_000), "another body");
        assert!(
            !Keys::parse(&[A]).unwrap().verify(&headers, b"{}", 1_000),
            "another key"
        );
    }

    #[test]
    fn keys_are_checked_and_never_printed() {
        assert_eq!(Keys::parse(&[] as &[&str]).unwrap_err(), KeyError::Count);
        assert_eq!(
            Keys::parse(&[A, "whsec_c2hvcnQ="]).unwrap_err(),
            KeyError::Malformed(2)
        );
        assert_eq!(
            format!("{:?}", Keys::parse(&[A]).unwrap()),
            "Keys(<1 redacted>)"
        );
    }
}
