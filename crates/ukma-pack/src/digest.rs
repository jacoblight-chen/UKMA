//! Canonical JSON and SHA-256 digests.
//!
//! A pack digest must be reproducible across processes, platforms and serde
//! versions, so it is computed over a canonical rendering: object keys sorted,
//! no insignificant whitespace, numbers as written by `serde_json` (ADR-070).

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Render a JSON value with sorted object keys and no whitespace.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Lowercase hex SHA-256 of raw bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Digest of one JSON value: SHA-256 over its canonical rendering.
pub fn value_digest(value: &Value) -> String {
    sha256_hex(canonical_json(value).as_bytes())
}

/// Lowercase hex encoding, used to carry sealed bytes inside a JSON document.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Decode lowercase or uppercase hex.
pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push((high * 16 + low) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_order_does_not_change_the_digest() {
        let left = json!({"b": 1, "a": [3, 2, 1]});
        let right = json!({"a": [3, 2, 1], "b": 1});
        assert_eq!(canonical_json(&left), canonical_json(&right));
        assert_eq!(value_digest(&left), value_digest(&right));
    }

    #[test]
    fn a_changed_value_changes_the_digest() {
        assert_ne!(
            value_digest(&json!({"a": 1})),
            value_digest(&json!({"a": 2}))
        );
    }

    #[test]
    fn sha256_matches_a_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hex_decode_refuses_odd_length_and_invalid_characters() {
        assert!(hex_decode("abc").is_none(), "odd length is not hex");
        assert!(hex_decode("zz").is_none(), "non-hex characters are refused");
        assert!(
            hex_decode("abZd").is_none(),
            "a single bad byte refuses all"
        );
    }

    #[test]
    fn hex_round_trips_bytes() {
        let bytes = [0u8, 1, 0xff, 0x7f, 0x00];
        assert_eq!(hex_decode(&hex_encode(&bytes)), Some(bytes.to_vec()));
    }
}
