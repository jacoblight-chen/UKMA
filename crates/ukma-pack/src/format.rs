//! The pack container: manifest, entries and integrity verification.
//!
//! Layout (ADR-070):
//!
//! ```text
//! {
//!   "manifest": { spec_version, pack_id, kind, created_by, created_at,
//!                 counts, entries, digest, includes_derived, encryption },
//!   "entries":  [ { "group", "id", "digest", "value" } ],   // plaintext packs
//!   "sealed":   "<hex envelope>"                            // encrypted packs
//! }
//! ```
//!
//! `digest` is the SHA-256 of the canonical rendering of the entry list, so a
//! reader can reject a damaged pack before it writes anything.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::digest::{sha256_hex, value_digest};
use crate::{PackError, Result, SUPPORTED_MAJOR};

/// What a pack was produced for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackKind {
    /// Everything canonical: knowledge, memory, sessions, artifacts, indexes.
    Full,
    /// A scheduled snapshot; identical content rules to `Full`, different label.
    Backup,
}

impl PackKind {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Backup => "backup",
        }
    }

    /// Parse a wire token.
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "full" => Ok(Self::Full),
            "backup" => Ok(Self::Backup),
            other => Err(PackError::InvalidArgument(format!(
                "unknown pack kind `{other}`"
            ))),
        }
    }
}

/// How an encrypted pack was sealed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncryptionDescriptor {
    /// Key id the reader must have.
    pub key_id: String,
    /// AEAD algorithm token.
    pub algorithm: String,
}

/// One canonical record inside a pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackEntry {
    /// Canonical group (`items`, `facts`, `sessions`, ...).
    pub group: String,
    /// Record id inside the group.
    pub id: String,
    /// SHA-256 of the canonical rendering of `value`.
    pub digest: String,
    /// The record itself.
    pub value: Value,
}

impl PackEntry {
    /// Build an entry, computing its digest.
    pub fn new(group: impl Into<String>, id: impl Into<String>, value: Value) -> Self {
        let digest = value_digest(&value);
        Self {
            group: group.into(),
            id: id.into(),
            digest,
            value,
        }
    }

    /// Whether the recorded digest still matches the value.
    pub fn verify(&self) -> bool {
        value_digest(&self.value) == self.digest
    }
}

/// Pack metadata. Everything a reader must know before touching state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    /// Producer contract version (`major.minor.patch`).
    pub spec_version: String,
    /// Stable id of this pack.
    pub pack_id: String,
    /// What the pack was produced for.
    pub kind: PackKind,
    /// Producing surface (for a backup: the scheduler id).
    pub created_by: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Records per group.
    pub counts: BTreeMap<String, u64>,
    /// Total records.
    pub entries: u64,
    /// SHA-256 over the canonical entry list (or over the plaintext of a sealed pack).
    pub digest: String,
    /// Whether derived projections are included (they may always be rebuilt).
    pub includes_derived: bool,
    /// Present when `sealed` carries the entries.
    pub encryption: Option<EncryptionDescriptor>,
}

impl PackManifest {
    /// Whether this crate can read the pack's contract version.
    ///
    /// Only the major version is a compatibility boundary; a minor bump is
    /// additive by contract (ADR-075), so it is accepted.
    pub fn is_supported(&self) -> bool {
        match self.spec_version.split_once('.') {
            Some((major, _)) => major.parse::<u32>().map(|m| m == SUPPORTED_MAJOR) == Ok(true),
            None => false,
        }
    }
}

/// A pack in wire form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackDocument {
    /// Metadata.
    pub manifest: PackManifest,
    /// Plaintext entries; empty for a sealed pack.
    #[serde(default)]
    pub entries: Vec<PackEntry>,
    /// Hex AEAD envelope of the canonical entry list; set for encrypted packs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<String>,
}

impl PackDocument {
    /// Digest of a canonical entry list.
    pub fn digest_of(entries: &[PackEntry]) -> String {
        let value = Value::Array(
            entries
                .iter()
                .map(|entry| {
                    serde_json::json!({
                        "group": entry.group,
                        "id": entry.id,
                        "digest": entry.digest,
                    })
                })
                .collect(),
        );
        value_digest(&value)
    }

    /// Serialize the pack. Output is deterministic for a given entry order.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self)
            .map_err(|error| PackError::InvalidArgument(format!("cannot serialize pack: {error}")))
    }

    /// Parse a pack, rejecting an unsupported contract version.
    ///
    /// The version check happens before the body is trusted: a pack written by
    /// an incompatible producer must not reach the verification path.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|error| PackError::FormatUnsupported(format!("unreadable pack: {error}")))?;
        let version = value
            .get("manifest")
            .and_then(|manifest| manifest.get("spec_version"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let document: Self = serde_json::from_value(value).map_err(|error| {
            PackError::FormatUnsupported(format!("pack does not match the format: {error}"))
        })?;
        if !document.manifest.is_supported() {
            return Err(PackError::FormatUnsupported(format!(
                "spec_version `{version}` is not readable by this build"
            )));
        }
        Ok(document)
    }

    /// Verify the manifest digest and every entry digest.
    ///
    /// Runs to completion before any write, so a damaged pack never leaves a
    /// half-applied state behind. A sealed pack is only checked structurally
    /// here; its payload is verified after it is unsealed.
    pub fn verify(&self) -> Result<()> {
        if self.sealed.is_some() {
            if !self.entries.is_empty() {
                return Err(PackError::IntegrityFailed(
                    "a sealed pack must not carry plaintext entries".into(),
                ));
            }
            return Ok(());
        }
        let computed = Self::digest_of(&self.entries);
        if computed != self.manifest.digest {
            return Err(PackError::IntegrityFailed(format!(
                "manifest digest mismatch: expected {}, computed {computed}",
                self.manifest.digest
            )));
        }
        if self.manifest.entries != self.entries.len() as u64 {
            return Err(PackError::IntegrityFailed(format!(
                "manifest counts {} entries but the pack carries {}",
                self.manifest.entries,
                self.entries.len()
            )));
        }
        for entry in &self.entries {
            if !entry.verify() {
                return Err(PackError::IntegrityFailed(format!(
                    "{}/{} does not match its digest",
                    entry.group, entry.id
                )));
            }
        }
        Ok(())
    }

    /// Verify a sealed pack's plaintext after it has been opened.
    pub fn verify_sealed_payload(&self, plaintext: &[u8]) -> Result<Vec<PackEntry>> {
        if sha256_hex(plaintext) != self.manifest.digest {
            return Err(PackError::IntegrityFailed(
                "sealed payload does not match the manifest digest".into(),
            ));
        }
        let entries: Vec<PackEntry> = serde_json::from_slice(plaintext).map_err(|error| {
            PackError::IntegrityFailed(format!("sealed payload is not an entry list: {error}"))
        })?;
        for entry in &entries {
            if !entry.verify() {
                return Err(PackError::IntegrityFailed(format!(
                    "{}/{} does not match its digest",
                    entry.group, entry.id
                )));
            }
        }
        Ok(entries)
    }

    /// A short descriptor for a listing surface.
    pub fn summary(&self) -> PackSummary {
        PackSummary {
            pack_id: self.manifest.pack_id.clone(),
            kind: self.manifest.kind,
            created_at: self.manifest.created_at,
            created_by: self.manifest.created_by.clone(),
            entries: self.manifest.entries,
            digest: self.manifest.digest.clone(),
            encrypted: self.manifest.encryption.is_some(),
        }
    }
}

/// Listing view of a stored pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackSummary {
    /// Stable id.
    pub pack_id: String,
    /// What it was produced for.
    pub kind: PackKind,
    /// Unix seconds.
    pub created_at: i64,
    /// Producing surface.
    pub created_by: String,
    /// Total records.
    pub entries: u64,
    /// Manifest digest.
    pub digest: String,
    /// Whether the body is sealed.
    pub encrypted: bool,
}
