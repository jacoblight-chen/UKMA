//! Embedded adapter (profile A): canonical metadata + durable outbox on one
//! JSON file; full-text and vector are **derived, rebuildable projections**
//! held in memory (§6.4: derived indexes are not the source of truth).
//!
//! Why this shape is honest about §40.5: the eight capabilities the minimum
//! production profile requires (durable canonical transaction, write
//! idempotency, CAS, typed key equality, revisioned read, delete tombstone,
//! durable outbox, scoped ACL enforcement) are provided for *canonical* data.
//! The derived projections survive a restart as a rebuildable cache persisted
//! beside the canonical snapshot: `open` replays the cached documents/items
//! back into the live indexes, and the domains remain free to re-index from
//! canonical data at any time (a wiped cache is simply rebuilt).
//!
//! Known limits (stated, not hidden): single-process single-writer; durability
//! is obtained at [`EmbeddedStore::flush`], not per mutation.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use storage_ports::capabilities::{
    AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::error::{io_error, PortResult, StorageError};
use storage_ports::testing::{InMemoryFullText, InMemoryVector};
use storage_ports::{
    validate_scope, EmbeddingProfile, FullTextDoc, FullTextHit, FullTextPort, MetadataEntry,
    MetadataPort, OutboxEvent, OutboxPort, VectorHit, VectorItem, VectorPort,
};
use ukma_contracts::ScopeRef;

const SNAPSHOT_FORMAT: u32 = 1;

/// Canonical schema version of a snapshot written before FM-006 existed.
fn legacy_schema_version() -> u32 {
    1
}

fn scope_key(scope: &ScopeRef) -> String {
    // One canonical key for every adapter: all six scope fields isolate data.
    storage_ports::scope_key(scope)
}

/// Reconstruct a [`ScopeRef`] from a `scope_key` bucket. The persisted
/// projection caches are keyed by the same bucket string, so the boot replay
/// resolves them back; an unparseable key is skipped (the projection is a
/// rebuildable cache, never a hard failure).
fn scope_of_key(key: &str) -> Option<ScopeRef> {
    storage_ports::scope_from_key(key)
}

fn etag_of(key: &str, revision: u64, value: &serde_json::Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update(revision.to_le_bytes());
    hasher.update(value.to_string().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedState {
    format: u32,
    /// Canonical schema version (FM-006). Snapshots written before versioning
    /// existed carry no field, so they load as v1 and are migrated explicitly.
    #[serde(default = "legacy_schema_version")]
    schema_version: u32,
    /// scope -> key -> entry
    entries: BTreeMap<String, BTreeMap<String, MetadataEntry>>,
    /// scope -> manifest name -> generation
    manifests: BTreeMap<String, BTreeMap<String, String>>,
    /// scope -> aggregate -> fencing token
    writers: BTreeMap<String, BTreeMap<String, String>>,
    /// scope -> events
    events: BTreeMap<String, Vec<OutboxEvent>>,
    /// (scope, consumer, event_id)
    acked: Vec<(String, String, String)>,
    /// scope -> consumer -> dead letters
    dead: BTreeMap<String, BTreeMap<String, Vec<(String, String)>>>,
    /// Derived full-text projection cache (scope -> analyzer -> doc id ->
    /// doc). A rebuildable cache, not a source of truth (§6.4): it is
    /// persisted so the development profile's restart keeps the serving
    /// surface, and a wiped cache is simply re-indexed by the domains.
    #[serde(default)]
    fulltext_docs: BTreeMap<String, BTreeMap<String, BTreeMap<String, FullTextDoc>>>,
    /// Derived vector profile cache (scope -> profile id -> profile).
    #[serde(default)]
    vector_profiles: BTreeMap<String, BTreeMap<String, EmbeddingProfile>>,
    /// Derived vector item cache (scope -> profile id -> item id -> item).
    #[serde(default)]
    vector_items: BTreeMap<String, BTreeMap<String, BTreeMap<String, VectorItem>>>,
}

/// Rewrite every legacy three-component scope bucket to the canonical
/// six-component key (one-time, idempotent).
///
/// A bucket whose canonical target already exists keeps its rows where they
/// are: merging two buckets would have to pick a winner, and dropping data is
/// worse than leaving a legacy bucket for a later migration to report.
fn rekey_legacy_buckets(mut state: PersistedState) -> PersistedState {
    fn rekey_map<V>(map: &mut BTreeMap<String, V>) {
        let legacy: Vec<String> = map
            .keys()
            .filter(|bucket| storage_ports::rekey_legacy_scope_key(bucket).is_some())
            .cloned()
            .collect();
        for old in legacy {
            let Some(new) = storage_ports::rekey_legacy_scope_key(&old) else {
                continue;
            };
            if map.contains_key(&new) {
                continue;
            }
            if let Some(value) = map.remove(&old) {
                map.insert(new, value);
            }
        }
    }

    rekey_map(&mut state.entries);
    rekey_map(&mut state.manifests);
    rekey_map(&mut state.writers);
    rekey_map(&mut state.events);
    rekey_map(&mut state.dead);
    rekey_map(&mut state.fulltext_docs);
    rekey_map(&mut state.vector_profiles);
    rekey_map(&mut state.vector_items);
    for acked in state.acked.iter_mut() {
        if let Some(new) = storage_ports::rekey_legacy_scope_key(&acked.0) {
            acked.0 = new;
        }
    }
    state
}

/// Embedded canonical store with a durable outbox.
pub struct EmbeddedStore {
    path: PathBuf,
    state: Mutex<PersistedState>,
    fulltext: InMemoryFullText,
    vector: InMemoryVector,
}

impl EmbeddedStore {
    /// Open (creating if absent) the store; a corrupt file is a typed error.
    pub fn open(path: impl AsRef<Path>) -> PortResult<Self> {
        let path = path.as_ref().to_path_buf();
        let state = if path.exists() {
            let raw = std::fs::read(&path).map_err(|e| io_error(&path, e))?;
            let loaded: PersistedState = serde_json::from_slice(&raw).map_err(|e| {
                StorageError::Internal(format!("corrupt embedded store {}: {e}", path.display()))
            })?;
            if loaded.format != SNAPSHOT_FORMAT {
                return Err(StorageError::Internal(format!(
                    "unsupported embedded store format {} at {} (expected {SNAPSHOT_FORMAT})",
                    loaded.format,
                    path.display()
                )));
            }
            loaded
        } else {
            PersistedState {
                format: SNAPSHOT_FORMAT,
                // A brand new store already conforms to the current schema.
                schema_version: storage_ports::CANONICAL_SCHEMA_VERSION,
                ..Default::default()
            }
        };
        // One-time rekey of buckets written before the six-field scope key: a
        // legacy `tenant␟project␟repo` bucket becomes the canonical key, so an
        // upgraded store keeps serving its rows instead of orphaning them.
        let state = rekey_legacy_buckets(state);
        // Boot replay of the derived projections: the persisted caches are
        // rebuilt into the live in-memory indexes, so the development
        // profile's serving surface survives a restart (§6.4: they remain
        // rebuildable caches — a wiped or corrupt cache entry is skipped,
        // and the domains re-index from canonical data).
        let fulltext = InMemoryFullText::new();
        for (bucket, analyzers) in &state.fulltext_docs {
            let Some(scope) = scope_of_key(bucket) else {
                continue;
            };
            for (analyzer, docs) in analyzers {
                for doc in docs.values() {
                    let _ = fulltext.index(&scope, analyzer, doc);
                }
            }
        }
        let vector = InMemoryVector::new();
        for (bucket, profiles) in &state.vector_profiles {
            let Some(scope) = scope_of_key(bucket) else {
                continue;
            };
            for profile in profiles.values() {
                let _ = vector.declare_profile(&scope, profile);
            }
        }
        for (bucket, profiles) in &state.vector_items {
            let Some(scope) = scope_of_key(bucket) else {
                continue;
            };
            for (profile_id, items) in profiles {
                if vector.profile(&scope, profile_id).ok().flatten().is_none() {
                    continue;
                }
                let _ = vector.upsert(
                    &scope,
                    profile_id,
                    &items.values().cloned().collect::<Vec<_>>(),
                );
            }
        }
        Ok(Self {
            path,
            state: Mutex::new(state),
            fulltext,
            vector,
        })
    }

    /// Backing file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Atomically persist canonical state (temp file + rename).
    pub fn flush(&self) -> PortResult<()> {
        let guard = self
            .state
            .lock()
            .map_err(|_| StorageError::Internal("embedded lock poisoned".into()))?;
        let mut snapshot = PersistedState {
            format: SNAPSHOT_FORMAT,
            schema_version: guard.schema_version,
            entries: guard.entries.clone(),
            manifests: guard.manifests.clone(),
            writers: guard.writers.clone(),
            events: guard.events.clone(),
            acked: guard.acked.clone(),
            dead: guard.dead.clone(),
            fulltext_docs: guard.fulltext_docs.clone(),
            vector_profiles: guard.vector_profiles.clone(),
            vector_items: guard.vector_items.clone(),
        };
        let encoded = serde_json::to_vec_pretty(&snapshot)
            .map_err(|e| StorageError::Internal(format!("embedded snapshot encode: {e}")))?;
        snapshot.entries.clear(); // release the clone early
        let temp = self.path.with_extension("tmp");
        std::fs::write(&temp, encoded).map_err(|e| io_error(&temp, e))?;
        std::fs::rename(&temp, &self.path).map_err(|e| io_error(&self.path, e))?;
        Ok(())
    }

    /// Number of pending (not yet acked) events for a consumer.
    pub fn pending_count(&self, scope: &ScopeRef, consumer: &str) -> PortResult<usize> {
        Ok(self.pending(scope, consumer, usize::MAX)?.len())
    }
}

fn lock_error() -> StorageError {
    StorageError::Internal("embedded lock poisoned".into())
}

impl MetadataPort for EmbeddedStore {
    fn put_cas(
        &self,
        scope: &ScopeRef,
        key: &str,
        value: serde_json::Value,
        expected_revision: Option<u64>,
    ) -> PortResult<MetadataEntry> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let scope_key_value = scope_key(scope);
        let current = guard
            .entries
            .get(&scope_key_value)
            .and_then(|bucket| bucket.get(key))
            .cloned();
        let revision = match (current.as_ref(), expected_revision) {
            (None, None) => 1,
            (None, Some(expected)) => {
                return Err(StorageError::Conflict {
                    collection: "metadata",
                    key: key.to_string(),
                    expected_revision: expected,
                    actual_revision: 0,
                })
            }
            (Some(existing), Some(expected)) if existing.revision != expected => {
                return Err(StorageError::Conflict {
                    collection: "metadata",
                    key: key.to_string(),
                    expected_revision: expected,
                    actual_revision: existing.revision,
                })
            }
            (Some(existing), _) => existing.revision + 1,
        };
        let entry = MetadataEntry {
            key: key.to_string(),
            revision,
            etag: etag_of(key, revision, &value),
            value,
        };
        guard
            .entries
            .entry(scope_key_value)
            .or_default()
            .insert(key.to_string(), entry.clone());
        Ok(entry)
    }

    fn get(&self, scope: &ScopeRef, key: &str) -> PortResult<Option<MetadataEntry>> {
        validate_scope(scope)?;
        let guard = self.state.lock().map_err(|_| lock_error())?;
        Ok(guard
            .entries
            .get(&scope_key(scope))
            .and_then(|bucket| bucket.get(key))
            .cloned())
    }

    fn list(
        &self,
        scope: &ScopeRef,
        prefix: &str,
        limit: usize,
        cursor: Option<&str>,
    ) -> PortResult<(Vec<MetadataEntry>, Option<String>)> {
        validate_scope(scope)?;
        if limit == 0 {
            return Err(StorageError::InvalidArgument {
                field: "limit",
                reason: "must be >= 1".into(),
            });
        }
        let guard = self.state.lock().map_err(|_| lock_error())?;
        let key = scope_key(scope);
        let mut entries: Vec<MetadataEntry> = guard
            .entries
            .get(&key)
            .map(|bucket| {
                bucket
                    .iter()
                    .filter(|(entry_key, _)| entry_key.starts_with(prefix))
                    .map(|(_, entry)| entry.clone())
                    .collect()
            })
            .unwrap_or_default();
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        let start = match cursor {
            Some(cursor) => entries
                .iter()
                .position(|entry| entry.key.as_str() > cursor)
                .unwrap_or(entries.len()),
            None => 0,
        };
        // Fetch one extra entry: a cursor is only returned when a further
        // entry really exists, so the last page never points at an empty one.
        let mut page: Vec<MetadataEntry> = entries
            .into_iter()
            .skip(start)
            .take(limit.saturating_add(1))
            .collect();
        let has_more = page.len() > limit;
        page.truncate(limit);
        let next = if has_more {
            page.last().map(|entry| entry.key.clone())
        } else {
            None
        };
        Ok((page, next))
    }

    fn put_manifest(&self, scope: &ScopeRef, name: &str, generation: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        guard
            .manifests
            .entry(scope_key(scope))
            .or_default()
            .insert(name.to_string(), generation.to_string());
        Ok(())
    }

    fn get_manifest(&self, scope: &ScopeRef, name: &str) -> PortResult<Option<String>> {
        validate_scope(scope)?;
        let guard = self.state.lock().map_err(|_| lock_error())?;
        Ok(guard
            .manifests
            .get(&scope_key(scope))
            .and_then(|bucket| bucket.get(name))
            .cloned())
    }

    fn acquire_writer(&self, scope: &ScopeRef, aggregate: &str, token: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let scope_key_value = scope_key(scope);
        let existing = guard
            .writers
            .get(&scope_key_value)
            .and_then(|bucket| bucket.get(aggregate))
            .cloned();
        match existing {
            Some(current) if current != token => Err(StorageError::Conflict {
                collection: "writer_fence",
                key: aggregate.to_string(),
                expected_revision: 0,
                actual_revision: 1,
            }),
            _ => {
                guard
                    .writers
                    .entry(scope_key_value)
                    .or_default()
                    .insert(aggregate.to_string(), token.to_string());
                Ok(())
            }
        }
    }
}

impl OutboxPort for EmbeddedStore {
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> PortResult<()> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let bucket = guard.events.entry(scope_key(scope)).or_default();
        if bucket
            .iter()
            .any(|existing| existing.event_id == event.event_id)
        {
            return Ok(());
        }
        bucket.push(event);
        Ok(())
    }

    fn pending(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        limit: usize,
    ) -> PortResult<Vec<OutboxEvent>> {
        validate_scope(scope)?;
        if limit == 0 {
            return Err(StorageError::InvalidArgument {
                field: "limit",
                reason: "must be >= 1".into(),
            });
        }
        let guard = self.state.lock().map_err(|_| lock_error())?;
        let key = scope_key(scope);
        let acked: HashSet<&(String, String, String)> = guard.acked.iter().collect();
        let dead: HashSet<&str> = guard
            .dead
            .get(&key)
            .and_then(|bucket| bucket.get(consumer))
            .map(|entries| entries.iter().map(|(id, _)| id.as_str()).collect())
            .unwrap_or_default();
        Ok(guard
            .events
            .get(&key)
            .map(|bucket| {
                bucket
                    .iter()
                    .filter(|event| {
                        !acked.contains(&(
                            key.clone(),
                            consumer.to_string(),
                            event.event_id.clone(),
                        )) && !dead.contains(event.event_id.as_str())
                    })
                    .take(limit)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }

    fn ack(&self, scope: &ScopeRef, consumer: &str, event_id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let tuple = (scope_key(scope), consumer.to_string(), event_id.to_string());
        if !guard.acked.contains(&tuple) {
            guard.acked.push(tuple);
        }
        Ok(())
    }

    fn dead_letter(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        event_id: &str,
        reason: &str,
    ) -> PortResult<()> {
        validate_scope(scope)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let entries = guard
            .dead
            .entry(scope_key(scope))
            .or_default()
            .entry(consumer.to_string())
            .or_default();
        // One dead-letter record per event id, mirroring the SQL adapters
        // (primary key `(scope, consumer, event_id)`).
        if !entries.iter().any(|(id, _)| id == event_id) {
            entries.push((event_id.to_string(), reason.to_string()));
        }
        Ok(())
    }

    fn dead_letters(&self, scope: &ScopeRef, consumer: &str) -> PortResult<Vec<String>> {
        validate_scope(scope)?;
        let guard = self.state.lock().map_err(|_| lock_error())?;
        let mut ids: Vec<String> = guard
            .dead
            .get(&scope_key(scope))
            .and_then(|bucket| bucket.get(consumer))
            .map(|entries| entries.iter().map(|(id, _)| id.clone()).collect())
            .unwrap_or_default();
        // Deterministic order, matching `ORDER BY event_id` in the SQL adapters.
        ids.sort();
        Ok(ids)
    }
}

impl FullTextPort for EmbeddedStore {
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()> {
        self.fulltext.index(scope, analyzer, doc)?;
        // The derived cache mirrors the live index: a restart replays it
        // back (a rebuildable cache, never the source of truth).
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        guard
            .fulltext_docs
            .entry(scope_key(scope))
            .or_default()
            .entry(analyzer.to_string())
            .or_default()
            .insert(doc.id.clone(), doc.clone());
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()> {
        self.fulltext.delete(scope, analyzer, id)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let bucket_empty = match guard.fulltext_docs.get_mut(&scope_key(scope)) {
            Some(analyzers) => {
                if let Some(docs) = analyzers.get_mut(analyzer) {
                    docs.remove(id);
                    if docs.is_empty() {
                        analyzers.remove(analyzer);
                    }
                }
                analyzers.is_empty()
            }
            None => false,
        };
        if bucket_empty {
            guard.fulltext_docs.remove(&scope_key(scope));
        }
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<FullTextHit>> {
        self.fulltext.search(scope, analyzer, field, query, limit)
    }

    fn analyzers(&self) -> Vec<String> {
        self.fulltext.analyzers()
    }
}

impl VectorPort for EmbeddedStore {
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        self.vector.declare_profile(scope, profile)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        guard
            .vector_profiles
            .entry(scope_key(scope))
            .or_default()
            .insert(profile.profile_id.clone(), profile.clone());
        Ok(())
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        self.vector.profile(scope, profile_id)
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        self.vector.upsert(scope, profile_id, items)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        let bucket = guard
            .vector_items
            .entry(scope_key(scope))
            .or_default()
            .entry(profile_id.to_string())
            .or_default();
        for item in items {
            bucket.insert(item.id.clone(), item.clone());
        }
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        self.vector.delete(scope, profile_id, id)?;
        let mut guard = self.state.lock().map_err(|_| lock_error())?;
        if let Some(items) = guard
            .vector_items
            .get_mut(&scope_key(scope))
            .and_then(|profiles| profiles.get_mut(profile_id))
        {
            items.remove(id);
        }
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&std::collections::BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        self.vector.search(scope, profile_id, query, k, filter)
    }
}

impl storage_ports::SchemaVersionPort for EmbeddedStore {
    fn schema_version(&self) -> PortResult<u32> {
        let guard = self
            .state
            .lock()
            .map_err(|_| StorageError::Internal("embedded lock poisoned".into()))?;
        Ok(guard.schema_version)
    }

    fn set_schema_version(&self, version: u32) -> PortResult<()> {
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| StorageError::Internal("embedded lock poisoned".into()))?;
            guard.schema_version = version;
        }
        self.flush()
    }
}

impl storage_ports::MigrationStore for EmbeddedStore {
    fn metadata(&self) -> &dyn MetadataPort {
        self
    }
}

impl CapabilityProbe for EmbeddedStore {
    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            adapter_id: "embedded-json".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Embedded,
            logical_contract_version: "1.2.3".to_string(),
            adapter_schema_version: "1".to_string(),
            supported_ports: vec![
                "MetadataPort".to_string(),
                "OutboxPort".to_string(),
                "FullTextPort".to_string(),
                "VectorPort".to_string(),
            ],
            transaction_scope: TransactionScope::MultiAggregate,
            atomic_batch: true,
            write_idempotency: true,
            compare_and_swap: true,
            typed_key_equality: true,
            snapshot_reads: true,
            acl_filtering: true,
            stable_cursor: true,
            native_graph_traversal: false,
            vector_filters: true,
            // Honest ids (ML-B2): the FTS engine is `InMemoryFullText`
            // (Unicode-lowercase + CJK bigrams), not ICU/jieba.
            fulltext_analyzers: vec!["unicode-lower-v1".to_string(), "cjk-bigram-v1".to_string()],
            durable_outbox: true,
            durable_canonical_transaction: true,
            delete_tombstone: true,
            backup_restore: false,
            max_batch_size: 1000,
            available: true,
            unavailable_reason: String::new(),
        }
    }
}

/// Declared-but-unavailable adapter used by profiles B (sql) and C (hybrid)
/// until a real backend is wired; it must never pretend to serve traffic (§6.3).
///
/// Audit note (2026-12 L0–L5 inventory): exercised by this crate's own tests;
/// no production caller states an unavailable adapter through it yet. Kept as
/// the honest-declaration seam (§6.3) — the tests are its contract.
pub fn unavailable_adapter_capabilities(adapter_id: &str, reason: &str) -> AdapterCapabilities {
    storage_ports::capabilities::unavailable_adapter(adapter_id, BackendKind::Hybrid, reason)
}

/// Convenience: scope-free default for tests.
pub fn default_scope(tenant: &str, project: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: tenant.to_string(),
        project_id: project.to_string(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

/// Re-export so downstream crates need not depend on `storage-ports` directly
/// for the common types.
pub use storage_ports as ports;

/// Helper used by tests to build an outbox event.
pub fn event(event_id: &str, event_type: &str, revision: u64) -> OutboxEvent {
    OutboxEvent {
        event_id: event_id.to_string(),
        event_type: event_type.to_string(),
        event_version: 1,
        aggregate_ref: format!("test:{event_id}"),
        aggregate_revision: revision,
        payload: serde_json::json!({"operation_id": "test"}),
        idempotency_key: None,
    }
}
