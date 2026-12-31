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
use std::sync::Arc;
use storage_ports::{MetadataPort, OutboxEvent};
use ukma_contracts::ScopeRef;
use ukma_crypto::Cipher;

/// Key prefix for all memory-domain metadata entries.
const KEY_PREFIX: &str = "mem/";

/// Field name of a sealed (encrypted) metadata value (M9-S08-T9).
const SEALED_FIELD: &str = "__ukma_sealed";

/// The persistence handle held by `MemoryService`.
///
/// When `None`, the service operates in pure in-memory mode (tests, benchmarks).
/// When `Some`, every mutation is recorded and a `flush()` persists the state.
pub struct MemoryPersistence {
    scope: ScopeRef,
    /// M9-S08-T9: when present, every value is sealed at the `MetadataPort`
    /// boundary, so a stolen database file is not a stolen memory.
    cipher: Option<Arc<Cipher>>,
}

impl MemoryPersistence {
    /// Create a persistence handle for the given scope.
    pub fn new(scope: ScopeRef) -> Self {
        Self {
            scope,
            cipher: None,
        }
    }

    /// Seal every value written to the port with `cipher` (M9-S08-T9).
    pub fn with_cipher(mut self, cipher: Arc<Cipher>) -> Self {
        self.cipher = Some(cipher);
        self
    }

    /// Whether at-rest sealing is enabled.
    pub fn is_sealed(&self) -> bool {
        self.cipher.is_some()
    }

    /// Associated data binding a ciphertext to its scope, so a value moved to
    /// another tenant/project cannot be opened.
    fn aad(&self) -> String {
        format!("{}:{}", self.scope.tenant_id, self.scope.project_id)
    }

    /// Seal one value for storage. Unsealed passthrough when no cipher is set.
    fn seal(&self, value: &Value) -> storage_ports::PortResult<Value> {
        let Some(cipher) = &self.cipher else {
            return Ok(value.clone());
        };
        let bytes = serde_json::to_vec(value).map_err(|error| {
            storage_ports::StorageError::Internal(format!(
                "cannot serialize a value to seal: {error}"
            ))
        })?;
        let envelope = cipher.seal(&bytes, &self.aad()).map_err(|error| {
            storage_ports::StorageError::Internal(format!("cannot seal a metadata value: {error}"))
        })?;
        Ok(serde_json::json!({ SEALED_FIELD: envelope }))
    }

    /// Open one value read from storage. A sealed value read without a key is a
    /// hard error: failing closed is the only honest option.
    fn open(&self, value: &Value) -> storage_ports::PortResult<Value> {
        let Some(sealed) = value.get(SEALED_FIELD) else {
            return Ok(value.clone());
        };
        let Some(cipher) = &self.cipher else {
            return Err(storage_ports::StorageError::Internal(
                "a sealed value cannot be read without an encryption key".to_string(),
            ));
        };
        let envelope: ukma_crypto::Envelope =
            serde_json::from_value(sealed.clone()).map_err(|error| {
                storage_ports::StorageError::Internal(format!("malformed sealed envelope: {error}"))
            })?;
        let bytes = cipher.open(&envelope, &self.aad()).map_err(|error| {
            storage_ports::StorageError::Internal(format!("cannot open a sealed value: {error}"))
        })?;
        serde_json::from_slice(&bytes).map_err(|error| {
            storage_ports::StorageError::Internal(format!("sealed value is not JSON: {error}"))
        })
    }

    fn put(
        &self,
        port: &dyn MetadataPort,
        key: &str,
        value: &Value,
    ) -> storage_ports::PortResult<()> {
        let sealed = self.seal(value)?;
        port.put_cas(&self.scope, key, sealed, None)?;
        Ok(())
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
    fn review_receipt_key(key: &str) -> String {
        format!("{KEY_PREFIX}reviewreceipt/{key}")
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

    fn skill_key(id: &str) -> String {
        format!("{KEY_PREFIX}skill/{id}")
    }

    fn rule_key(id: &str) -> String {
        format!("{KEY_PREFIX}rule/{id}")
    }
    fn skill_audit_key(id: &str) -> String {
        format!("{KEY_PREFIX}skill_audit/{id}")
    }
    fn gateway_key_key(id: &str) -> String {
        format!("{KEY_PREFIX}gwkey/{id}")
    }
    fn key_sequence_key() -> String {
        format!("{KEY_PREFIX}gwkeyseq")
    }
    fn privacy_key() -> String {
        format!("{KEY_PREFIX}privacy")
    }
    fn privacy_enabled_key() -> String {
        format!("{KEY_PREFIX}privacy_enabled")
    }
    fn privacy_config_key() -> String {
        format!("{KEY_PREFIX}privacy_config")
    }
    fn sequence_key() -> String {
        format!("{KEY_PREFIX}sequence")
    }
    fn generation_key() -> String {
        format!("{KEY_PREFIX}generation")
    }
    // -- state that used to be dropped on restart (2026-12-31) --------------
    fn remembered_key(id: &str) -> String {
        format!("{KEY_PREFIX}remembered/{id}")
    }
    fn acl_key(id: &str) -> String {
        format!("{KEY_PREFIX}acl/{id}")
    }
    fn namespace_key(id: &str) -> String {
        format!("{KEY_PREFIX}namespace/{id}")
    }
    fn peer_grant_key(id: &str) -> String {
        format!("{KEY_PREFIX}peergrant/{id}")
    }
    fn import_key(id: &str) -> String {
        format!("{KEY_PREFIX}import/{id}")
    }
    fn abstract_job_key(id: &str) -> String {
        format!("{KEY_PREFIX}abstractjob/{id}")
    }
    fn live_server_key(id: &str) -> String {
        format!("{KEY_PREFIX}liveserver/{id}")
    }
    fn live_node_key(id: &str) -> String {
        format!("{KEY_PREFIX}livenode/{id}")
    }
    fn live_mount_key(id: &str) -> String {
        format!("{KEY_PREFIX}livemount/{id}")
    }
    fn gateway_upstream_key(id: &str) -> String {
        format!("{KEY_PREFIX}gwupstream/{id}")
    }
    fn gateway_profile_key(id: &str) -> String {
        format!("{KEY_PREFIX}gwprofile/{id}")
    }
    fn upstream_usage_key(id: &str) -> String {
        format!("{KEY_PREFIX}gwusage/{id}")
    }
    fn snapshot_project_key(id: &str) -> String {
        format!("{KEY_PREFIX}snapshotproject/{id}")
    }
    fn recall_policy_key() -> String {
        format!("{KEY_PREFIX}recall_policy")
    }
    fn session_auto_commit_key() -> String {
        format!("{KEY_PREFIX}session_auto_commit")
    }
    fn gateway_catalog_key() -> String {
        format!("{KEY_PREFIX}gw_catalog")
    }
    fn gateway_privacy_config_key() -> String {
        format!("{KEY_PREFIX}gw_privacy_config")
    }
    fn gateway_context_window_key() -> String {
        format!("{KEY_PREFIX}gw_context_window")
    }
    fn gateway_context_etag_key() -> String {
        format!("{KEY_PREFIX}gw_context_etag")
    }
    fn gateway_handovers_key() -> String {
        format!("{KEY_PREFIX}gw_handovers")
    }

    // -- save -----------------------------------------------------------------

    /// Persist the entire service state. Returns the number of entries written.
    pub fn save(
        &self,
        port: &dyn MetadataPort,
        state: &PersistedState,
    ) -> storage_ports::PortResult<usize> {
        let mut count = 0usize;

        for (id, value) in &state.items {
            self.put(port, &Self::item_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.facts {
            self.put(port, &Self::fact_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.procedures {
            self.put(port, &Self::procedure_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.blocks {
            self.put(port, &Self::block_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.evicted {
            self.put(port, &Self::evicted_block_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.pages {
            self.put(port, &Self::page_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.scope_records {
            self.put(port, &Self::scope_record_key(id), value)?;
            count += 1;
        }
        for (key, value) in &state.turns {
            let full_key = Self::turn_key(
                key.split('\0').next().unwrap_or(""),
                key.split('\0').nth(1).unwrap_or(""),
            );
            self.put(port, &full_key, value)?;
            count += 1;
        }
        for (id, value) in &state.quarantines {
            self.put(port, &Self::quarantine_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.pipelines {
            self.put(port, &Self::pipeline_key(id), value)?;
            count += 1;
        }
        for (key, value) in &state.idempotency {
            self.put(port, &Self::idempotency_key(key), value)?;
            count += 1;
        }
        for (key, value) in &state.review_receipts {
            self.put(port, &Self::review_receipt_key(key), value)?;
            count += 1;
        }
        for (id, value) in &state.trace_links {
            self.put(port, &Self::trace_link_key(id), value)?;
            count += 1;
        }
        for trace_id in &state.stale_traces {
            self.put(port, &Self::stale_trace_key(trace_id), &Value::Bool(true))?;
            count += 1;
        }

        for (id, value) in &state.sessions {
            self.put(port, &Self::session_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.extractions {
            self.put(port, &Self::extraction_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.extraction_requests {
            self.put(port, &Self::extraction_request_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.summaries {
            self.put(port, &Self::summary_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.skills {
            self.put(port, &Self::skill_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.rules {
            self.put(port, &Self::rule_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.skill_audit_log {
            self.put(port, &Self::skill_audit_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.gateway_keys {
            self.put(port, &Self::gateway_key_key(id), value)?;
            count += 1;
        }
        // State that used to be dropped on restart (2026-12-31 inventory):
        // every canonical map below is written and read back, so a restart
        // no longer loses ACLs, namespaces, remembered records, live nodes,
        // gateway registries, snapshots or the two policies.
        for (id, value) in &state.remembered {
            self.put(port, &Self::remembered_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.acl {
            self.put(port, &Self::acl_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.namespaces {
            self.put(port, &Self::namespace_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.peer_grants {
            self.put(port, &Self::peer_grant_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.imports {
            self.put(port, &Self::import_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.abstract_jobs {
            self.put(port, &Self::abstract_job_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.live_servers {
            self.put(port, &Self::live_server_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.live_nodes {
            self.put(port, &Self::live_node_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.live_mounts {
            self.put(port, &Self::live_mount_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.gateway_upstreams {
            self.put(port, &Self::gateway_upstream_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.gateway_profiles {
            self.put(port, &Self::gateway_profile_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.upstream_usage {
            self.put(port, &Self::upstream_usage_key(id), value)?;
            count += 1;
        }
        for (id, value) in &state.snapshot_projects {
            self.put(port, &Self::snapshot_project_key(id), value)?;
            count += 1;
        }
        if let Some(value) = state.recall_policy.as_ref() {
            self.put(port, &Self::recall_policy_key(), value)?;
            count += 1;
        }
        if let Some(value) = state.session_auto_commit_policy.as_ref() {
            self.put(port, &Self::session_auto_commit_key(), value)?;
            count += 1;
        }
        if let Some(value) = state.gateway_catalog.as_ref() {
            self.put(port, &Self::gateway_catalog_key(), value)?;
            count += 1;
        }
        if let Some(value) = state.gateway_privacy_config.as_ref() {
            self.put(port, &Self::gateway_privacy_config_key(), value)?;
            count += 1;
        }
        if let Some(window) = state.gateway_context_window {
            self.put(
                port,
                &Self::gateway_context_window_key(),
                &Value::from(window),
            )?;
            count += 1;
        }
        if let Some(etag) = state.gateway_context_etag.as_ref() {
            self.put(
                port,
                &Self::gateway_context_etag_key(),
                &Value::String(etag.clone()),
            )?;
            count += 1;
        }
        if !state.gateway_handovers.is_empty() {
            self.put(
                port,
                &Self::gateway_handovers_key(),
                &Value::Array(state.gateway_handovers.clone()),
            )?;
            count += 1;
        }
        self.put(
            port,
            &Self::key_sequence_key(),
            &Value::from(state.key_sequence),
        )?;
        count += 1;
        if let Some(value) = state.privacy.as_ref() {
            self.put(port, &Self::privacy_key(), value)?;
            count += 1;
        }
        // The activation flag is only written once masking has been used: a
        // deployment that never touches the privacy surface should not gain a
        // key it does not need.
        if state.privacy_enabled || state.privacy.is_some() {
            self.put(
                port,
                &Self::privacy_enabled_key(),
                &Value::Bool(state.privacy_enabled),
            )?;
            count += 1;
        }
        if let Some(value) = state.privacy_config.as_ref() {
            self.put(port, &Self::privacy_config_key(), value)?;
            count += 1;
        }

        // Sequence and generation counters.
        self.put(port, &Self::sequence_key(), &Value::from(state.sequence))?;
        count += 1;
        self.put(
            port,
            &Self::generation_key(),
            &Value::from(state.generation),
        )?;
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
        let privacy = match port.get(&self.scope, &Self::privacy_key())? {
            Some(entry) => Some(self.open(&entry.value)?),
            None => None,
        };
        let privacy_enabled = match port.get(&self.scope, &Self::privacy_enabled_key())? {
            Some(entry) => self.open(&entry.value)?.as_bool().unwrap_or(false),
            None => false,
        };
        let privacy_config = match port.get(&self.scope, &Self::privacy_config_key())? {
            Some(entry) => Some(self.open(&entry.value)?),
            None => None,
        };
        // The scalar state added by the 2026-12-31 inventory (see `save`).
        let recall_policy = match port.get(&self.scope, &Self::recall_policy_key())? {
            Some(entry) => Some(self.open(&entry.value)?),
            None => None,
        };
        let session_auto_commit_policy =
            match port.get(&self.scope, &Self::session_auto_commit_key())? {
                Some(entry) => Some(self.open(&entry.value)?),
                None => None,
            };
        let gateway_catalog = match port.get(&self.scope, &Self::gateway_catalog_key())? {
            Some(entry) => Some(self.open(&entry.value)?),
            None => None,
        };
        let gateway_privacy_config =
            match port.get(&self.scope, &Self::gateway_privacy_config_key())? {
                Some(entry) => Some(self.open(&entry.value)?),
                None => None,
            };
        let gateway_context_window =
            match port.get(&self.scope, &Self::gateway_context_window_key())? {
                Some(entry) => self
                    .open(&entry.value)?
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok()),
                None => None,
            };
        let gateway_context_etag = match port.get(&self.scope, &Self::gateway_context_etag_key())? {
            Some(entry) => self.open(&entry.value)?.as_str().map(str::to_string),
            None => None,
        };
        let gateway_handovers = match port.get(&self.scope, &Self::gateway_handovers_key())? {
            Some(entry) => self
                .open(&entry.value)?
                .as_array()
                .cloned()
                .unwrap_or_default(),
            None => Vec::new(),
        };

        // Check if any data exists.
        let (entries, _) = port.list(&self.scope, KEY_PREFIX, 1, None)?;
        if entries.is_empty() {
            return Ok(None);
        }

        // Load sequence and generation.
        let sequence = match port.get(&self.scope, &Self::sequence_key())? {
            Some(entry) => self.open(&entry.value)?.as_u64().unwrap_or(0),
            None => 0,
        };
        let generation = match port.get(&self.scope, &Self::generation_key())? {
            Some(entry) => self.open(&entry.value)?.as_u64().unwrap_or(0),
            None => 0,
        };
        // The gateway key sequence (ADR-103). A store written before this
        // field loads as 0: the first issue after an upgrade continues from
        // there, and an id collision with a retired key is impossible because
        // retired keys are not re-issued (the sequence only advances).
        let key_sequence = match port.get(&self.scope, &Self::key_sequence_key())? {
            Some(entry) => self.open(&entry.value)?.as_u64().unwrap_or(0),
            None => 0,
        };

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
        let mut review_receipts = BTreeMap::new();
        let mut trace_links = BTreeMap::new();
        let mut stale_traces = BTreeSet::new();
        let mut sessions = BTreeMap::new();
        let mut extractions = BTreeMap::new();
        let mut extraction_requests = BTreeMap::new();
        let mut summaries = BTreeMap::new();
        let mut skills = BTreeMap::new();
        let mut rules = BTreeMap::new();
        let mut skill_audit_log = BTreeMap::new();
        let mut gateway_keys = BTreeMap::new();
        let mut remembered = BTreeMap::new();
        let mut acl = BTreeMap::new();
        let mut namespaces = BTreeMap::new();
        let mut peer_grants = BTreeMap::new();
        let mut imports = BTreeMap::new();
        let mut abstract_jobs = BTreeMap::new();
        let mut live_servers = BTreeMap::new();
        let mut live_nodes = BTreeMap::new();
        let mut live_mounts = BTreeMap::new();
        let mut gateway_upstreams = BTreeMap::new();
        let mut gateway_profiles = BTreeMap::new();
        let mut upstream_usage = BTreeMap::new();
        let mut snapshot_projects = BTreeMap::new();

        let mut cursor: Option<String> = None;
        loop {
            let (batch, next) = port.list(&self.scope, KEY_PREFIX, 500, cursor.as_deref())?;
            for entry in &batch {
                let key = &entry.key;
                let value = self.open(&entry.value)?;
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
                        Some(("reviewreceipt", id)) => {
                            review_receipts.insert(id.to_string(), value.clone());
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
                        Some(("skill", id)) => {
                            skills.insert(id.to_string(), value.clone());
                        }
                        Some(("rule", id)) => {
                            rules.insert(id.to_string(), value.clone());
                        }
                        Some(("skill_audit", id)) => {
                            skill_audit_log.insert(id.to_string(), value.clone());
                        }
                        Some(("gwkey", id)) => {
                            gateway_keys.insert(id.to_string(), value.clone());
                        }
                        Some(("remembered", id)) => {
                            remembered.insert(id.to_string(), value.clone());
                        }
                        Some(("acl", id)) => {
                            acl.insert(id.to_string(), value.clone());
                        }
                        Some(("namespace", id)) => {
                            namespaces.insert(id.to_string(), value.clone());
                        }
                        Some(("peergrant", id)) => {
                            peer_grants.insert(id.to_string(), value.clone());
                        }
                        Some(("import", id)) => {
                            imports.insert(id.to_string(), value.clone());
                        }
                        Some(("abstractjob", id)) => {
                            abstract_jobs.insert(id.to_string(), value.clone());
                        }
                        Some(("liveserver", id)) => {
                            live_servers.insert(id.to_string(), value.clone());
                        }
                        Some(("livenode", id)) => {
                            live_nodes.insert(id.to_string(), value.clone());
                        }
                        Some(("livemount", id)) => {
                            live_mounts.insert(id.to_string(), value.clone());
                        }
                        Some(("gwupstream", id)) => {
                            gateway_upstreams.insert(id.to_string(), value.clone());
                        }
                        Some(("gwprofile", id)) => {
                            gateway_profiles.insert(id.to_string(), value.clone());
                        }
                        Some(("gwusage", id)) => {
                            upstream_usage.insert(id.to_string(), value.clone());
                        }
                        Some(("snapshotproject", id)) => {
                            snapshot_projects.insert(id.to_string(), value.clone());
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
            review_receipts,
            trace_links,
            stale_traces,
            sequence,
            generation,
            sessions,
            extractions,
            extraction_requests,
            summaries,
            skills,
            rules,
            skill_audit_log,
            gateway_keys,
            key_sequence,
            privacy,
            privacy_enabled,
            privacy_config,
            remembered,
            acl,
            namespaces,
            peer_grants,
            imports,
            abstract_jobs,
            live_servers,
            live_nodes,
            live_mounts,
            gateway_upstreams,
            gateway_profiles,
            upstream_usage,
            snapshot_projects,
            recall_policy,
            session_auto_commit_policy,
            gateway_catalog,
            gateway_privacy_config,
            gateway_context_window,
            gateway_context_etag,
            gateway_handovers,
        }))
    }

    // -- outbox event helper --------------------------------------------------

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the outbox-event constructor for memory mutations; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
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
    /// Stored review receipts for idempotent replay of
    /// `memory.review_extraction`, keyed by idempotency key.
    pub review_receipts: BTreeMap<String, Value>,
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
    /// Skill artifacts (ADR-072).
    pub skills: BTreeMap<String, Value>,
    /// Compiled rules (ADR-072).
    pub rules: BTreeMap<String, Value>,
    /// Skill change history (Phase 12 S11, ADR-110), keyed by skill name;
    /// the value is the append-only entry array.
    pub skill_audit_log: BTreeMap<String, Value>,
    /// Gateway keys (Phase 12 S03, ADR-103), keyed by the storage key. The
    /// secret is already sealed at issue (INV-18); the whole record is
    /// sealed again at the metadata boundary like every other value.
    /// Additive field: a store written before this field loads as empty.
    pub gateway_keys: BTreeMap<String, Value>,
    /// The gateway key identifier sequence (continues across restarts so a
    /// restarted process never re-issues `gk-000000` over a retired id).
    pub key_sequence: u64,
    /// Whether masking is on.
    pub privacy_enabled: bool,
    /// Masking policy (M9-S08-T7).
    pub privacy_config: Option<Value>,
    /// `memory.remember` records (W-2.9).
    pub remembered: BTreeMap<String, Value>,
    /// Per-namespace ACLs (W-2.11).
    pub acl: BTreeMap<String, Value>,
    /// Writable `ukma://` namespace resources (ADR-080).
    pub namespaces: BTreeMap<String, Value>,
    /// Peer grants (ADR-097).
    pub peer_grants: BTreeMap<String, Value>,
    /// Import provenance (ADR-098).
    pub imports: BTreeMap<String, Value>,
    /// `memory.namespace.*` abstract-generation jobs (MAPI-38).
    pub abstract_jobs: BTreeMap<String, Value>,
    /// Seeded external live MCP servers (ADR-081).
    pub live_servers: BTreeMap<String, Value>,
    /// Registered live context nodes (ADR-081).
    pub live_nodes: BTreeMap<String, Value>,
    /// Mounted live tools (ADR-081).
    pub live_mounts: BTreeMap<String, Value>,
    /// Gateway upstream registry (ADR-101).
    pub gateway_upstreams: BTreeMap<String, Value>,
    /// Gateway context profiles (ADR-102).
    pub gateway_profiles: BTreeMap<String, Value>,
    /// Per-upstream usage (ADR-102).
    pub upstream_usage: BTreeMap<String, Value>,
    /// Snapshot domain (ADR-105/106).
    pub snapshot_projects: BTreeMap<String, Value>,
    /// The recall policy (W-2.8).
    pub recall_policy: Option<Value>,
    /// The session auto-commit policy (W-2.10).
    pub session_auto_commit_policy: Option<Value>,
    /// Gateway capture privacy catalog (ADR-103).
    pub gateway_catalog: Option<Value>,
    /// Gateway capture privacy configuration (ADR-103).
    pub gateway_privacy_config: Option<Value>,
    /// The gateway context window (CAPI-60), when it was ever set.
    pub gateway_context_window: Option<u32>,
    /// The gateway context etag (optimistic-concurrency token).
    pub gateway_context_etag: Option<String>,
    /// Handover notes recorded by `gateway.new_context` (CAPI-60).
    pub gateway_handovers: Vec<Value>,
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

    /// Seal every persisted value at the metadata boundary (M9-S08-T9).
    pub fn with_cipher(mut self, cipher: std::sync::Arc<Cipher>) -> Self {
        self.persistence = self.persistence.with_cipher(cipher);
        self
    }

    /// Whether at-rest sealing is enabled.
    pub fn is_sealed(&self) -> bool {
        self.persistence.is_sealed()
    }
}

impl PersistenceBackend for MetadataBackend {
    fn save(&self, state: &PersistedState) -> storage_ports::PortResult<usize> {
        self.persistence.save(self.port.as_ref(), state)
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
    /// Embedded JSON canonical store (single-host deployment: one authoritative
    /// writer, no cross-process safety). The reduced profile tier — it serves
    /// Metadata/Outbox/FullText/Vector canonically and Graph via a
    /// development-grade file store, so the build asserts the four canonical
    /// ports and does not assert Graph readiness (the graph store is not
    /// canonical-grade; the warnings say so).
    Embedded { path: String },
    /// PostgreSQL + Qdrant (production deployment).
    Postgres { url: String, qdrant_url: String },
    /// MySQL canonical store (profile C's SQL alternative: Metadata + Outbox;
    /// the derived projections stay with PostgreSQL/Qdrant or the SQLite
    /// file, and the capability declaration says so).
    Mysql { url: String },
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
        let state = PersistedState {
            items,
            sequence: 5,
            generation: 3,
            ..PersistedState::default()
        };
        let count = persistence.save(&port, &state).unwrap();
        // 2 items + sequence + generation + the gateway key sequence counter
        // (written unconditionally, like the other two counters).
        assert_eq!(count, 5);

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

    fn test_scope() -> ScopeRef {
        ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    #[test]
    fn mc_crypto_t9_sealed_values_roundtrip_and_never_land_in_plaintext() {
        let port = InMemoryMetadata::new();
        let scope = test_scope();
        let cipher =
            Arc::new(Cipher::new("k1", &"11".repeat(ukma_crypto::KEY_LEN)).expect("cipher"));
        let persistence = MemoryPersistence::new(scope.clone()).with_cipher(cipher);
        let state = PersistedState {
            items: BTreeMap::from([("item-1".to_string(), Value::String("secret-value".into()))]),
            sequence: 7,
            generation: 3,
            ..PersistedState::default()
        };
        persistence.save(&port, &state).expect("saved");

        // A direct read of the port shows a sealed envelope, not plaintext.
        let raw = port
            .get(&scope, "mem/item/item-1")
            .expect("read")
            .expect("present");
        assert!(raw.value.get(SEALED_FIELD).is_some());
        assert!(!raw.value.to_string().contains("secret-value"));

        let loaded = persistence.load(&port).expect("load").expect("state");
        assert_eq!(
            loaded.items.get("item-1"),
            Some(&Value::String("secret-value".into()))
        );
        assert_eq!(loaded.sequence, 7);
        assert_eq!(loaded.generation, 3);
    }

    #[test]
    fn mc_crypto_t9_a_sealed_value_without_a_key_fails_closed() {
        let port = InMemoryMetadata::new();
        let scope = test_scope();
        let cipher =
            Arc::new(Cipher::new("k1", &"22".repeat(ukma_crypto::KEY_LEN)).expect("cipher"));
        let sealed = MemoryPersistence::new(scope.clone()).with_cipher(cipher);
        sealed
            .save(
                &port,
                &PersistedState {
                    sequence: 1,
                    ..PersistedState::default()
                },
            )
            .expect("saved");

        // Reading without the key is an error, never a silent plaintext read.
        let plain = MemoryPersistence::new(scope);
        assert!(plain.load(&port).is_err());
    }

    #[test]
    fn mc_crypto_t9_a_value_moved_to_another_scope_does_not_open() {
        let port = InMemoryMetadata::new();
        let scope = test_scope();
        let cipher =
            Arc::new(Cipher::new("k1", &"33".repeat(ukma_crypto::KEY_LEN)).expect("cipher"));
        MemoryPersistence::new(scope.clone())
            .with_cipher(Arc::clone(&cipher))
            .save(
                &port,
                &PersistedState {
                    sequence: 1,
                    ..PersistedState::default()
                },
            )
            .expect("saved");
        // Same key, different scope: the other scope cannot see the records at
        // all, and the ciphertext's associated data would also refuse to open if
        // it were copied across. Either way, no plaintext is returned.
        let other = ScopeRef {
            tenant_id: "t2".into(),
            ..scope
        };
        let moved = MemoryPersistence::new(other).with_cipher(cipher);
        match moved.load(&port) {
            Ok(None) | Err(_) => {}
            Ok(Some(state)) => panic!("another scope must not read sealed values: {state:?}"),
        }
    }
}
