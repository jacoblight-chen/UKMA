//! Producing packs and keeping them.
//!
//! A pack is written once and read many times, so the store is append-only:
//! `put` never mutates an existing pack, and retention deletes whole packs
//! oldest-first.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use memory_domain::persistence::PersistedState;
use storage_ports::MetadataPort;
use ukma_contracts::ScopeRef;
use ukma_crypto::Cipher;

use crate::digest::{hex_decode, hex_encode, sha256_hex};
use crate::format::{EncryptionDescriptor, PackDocument, PackEntry, PackKind, PackSummary};
use crate::state::entries_of;
use crate::{PackError, Result, SPEC_VERSION};

/// Key prefix for stored packs.
const PACK_PREFIX: &str = "pack/";

/// What to export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRequest {
    /// Stable id for the resulting pack.
    pub pack_id: String,
    /// What it is produced for.
    pub kind: PackKind,
    /// Producing surface (`cli`, `worker`, a scheduler id).
    pub created_by: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Seal the body with the configured key.
    pub encrypt: bool,
    /// Whether derived projections are included.
    pub includes_derived: bool,
}

/// Build a pack from canonical state.
///
/// Verification is the reader's job: this function only guarantees that what it
/// writes is internally consistent (counts match, digest matches the entries).
pub fn export(
    state: &PersistedState,
    request: &ExportRequest,
    cipher: Option<&Cipher>,
) -> Result<PackDocument> {
    let entries: Vec<PackEntry> = entries_of(state);
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for entry in &entries {
        *counts.entry(entry.group.clone()).or_insert(0) += 1;
    }
    let (digest, sealed, encryption) = if request.encrypt {
        let cipher = cipher.ok_or_else(|| {
            PackError::KeyRequired(
                "an encrypted pack was requested but no usable key is configured".into(),
            )
        })?;
        let plaintext = serde_json::to_vec(&entries).map_err(|error| {
            PackError::InvalidArgument(format!("cannot serialize entries: {error}"))
        })?;
        let digest = sha256_hex(&plaintext);
        let envelope = cipher
            .seal(&plaintext, &request.pack_id)
            .map_err(|error| PackError::KeyRequired(error.to_string()))?;
        let encoded = serde_json::to_vec(&envelope).map_err(|error| {
            PackError::InvalidArgument(format!("cannot serialize envelope: {error}"))
        })?;
        let descriptor = EncryptionDescriptor {
            key_id: envelope.key_id.clone(),
            algorithm: envelope.alg.clone(),
        };
        (digest, Some(hex_encode(&encoded)), Some(descriptor))
    } else {
        (PackDocument::digest_of(&entries), None, None)
    };
    Ok(PackDocument {
        manifest: crate::format::PackManifest {
            spec_version: SPEC_VERSION.to_string(),
            pack_id: request.pack_id.clone(),
            kind: request.kind,
            created_by: request.created_by.clone(),
            created_at: request.created_at,
            counts,
            entries: entries.len() as u64,
            digest,
            includes_derived: request.includes_derived,
            encryption,
        },
        entries: if request.encrypt { Vec::new() } else { entries },
        sealed,
    })
}

/// Open a sealed pack's entries.
///
/// A sealed pack without a key is refused rather than skipped: returning an
/// empty record set would look like a successful restore of nothing.
pub fn open_entries(pack: &PackDocument, cipher: Option<&Cipher>) -> Result<Vec<PackEntry>> {
    if pack.sealed.is_none() {
        pack.verify()?;
        return Ok(pack.entries.clone());
    }
    let cipher = cipher.ok_or_else(|| {
        PackError::KeyRequired(format!(
            "pack {} is encrypted with key `{}`; no usable key is configured",
            pack.manifest.pack_id,
            pack.manifest
                .encryption
                .as_ref()
                .map(|descriptor| descriptor.key_id.as_str())
                .unwrap_or("unknown")
        ))
    })?;
    let raw = hex_decode(pack.sealed.as_deref().unwrap_or_default()).ok_or_else(|| {
        PackError::IntegrityFailed("sealed pack body is not valid hex".to_string())
    })?;
    let envelope: ukma_crypto::Envelope = serde_json::from_slice(&raw).map_err(|error| {
        PackError::IntegrityFailed(format!("sealed pack envelope is unreadable: {error}"))
    })?;
    let plaintext = cipher
        .open(&envelope, &pack.manifest.pack_id)
        .map_err(|error| PackError::IntegrityFailed(error.to_string()))?;
    pack.verify_sealed_payload(&plaintext)
}

/// A store of packs: in memory by default, durable over a metadata port.
pub struct PackStore {
    durable: Option<(ScopeRef, Arc<dyn MetadataPort>)>,
    memory: Mutex<BTreeMap<String, PackDocument>>,
}

impl Default for PackStore {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl PackStore {
    /// A store that lives for the life of the process.
    pub fn in_memory() -> Self {
        Self {
            durable: None,
            memory: Mutex::new(BTreeMap::new()),
        }
    }

    /// A store that persists each pack as one metadata record.
    pub fn on(scope: ScopeRef, port: Arc<dyn MetadataPort>) -> Self {
        Self {
            durable: Some((scope, port)),
            memory: Mutex::new(BTreeMap::new()),
        }
    }

    /// Whether packs survive a restart.
    pub fn durable(&self) -> bool {
        self.durable.is_some()
    }

    /// Store a pack. An existing pack with the same id is replaced.
    pub fn put(&self, pack: &PackDocument) -> Result<()> {
        let id = pack.manifest.pack_id.clone();
        if let Some((scope, port)) = &self.durable {
            let value = serde_json::to_value(pack).map_err(|error| {
                PackError::InvalidArgument(format!("cannot serialize pack: {error}"))
            })?;
            port.put_cas(scope, &format!("{PACK_PREFIX}{id}"), value, None)
                .map_err(|error| {
                    PackError::InvalidArgument(format!("cannot persist pack: {error}"))
                })?;
        }
        self.memory
            .lock()
            .expect("pack store lock")
            .insert(id, pack.clone());
        Ok(())
    }

    /// Read one pack back.
    pub fn get(&self, pack_id: &str) -> Result<Option<PackDocument>> {
        if let Some(found) = self
            .memory
            .lock()
            .expect("pack store lock")
            .get(pack_id)
            .cloned()
        {
            return Ok(Some(found));
        }
        let Some((scope, port)) = &self.durable else {
            return Ok(None);
        };
        let entry = port
            .get(scope, &format!("{PACK_PREFIX}{pack_id}"))
            .map_err(|error| PackError::InvalidArgument(format!("cannot read pack: {error}")))?;
        let Some(entry) = entry else {
            return Ok(None);
        };
        let pack: PackDocument = serde_json::from_value(entry.value).map_err(|error| {
            PackError::IntegrityFailed(format!("stored pack is unreadable: {error}"))
        })?;
        self.memory
            .lock()
            .expect("pack store lock")
            .insert(pack_id.to_string(), pack.clone());
        Ok(Some(pack))
    }

    /// Every stored pack, newest first.
    pub fn list(&self) -> Result<Vec<PackSummary>> {
        let mut packs: Vec<PackSummary> = Vec::new();
        if let Some((scope, port)) = &self.durable {
            let mut cursor: Option<String> = None;
            loop {
                let (batch, next) = port
                    .list(scope, PACK_PREFIX, 200, cursor.as_deref())
                    .map_err(|error| {
                        PackError::InvalidArgument(format!("cannot list packs: {error}"))
                    })?;
                for entry in batch {
                    if let Ok(pack) = serde_json::from_value::<PackDocument>(entry.value) {
                        packs.push(pack.summary());
                    }
                }
                cursor = next;
                if cursor.is_none() {
                    break;
                }
            }
        }
        for pack in self.memory.lock().expect("pack store lock").values() {
            if !packs
                .iter()
                .any(|known| known.pack_id == pack.manifest.pack_id)
            {
                packs.push(pack.summary());
            }
        }
        packs.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.pack_id.cmp(&right.pack_id))
        });
        Ok(packs)
    }

    /// Drop one pack.
    pub fn remove(&self, pack_id: &str) -> Result<bool> {
        let removed = self
            .memory
            .lock()
            .expect("pack store lock")
            .remove(pack_id)
            .is_some();
        if let Some((scope, port)) = &self.durable {
            // The metadata port has no delete: overwrite with a tombstone so a
            // listing never resurrects the pack.
            let tombstone = serde_json::json!({ "deleted": true, "pack_id": pack_id });
            port.put_cas(scope, &format!("{PACK_PREFIX}{pack_id}"), tombstone, None)
                .map_err(|error| {
                    PackError::InvalidArgument(format!("cannot drop pack: {error}"))
                })?;
        }
        Ok(removed)
    }

    /// Keep the newest `keep` packs of one kind, dropping the rest.
    ///
    /// Only packs of the requested kind are considered, so a retention policy
    /// for backups never deletes a hand-made full export.
    pub fn prune(&self, kind: PackKind, keep: usize) -> Result<usize> {
        let mut candidates: Vec<PackSummary> = self
            .list()?
            .into_iter()
            .filter(|summary| summary.kind == kind)
            .collect();
        candidates.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.pack_id.cmp(&right.pack_id))
        });
        let mut dropped = 0usize;
        for stale in candidates.into_iter().skip(keep) {
            self.remove(&stale.pack_id)?;
            dropped += 1;
        }
        Ok(dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state_with_items(ids: &[&str]) -> PersistedState {
        let mut state = PersistedState::default();
        for id in ids {
            state.items.insert((*id).to_string(), json!({ "id": id }));
        }
        state.generation = 7;
        state
    }

    fn request(id: &str) -> ExportRequest {
        ExportRequest {
            pack_id: id.to_string(),
            kind: PackKind::Backup,
            created_by: "test".into(),
            created_at: 100,
            encrypt: false,
            includes_derived: false,
        }
    }

    #[test]
    fn an_exported_pack_verifies() {
        let state = state_with_items(&["a", "b"]);
        let pack = export(&state, &request("p1"), None).expect("export");
        pack.verify().expect("verifies");
        assert_eq!(pack.manifest.entries, 5); // two items, the privacy flag, two meta scalars
        assert_eq!(pack.manifest.counts.get("items"), Some(&2));
    }

    #[test]
    fn an_encrypted_pack_without_a_key_is_refused() {
        let state = state_with_items(&["a"]);
        let mut sealed_request = request("p2");
        sealed_request.encrypt = true;
        let error = export(&state, &sealed_request, None).expect_err("no key");
        assert_eq!(error.code(), "ENCRYPTION_UNAVAILABLE");
    }

    #[test]
    fn retention_keeps_the_newest_packs_of_the_requested_kind() {
        let store = PackStore::in_memory();
        for (index, created) in [10, 20, 30].iter().enumerate() {
            let mut pack = export(
                &state_with_items(&["a"]),
                &request(&format!("p{index}")),
                None,
            )
            .expect("export");
            pack.manifest.created_at = *created;
            store.put(&pack).expect("put");
        }
        let mut other =
            export(&state_with_items(&["a"]), &request("keep-me"), None).expect("export");
        other.manifest.kind = PackKind::Full;
        store.put(&other).expect("put");

        assert_eq!(store.prune(PackKind::Backup, 1).expect("prune"), 2);
        let remaining: Vec<String> = store
            .list()
            .expect("list")
            .into_iter()
            .map(|summary| summary.pack_id)
            .collect();
        assert!(remaining.contains(&"p2".to_string()));
        assert!(remaining.contains(&"keep-me".to_string()));
        assert!(!remaining.contains(&"p0".to_string()));
    }

    fn scope() -> ScopeRef {
        ScopeRef {
            tenant_id: "tenant-pack".into(),
            project_id: "project-pack".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    #[test]
    fn a_durable_store_round_trips_over_the_metadata_port() {
        use storage_ports::testing::InMemoryMetadata;

        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let store = PackStore::on(scope(), port.clone());
        assert!(store.durable());
        assert!(!PackStore::in_memory().durable());

        for (index, created) in [10, 20].iter().enumerate() {
            let mut pack = export(
                &state_with_items(&["a"]),
                &request(&format!("d{index}")),
                None,
            )
            .expect("export");
            pack.manifest.created_at = *created;
            store.put(&pack).expect("put");
        }

        // A fresh store over the same port reads the packs back.
        let reader = PackStore::on(scope(), port.clone());
        let read_back = reader.get("d1").expect("get").expect("present");
        read_back
            .verify()
            .expect("verifies after the port round trip");
        let listed = reader.list().expect("list");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].pack_id, "d1", "newest first");

        // Retention through the port: the metadata port has no delete, so the
        // pruned pack is tombstoned. A tombstone is not a pack: a read-back
        // is a reported failure, and a listing never resurrects it.
        assert_eq!(reader.prune(PackKind::Backup, 1).expect("prune"), 1);
        let error = reader.get("d0").expect_err("a tombstone is not a pack");
        assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
        let listed = reader.list().expect("list");
        assert_eq!(listed.len(), 1, "the tombstone never resurfaces");
        assert_eq!(listed[0].pack_id, "d1");
    }

    fn sealed_pack() -> (PackDocument, Cipher) {
        let key = "11".repeat(32);
        let cipher = Cipher::new("pack-test", &key).expect("cipher");
        let mut request_sealed = request("p-sealed");
        request_sealed.encrypt = true;
        let pack =
            export(&state_with_items(&["a"]), &request_sealed, Some(&cipher)).expect("export");
        (pack, cipher)
    }

    #[test]
    fn a_sealed_body_that_is_not_hex_is_refused() {
        let (mut pack, cipher) = sealed_pack();
        pack.sealed = Some("zz".into()); // not hex
        let error = open_entries(&pack, Some(&cipher)).expect_err("not hex");
        assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
    }

    #[test]
    fn a_sealed_body_that_is_not_an_envelope_is_refused() {
        let (mut pack, cipher) = sealed_pack();
        pack.sealed = Some(hex_encode(b"not an envelope"));
        let error = open_entries(&pack, Some(&cipher)).expect_err("not an envelope");
        assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
    }

    #[test]
    fn a_tampered_manifest_digest_on_a_sealed_pack_is_refused_after_open() {
        let (mut pack, cipher) = sealed_pack();
        // The key still opens the envelope; the tampered manifest digest must
        // be what refuses the pack.
        pack.manifest.digest = "0".repeat(64);
        let error = open_entries(&pack, Some(&cipher)).expect_err("digest mismatch");
        assert_eq!(error.code(), "PACK_INTEGRITY_FAILED");
    }
}
