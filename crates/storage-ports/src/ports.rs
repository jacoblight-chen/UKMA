//! The five non-graph storage ports (§6.2) plus the graph port re-export.
//!
//! Every port is scope-keyed (`tenant_id`/`project_id` at minimum), is
//! interior-mutable (`&self`) so adapters can be shared behind `Arc<dyn _>`,
//! and MUST report capability gaps instead of degrading silently.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ukma_contracts::ScopeRef;

use crate::error::{PortResult, StorageError};

/// The graph port is the S1 `GraphStore` contract — one contract, one name
/// (ADR-022). `graph_engine::GraphStore` is what adapters implement.
pub use graph_engine::GraphStore as GraphPort;

/// Reject scopes that cannot isolate data.
pub fn validate_scope(scope: &ScopeRef) -> PortResult<()> {
    if scope.tenant_id.trim().is_empty() {
        return Err(StorageError::InvalidArgument {
            field: "tenant_id",
            reason: "must be non-empty".into(),
        });
    }
    if scope.project_id.trim().is_empty() {
        return Err(StorageError::InvalidArgument {
            field: "project_id",
            reason: "must be non-empty".into(),
        });
    }
    Ok(())
}

/// The canonical scope bucket key: every [`ScopeRef`] field, in fixed order,
/// joined with the ASCII unit separator (U+001F).
///
/// Every adapter keys its rows/buckets by this string, so all six dimensions
/// of the scope isolate data and every profile (A/B/C) agrees on what "same
/// scope" means: two records that differ only in `workspace_id`, `agent_id`
/// or `session_id` must never share a bucket.
pub fn scope_key(scope: &ScopeRef) -> String {
    let field = |value: &Option<String>| value.clone().unwrap_or_default();
    format!(
        "{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
        scope.tenant_id,
        scope.project_id,
        field(&scope.repo_id),
        field(&scope.workspace_id),
        field(&scope.agent_id),
        field(&scope.session_id),
    )
}

/// The inverse of [`scope_key`]: an empty component is `None`. `None` when
/// the key does not carry exactly six components (a key in an older format),
/// so a caller can skip a row it cannot attribute rather than guess a scope.
pub fn scope_from_key(key: &str) -> Option<ScopeRef> {
    let mut parts = key.split('\x1f');
    let tenant_id = parts.next()?.to_string();
    let project_id = parts.next()?.to_string();
    let mut rest = Vec::with_capacity(4);
    for _ in 0..4 {
        rest.push(parts.next()?);
    }
    if parts.next().is_some() {
        return None;
    }
    let opt = |value: &str| {
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    };
    Some(ScopeRef {
        tenant_id,
        project_id,
        repo_id: opt(rest[0]),
        workspace_id: opt(rest[1]),
        agent_id: opt(rest[2]),
        session_id: opt(rest[3]),
    })
}

/// The canonical storage key of a tenant/project-only scope.
///
/// The graph store's `ScopeKey` (tenant + project, no optional dimensions)
/// keys its rows with this form — the six-component [`scope_key`] with the
/// four optional dimensions empty — so a graph row and a canonical row of the
/// same tenant/project share one key shape, and a scope purge that deletes by
/// [`scope_key`] reaches the graph projections too (RM-B5 / RM-C3).
pub fn tenant_project_scope_key(tenant_id: &str, project_id: &str) -> String {
    scope_key(&ScopeRef {
        tenant_id: tenant_id.to_string(),
        project_id: project_id.to_string(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    })
}

/// Rewrite a legacy three-component scope key to the canonical six-component
/// form.
///
/// Before the six-field `ScopeRef` the adapters keyed rows by
/// `tenant ␟ project ␟ repo`; those rows are still on disk after an upgrade
/// and would answer under a bucket nobody reads. `None` means the key is
/// already canonical (or is not a scope key at all) — the caller leaves it
/// alone rather than guessing.
pub fn rekey_legacy_scope_key(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('\x1f').collect();
    if parts.len() != 3 {
        return None;
    }
    Some(format!(
        "{}\x1f{}\x1f{}\x1f\x1f\x1f",
        parts[0], parts[1], parts[2]
    ))
}

/// Rewrite a legacy two-component `tenant ␟ project` key (the graph port's
/// old key) to the canonical six-component form.
///
/// `None` when the key is not a two-component key, so a caller can leave an
/// already-canonical row alone.
pub fn rekey_legacy_tenant_project_key(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('\x1f').collect();
    if parts.len() != 2 {
        return None;
    }
    Some(format!("{}\x1f{}\x1f\x1f\x1f\x1f", parts[0], parts[1]))
}

// ---------------------------------------------------------------------------
// Artifact port — immutable, content-addressed, tamper-evident (§6.2, §30)
// ---------------------------------------------------------------------------

/// Retention policy of a stored artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    /// Retained until explicitly deleted by policy.
    KeepForever,
    /// Retained until the given RFC3339 instant.
    ExpireAt(String),
}

/// Metadata of a stored artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    /// `sha256:<hex>` content address (§31.3 `Hash`).
    pub hash: String,
    /// Declared media type.
    pub media_type: String,
    /// Exact byte length.
    pub byte_len: u64,
    /// Retention policy.
    pub retention: Retention,
}

/// Immutable artifact storage.
pub trait ArtifactPort: Send + Sync {
    /// Store bytes; identical bytes always map to the same hash (idempotent).
    fn put_immutable(
        &self,
        scope: &ScopeRef,
        bytes: &[u8],
        media_type: &str,
        retention: Retention,
    ) -> PortResult<ArtifactRecord>;

    /// Read bytes back by content address.
    fn get(&self, scope: &ScopeRef, hash: &str) -> PortResult<Vec<u8>>;

    /// Recompute the hash and compare (tamper detection).
    fn verify(&self, scope: &ScopeRef, hash: &str) -> PortResult<bool>;

    /// Whether the artifact exists in scope.
    fn exists(&self, scope: &ScopeRef, hash: &str) -> PortResult<bool>;
}

// ---------------------------------------------------------------------------
// Metadata port — CAS, manifests, single-writer fencing (§6.2, §40.5)
// ---------------------------------------------------------------------------

/// One versioned metadata record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataEntry {
    /// Logical key inside the scope.
    pub key: String,
    /// Monotonic revision (starts at 1).
    pub revision: u64,
    /// Opaque ETag of this revision.
    pub etag: String,
    /// Stored JSON value.
    pub value: serde_json::Value,
}

/// Authoritative metadata store; also owns generation manifests.
pub trait MetadataPort: Send + Sync {
    /// Compare-and-swap write.
    ///
    /// `expected_revision = Some(n)` requires the current revision to be `n`
    /// (`ETAG_MISMATCH` otherwise, including when the key does not exist).
    /// `expected_revision = None` means "no precondition": it creates the key at
    /// revision 1 or bumps an existing key by one.
    fn put_cas(
        &self,
        scope: &ScopeRef,
        key: &str,
        value: serde_json::Value,
        expected_revision: Option<u64>,
    ) -> PortResult<MetadataEntry>;

    /// Read one record.
    fn get(&self, scope: &ScopeRef, key: &str) -> PortResult<Option<MetadataEntry>>;

    /// List records by key prefix, stable order `(key asc)`, cursor-bound paging.
    fn list(
        &self,
        scope: &ScopeRef,
        prefix: &str,
        limit: usize,
        cursor: Option<&str>,
    ) -> PortResult<(Vec<MetadataEntry>, Option<String>)>;

    /// Atomically point a manifest name at a generation (§36.3).
    fn put_manifest(&self, scope: &ScopeRef, name: &str, generation: &str) -> PortResult<()>;

    /// Read the currently published generation for a manifest name.
    fn get_manifest(&self, scope: &ScopeRef, name: &str) -> PortResult<Option<String>>;

    /// Acquire/renew the single-writer fencing token of one aggregate (§40.5).
    /// A different live token for the same aggregate is rejected.
    fn acquire_writer(&self, scope: &ScopeRef, aggregate: &str, token: &str) -> PortResult<()>;
}

// ---------------------------------------------------------------------------
// Full-text port — fielded search, analyzer-versioned (§6.2, §24.2)
// ---------------------------------------------------------------------------

/// One indexed document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullTextDoc {
    /// Logical document id.
    pub id: String,
    /// Source revision this document was built from.
    pub revision: String,
    /// Field name -> text.
    pub fields: BTreeMap<String, String>,
}

/// One search hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FullTextHit {
    /// Document id.
    pub id: String,
    /// BM25 score (raw; never compared across analyzers, §24.2).
    pub score: f64,
    /// Source revision of the hit.
    pub revision: String,
}

/// Full-text index.
///
/// An `analyzer` is a versioned **index namespace**: two analyzer ids keep two
/// separate indexes, and a document indexed under `unicode-lower-v1` is
/// invisible to `cjk-bigram-v1` (§24.2). Adapters that tokenise in-process
/// also segment CJK text (a run of ideographs contributes its character
/// bigrams), so a substring query matches inside Chinese/Japanese text rather
/// than never matching a whole-run token.
pub trait FullTextPort: Send + Sync {
    /// Index or replace a document under a specific analyzer version.
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()>;

    /// Remove a document.
    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()>;

    /// Fielded search; deterministic ordering `(score desc, id asc)`.
    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<FullTextHit>>;

    /// Analyzer versions this adapter can serve.
    fn analyzers(&self) -> Vec<String>;
}

// ---------------------------------------------------------------------------
// Outbox port — durable at-least-once with per-consumer dedup (§6.2, §40.6)
// ---------------------------------------------------------------------------

/// One durable event awaiting projection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutboxEvent {
    /// Globally unique event id (dedup key).
    pub event_id: String,
    /// Registered event type (§40.6).
    pub event_type: String,
    /// Event schema version.
    pub event_version: u32,
    /// Aggregate this event belongs to.
    pub aggregate_ref: String,
    /// Aggregate revision after the change.
    pub aggregate_revision: u64,
    /// Closed payload (§40.6: never raw sensitive content).
    pub payload: serde_json::Value,
    /// Idempotency key of the originating operation.
    pub idempotency_key: Option<String>,
}

/// Durable outbox.
pub trait OutboxPort: Send + Sync {
    /// Enqueue; replaying the same `event_id` is a no-op.
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> PortResult<()>;

    /// Pending events for a consumer, ordered by insertion. Events already
    /// acked by this consumer are excluded, so delivery is at-least-once with
    /// `(event_id, consumer)` dedup. Events dead-lettered by this consumer are
    /// excluded as well: a poison event is never offered again (the
    /// `dead_letters` list is the record of it).
    fn pending(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        limit: usize,
    ) -> PortResult<Vec<OutboxEvent>>;

    /// Acknowledge successful projection by one consumer.
    fn ack(&self, scope: &ScopeRef, consumer: &str, event_id: &str) -> PortResult<()>;

    /// Move an event to the dead-letter list for a consumer.
    fn dead_letter(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        event_id: &str,
        reason: &str,
    ) -> PortResult<()>;

    /// Dead-lettered event ids for a consumer.
    fn dead_letters(&self, scope: &ScopeRef, consumer: &str) -> PortResult<Vec<String>>;
}

// ---------------------------------------------------------------------------
// Vector port — profile-isolated ANN (§6.2, §25.2, DB-004)
// ---------------------------------------------------------------------------

/// Distance metric of a vector space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// Cosine similarity.
    Cosine,
    /// Dot product.
    Dot,
    /// Euclidean distance (lower is closer).
    L2,
}

/// Embedding profile identity; vectors are only comparable inside one profile
/// (PROP-07).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingProfile {
    /// Stable profile id.
    pub profile_id: String,
    /// Model identity.
    pub model_id: String,
    /// Model revision.
    pub model_revision: String,
    /// Vector dimension.
    pub dimension: usize,
    /// Metric.
    pub metric: Metric,
    /// Normalization policy (e.g. `l2`).
    pub normalization: String,
}

/// One stored vector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorItem {
    /// Logical item id.
    pub id: String,
    /// Source revision.
    pub revision: String,
    /// Dense vector; length MUST equal the profile dimension.
    pub vector: Vec<f32>,
    /// Metadata used for filtering.
    pub metadata: BTreeMap<String, String>,
}

/// One vector hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorHit {
    /// Item id.
    pub id: String,
    /// Similarity score (higher is better for cosine/dot).
    pub score: f64,
    /// Source revision.
    pub revision: String,
}

/// Vector index.
pub trait VectorPort: Send + Sync {
    /// Number of physical shards this adapter separates vectors into (FC-D1).
    ///
    /// The default `1` is the honest declaration of a single-collection
    /// adapter. An adapter that physically partitions vectors (per-language
    /// collections, partitioned tables, shard-routed clusters) overrides this
    /// with its real count; the storage router refuses a deployment that
    /// requires more shards than the adapter declares. The declaration is a
    /// probe fact about the adapter, never a configuration claim.
    fn shard_count(&self) -> usize {
        1
    }

    /// Register a profile in scope; re-declaring the same id is idempotent.
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()>;

    /// Look up a declared profile.
    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>>;

    /// Upsert vectors; a dimension/metric mismatch is `MODEL_PROFILE_MISMATCH`.
    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()>;

    /// Delete one vector.
    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()>;

    /// k-NN search inside a single profile, optionally metadata-filtered.
    /// An undeclared profile is `MODEL_PROFILE_MISMATCH`, never an empty
    /// success: "no such profile" and "no vectors" must not look alike.
    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>>;
}
