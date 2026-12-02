//! Persistence bridge: serializes/deserializes `ServiceState` through the
//! StorageRouter ports so that `MemoryService` survives a restart.
//!
//! Design (§6.4, ADR-021):
//! - Canonical data (items, facts, procedures, blocks, pages, scopes, turns,
//!   quarantines, pipelines, idempotency) is stored via `MetadataPort` as
//!   JSON values under deterministic keys.
//! - Derived projections (search index) are rebuilt from canonical data on
//!   load; they are never persisted directly.
//! - The outbox records every mutation for at-least-once replay.
//! - A single `flush` call writes all dirty state in one CAS batch.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use storage_ports::{MetadataPort, OutboxEvent};
use ukma_contracts::ScopeRef;

/// Key prefix for all memory-domain metadata entries.
const KEY_PREFIX: &str = "mem/";

/// The persistence handle held by `MemoryService`.
///
/// When `None`, the service operates in pure in-memory mode (tests, benchmarks).
/// When `Some`, every mutation is recorded and a `flush()` persists the state.
pub struct MemoryPersistence {
    scope: ScopeRef,
}

impl MemoryPersistence {
    /// Create a persistence handle for the given scope.
    pub fn new(scope: ScopeRef) -> Self {
        Self { scope }
    }

    /// The scope this persistence targets.
    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // -- key helpers ----------------------------------------------------------

    fn item_key(id: &str) -> String {
        format!("{KEY_PREFIX}item/{id}")
    }
    fn fact_key(id: &str) -> String {
        format!("{KEY_PREFIX}fact/{id}")
    }
    fn procedure_key(id: &str) -> String {
        format!("{KEY_PREFIX}procedure/{id}")
    }
    fn block_key(id: &str) -> String {
        format!("{KEY_PREFIX}block/{id}")
    }
    fn evicted_block_key(id: &str) -> String {
        format!("{KEY_PREFIX}evicted/{id}")
    }
    fn page_key(id: &str) -> String {
        format!("{KEY_PREFIX}page/{id}")
    }
    fn scope_record_key(id: &str) -> String {
        format!("{KEY_PREFIX}scope/{id}")
    }
    fn turn_key(session_id: &str, agent_id: &str) -> String {
        format!("{KEY_PREFIX}turn/{session_id}\u{0}{agent_id}")
    }
    fn quarantine_key(source_group: &str) -> String {
        format!("{KEY_PREFIX}quarantine/{source_group}")
    }
    fn pipeline_key(job_id: &str) -> String {
        format!("{KEY_PREFIX}pipeline/{job_id}")
    }
    fn idempotency_key(key: &str) -> String {
        format!("{KEY_PREFIX}idem/{key}")
    }
    fn trace_link_key(memory_id: &str) -> String {
        format!("{KEY_PREFIX}tracelink/{memory_id}")
    }
    fn stale_trace_key(trace_id: &str) -> String {
        format!("{KEY_PREFIX}staletrace/{trace_id}")
    }
    fn session_key(id: &str) -> String {
        format!("{KEY_PREFIX}session/{id}")
    }
    fn extraction_key(id: &str) -> String {
        format!("{KEY_PREFIX}extraction/{id}")
    }
    fn extraction_request_key(id: &str) -> String {
        format!("{KEY_PREFIX}extraction_request/{id}")
    }
    fn summary_key(id: &str) -> String {
        format!("{KEY_PREFIX}summary/{id}")
    }
    fn privacy_key() -> String {
        format!("{KEY_PREFIX}privacy")
    }
    fn privacy_enabled_key() -> String {
        format!("{KEY_PREFIX}privacy_enabled")
    }
    fn sequence_key() -> String {
        format!("{KEY_PREFIX}sequence")
    }
    fn generation_key() -> String {
        format!("{KEY_PREFIX}generation")
    }

    // -- save -----------------------------------------------------------------

    /// Persist the entire service state. Returns the number of entries written.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &self,
        port: &dyn MetadataPort,
        items: &BTreeMap<String, Value>,
        facts: &BTreeMap<String, Value>,
        procedures: &BTreeMap<String, Value>,
        blocks: &BTreeMap<String, Value>,
        evicted: &BTreeMap<String, Value>,
        pages: &BTreeMap<String, Value>,
        scope_records: &BTreeMap<String, Value>,
        turns: &BTreeMap<String, Value>,
        quarantines: &BTreeMap<String, Value>,
        pipelines: &BTreeMap<String, Value>,
        idempotency: &BTreeMap<String, Value>,
        trace_links: &BTreeMap<String, Value>,
        stale_traces: &BTreeSet<String>,
        sequence: u64,
        generation: u64,
        sessions: &BTreeMap<String, Value>,
        extractions: &BTreeMap<String, Value>,
        extraction_requests: &BTreeMap<String, Value>,
        summaries: &BTreeMap<String, Value>,
        privacy: Option<&Value>,
        privacy_enabled: bool,
    ) -> storage_ports::PortResult<usize> {
        let mut count = 0usize;

        for (id, value) in items {
            let key = Self::item_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in facts {
            let key = Self::fact_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in procedures {
            let key = Self::procedure_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in blocks {
            let key = Self::block_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in evicted {
            let key = Self::evicted_block_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in pages {
            let key = Self::page_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in scope_records {
            let key = Self::scope_record_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (key, value) in turns {
            let full_key = Self::turn_key(
                key.split('\0').next().unwrap_or(""),
                key.split('\0').nth(1).unwrap_or(""),
            );
            let _ = port.put_cas(&self.scope, &full_key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in quarantines {
            let key = Self::quarantine_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in pipelines {
            let key = Self::pipeline_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (key, value) in idempotency {
            let full_key = Self::idempotency_key(key);
            let _ = port.put_cas(&self.scope, &full_key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in trace_links {
            let key = Self::trace_link_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for trace_id in stale_traces {
            let key = Self::stale_trace_key(trace_id);
            let _ = port.put_cas(&self.scope, &key, Value::Bool(true), None)?;
            count += 1;
        }

        for (id, value) in sessions {
            let key = Self::session_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in extractions {
            let key = Self::extraction_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in extraction_requests {
            let key = Self::extraction_request_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        for (id, value) in summaries {
            let key = Self::summary_key(id);
            let _ = port.put_cas(&self.scope, &key, value.clone(), None)?;
            count += 1;
        }
        if let Some(value) = privacy {
            let _ = port.put_cas(&self.scope, &Self::privacy_key(), value.clone(), None)?;
            count += 1;
        }
        // The activation flag is only written once masking has been used: a
        // deployment that never touches the privacy surface should not gain a
        // key it does not need.
        if privacy_enabled || privacy.is_some() {
            let _ = port.put_cas(
                &self.scope,
                &Self::privacy_enabled_key(),
                Value::Bool(privacy_enabled),
                None,
            )?;
            count += 1;
        }

        // Sequence and generation counters.
        let seq_entry = port.put_cas(
            &self.scope,
            &Self::sequence_key(),
            Value::from(sequence),
            None,
        )?;
        let _ = seq_entry;
        count += 1;
        let gen_entry = port.put_cas(
            &self.scope,
            &Self::generation_key(),
            Value::from(generation),
            None,
        )?;
        let _ = gen_entry;
        count += 1;

        Ok(count)
    }

    // -- load -----------------------------------------------------------------

    /// Load the service state from the metadata port.
    /// Returns `None` if no entries exist (first run).
    pub fn load(
        &self,
        port: &dyn MetadataPort,
    ) -> storage_ports::PortResult<Option<PersistedState>> {
        let privacy = port
            .get(&self.scope, &Self::privacy_key())?
            .map(|e| e.value);
        let privacy_enabled = port
            .get(&self.scope, &Self::privacy_enabled_key())?
            .and_then(|e| e.value.as_bool())
            .unwrap_or(false);

        // Check if any data exists.
        let (entries, _) = port.list(&self.scope, KEY_PREFIX, 1, None)?;
        if entries.is_empty() {
            return Ok(None);
        }

        // Load sequence and generation.
        let sequence = port
            .get(&self.scope, &Self::sequence_key())?
            .and_then(|e| e.value.as_u64())
            .unwrap_or(0);
        let generation = port
            .get(&self.scope, &Self::generation_key())?
            .and_then(|e| e.value.as_u64())
            .unwrap_or(0);

        // Load all entries by prefix scan. We use a large limit since the
        // metadata port's list is cursor-paged; for the initial load we
        // iterate until exhausted.
        let mut items = BTreeMap::new();
        let mut facts = BTreeMap::new();
        let mut procedures = BTreeMap::new();
        let mut blocks = BTreeMap::new();
        let mut evicted = BTreeMap::new();
        let mut pages = BTreeMap::new();
        let mut scope_records = BTreeMap::new();
        let mut turns = BTreeMap::new();
        let mut quarantines = BTreeMap::new();
        let mut pipelines = BTreeMap::new();
        let mut idempotency = BTreeMap::new();
        let mut trace_links = BTreeMap::new();
        let mut stale_traces = BTreeSet::new();
        let mut sessions = BTreeMap::new();
        let mut extractions = BTreeMap::new();
        let mut extraction_requests = BTreeMap::new();
        let mut summaries = BTreeMap::new();

        let mut cursor: Option<String> = None;
        loop {
            let (batch, next) = port.list(&self.scope, KEY_PREFIX, 500, cursor.as_deref())?;
            for entry in &batch {
                let key = &entry.key;
                let value = &entry.value;
                if let Some(rest) = key.strip_prefix(KEY_PREFIX) {
                    match rest.split_once('/') {
                        Some(("item", id)) => {
                            items.insert(id.to_string(), value.clone());
                        }
                        Some(("fact", id)) => {
                            facts.insert(id.to_string(), value.clone());
                        }
                        Some(("procedure", id)) => {
                            procedures.insert(id.to_string(), value.clone());
                        }
                        Some(("block", id)) => {
                            blocks.insert(id.to_string(), value.clone());
                        }
                        Some(("evicted", id)) => {
                            evicted.insert(id.to_string(), value.clone());
                        }
                        Some(("page", id)) => {
                            pages.insert(id.to_string(), value.clone());
                        }
                        Some(("scope", id)) => {
                            scope_records.insert(id.to_string(), value.clone());
                        }
                        Some(("turn", rest)) => {
                            turns.insert(rest.to_string(), value.clone());
                        }
                        Some(("quarantine", id)) => {
                            quarantines.insert(id.to_string(), value.clone());
                        }
                        Some(("pipeline", id)) => {
                            pipelines.insert(id.to_string(), value.clone());
                        }
                        Some(("idem", id)) => {
                            idempotency.insert(id.to_string(), value.clone());
                        }
                        Some(("tracelink", id)) => {
                            trace_links.insert(id.to_string(), value.clone());
                        }
                        Some(("staletrace", id)) => {
                            stale_traces.insert(id.to_string());
                        }
                        Some(("session", id)) => {
                            sessions.insert(id.to_string(), value.clone());
                        }
                        Some(("extraction", id)) => {
                            extractions.insert(id.to_string(), value.clone());
                        }
                        Some(("extraction_request", id)) => {
                            extraction_requests.insert(id.to_string(), value.clone());
                        }
                        Some(("summary", id)) => {
                            summaries.insert(id.to_string(), value.clone());
                        }
                        _ => {}
                    }
                }
            }
            cursor = next;
            if cursor.is_none() {
                break;
            }
        }

        Ok(Some(PersistedState {
            items,
            facts,
            procedures,
            blocks,
            evicted,
            pages,
            scope_records,
            turns,
            quarantines,
            pipelines,
            idempotency,
            trace_links,
            stale_traces,
            sequence,
            generation,
            sessions,
            extractions,
            extraction_requests,
            summaries,
            privacy,
            privacy_enabled,
        }))
    }

    // -- outbox event helper --------------------------------------------------

    /// Build an outbox event for a memory mutation.
    pub fn mutation_event(
        operation: &str,
        resource_id: &str,
        revision: u64,
        payload: Value,
    ) -> OutboxEvent {
        OutboxEvent {
            event_id: format!("{}:{resource_id}:{revision}", operation),
            event_type: operation.to_string(),
            event_version: 1,
            aggregate_ref: resource_id.to_string(),
            aggregate_revision: revision,
            payload,
            idempotency_key: None,
        }
    }
}

/// The deserialized state loaded from the metadata port.
#[derive(Debug, Default)]
pub struct PersistedState {
    pub items: BTreeMap<String, Value>,
    pub facts: BTreeMap<String, Value>,
    pub procedures: BTreeMap<String, Value>,
    pub blocks: BTreeMap<String, Value>,
    pub evicted: BTreeMap<String, Value>,
    pub pages: BTreeMap<String, Value>,
    pub scope_records: BTreeMap<String, Value>,
    pub turns: BTreeMap<String, Value>,
    pub quarantines: BTreeMap<String, Value>,
    pub pipelines: BTreeMap<String, Value>,
    pub idempotency: BTreeMap<String, Value>,
    pub trace_links: BTreeMap<String, Value>,
    pub stale_traces: BTreeSet<String>,
    pub sequence: u64,
    pub generation: u64,
    /// Conversation sessions (ADR-064).
    pub sessions: BTreeMap<String, Value>,
    /// Extraction proposals (ADR-065).
    pub extractions: BTreeMap<String, Value>,
    /// Durable extraction requests raised by `memory.session_commit`.
    pub extraction_requests: BTreeMap<String, Value>,
    /// L0/L1 sidecars (ADR-067).
    pub summaries: BTreeMap<String, Value>,
    /// Privacy catalog (ADR-069), stored whole: it is small and versioned.
    pub privacy: Option<Value>,
    /// Whether masking is on.
    pub privacy_enabled: bool,
}

/// Trait for a backend that can save/restore memory service state.
///
/// Implementations wrap a `MetadataPort` (and optionally an `OutboxPort`)
/// and provide the serialization layer between `ServiceState` and storage.
pub trait PersistenceBackend: Send + Sync {
    /// Persist the current state. Returns the number of entries written.
    fn save(&self, state: &PersistedState) -> storage_ports::PortResult<usize>;
    /// Restore state from storage. Returns `None` on first run.
    fn load(&self) -> storage_ports::PortResult<Option<PersistedState>>;
}

/// A concrete backend that uses a `MemoryPersistence` handle.
pub struct MetadataBackend {
    persistence: MemoryPersistence,
    port: std::sync::Arc<dyn MetadataPort>,
}

impl MetadataBackend {
    /// Create a new metadata-backed persistence backend.
    pub fn new(scope: ScopeRef, port: std::sync::Arc<dyn MetadataPort>) -> Self {
        Self {
            persistence: MemoryPersistence::new(scope),
            port,
        }
    }
}

impl PersistenceBackend for MetadataBackend {
    fn save(&self, state: &PersistedState) -> storage_ports::PortResult<usize> {
        self.persistence.save(
            self.port.as_ref(),
            &state.items,
            &state.facts,
            &state.procedures,
            &state.blocks,
            &state.evicted,
            &state.pages,
            &state.scope_records,
            &state.turns,
            &state.quarantines,
            &state.pipelines,
            &state.idempotency,
            &state.trace_links,
            &state.stale_traces,
            state.sequence,
            state.generation,
            &state.sessions,
            &state.extractions,
            &state.extraction_requests,
            &state.summaries,
            state.privacy.as_ref(),
            state.privacy_enabled,
        )
    }

    fn load(&self) -> storage_ports::PortResult<Option<PersistedState>> {
        self.persistence.load(self.port.as_ref())
    }
}

/// An adapter profile descriptor for configuration-driven factory.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterProfileKind {
    /// In-memory only (tests, benchmarks). No persistence.
    Memory,
    /// SQLite file-backed (embedded deployment).
    Sqlite { path: String },
    /// PostgreSQL + Qdrant (production deployment).
    Postgres { url: String, qdrant_url: String },
}

/// Configuration for building a StorageRouter from a profile.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AdapterProfileConfig {
    /// Which backend to use.
    pub kind: AdapterProfileKind,
    /// Tenant/project scope for the memory domain.
    pub tenant_id: String,
    pub project_id: String,
}

impl AdapterProfileConfig {
    /// Validate the configuration before building.
    pub fn validate(&self) -> Result<(), String> {
        if self.tenant_id.trim().is_empty() {
            return Err("tenant_id must be non-empty".into());
        }
        if self.project_id.trim().is_empty() {
            return Err("project_id must be non-empty".into());
        }
        Ok(())
    }

    /// The scope reference for this profile.
    pub fn scope(&self) -> ScopeRef {
        ScopeRef {
            tenant_id: self.tenant_id.clone(),
            project_id: self.project_id.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use storage_ports::testing::InMemoryMetadata;

    #[test]
    fn save_and_load_roundtrip() {
        let port = InMemoryMetadata::new();
        let scope = ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        };
        let persistence = MemoryPersistence::new(scope.clone());

        // Save.
        let items = BTreeMap::from([
            ("item-1".to_string(), Value::String("hello".into())),
            ("item-2".to_string(), Value::Number(42.into())),
        ]);
        let empty = BTreeMap::<String, Value>::new();
        let empty_set = BTreeSet::new();
        let count = persistence
            .save(
                &port, &items, &empty, &empty, &empty, &empty, &empty, &empty, &empty, &empty,
                &empty, &empty, &empty, &empty_set, 5, 3, &empty, &empty, &empty, &empty, None,
                false,
            )
            .unwrap();
        assert_eq!(count, 4); // 2 items + sequence + generation

        // Load.
        let loaded = persistence.load(&port).unwrap().expect("state");
        assert_eq!(loaded.sequence, 5);
        assert_eq!(loaded.generation, 3);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(
            loaded.items.get("item-1").unwrap(),
            &Value::String("hello".into())
        );
    }

    #[test]
    fn load_returns_none_on_first_run() {
        let port = InMemoryMetadata::new();
        let scope = ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        };
        let persistence = MemoryPersistence::new(scope);
        let result = persistence.load(&port).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn adapter_profile_config_validates() {
        let config = AdapterProfileConfig {
            kind: AdapterProfileKind::Memory,
            tenant_id: "tenant-a".into(),
            project_id: "proj-1".into(),
        };
        assert!(config.validate().is_ok());

        let bad = AdapterProfileConfig {
            kind: AdapterProfileKind::Memory,
            tenant_id: "".into(),
            project_id: "proj-1".into(),
        };
        assert!(bad.validate().is_err());
    }
}
