//! At-rest encryption (ADR-069, M9-S08).
//!
//! Adapter payloads pass through an AEAD envelope so a stolen database file is
//! not a stolen memory. The crate is deliberately small and fail-closed:
//!
//! - [`Cipher::seal`] / [`Cipher::open`] wrap ChaCha20-Poly1305 (RFC 8439);
//! - the envelope names its key id and algorithm, so rotation is decidable
//!   without guessing;
//! - a key id that is not configured is [`CryptoError::UnknownKey`], and an
//!   unconfigured cipher is [`CryptoError::Unavailable`] — never plaintext.
//!
//! A nonce is random per seal and stored in the envelope. The associated data
//! is the canonical scope of the payload, so a ciphertext moved to another
//! tenant/collection does not open.

use std::collections::BTreeMap;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Algorithm token written into every envelope.
pub const ALGORITHM: &str = "chacha20poly1305";
/// Length of a key, in bytes.
pub const KEY_LEN: usize = 32;
/// Length of a nonce, in bytes.
pub const NONCE_LEN: usize = 12;
/// Environment variable holding the active key, hex encoded.
pub const ENV_KEY: &str = "UKMA_ENCRYPTION_KEY";
/// Environment variable holding the active key id.
pub const ENV_KEY_ID: &str = "UKMA_ENCRYPTION_KEY_ID";

/// A sealed payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// Algorithm token.
    pub alg: String,
    /// Key that sealed it.
    pub key_id: String,
    /// Hex nonce.
    pub nonce: String,
    /// Hex ciphertext (includes the Poly1305 tag).
    pub ciphertext: String,
}

/// Why a crypto operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// No key is configured: the operation must fail rather than write plaintext.
    Unavailable,
    /// The envelope names a key that is not configured.
    UnknownKey(String),
    /// The envelope names an algorithm this build does not implement.
    UnknownAlgorithm(String),
    /// The key material is malformed.
    InvalidKey(String),
    /// The envelope is malformed.
    InvalidEnvelope(String),
    /// Authentication failed: wrong key, tampered ciphertext or wrong scope.
    Tampered,
}

impl CryptoError {
    /// Registered error code.
    pub fn code(&self) -> &'static str {
        match self {
            CryptoError::Unavailable => "ENCRYPTION_UNAVAILABLE",
            CryptoError::UnknownKey(_) => "ENCRYPTION_UNAVAILABLE",
            CryptoError::UnknownAlgorithm(_) => "ENCRYPTION_UNAVAILABLE",
            CryptoError::InvalidKey(_) => "PRIVACY_CONFIG_INVALID",
            CryptoError::InvalidEnvelope(_) => "INVALID_ARGUMENT",
            CryptoError::Tampered => "FORBIDDEN",
        }
    }
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::Unavailable => write!(f, "no encryption key is configured"),
            // The message must name the repair: a deployment that rotated
            // (or replaced) its key cannot open values sealed under the old
            // one, and "unknown key" alone does not say that keeping the old
            // key configured is the fix (the K5 rotation finding).
            CryptoError::UnknownKey(id) => write!(
                f,
                "encryption key `{id}` is not configured; if this store was \
                 written under a rotated or replaced key, configure that key \
                 (UKMA_ENCRYPTION_KEY + UKMA_ENCRYPTION_KEY_ID) alongside the \
                 active one, or the sealed values are unreachable"
            ),
            CryptoError::UnknownAlgorithm(alg) => write!(f, "unknown algorithm `{alg}`"),
            CryptoError::InvalidKey(detail) => write!(f, "invalid key: {detail}"),
            CryptoError::InvalidEnvelope(detail) => write!(f, "invalid envelope: {detail}"),
            CryptoError::Tampered => write!(f, "the payload failed authentication"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// A keyed AEAD with rotation.
pub struct Cipher {
    active: String,
    keys: BTreeMap<String, [u8; KEY_LEN]>,
    /// Key ids in the order they were added (oldest first). A `BTreeMap`
    /// alone would sort by id, which is not rotation order.
    order: Vec<String>,
}

impl std::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Key material must never reach a log line.
        f.debug_struct("Cipher")
            .field("active", &self.active)
            .field("keys", &self.keys.len())
            .finish()
    }
}

impl Cipher {
    /// A cipher with one active key.
    pub fn new(key_id: impl Into<String>, key_hex: &str) -> Result<Self, CryptoError> {
        let key_id = key_id.into();
        if key_id.trim().is_empty() {
            return Err(CryptoError::InvalidKey(
                "the key id is required".to_string(),
            ));
        }
        let key = parse_key(key_hex)?;
        let mut keys = BTreeMap::new();
        keys.insert(key_id.clone(), key);
        Ok(Self {
            active: key_id.clone(),
            keys,
            order: vec![key_id],
        })
    }

    /// Add or rotate a key.
    ///
    /// The new key becomes active; older keys stay readable so existing
    /// ciphertexts still open. A rotation therefore never needs a rewrite pass
    /// to keep serving reads.
    pub fn rotate(&mut self, key_id: impl Into<String>, key_hex: &str) -> Result<(), CryptoError> {
        let key_id = key_id.into();
        if key_id.trim().is_empty() {
            return Err(CryptoError::InvalidKey(
                "the key id is required".to_string(),
            ));
        }
        self.keys.insert(key_id.clone(), parse_key(key_hex)?);
        // Re-adding an existing id keeps its original position: the id keeps
        // its age, only its material changed.
        if !self.order.iter().any(|existing| existing == &key_id) {
            self.order.push(key_id.clone());
        }
        self.active = key_id;
        Ok(())
    }

    /// The active key id.
    pub fn active_key_id(&self) -> &str {
        &self.active
    }

    /// Every configured key id, oldest first (addition order, not id order).
    pub fn key_ids(&self) -> Vec<&str> {
        self.order.iter().map(String::as_str).collect()
    }

    /// Read the configuration from the environment.
    ///
    /// `None` means "no encryption requested". A key without an id (or the
    /// reverse) is a configuration error, not a silent fallback.
    pub fn from_env() -> Result<Option<Self>, CryptoError> {
        let key = std::env::var(ENV_KEY).ok().filter(|k| !k.trim().is_empty());
        let key_id = std::env::var(ENV_KEY_ID)
            .ok()
            .filter(|k| !k.trim().is_empty());
        match (key, key_id) {
            (None, None) => Ok(None),
            (Some(key), Some(id)) => Ok(Some(Self::new(id, &key)?)),
            (Some(_), None) => Err(CryptoError::InvalidKey(format!("{ENV_KEY_ID} is required"))),
            (None, Some(_)) => Err(CryptoError::InvalidKey(format!("{ENV_KEY} is required"))),
        }
    }

    /// Seal `plaintext`, binding it to `scope` as associated data.
    pub fn seal(&self, plaintext: &[u8], scope: &str) -> Result<Envelope, CryptoError> {
        let key = self
            .keys
            .get(&self.active)
            .ok_or(CryptoError::Unavailable)?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let mut nonce = [0u8; NONCE_LEN];
        OsRng.fill_bytes(&mut nonce);
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: scope.as_bytes(),
                },
            )
            .map_err(|_| CryptoError::Tampered)?;
        Ok(Envelope {
            alg: ALGORITHM.to_string(),
            key_id: self.active.clone(),
            nonce: hex(&nonce),
            ciphertext: hex(&ciphertext),
        })
    }

    /// Open an envelope, requiring the same `scope` it was sealed with.
    pub fn open(&self, envelope: &Envelope, scope: &str) -> Result<Vec<u8>, CryptoError> {
        if envelope.alg != ALGORITHM {
            return Err(CryptoError::UnknownAlgorithm(envelope.alg.clone()));
        }
        let key = self
            .keys
            .get(&envelope.key_id)
            .ok_or_else(|| CryptoError::UnknownKey(envelope.key_id.clone()))?;
        let nonce = unhex(&envelope.nonce)?;
        if nonce.len() != NONCE_LEN {
            return Err(CryptoError::InvalidEnvelope("bad nonce length".to_string()));
        }
        let ciphertext = unhex(&envelope.ciphertext)?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: scope.as_bytes(),
                },
            )
            .map_err(|_| CryptoError::Tampered)
    }
}

fn parse_key(key_hex: &str) -> Result<[u8; KEY_LEN], CryptoError> {
    let bytes = unhex(key_hex.trim())?;
    if bytes.len() != KEY_LEN {
        return Err(CryptoError::InvalidKey(format!(
            "a key must be {KEY_LEN} bytes ({} hex characters), got {}",
            KEY_LEN * 2,
            bytes.len()
        )));
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, CryptoError> {
    if !text.len().is_multiple_of(2) {
        return Err(CryptoError::InvalidEnvelope("odd hex length".to_string()));
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let high = (bytes[index] as char)
            .to_digit(16)
            .ok_or_else(|| CryptoError::InvalidEnvelope("non-hex digit".to_string()))?;
        let low = (bytes[index + 1] as char)
            .to_digit(16)
            .ok_or_else(|| CryptoError::InvalidEnvelope("non-hex digit".to_string()))?;
        out.push(((high << 4) | low) as u8);
        index += 2;
    }
    Ok(out)
}

/// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
/// Kept as public surface — the publishable digest of a key id; removing it is an API-change
/// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
/// Digest of a key id, safe to publish in storage status.
pub fn key_fingerprint(key_id: &str) -> String {
    let digest = Sha256::digest(key_id.as_bytes());
    digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(seed: u8) -> String {
        hex(&[seed; KEY_LEN])
    }

    #[test]
    fn a_payload_round_trips_within_its_scope() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let envelope = cipher
            .seal(b"the sky is blue", "acme/repo/memory")
            .expect("seal");
        assert_eq!(envelope.alg, ALGORITHM);
        assert_eq!(envelope.key_id, "k1");
        let opened = cipher.open(&envelope, "acme/repo/memory").expect("open");
        assert_eq!(opened, b"the sky is blue");
    }

    #[test]
    fn the_ciphertext_never_contains_the_plaintext() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let envelope = cipher
            .seal(b"alice@example.com", "acme/repo")
            .expect("seal");
        let json = serde_json::to_string(&envelope).expect("json");
        assert!(!json.contains("alice@example.com"), "{json}");
    }

    #[test]
    fn a_different_scope_does_not_open() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let envelope = cipher.seal(b"secret", "acme/repo").expect("seal");
        assert_eq!(
            cipher
                .open(&envelope, "other/repo")
                .expect_err("wrong scope"),
            CryptoError::Tampered
        );
    }

    #[test]
    fn a_tampered_ciphertext_is_refused() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let mut envelope = cipher.seal(b"secret", "acme").expect("seal");
        let mut bytes = unhex(&envelope.ciphertext).expect("hex");
        bytes[0] ^= 0x01;
        envelope.ciphertext = hex(&bytes);
        assert_eq!(
            cipher.open(&envelope, "acme").expect_err("tampered"),
            CryptoError::Tampered
        );
    }

    #[test]
    fn rotation_keeps_old_ciphertexts_readable() {
        let mut cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let old = cipher
            .seal(b"written before rotation", "acme")
            .expect("seal");
        cipher.rotate("k2", &key(2)).expect("rotate");
        assert_eq!(cipher.active_key_id(), "k2");
        assert_eq!(cipher.key_ids(), ["k1", "k2"]);
        // New writes use the new key...
        let new = cipher.seal(b"written after", "acme").expect("seal");
        assert_eq!(new.key_id, "k2");
        // ...and the old ciphertext still opens.
        assert_eq!(
            cipher.open(&old, "acme").expect("old opens"),
            b"written before rotation"
        );
    }

    /// `key_ids` reports addition order (oldest first), not id order: a
    /// rotation `k1 -> "zz" -> "aa"` lists the newest last even though its id
    /// sorts first.
    #[test]
    fn key_ids_are_oldest_first_not_sorted_by_id() {
        let mut cipher = Cipher::new("k1", &key(1)).expect("cipher");
        cipher.rotate("zz", &key(2)).expect("rotate");
        cipher.rotate("aa", &key(3)).expect("rotate");
        assert_eq!(cipher.key_ids(), ["k1", "zz", "aa"]);
        assert_eq!(cipher.active_key_id(), "aa");

        // Re-adding an existing id keeps its original age.
        cipher.rotate("k1", &key(4)).expect("rotate");
        assert_eq!(cipher.key_ids(), ["k1", "zz", "aa"]);
        assert_eq!(cipher.active_key_id(), "k1");
    }

    #[test]
    fn an_unknown_key_id_is_unavailable_not_plaintext() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let envelope = Envelope {
            alg: ALGORITHM.to_string(),
            key_id: "k9".to_string(),
            nonce: hex(&[0u8; NONCE_LEN]),
            ciphertext: hex(&[0u8; 32]),
        };
        assert_eq!(
            cipher.open(&envelope, "acme").expect_err("unknown key"),
            CryptoError::UnknownKey("k9".to_string())
        );
        assert_eq!(
            CryptoError::UnknownKey("k9".into()).code(),
            "ENCRYPTION_UNAVAILABLE"
        );
        // The message names the repair, not just the fact (K5 rotation
        // finding): a deployment that rotated its key must learn that
        // keeping the old key configured is the fix.
        let message = CryptoError::UnknownKey("k9".into()).to_string();
        assert!(message.contains("k9"), "the id is named: {message}");
        assert!(
            message.contains("rotated"),
            "the rotation repair is named: {message}"
        );
    }

    #[test]
    fn an_unknown_algorithm_is_refused() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let envelope = Envelope {
            alg: "rot13".to_string(),
            key_id: "k1".to_string(),
            nonce: hex(&[0u8; NONCE_LEN]),
            ciphertext: hex(&[0u8; 32]),
        };
        assert_eq!(
            cipher.open(&envelope, "acme").expect_err("algorithm"),
            CryptoError::UnknownAlgorithm("rot13".to_string())
        );
    }

    #[test]
    fn a_short_key_is_refused() {
        assert!(matches!(
            Cipher::new("k1", &hex(&[1u8; 16])),
            Err(CryptoError::InvalidKey(_))
        ));
        assert_eq!(
            Cipher::new("", &key(1)).expect_err("no id").code(),
            "PRIVACY_CONFIG_INVALID"
        );
    }

    #[test]
    fn a_half_configuration_is_an_error_not_a_fallback() {
        std::env::set_var(ENV_KEY, key(1));
        std::env::remove_var(ENV_KEY_ID);
        assert!(matches!(
            Cipher::from_env(),
            Err(CryptoError::InvalidKey(_))
        ));
        std::env::remove_var(ENV_KEY);
        assert!(
            Cipher::from_env().expect("unconfigured").is_none(),
            "no key configured means no encryption was requested"
        );
    }

    #[test]
    fn nonces_are_unique() {
        let cipher = Cipher::new("k1", &key(1)).expect("cipher");
        let first = cipher.seal(b"x", "s").expect("seal");
        let second = cipher.seal(b"x", "s").expect("seal");
        assert_ne!(
            first.nonce, second.nonce,
            "a repeated nonce breaks the AEAD"
        );
        assert_ne!(first.ciphertext, second.ciphertext);
    }
}
