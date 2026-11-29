//! The canonical encoding and its SHA-256 digest.
//!
//! Every value is written so that no two different sequences of values produce the same
//! bytes: texts and lists carry a length prefix, variants a tag byte, and every encoding
//! opens with a domain tag such as `konto/bill/v1`.
//!
//! | Value | Bytes |
//! |---|---|
//! | domain tag | the tag, as a text (first) |
//! | text | u64 big-endian byte length, then the UTF-8 bytes |
//! | decimal | the text of its normalised form: no trailing zeros, `-` for negatives, `0` for zero |
//! | date | the text `YYYY-MM-DD` |
//! | u64, u32 | big-endian, 8 or 4 bytes |
//! | tag | one byte, the variant index |
//! | option | `0x00` for none; `0x01` then the value |
//! | list | u64 big-endian count, then each element |
//! | digest | its 32 raw bytes |
//!
//! Anyone can recompute a digest in any language from this table.

use core::fmt;

use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use sha2::{Digest as _, Sha256};
use time::Date;

use crate::period::{Period, day};

/// A SHA-256 digest. Lowercase hex in text and JSON.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest([u8; 32]);

impl Digest {
    /// The digest of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        let mut out = [0u8; 32];
        out.copy_from_slice(&Sha256::digest(bytes));
        Self(out)
    }

    /// From raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Parse 64 hex characters (either case).
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let nibble = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            }
        };
        let mut out = [0u8; 32];
        let (pairs, _) = bytes.as_chunks::<2>();
        for (slot, [hi, lo]) in out.iter_mut().zip(pairs) {
            *slot = (nibble(*hi)? << 4) | nibble(*lo)?;
        }
        Some(Self(out))
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text).ok_or_else(|| D::Error::custom("Prüfsumme: 64 Hex-Zeichen erwartet"))
    }
}

/// The canonical encoder. Build the bytes, then take [`Canon::digest`] or
/// [`Canon::into_bytes`] for a keyed tag.
#[derive(Debug, Clone)]
pub struct Canon {
    bytes: Vec<u8>,
}

impl Canon {
    /// Start an encoding under a domain `tag` such as `konto/bill/v1`.
    #[must_use]
    pub fn new(tag: &str) -> Self {
        let mut canon = Self { bytes: Vec::new() };
        canon.text(tag);
        canon
    }

    /// A length-prefixed UTF-8 text.
    pub fn text(&mut self, text: &str) -> &mut Self {
        self.len(text.len());
        self.bytes.extend_from_slice(text.as_bytes());
        self
    }

    /// A decimal in normalised form.
    pub fn decimal(&mut self, value: Decimal) -> &mut Self {
        if value.is_zero() {
            self.text("0")
        } else {
            self.text(&value.normalize().to_string())
        }
    }

    /// A date as `YYYY-MM-DD`.
    pub fn date(&mut self, date: Date) -> &mut Self {
        self.text(&day::format(date))
    }

    /// A period as its two dates.
    pub fn period(&mut self, period: &Period) -> &mut Self {
        self.date(period.start()).date(period.end())
    }

    /// A u64, big-endian.
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// A u32, big-endian.
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// A variant tag.
    pub fn tag(&mut self, variant: u8) -> &mut Self {
        self.bytes.push(variant);
        self
    }

    /// A list count; the caller writes the elements after it.
    pub fn len(&mut self, count: usize) -> &mut Self {
        self.u64(count as u64)
    }

    /// An optional value.
    pub fn option<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T)) -> &mut Self {
        match value {
            None => self.tag(0),
            Some(v) => {
                self.tag(1);
                write(self, v);
                self
            }
        }
    }

    /// A digest's raw bytes.
    pub fn digest_value(&mut self, digest: &Digest) -> &mut Self {
        self.bytes.extend_from_slice(digest.as_bytes());
        self
    }

    /// The SHA-256 digest of the bytes written.
    #[must_use]
    pub fn digest(&self) -> Digest {
        Digest::of(&self.bytes)
    }

    /// The bytes written.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn adjacent_texts_cannot_collide() {
        // "ab" + "c" and "a" + "bc" must differ.
        let mut a = Canon::new("t");
        a.text("ab").text("c");
        let mut b = Canon::new("t");
        b.text("a").text("bc");
        assert_ne!(a.digest(), b.digest());
    }

    #[test]
    fn domain_tag_separates() {
        let mut a = Canon::new("konto/bill/v1");
        a.text("x");
        let mut b = Canon::new("konto/preview/v1");
        b.text("x");
        assert_ne!(a.digest(), b.digest());
    }

    #[test]
    fn decimals_are_normalised() {
        let mut a = Canon::new("t");
        a.decimal(d("1.50"));
        let mut b = Canon::new("t");
        b.decimal(d("1.5"));
        assert_eq!(a.digest(), b.digest());
        let mut z = Canon::new("t");
        z.decimal(-d("0.00"));
        let mut zz = Canon::new("t");
        zz.decimal(d("0"));
        assert_eq!(z.digest(), zz.digest());
    }

    #[test]
    fn hex_round_trip() {
        let d = Digest::of(b"konto");
        assert_eq!(Digest::from_hex(&d.to_string()), Some(d));
        assert_eq!(Digest::from_hex(&d.to_string().to_uppercase()), Some(d));
        assert!(Digest::from_hex("zz").is_none());
        // The published test vector of the encoding: SHA-256 of an empty tag-only encoding
        assert_eq!(
            Canon::new("konto").digest(),
            Digest::of(&[0, 0, 0, 0, 0, 0, 0, 5, b'k', b'o', b'n', b't', b'o'])
        );
    }
}
