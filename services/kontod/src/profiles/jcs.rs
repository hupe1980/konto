//! The umbrella's digest: SHA-256 over the RFC 8785 (JSON Canonicalization Scheme) form of a
//! document, written `sha256:<64 hex>`.
//!
//! Profile documents carry only strings, integers within ±2^53, booleans, null, arrays and
//! objects; a float is refused, not digested, because its canonical form depends on
//! formatting rules the umbrella does not rely on.

use std::fmt::Write as _;

use konto_core::{Digest, Refusal, RefusalKind};
use serde_json::Value;

/// The largest integer JCS writes exactly.
const EXACT: u64 = 1 << 53;

fn refuse(why: &str) -> Refusal {
    Refusal::new(
        RefusalKind::InvalidAmount,
        format!("Das Dokument ist nicht kanonisierbar: {why}."),
    )
}

/// The RFC 8785 form of `value`.
///
/// # Errors
///
/// A refusal for a float or an integer beyond ±2^53.
pub fn canonical(value: &Value) -> Result<String, Refusal> {
    let mut out = String::new();
    write(value, &mut out)?;
    Ok(out)
}

/// `sha256:` and the hex SHA-256 of the RFC 8785 form of `value`.
///
/// # Errors
///
/// As [`canonical`].
pub fn digest(value: &Value) -> Result<String, Refusal> {
    Ok(format!(
        "sha256:{}",
        Digest::of(canonical(value)?.as_bytes())
    ))
}

fn write(value: &Value, out: &mut String) -> Result<(), Refusal> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            let exact = n
                .as_i64()
                .map(i64::unsigned_abs)
                .or_else(|| n.as_u64())
                .is_some_and(|m| m <= EXACT);
            if !exact {
                return Err(refuse("eine Zahl ist keine ganze Zahl im Bereich ±2^53"));
            }
            out.push_str(&n.to_string());
        }
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Keys in the order of their UTF-16 code units, as RFC 8785 § 3.2.3 asks.
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(key, out);
                out.push(':');
                write(&map[key], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// A string as ECMAScript's `JSON.stringify` writes it (RFC 8785 § 3.2.2.2).
fn string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_sort_by_utf16_and_strings_escape_minimally() {
        // RFC 8785 § 3.2.3's example: "\u{20ac}" sorts after "\r" and "1", before "😀"
        // (a surrogate pair), and "ö" by its single code unit.
        let value = json!({ "\u{20ac}": "Euro", "\r": "CR", "1": "One", "😀": "Smiley", "ö": "o" });
        assert_eq!(
            canonical(&value).unwrap(),
            "{\"\\r\":\"CR\",\"1\":\"One\",\"ö\":\"o\",\"€\":\"Euro\",\"😀\":\"Smiley\"}"
        );
        assert_eq!(
            canonical(&json!([
                "\u{1}\u{1f}",
                "€ \"x\"\n",
                9_007_199_254_740_992_u64,
                -3,
                true,
                null
            ]))
            .unwrap(),
            "[\"\\u0001\\u001f\",\"€ \\\"x\\\"\\n\",9007199254740992,-3,true,null]"
        );
    }

    #[test]
    fn a_float_or_an_inexact_integer_is_refused() {
        assert!(canonical(&json!({ "x": 0.5 })).is_err());
        assert!(canonical(&json!(9_007_199_254_740_993_u64)).is_err());
    }
}
