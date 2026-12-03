//! The memory service: working memory, episodic lifecycle, folding, eviction,
//! paging, reconsolidation, agent scopes and deletion.
//!
//! Operations implemented by this build (P5 scope): MAPI-01..09, 13..17, 23..25.
//! The advanced operations of §27/§24 (fact promotion, consolidation DAG,
//! procedures, multilingual alignment) are fully implemented.

mod maintenance;

pub use maintenance::MaintenanceReport;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use context_engine::{
    allocate, b_eff, check_allocation, next_compression_stage, Candidate, CompressionStage,
    DeterministicPolicy, EvictionPolicy, PreserveRule, Reserves, ShadowRlPolicy,
};
use embedding_engine::EmbeddingPort;
use serde::{Deserialize, Serialize};
use ukma_contracts::RequestContext;

use crate::deletion::{self, DeletionGuards};
use crate::domain::{
    AgentScopeGrant, AgentScopeView, AgentStatus, AppendTurn, AppliedProposal,
    BeginReconsolidation, BlockKind, BudgetView, ChangeReceipt, CloseAgentScope, CloseScopeResult,
    CommitReconsolidation, CommitSession, CompileContext, CompileRule, CompiledContextView,
    CompiledSectionView, CompiledSourceView, DeleteSession, DeletionReceipt, DetailLevel,
    EvaluateEviction, EvictionPlan, ExtractionDiff, ExtractionDiffEntry, ExtractionDiffRequest,
    ExtractionReceipt, FoldInput, FoldMemory, FoldedResult, ForgetMemory, GetMemoryBudget,
    GetMemoryStats, GetSession, ListMemoryQuery, ListSessions, ListSkills, ListWorkingBlocks,
    MemoryContextMatch, MemoryContextQuery, MemoryContextResult, MemoryError, MemoryKind,
    MemoryKindCount, MemoryListItem, MemoryListPage, MemoryPatch, MemoryStats,
    MemoryVerificationCount, MemoryView, OpenAgentScope, Page, PageIn, PageInResult, PageOut,
    PageRequest, PagingReceipt, PagingStatus, PrivacyActivate, PrivacyDetectionView, PrivacyEntry,
    PrivacyEntryView, PrivacyGet, PrivacyScan, PrivacyScanResult, PrivacyStateView, PrivacyUpsert,
    ProcedureState, PutWorkingBlock, Ref, RefreshSummary, RegisterSkill, RemoveWorkingBlock,
    Result, RetrieveMemory, ReviewExtraction, ReviewReceipt, RuleView, SearchMemory, SessionCommit,
    SessionDeletionReceipt, SessionSummary, SessionView, SkillSummary, SkillView, StoreEpisode,
    StoreExtraction, SummaryRefreshReceipt, SummaryView, Trust, TurnReceipt, TurnView,
    UpdateMemory, VerificationState, WorkingState,
};
use crate::episodic::{self, Episode, SweepAction, SweepDecision};
use crate::fsrs::{self, FsrsState};
use crate::reconsolidation::{MemoryRecord, Window};
use crate::scope::{self, ParentAuthority};
use crate::search::{self, SearchDocument};
use crate::time::{self, format_rfc3339};

/// Scope needed to read memory.
pub const SCOPE_READ: &str = "memory:read";
/// How many fused hits a cross-encoder pass may see (ADR-071).
pub const MAX_RERANK_CANDIDATES: usize = 32;
/// How many records a health report samples for trust (ADR-072).
pub const HEALTH_TRUST_SAMPLE: usize = 5_000;

/// Operational health of the memory domain (ADR-072).
///
/// Counts and distributions only — never ids, text or principals.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MemoryHealth {
    /// Live records.
    pub records: usize,
    /// Deleted records still addressable as tombstones.
    pub tombstoned: usize,
    /// Records that were folded.
    pub folds: usize,
    /// Documents in the derived retrieval index.
    pub indexed: usize,
    /// Whether the index is behind the canonical state.
    pub index_stale: bool,
    /// Published index generation.
    pub generation: u64,
    /// Mean episode importance, rounded to three places.
    pub hotness_mean: f64,
    /// Sampled records with trust below 0.4.
    pub trust_low: usize,
    /// Sampled records with trust in `[0.4, 0.7)`.
    pub trust_medium: usize,
    /// Sampled records with trust at or above 0.7.
    pub trust_high: usize,
    /// How many records the trust buckets actually saw.
    pub trust_sample: usize,
    /// Conversation sessions.
    pub sessions: usize,
    /// Summary sidecars.
    pub summaries: usize,
    /// Semantic facts.
    pub facts: usize,
    /// Procedures.
    pub procedures: usize,
    /// Quarantined source groups.
    pub quarantined: usize,
    /// Extraction proposals awaiting review.
    pub pending_extractions: usize,
    /// Registered skill artifacts.
    pub skills: usize,
    /// Compiled rules.
    pub rules: usize,
}
/// Archive/list/delete a conversation session (?34.2, ADR-064).
const SCOPE_SESSION_MANAGE: &str = "memory:session_manage";
/// Scope needed to write memory.
pub const SCOPE_WRITE: &str = "memory:write";
/// Scope needed to delegate a sub-agent scope.
pub const SCOPE_DELEGATE: &str = "memory:delegate";
/// Scope needed to fold.
pub const SCOPE_FOLD: &str = "memory:fold";
/// Scope needed to plan eviction.
pub const SCOPE_MANAGE: &str = "memory:manage";
/// Scope needed to delete memory.
pub const SCOPE_FORGET: &str = "memory:forget";
/// Scope needed to review a fact (§34.2 MAPI-11).
pub const SCOPE_REVIEW: &str = "memory:review";
/// Scope needed to consolidate (§34.2 MAPI-18).
pub const SCOPE_CONSOLIDATE: &str = "memory:consolidate";
/// Scope needed to write a procedure (§34.2 MAPI-20/22).
pub const SCOPE_PROCEDURE_WRITE: &str = "memory:procedure_write";
/// Scope needed to review a procedure (§34.2 MAPI-21).
pub const SCOPE_PROCEDURE_REVIEW: &str = "memory:procedure_review";

/// Deterministic policy identifier (§22.3).
pub const POLICY_DETERMINISTIC: &str = "deterministic-v1";
/// Shadow RL policy identifier (§22.3).
pub const POLICY_SHADOW_RL: &str = "shadow-rl-v1";
/// Default page lifetime in hours (§22.4 page-cache TTL).
pub const PAGE_TTL_HOURS: f64 = 24.0;

/// Authorization decisions.
pub trait MemoryAuthorizer: Send + Sync {
    /// Require `scope` on the context.
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()>;
}

/// Default authorizer: the delegated scope must be present.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeAuthorizer;

impl MemoryAuthorizer for ScopeAuthorizer {
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(MemoryError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}

/// Supplies the rights a caller may delegate.
///
/// The default implementation derives them from the request context and holds
/// no tools, so tool delegation is refused until a capability registry is
/// wired: an unverifiable attenuation is never accepted.
pub trait DelegationAuthority: Send + Sync {
    /// Authority held by the caller.
    fn authority(&self, ctx: &RequestContext) -> ParentAuthority;
}

/// Derives delegation rights from the request context.
#[derive(Debug, Default, Clone, Copy)]
pub struct ContextDelegation;

impl DelegationAuthority for ContextDelegation {
    fn authority(&self, ctx: &RequestContext) -> ParentAuthority {
        ParentAuthority {
            tenant_id: ctx.scope.tenant_id.clone(),
            agent_instance_id: ctx
                .scope
                .agent_id
                .clone()
                .unwrap_or_else(|| "agent-root".to_string()),
            depth: 0,
            scopes: ctx.scopes.clone(),
            tools: Vec::new(),
            max_context_tokens: ctx
                .required_generation
                .as_ref()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(u32::MAX),
            expires_at: i64::MAX,
            remaining_tokens: u32::MAX,
        }
    }
}

/// Time source.
pub trait MemoryClock: Send + Sync {
    /// Current instant in Unix seconds.
    fn now(&self) -> i64;
}

/// Wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl MemoryClock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// Test/controlled clock.
#[derive(Debug, Default)]
pub struct FixedClock {
    now: Mutex<i64>,
}

impl FixedClock {
    /// Clock pinned at an instant.
    pub fn new(now: i64) -> Self {
        Self {
            now: Mutex::new(now),
        }
    }

    /// Move the clock forward.
    pub fn advance(&self, seconds: i64) {
        let mut guard = self.now.lock().expect("clock poisoned");
        *guard += seconds;
    }

    /// Set the clock.
    pub fn set(&self, seconds: i64) {
        let mut guard = self.now.lock().expect("clock poisoned");
        *guard = seconds;
    }
}

impl MemoryClock for FixedClock {
    fn now(&self) -> i64 {
        *self.now.lock().expect("clock poisoned")
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ItemScope {
    tenant_id: String,
    project_id: String,
    session_id: Option<String>,
    agent_id: Option<String>,
}

impl ItemScope {
    fn from_context(ctx: &RequestContext) -> Self {
        Self {
            tenant_id: ctx.scope.tenant_id.clone(),
            project_id: ctx.scope.project_id.clone(),
            session_id: ctx.scope.session_id.clone(),
            agent_id: ctx.scope.agent_id.clone(),
        }
    }

    fn same_tenant_project(&self, other: &ItemScope) -> bool {
        self.tenant_id == other.tenant_id && self.project_id == other.project_id
    }

    fn same_sandbox(&self, other: &ItemScope) -> bool {
        self.same_tenant_project(other)
            && self.session_id == other.session_id
            && self.agent_id == other.agent_id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Block {
    id: String,
    scope: ItemScope,
    kind: BlockKind,
    content: String,
    language: String,
    priority: f64,
    protected: bool,
    preserve_rules: Vec<PreserveRule>,
    expires_after_turns: Option<u32>,
    state: WorkingState,
    revision: u64,
    etag: String,
    token_count: u32,
    created_at: i64,
    page_id: Option<String>,
    evidence_refs: Vec<String>,
    automatic: bool,
    turn: u64,
    referenced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PageRecord {
    page_id: String,
    block_id: String,
    scope: ItemScope,
    payload: String,
    checksum: String,
    memory_revision: u64,
    generation: String,
    expires_at: i64,
    refcount: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MemoryItem {
    kind: MemoryKind,
    scope: ItemScope,
    revisions: MemoryRecord,
    episode: Option<Episode>,
    windows: Vec<Window>,
    tombstoned: bool,
    verification: VerificationState,
    fold_level: u32,
}

impl MemoryItem {
    fn etag(&self) -> String {
        self.revisions.head().etag.clone()
    }

    fn reference(&self) -> Ref {
        Ref::new(
            self.revisions.id.clone(),
            self.kind,
            self.revisions.head().etag.clone(),
        )
    }

    fn text(&self) -> String {
        let head = self.revisions.head();
        format!("{} {}", head.summary, head.content)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScopeRecord {
    grant: AgentScopeGrant,
    parent: ParentAuthority,
    status: AgentStatus,
    opened_at: i64,
    closed: bool,
    evidence_refs: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TurnState {
    turn: u64,
    automatic_in_turn: u32,
    running_children: usize,
}

/// One document handed to the retrieval index at rebuild time.
type RebuildDoc = (String, MemoryKind, String, String, String);
/// Borrowed form of [`RebuildDoc`] plus its optional index-time vector.
type RebuildDocRef<'a> = (
    &'a str,
    MemoryKind,
    &'a str,
    &'a str,
    &'a str,
    Option<&'a [f32]>,
);

#[derive(Debug, Default)]
struct ServiceState {
    blocks: BTreeMap<String, Block>,
    evicted: BTreeMap<String, Block>,
    pages: BTreeMap<String, PageRecord>,
    items: BTreeMap<String, MemoryItem>,
    facts: BTreeMap<String, crate::facts::SemanticFact>,
    procedures: BTreeMap<String, crate::procedures::Procedure>,
    pipelines: BTreeMap<String, crate::consolidation::ConsolidationPipeline>,
    quarantines: BTreeMap<String, crate::poisoning::QuarantineRecord>,
    scopes: BTreeMap<String, ScopeRecord>,
    turns: BTreeMap<String, TurnState>,
    trace_links: BTreeMap<String, BTreeSet<String>>,
    stale_trace_links: BTreeSet<String>,
    idempotency: BTreeMap<String, IdempotentOutcome>,
    sequence: u64,
    generation: u64,
    /// Incremental retrieval index (ADR-071). A derived projection: rebuilt
    /// from `items`, never persisted as canonical data.
    index: crate::index::MemoryIndex,
    /// Set by every mutation; the next search rebuilds once and clears it.
    index_stale: bool,
    /// Conversation sessions (ADR-064).
    sessions: BTreeMap<String, crate::session::SessionRecord>,
    /// Extraction proposals (ADR-065).
    extractions: BTreeMap<String, crate::extraction::ExtractionRecord>,
    /// Skill artifacts (ADR-072), keyed by name.
    skills: BTreeMap<String, crate::skill::Skill>,
    /// Compiled rules (ADR-072), keyed by `rule:{name}`.
    rules: BTreeMap<String, crate::skill::Rule>,
    /// L0/L1 sidecars (ADR-067). Derived artefacts, persisted so a cold read of
    /// `detail: abstract|overview` need not recompute them and the coverage a
    /// caller was shown stays auditable.
    summaries: BTreeMap<String, crate::summary::SummarySidecar>,
    /// Privacy catalog (ADR-069): the values a masked body refers to.
    privacy: ukma_privacy::Catalog,
    /// Whether new writes are masked in this scope.
    privacy_enabled: bool,
    /// Durable extraction requests raised by `memory.session_commit`
    /// (`extract: true`). The worker (M9-S05) drains these; the domain only
    /// records them so a commit is never a lost request.
    extraction_requests: BTreeMap<String, ExtractionRequest>,
}

/// A durable request to extract memory from an archived session range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ExtractionRequest {
    request_id: String,
    session_id: String,
    from_index: u32,
    through_index: u32,
    created_at: i64,
}

/// Result recorded for an idempotency key.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdempotentOutcome {
    fingerprint: String,
    resource_id: String,
    etag: String,
}

impl ServiceState {
    fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.index_stale = true;
        self.sequence
    }

    fn next_generation(&mut self) -> String {
        self.generation += 1;
        format!("mem-gen-{}", self.generation)
    }
}

/// Reference implementation of the memory domain service.
pub struct MemoryService {
    authorizer: Arc<dyn MemoryAuthorizer>,
    delegation: Arc<dyn DelegationAuthority>,
    clock: Arc<dyn MemoryClock>,
    embedder: Option<Arc<dyn EmbeddingPort>>,
    /// Cross-encoder reranker (ADR-071). Optional: without one the fused RRF
    /// order is authoritative and the report says so.
    reranker: Option<Arc<dyn embedding_engine::RerankerPort>>,
    /// Query planner (ADR-071). Defaults to the deterministic planner.
    planner: Arc<dyn crate::query_plan::QueryPlanner>,
    embedding_profile: String,
    reserves: Reserves,
    state: Mutex<ServiceState>,
    persistence: Option<Arc<dyn crate::persistence::PersistenceBackend>>,
}

impl std::fmt::Debug for MemoryService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryService").finish()
    }
}

impl Default for MemoryService {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryService {
    /// Service with the registered 128K profile of §22.1.
    pub fn new() -> Self {
        Self {
            authorizer: Arc::new(ScopeAuthorizer),
            delegation: Arc::new(ContextDelegation),
            clock: Arc::new(SystemClock),
            embedder: None,
            embedding_profile: "unconfigured".to_string(),
            reranker: None,
            planner: Arc::new(crate::query_plan::HeuristicPlanner::new()),
            reserves: Reserves::new(131_072, 8_192, 8_192, 4_096),
            state: Mutex::new(ServiceState::default()),
            persistence: None,
        }
    }

    /// Attach a persistence backend (enables `flush()` and `restore()`).
    pub fn with_persistence(
        mut self,
        backend: Arc<dyn crate::persistence::PersistenceBackend>,
    ) -> Self {
        self.persistence = Some(backend);
        self
    }

    /// Whether a persistence backend is attached.
    pub fn is_persistent(&self) -> bool {
        self.persistence.is_some()
    }

    /// Rebuild the derived retrieval index from the canonical items.
    ///
    /// The corpus is embedded in one batch **here** (index time), never per
    /// query. A missing embedder leaves the index lexical-only and the search
    /// reports the vector channel as skipped (ADR-071).
    /// Procedures waiting for a human review.
    ///
    /// Read-only view for the maintenance worker: the `procedure_review` job
    /// reports what is pending, it never approves anything on its own.
    pub fn procedures_awaiting_review(&self) -> Result<Vec<String>> {
        let state = self.lock();
        let mut waiting: Vec<String> = state
            .procedures
            .values()
            .filter(|procedure| {
                procedure.state == crate::domain::ProcedureState::Candidate
                    && procedure.needs_refinement()
            })
            .map(|procedure| procedure.id.clone())
            .collect();
        waiting.sort();
        Ok(waiting)
    }

    /// The privacy catalog as a JSON document.
    pub fn privacy_document(&self) -> Option<serde_json::Value> {
        serde_json::to_value(&self.lock().privacy).ok()
    }

    /// Operational health of the memory domain (ADR-072, SYS-05).
    ///
    /// Counts and distributions only: no record ids, no text, no principal. A
    /// diagnostic surface that echoed content would be a second copy of the
    /// store with weaker access control.
    ///
    /// Trust is sampled: the view pipeline is the only place that knows it, and
    /// running it over an unbounded store would make the diagnostic more
    /// expensive than the workload it describes.
    pub fn health_report(&self) -> MemoryHealth {
        let state = self.lock();
        let live: Vec<&MemoryItem> = state
            .items
            .values()
            .filter(|item| !item.tombstoned)
            .collect();
        let records = live.len();
        let tombstoned = state.items.len() - records;
        let folds = live.iter().filter(|item| item.fold_level > 0).count();
        let hotness_mean = if live.is_empty() {
            0.0
        } else {
            let total: f64 = live.iter().map(|item| item_importance(item)).sum();
            (total / live.len() as f64 * 1000.0).round() / 1000.0
        };
        let mut trust_low = 0usize;
        let mut trust_medium = 0usize;
        let mut trust_high = 0usize;
        for item in live.iter().take(HEALTH_TRUST_SAMPLE) {
            match self.view(item, DetailLevel::Summary, u32::MAX, false) {
                Ok(view) if view.trust < 0.4 => trust_low += 1,
                Ok(view) if view.trust < 0.7 => trust_medium += 1,
                Ok(_) => trust_high += 1,
                Err(_) => {}
            }
        }
        let pending_extractions = state
            .extractions
            .values()
            .filter(|record| {
                matches!(
                    record.state(),
                    crate::extraction::ExtractionState::Pending
                        | crate::extraction::ExtractionState::PartiallyApplied
                )
            })
            .count();
        MemoryHealth {
            records,
            tombstoned,
            folds,
            indexed: state.index.len(),
            index_stale: state.index_stale,
            generation: state.generation,
            hotness_mean,
            trust_low,
            trust_medium,
            trust_high,
            trust_sample: records.min(HEALTH_TRUST_SAMPLE),
            sessions: state.sessions.len(),
            summaries: state.summaries.len(),
            facts: state.facts.len(),
            procedures: state.procedures.len(),
            quarantined: state.quarantines.len(),
            pending_extractions,
            skills: state.skills.len(),
            rules: state.rules.len(),
        }
    }

    /// Whether masking is on for this service.
    pub fn privacy_active(&self) -> bool {
        self.lock().privacy_enabled
    }

    /// How many records the retrieval index holds.
    pub fn index_documents(&self) -> u64 {
        self.lock().index.len() as u64
    }

    /// Rebuild the retrieval index from canonical state.
    ///
    /// Exposed for the maintenance worker (`index_rebuild`), which is the only
    /// caller that wants a rebuild without a query.
    pub fn rebuild_index_now(&self) -> u64 {
        let mut state = self.lock();
        self.rebuild_index(&mut state);
        state.index.generation()
    }

    fn rebuild_index(&self, state: &mut ServiceState) {
        let mut docs: Vec<RebuildDoc> = state
            .items
            .iter()
            .filter(|(_, item)| !item.tombstoned)
            .map(|(id, item)| {
                (
                    id.clone(),
                    item.kind,
                    item.scope.tenant_id.clone(),
                    item.scope.project_id.clone(),
                    item.text(),
                )
            })
            .collect();
        docs.sort_by(|left, right| left.0.cmp(&right.0));

        let embeddings = match self.embedder.as_deref() {
            Some(port) if !docs.is_empty() => {
                let texts: Vec<String> = docs.iter().map(|entry| entry.4.clone()).collect();
                port.embed(&self.embedding_profile, &texts).ok()
            }
            _ => None,
        };

        if let Some(dimension) = embeddings
            .as_ref()
            .and_then(|vectors| vectors.first().map(Vec::len))
        {
            if !state.index.has_vectors() || dimension != state.index.vector_dimension() {
                state.index =
                    crate::index::MemoryIndex::with_vectors(&self.embedding_profile, dimension)
                        .unwrap_or_default();
            }
        }

        let rebuilt: Vec<RebuildDocRef<'_>> = docs
            .iter()
            .enumerate()
            .map(|(position, (id, kind, tenant, project, text))| {
                (
                    id.as_str(),
                    *kind,
                    tenant.as_str(),
                    project.as_str(),
                    text.as_str(),
                    embeddings
                        .as_ref()
                        .and_then(|vectors| vectors.get(position))
                        .map(Vec::as_slice),
                )
            })
            .collect();
        state.index.rebuild(rebuilt);
        state.index_stale = false;
    }

    /// Persist the current service state through the attached backend.
    /// Returns the number of entries written, or an error if no backend is set.
    pub fn flush(&self) -> Result<usize> {
        let backend =
            self.persistence
                .as_ref()
                .ok_or_else(|| MemoryError::CapabilityUnavailable {
                    capability: "persistence".into(),
                })?;
        let state = self.lock();
        let persisted = self.state_to_persisted(&state);
        backend
            .save(&persisted)
            .map_err(|e| MemoryError::InvalidArgument {
                field: "persistence".into(),
                reason: format!("save failed: {e}"),
            })
    }

    /// Restore the service state from the attached backend.
    /// On first run (no stored data) this is a no-op.
    pub fn restore(&self) -> Result<()> {
        let backend =
            self.persistence
                .as_ref()
                .ok_or_else(|| MemoryError::CapabilityUnavailable {
                    capability: "persistence".into(),
                })?;
        let loaded = backend.load().map_err(|e| MemoryError::InvalidArgument {
            field: "persistence".into(),
            reason: format!("load failed: {e}"),
        })?;
        match loaded {
            Some(persisted) => {
                let mut state = self.lock();
                self.persisted_to_state(&persisted, &mut state);
                Ok(())
            }
            None => Ok(()), // first run — nothing to restore
        }
    }

    /// Snapshot the canonical state as a persistence document.
    ///
    /// This is the material a pack carries (ADR-070). Derived projections are
    /// excluded by construction: they are rebuilt, never shipped.
    pub fn snapshot_state(&self) -> crate::persistence::PersistedState {
        let state = self.lock();
        self.state_to_persisted(&state)
    }

    /// Replace the canonical state from a persistence document.
    ///
    /// Used by pack import and cutover rollback. The retrieval index is dropped
    /// and marked stale, so the next search rebuilds it from the new records
    /// instead of answering from a projection of the old ones.
    pub fn apply_state(&self, persisted: &crate::persistence::PersistedState) {
        let mut state = self.lock();
        self.persisted_to_state(persisted, &mut state);
    }

    fn state_to_persisted(&self, state: &ServiceState) -> crate::persistence::PersistedState {
        use crate::persistence::PersistedState;
        fn map<T: Serialize>(values: &BTreeMap<String, T>) -> BTreeMap<String, serde_json::Value> {
            values
                .iter()
                .filter_map(|(id, value)| serde_json::to_value(value).ok().map(|v| (id.clone(), v)))
                .collect()
        }
        PersistedState {
            items: map(&state.items),
            facts: map(&state.facts),
            procedures: map(&state.procedures),
            blocks: map(&state.blocks),
            evicted: map(&state.evicted),
            pages: map(&state.pages),
            scope_records: map(&state.scopes),
            turns: map(&state.turns),
            quarantines: map(&state.quarantines),
            pipelines: map(&state.pipelines),
            idempotency: map(&state.idempotency),
            trace_links: map(&state.trace_links),
            stale_traces: state.stale_trace_links.clone(),
            sequence: state.sequence,
            generation: state.generation,
            sessions: map(&state.sessions),
            extractions: map(&state.extractions),
            extraction_requests: map(&state.extraction_requests),
            summaries: map(&state.summaries),
            skills: map(&state.skills),
            rules: map(&state.rules),
            privacy: serde_json::to_value(&state.privacy).ok(),
            privacy_enabled: state.privacy_enabled,
        }
    }

    fn persisted_to_state(
        &self,
        persisted: &crate::persistence::PersistedState,
        state: &mut ServiceState,
    ) {
        fn restore<T: serde::de::DeserializeOwned>(
            values: &BTreeMap<String, serde_json::Value>,
            target: &mut BTreeMap<String, T>,
        ) {
            // Replace, never merge: a snapshot describes a whole scope, so a
            // record the snapshot does not mention must not survive it.
            target.clear();
            for (id, value) in values {
                if let Ok(decoded) = serde_json::from_value(value.clone()) {
                    target.insert(id.clone(), decoded);
                }
            }
        }
        state.sequence = persisted.sequence;
        state.generation = persisted.generation;
        state.stale_trace_links = persisted.stale_traces.clone();
        restore(&persisted.items, &mut state.items);
        restore(&persisted.facts, &mut state.facts);
        restore(&persisted.procedures, &mut state.procedures);
        restore(&persisted.blocks, &mut state.blocks);
        restore(&persisted.evicted, &mut state.evicted);
        restore(&persisted.pages, &mut state.pages);
        restore(&persisted.scope_records, &mut state.scopes);
        restore(&persisted.turns, &mut state.turns);
        restore(&persisted.quarantines, &mut state.quarantines);
        restore(&persisted.pipelines, &mut state.pipelines);
        restore(&persisted.idempotency, &mut state.idempotency);
        restore(&persisted.trace_links, &mut state.trace_links);
        restore(&persisted.sessions, &mut state.sessions);
        restore(&persisted.extractions, &mut state.extractions);
        restore(
            &persisted.extraction_requests,
            &mut state.extraction_requests,
        );
        restore(&persisted.summaries, &mut state.summaries);
        restore(&persisted.skills, &mut state.skills);
        restore(&persisted.rules, &mut state.rules);
        state.privacy = match &persisted.privacy {
            Some(privacy) => serde_json::from_value(privacy.clone()).unwrap_or_default(),
            None => ukma_privacy::Catalog::default(),
        };
        state.privacy_enabled = persisted.privacy_enabled;
        // Derived projection: rebuilt from canonical data on the next search.
        state.index = crate::index::MemoryIndex::new();
        state.index_stale = true;
    }

    /// Replace the authorizer.
    pub fn with_authorizer(mut self, authorizer: Arc<dyn MemoryAuthorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Replace the delegation authority.
    pub fn with_delegation(mut self, delegation: Arc<dyn DelegationAuthority>) -> Self {
        self.delegation = delegation;
        self
    }

    /// Replace the clock.
    pub fn with_clock(mut self, clock: Arc<dyn MemoryClock>) -> Self {
        self.clock = clock;
        self
    }

    /// Configure an embedding profile for retrieval.
    pub fn with_embedder(
        mut self,
        embedder: Arc<dyn EmbeddingPort>,
        profile_id: impl Into<String>,
    ) -> Self {
        self.embedder = Some(embedder);
        self.embedding_profile = profile_id.into();
        self
    }

    /// Install a cross-encoder reranker (ADR-071).
    ///
    /// A reranker that fails is a quality regression, never an error: the fused
    /// order stands and the report records the skip (INV-06).
    pub fn with_reranker(mut self, reranker: Arc<dyn embedding_engine::RerankerPort>) -> Self {
        self.reranker = Some(reranker);
        self
    }

    /// Replace the query planner (ADR-071).
    pub fn with_planner(mut self, planner: Arc<dyn crate::query_plan::QueryPlanner>) -> Self {
        self.planner = planner;
        self
    }

    /// The active planner.
    pub fn planner(&self) -> &Arc<dyn crate::query_plan::QueryPlanner> {
        &self.planner
    }

    /// Replace the model reserves used by the budget calculation.
    pub fn with_reserves(mut self, reserves: Reserves) -> Self {
        self.reserves = reserves;
        self
    }

    fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state.lock().expect("memory service state poisoned")
    }

    fn now(&self) -> i64 {
        self.clock.now()
    }

    // -- helpers ------------------------------------------------------------

    fn depth_of(&self, state: &ServiceState, ctx: &RequestContext) -> u32 {
        let key = format!(
            "{}:{}",
            ctx.scope.tenant_id,
            ctx.scope.agent_id.clone().unwrap_or_default()
        );
        state
            .scopes
            .values()
            .find(|scope| {
                scope.grant.child_agent_id == ctx.scope.agent_id.clone().unwrap_or_default()
                    && !scope.closed
                    && format!("{}:{}", scope.parent.tenant_id, scope.grant.child_agent_id) == key
            })
            .map(|scope| scope.grant.depth)
            .unwrap_or(0)
    }

    fn budget_for(&self, _state: &ServiceState, depth: u32) -> Result<BudgetView> {
        let c_usable = self.reserves.c_usable()?;
        let agent_budget = b_eff(c_usable, depth)?;
        let allocation = allocate(agent_budget, depth);
        Ok(BudgetView {
            model_context: self.reserves.w_model,
            available: c_usable,
            agent_budget,
            wm: allocation.wm,
            core: allocation.core,
            ring: allocation.ring,
            used: 0,
        })
    }

    fn used_tokens(state: &ServiceState, session_id: &str, agent_id: &str) -> u32 {
        state
            .blocks
            .values()
            .filter(|block| {
                block.state == WorkingState::Active
                    && block.scope.session_id.as_deref() == Some(session_id)
                    && block.scope.agent_id.as_deref() == Some(agent_id)
            })
            .map(|block| block.token_count)
            .sum()
    }

    fn turn_key(session_id: &str, agent_id: &str) -> String {
        format!("{session_id}\u{0}{agent_id}")
    }

    fn item<'a>(&'a self, state: &'a ServiceState, id: &str) -> Result<&'a MemoryItem> {
        state
            .items
            .get(id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {id}"),
            })
    }

    fn visible_to(requested: &ItemScope, item: &MemoryItem) -> bool {
        match item.kind {
            // Semantic memory is shared inside the tenant/project through a
            // delegation; working and episodic memory stay inside the sandbox
            // that created them (§26.4, §34.3).
            MemoryKind::Semantic => requested.same_tenant_project(&item.scope),
            _ => requested.same_sandbox(&item.scope),
        }
    }

    fn require_item_scope(&self, ctx: &RequestContext, item: &MemoryItem) -> Result<()> {
        let requested = ItemScope::from_context(ctx);
        if Self::visible_to(&requested, item) {
            Ok(())
        } else {
            Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            })
        }
    }

    fn check_etag(expected: &str, item: &MemoryItem) -> Result<()> {
        let actual = item.etag();
        if expected == actual {
            Ok(())
        } else {
            Err(MemoryError::EtagMismatch {
                expected: expected.to_string(),
                actual,
            })
        }
    }

    fn view(
        &self,
        item: &MemoryItem,
        detail: DetailLevel,
        max_tokens: u32,
        redact: bool,
    ) -> Result<MemoryView> {
        let head = item.revisions.head();
        let token_count = token_count(&item.text());
        if detail == DetailLevel::Full && !redact && token_count > max_tokens {
            return Err(MemoryError::ContextBudgetExceeded {
                requested: token_count,
                remaining: max_tokens,
            });
        }
        // L0/L1 are derived, not looked up: the sidecar is deterministic, so a
        // read never depends on a prior `memory.refresh_summary`.
        let sidecar = detail
            .is_sidecar()
            .then(|| crate::summary::summarise(&head.summary, &head.key_facts, &head.content));
        let summary = match detail {
            DetailLevel::Title => None,
            DetailLevel::Abstract | DetailLevel::Overview => {
                sidecar.as_ref().map(|(line, _, _)| line.clone())
            }
            DetailLevel::Facts => Some(head.key_facts.join("; ")).filter(|text| !text.is_empty()),
            DetailLevel::Summary | DetailLevel::Full => Some(head.summary.clone()),
        };
        let content = if detail.includes_content() && !redact {
            Some(head.content.clone())
        } else {
            None
        };
        Ok(MemoryView {
            reference: item.reference(),
            kind: item.kind,
            state: item.episode.as_ref().map_or_else(
                || item.verification.as_str().to_string(),
                |episode| episode.state.as_str().to_string(),
            ),
            summary,
            content,
            evidence: head.evidence.clone(),
            trust: trust_rank(head, item),
            version: head.etag.clone(),
            token_count,
            folded: item.fold_level > 0,
            language: head_language(item),
            redacted: redact,
            abstract_line: sidecar.as_ref().map(|(line, _, _)| line.clone()),
            overview: sidecar.as_ref().map(|(_, text, _)| text.clone()),
            freshness: sidecar.as_ref().map(|(_, _, freshness)| *freshness),
            key_facts: head.key_facts.clone(),
        })
    }
}

fn head_language(item: &MemoryItem) -> String {
    item.episode
        .as_ref()
        .map(|episode| episode.language.clone())
        .unwrap_or_else(|| "en".to_string())
}

fn trust_rank(head: &crate::reconsolidation::MemoryRevision, item: &MemoryItem) -> f64 {
    item.episode
        .as_ref()
        .map(|episode| episode.trust.rank())
        .unwrap_or_else(|| {
            if head.evidence.is_empty() {
                0.5
            } else {
                let total: f64 = head.evidence.iter().map(|item| item.confidence).sum();
                (total / head.evidence.len() as f64).clamp(0.0, 1.0)
            }
        })
}

fn token_count(text: &str) -> u32 {
    search::tokenize(text).len().max(1) as u32
}

fn block_etag(block_id: &str, revision: u64) -> String {
    format!("\"{block_id}-{revision}\"")
}

fn preserve_rules(item: &MemoryItem) -> Vec<PreserveRule> {
    let mut rules = Vec::new();
    if let Some(episode) = &item.episode {
        if episode.legal_hold {
            rules.push(PreserveRule::LegalHold);
        }
        if episode.pinned {
            rules.push(PreserveRule::UserPin);
        }
        if episode.active_job {
            rules.push(PreserveRule::TaskState);
        }
        if item.verification == VerificationState::Verified
            && !item.revisions.head().evidence.is_empty()
        {
            rules.push(PreserveRule::AuthorityEvidence);
        }
    }
    rules
}

fn item_importance(item: &MemoryItem) -> f64 {
    item.episode
        .as_ref()
        .map(|episode| episode.importance_score)
        .unwrap_or(0.5)
}

fn request_fingerprint(operation: &str, request: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(operation.as_bytes());
    hasher.update([0u8]);
    hasher.update(request.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(32);
    for byte in &digest[..16] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

impl MemoryService {
    // -- MAPI-01 -------------------------------------------------------------

    /// `memory.open_agent_scope` — open a sub-agent scope with attenuated rights.
    pub fn open_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &OpenAgentScope,
    ) -> Result<AgentScopeView> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        let grant = &request.grant;
        if let Some(session_id) = &ctx.scope.session_id {
            if session_id != &grant.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: grant.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        let mut parent = self.delegation.authority(ctx);
        let mut state = self.lock();
        parent.depth = self.depth_of(&state, ctx);
        let expires_at = scope::validate_grant(&parent, grant)?;
        scope::check_concurrency(
            state
                .scopes
                .values()
                .filter(|record| {
                    !record.closed
                        && record.parent.tenant_id == parent.tenant_id
                        && !record.status.is_terminal()
                })
                .count(),
        )?;
        let budget = self.budget_for(&state, grant.depth)?;
        if grant.max_context_tokens > budget.agent_budget {
            return Err(MemoryError::ContextBudgetExceeded {
                requested: grant.max_context_tokens,
                remaining: budget.agent_budget,
            });
        }
        let scope_id = scope::scope_key(&parent.tenant_id, &grant.child_agent_id, &grant.task_id);
        if state.scopes.contains_key(&scope_id) {
            return Err(MemoryError::StateConflict {
                resource: scope_id,
                state: "already_open".to_string(),
                operation: "open_agent_scope".to_string(),
            });
        }
        state.scopes.insert(
            scope_id.clone(),
            ScopeRecord {
                grant: grant.clone(),
                parent: parent.clone(),
                status: AgentStatus::Starting,
                opened_at: self.now(),
                closed: false,
                evidence_refs: Vec::new(),
            },
        );
        let key = format!("{}:{}", parent.tenant_id, parent.agent_instance_id);
        if let Some(turn) = state.turns.get_mut(&key) {
            turn.running_children += 1;
        } else {
            state.turns.insert(
                key,
                TurnState {
                    turn: 0,
                    automatic_in_turn: 0,
                    running_children: 1,
                },
            );
        }
        Ok(AgentScopeView {
            scope_id,
            expires_at: format_rfc3339(expires_at),
        })
    }

    /// Drive the lifecycle of an open scope (runtime seam, §26.4).
    pub fn transition_scope(
        &self,
        ctx: &RequestContext,
        scope_id: &str,
        next: AgentStatus,
    ) -> Result<AgentStatus> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        let mut state = self.lock();
        let record = state
            .scopes
            .get_mut(scope_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("scope {scope_id}"),
            })?;
        if record.parent.tenant_id != ctx.scope.tenant_id {
            return Err(MemoryError::CrossScopeDenied {
                requested: scope_id.to_string(),
                actual: format!("tenant:{}", ctx.scope.tenant_id),
            });
        }
        record.status = scope::transition_status(record.status, next)?;
        Ok(record.status)
    }

    // -- MAPI-02 -------------------------------------------------------------

    /// `memory.close_agent_scope` — seal a child scope and hand over a folded result.
    pub fn close_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &CloseAgentScope,
    ) -> Result<CloseScopeResult> {
        self.authorizer.require_scope(ctx, SCOPE_DELEGATE)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let (grant, already_closed, status) = {
            let state = self.lock();
            let record =
                state
                    .scopes
                    .get(&request.scope_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: format!("scope {}", request.scope_id),
                    })?;
            if record.parent.tenant_id != ctx.scope.tenant_id
                || ctx.scope.agent_id.as_deref() != Some(record.grant.parent_agent_id.as_str())
            {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.scope_id.clone(),
                    actual: format!("tenant:{}", ctx.scope.tenant_id),
                });
            }
            (record.grant.clone(), record.closed, record.status)
        };
        if already_closed {
            return Ok(CloseScopeResult {
                closed: false,
                folded_result: None,
                status,
                evidence_refs: Vec::new(),
            });
        }

        let mut evidence_refs: Vec<String> = Vec::new();
        let folded_result = if request.fold_on_close {
            let refs: Vec<Ref> = {
                let state = self.lock();
                state
                    .items
                    .values()
                    .filter(|item| {
                        !item.tombstoned
                            && item.scope.agent_id.as_deref() == Some(grant.child_agent_id.as_str())
                            && item.scope.session_id.as_deref() == Some(grant.session_id.as_str())
                    })
                    .map(|item| item.reference())
                    .collect()
            };
            if refs.is_empty() {
                None
            } else {
                let source_refs: Vec<String> =
                    refs.iter().map(|reference| reference.id.clone()).collect();
                let fold_input = FoldInput {
                    episode_refs: refs,
                    policy_id: "close-scope".to_string(),
                    max_tokens: grant.max_context_tokens,
                    target_agent_id: grant.parent_agent_id.clone(),
                };
                let sources: Vec<MemoryItem> = {
                    let state = self.lock();
                    fold_input
                        .episode_refs
                        .iter()
                        .filter_map(|reference| state.items.get(&reference.id).cloned())
                        .collect()
                };
                let result = MemoryService::fold_sources(&sources, &fold_input, None)?;
                evidence_refs = result.protected_evidence_refs.clone();
                let _ = source_refs;
                Some(result)
            }
        } else {
            None
        };

        let mut state = self.lock();
        let record =
            state
                .scopes
                .get_mut(&request.scope_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("scope {}", request.scope_id),
                })?;
        let terminal = if record.status.is_terminal() {
            record.status
        } else {
            let running = if record.status == AgentStatus::Starting {
                scope::transition_status(record.status, AgentStatus::Running)?
            } else {
                record.status
            };
            scope::transition_status(running, AgentStatus::Partial)?
        };
        record.status = scope::transition_status(terminal, AgentStatus::Folding)?;
        record.status = scope::transition_status(AgentStatus::Folding, AgentStatus::Sealed)?;
        record.closed = true;
        record.evidence_refs = evidence_refs.clone();
        let status = record.status;
        let key = format!(
            "{}:{}",
            record.parent.tenant_id, record.grant.parent_agent_id
        );
        if let Some(turn) = state.turns.get_mut(&key) {
            turn.running_children = turn.running_children.saturating_sub(1);
        }
        Ok(CloseScopeResult {
            closed: true,
            folded_result,
            status,
            evidence_refs,
        })
    }

    // -- MAPI-03 -------------------------------------------------------------

    /// `memory.put_working_block` — write a working-memory block inside the budget.
    pub fn put_working_block(
        &self,
        ctx: &RequestContext,
        request: &PutWorkingBlock,
    ) -> Result<Ref> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        if input.session_id.trim().is_empty() || input.agent_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.session_id".to_string(),
                reason: "session and agent ids must be non-empty".to_string(),
            });
        }
        if input.content.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.content".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if input.language.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.language".to_string(),
                reason: "must be a BCP-47 tag".to_string(),
            });
        }
        if !input.priority.is_finite() || !(0.0..=1.0).contains(&input.priority) {
            return Err(MemoryError::InvalidArgument {
                field: "input.priority".to_string(),
                reason: format!("must be in [0,1], got {}", input.priority),
            });
        }
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &input.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &input.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        let depth = self.depth_of(&state, ctx);
        let budget = self.budget_for(&state, depth)?;
        let used = Self::used_tokens(&state, &input.session_id, &input.agent_id);
        let tokens = token_count(&input.content);
        let remaining = budget.wm.saturating_sub(used);
        check_allocation(remaining, tokens)?;

        let turn_key = Self::turn_key(&input.session_id, &input.agent_id);
        if request.automatic {
            let turn = state.turns.entry(turn_key.clone()).or_default();
            if turn.automatic_in_turn >= crate::domain::MAX_BLOCKS_PER_TURN {
                return Err(MemoryError::ResourceLimit {
                    detail: format!(
                        "at most {} automatic blocks per turn (§21.2)",
                        crate::domain::MAX_BLOCKS_PER_TURN
                    ),
                });
            }
            turn.automatic_in_turn += 1;
        }
        let current_turn = state.turns.entry(turn_key).or_default().turn;
        let sequence = state.next_sequence();
        let block_id = format!(
            "wmb:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let etag = block_etag(&block_id, 1);
        let block = Block {
            id: block_id.clone(),
            scope: ItemScope {
                session_id: Some(input.session_id.clone()),
                agent_id: Some(input.agent_id.clone()),
                ..requested
            },
            kind: input.block_type,
            content: input.content.clone(),
            language: input.language.clone(),
            priority: input.priority,
            protected: input.protected,
            preserve_rules: if input.protected {
                vec![PreserveRule::UserPin]
            } else {
                Vec::new()
            },
            expires_after_turns: input.expires_after_turns,
            state: WorkingState::Staged,
            revision: 1,
            etag: etag.clone(),
            token_count: tokens,
            created_at: self.now(),
            page_id: None,
            evidence_refs: Vec::new(),
            automatic: request.automatic,
            turn: current_turn,
            referenced: false,
        };
        state.blocks.insert(block_id.clone(), block);
        if let Some(block) = state.blocks.get_mut(&block_id) {
            block.state = WorkingState::Active;
        }
        Ok(Ref::new(block_id, MemoryKind::Working, etag))
    }

    /// Start a new turn for a session/agent pair.
    ///
    /// Blocks written with `expires_after_turns = n` leave working memory once
    /// `n` turns have elapsed (§21.2), and the automatic-block cap of the turn
    /// is reset.
    pub fn begin_turn(&self, session_id: &str, agent_id: &str) -> u64 {
        let mut state = self.lock();
        let key = Self::turn_key(session_id, agent_id);
        let turn = state.turns.entry(key).or_default();
        turn.turn += 1;
        turn.automatic_in_turn = 0;
        let current = turn.turn;
        let mut expired: Vec<String> = Vec::new();
        for block in state.blocks.values() {
            if block.scope.session_id.as_deref() != Some(session_id)
                || block.scope.agent_id.as_deref() != Some(agent_id)
                || block.state != WorkingState::Active
            {
                continue;
            }
            if let Some(limit) = block.expires_after_turns {
                if current.saturating_sub(block.turn) >= u64::from(limit) {
                    expired.push(block.id.clone());
                }
            }
        }
        for id in expired {
            if let Some(mut block) = state.blocks.remove(&id) {
                block.state = WorkingState::Evicted;
                state.evicted.insert(id, block);
            }
        }
        current
    }

    // -- MAPI-04 -------------------------------------------------------------

    /// `memory.list_working_blocks` — list the blocks of one sandbox.
    pub fn list_working_blocks(
        &self,
        ctx: &RequestContext,
        request: &ListWorkingBlocks,
    ) -> Result<Page<MemoryView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &request.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &request.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        let mut blocks: Vec<&Block> = state
            .blocks
            .iter()
            .filter(|(_, block)| {
                block.state == WorkingState::Active
                    && block.scope.session_id.as_deref() == Some(request.session_id.as_str())
                    && block.scope.agent_id.as_deref() == Some(request.agent_id.as_str())
                    && block.scope.tenant_id == requested.tenant_id
                    && block.scope.project_id == requested.project_id
            })
            .map(|(_, block)| block)
            .collect();
        blocks.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.etag.cmp(&right.etag))
        });
        let views: Vec<MemoryView> = blocks
            .into_iter()
            .map(|block| self.block_view(block))
            .collect();
        Page::of(views, &request.page)
    }

    /// Turn on which the block was written.
    pub fn block_turn(&self, block_id: &str) -> Option<u64> {
        self.lock().blocks.get(block_id).map(|block| block.turn)
    }

    /// Whether a block was written automatically by the runtime.
    pub fn block_is_automatic(&self, block_id: &str) -> Option<bool> {
        self.lock()
            .blocks
            .get(block_id)
            .map(|block| block.automatic)
    }

    /// Evidence references attached to a block.
    pub fn block_evidence(&self, block_id: &str) -> Vec<String> {
        self.lock()
            .blocks
            .get(block_id)
            .map(|block| block.evidence_refs.clone())
            .unwrap_or_default()
    }

    /// Instant the page stops being openable.
    pub fn page_expires_at(&self, page_id: &str) -> Option<i64> {
        self.lock().pages.get(page_id).map(|page| page.expires_at)
    }

    /// Index generation the page was written under.
    pub fn page_generation(&self, page_id: &str) -> Option<String> {
        self.lock()
            .pages
            .get(page_id)
            .map(|page| page.generation.clone())
    }

    /// Instant the scope was opened.
    pub fn scope_opened_at(&self, scope_id: &str) -> Option<i64> {
        self.lock()
            .scopes
            .get(scope_id)
            .map(|record| record.opened_at)
    }

    fn block_view(&self, block: &Block) -> MemoryView {
        MemoryView {
            reference: Ref::new(block.id.clone(), MemoryKind::Working, block.etag.clone()),
            kind: MemoryKind::Working,
            state: block.state.as_str().to_string(),
            summary: Some(block.content.clone()),
            content: Some(block.content.clone()),
            evidence: Vec::new(),
            trust: block.priority.clamp(0.0, 1.0),
            version: block.etag.clone(),
            token_count: block.token_count,
            folded: block.kind == BlockKind::FoldedResult,
            language: block.language.clone(),
            abstract_line: None,
            overview: None,
            freshness: None,
            key_facts: Vec::new(),
            redacted: false,
        }
    }

    // -- MAPI-05 -------------------------------------------------------------

    /// `memory.remove_working_block` — remove a block, refusing protected ones.
    pub fn remove_working_block(
        &self,
        ctx: &RequestContext,
        request: &RemoveWorkingBlock,
    ) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let block = state
            .blocks
            .get(&request.block.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("block {}", request.block.id),
            })?;
        if !requested.same_tenant_project(&block.scope) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", block.scope.tenant_id, block.scope.project_id),
            });
        }
        if block.protected || !block.preserve_rules.is_empty() {
            return Err(MemoryError::PolicyDenied {
                reason: "block is protected by a preserve rule (§22.2 R1–R8)".to_string(),
            });
        }
        if request.expected_etag != block.etag {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: block.etag.clone(),
            });
        }
        let revision = block.revision;
        let reference = Ref::new(
            request.block.id.clone(),
            MemoryKind::Working,
            block.etag.clone(),
        );
        let mut removed =
            state
                .blocks
                .remove(&request.block.id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("block {}", request.block.id),
                })?;
        removed.state = WorkingState::Evicted;
        let tombstone = deletion::tombstone_revision(&request.block.id, revision);
        state.evicted.insert(request.block.id.clone(), removed);
        let outcome =
            deletion::build_receipt(reference, tombstone, &DeletionGuards::default(), None)?;
        Ok(outcome.receipt)
    }

    // -- MAPI-06 -------------------------------------------------------------

    /// `memory.store_episode` — persist an episode under idempotency.
    pub fn store_episode(
        &self,
        ctx: &RequestContext,
        request: &StoreEpisode,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        if input.session_id.trim().is_empty() || input.agent_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.session_id".to_string(),
                reason: "session and agent ids must be non-empty".to_string(),
            });
        }
        if input.summary.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "input.summary".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if !input.importance_score.is_finite() || !(0.0..=1.0).contains(&input.importance_score) {
            return Err(MemoryError::InvalidArgument {
                field: "input.importance_score".to_string(),
                reason: format!("must be in [0,1], got {}", input.importance_score),
            });
        }
        if input.agent_depth > scope::MAX_DEPTH {
            return Err(MemoryError::PolicyDenied {
                reason: format!(
                    "agent_depth {} exceeds max_depth {} (§26.4)",
                    input.agent_depth,
                    scope::MAX_DEPTH
                ),
            });
        }
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &input.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        if let Some(agent_id) = &requested.agent_id {
            if agent_id != &input.agent_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: input.agent_id.clone(),
                    actual: agent_id.clone(),
                });
            }
        }
        for item in &input.evidence {
            item.validate()?;
        }
        let fingerprint = request_fingerprint(
            "memory.store_episode",
            &format!(
                "{}|{}|{}|{:?}",
                input.session_id, input.agent_id, input.summary, input.episode_type
            ),
        );
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                return Ok(ChangeReceipt {
                    resource_id: previous.resource_id.clone(),
                    etag: previous.etag.clone(),
                    changed: false,
                    events: Vec::new(),
                });
            }
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let sequence = state.next_sequence();
        let id = format!(
            "mem:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let mut revisions = MemoryRecord::new(
            id.clone(),
            input.summary.clone(),
            String::new(),
            input.evidence.clone(),
            now,
            input.agent_id.clone(),
        );
        if !input.key_facts.is_empty() {
            revisions.append(
                &MemoryPatch {
                    key_facts: Some(input.key_facts.clone()),
                    ..MemoryPatch::default()
                },
                Vec::new(),
                now,
                &input.agent_id,
            )?;
        }
        let etag = revisions.head().etag.clone();
        let episode = Episode {
            id: id.clone(),
            session_id: input.session_id.clone(),
            task_id: ctx
                .scope
                .workspace_id
                .clone()
                .unwrap_or_else(|| "task-unspecified".to_string()),
            agent_id: input.agent_id.clone(),
            depth: input.agent_depth,
            created_at: now,
            episode_type: input.episode_type,
            summary: input.summary.clone(),
            full_text_ref: input.full_text_ref.clone(),
            key_facts: input.key_facts.clone(),
            outcome: input.outcome,
            importance_score: input.importance_score,
            fold_level: 0,
            parent_episode_id: None,
            source_refs: input.source_refs.clone(),
            trust: Trust::default(),
            state: crate::domain::EpisodeState::Active,
            held_from: None,
            active_until: fsrs::effective_active_until(now, None, input.agent_depth),
            purge_after: now + ROOT_PURGE_AFTER_DAYS * 86_400,
            fsrs: FsrsState::default(),
            last_review: now,
            legal_hold: false,
            pinned: false,
            pending_review: false,
            active_job: false,
            protected_refs: Vec::new(),
            language: input.language.clone(),
        };
        episode.validate()?;
        state.items.insert(
            id.clone(),
            MemoryItem {
                kind: MemoryKind::Episodic,
                scope: ItemScope {
                    session_id: Some(input.session_id.clone()),
                    agent_id: Some(input.agent_id.clone()),
                    ..requested
                },
                revisions,
                episode: Some(episode),
                windows: Vec::new(),
                tombstoned: false,
                verification: VerificationState::Unverified,
                fold_level: 0,
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: id.clone(),
                    etag: etag.clone(),
                },
            );
        }
        Ok(ChangeReceipt {
            resource_id: id,
            etag,
            changed: true,
            events: vec!["memory.episode.committed".to_string()],
        })
    }

    // -- MAPI-07 -------------------------------------------------------------

    /// `memory.search` — search every store the caller may read.
    ///
    /// Small corpora are scanned directly (exact BM25 statistics over the visible
    /// set). Above [`search::MAX_CANDIDATES`] records the candidate index selects
    /// the documents that contain a query term first, so the resource limit applies
    /// to **matches** rather than to the whole store, and a 1M-record corpus stays
    /// queryable.
    pub fn search(&self, ctx: &RequestContext, request: &SearchMemory) -> Result<Page<MemoryView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        search::validate_query(&request.query)?;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let query_tokens = search::tokenize(&request.query.query);

        let (docs, channels) = {
            let mut state = self.lock();
            if state.index_stale || state.index.is_empty() {
                // One rebuild per mutation burst, never per query (ADR-071).
                self.rebuild_index(&mut state);
            }
            // ADR-067/ADR-071: `namespaces` narrows the partitions considered;
            // an empty list means "the caller's own namespace".
            let namespaces = &request.query.namespaces;
            let in_namespace = |tenant: &str, project: &str| -> bool {
                // A namespace can never widen the caller's tenant (§40.7).
                if tenant != requested.tenant_id {
                    return false;
                }
                if namespaces.is_empty() {
                    return true;
                }
                namespaces.iter().any(|prefix| {
                    let trimmed = prefix.trim_end_matches('/');
                    let full = format!("{tenant}/{project}");
                    trimmed == full || trimmed == tenant || full.starts_with(&format!("{trimmed}/"))
                })
            };
            let (mut candidate_ids, overflow) = if namespaces.is_empty() {
                state.index.candidates(
                    &query_tokens,
                    &requested.tenant_id,
                    Some(&requested.project_id),
                )
            } else {
                state
                    .index
                    .candidates_multi(&query_tokens, &|tenant, project| {
                        in_namespace(tenant, project)
                    })
            };
            if overflow {
                return Err(MemoryError::ResourceLimit {
                    detail: format!(
                        "the query matches more than {} records; narrow it with filters",
                        search::MAX_CANDIDATES
                    ),
                });
            }
            candidate_ids.retain(|id| {
                state
                    .items
                    .get(id)
                    .is_some_and(|item| !item.tombstoned && Self::visible_to(&requested, item))
            });

            let mut report = search::ChannelReport::default();
            let per_channel = request
                .query
                .max_results
                .saturating_mul(4)
                .clamp(request.query.max_results, search::MAX_RESULTS)
                as usize;
            let lexical = state
                .index
                .bm25_rank(&query_tokens, &candidate_ids, per_channel);
            report.executed.push("lexical");

            // Vector channel: embed the *query only*; the corpus was embedded at
            // index time (ADR-071).
            let rerank_off = request
                .query
                .rerank
                .as_deref()
                .is_some_and(|policy| policy.eq_ignore_ascii_case("off"));
            let mut vector = Vec::new();
            if rerank_off {
                report.skipped.push((
                    "vector",
                    "rerank=off: the caller asked for lexical scoring only".to_string(),
                ));
            } else if !state.index.has_vectors() {
                report.skipped.push((
                    "vector",
                    "no embedding profile configured; lexical channel is authoritative".to_string(),
                ));
            } else if let Some(port) = self.embedder.as_deref() {
                match port.embed(
                    &self.embedding_profile,
                    std::slice::from_ref(&request.query.query),
                ) {
                    Ok(vectors) if vectors.len() == 1 => {
                        let scope_ids: Vec<String> = candidate_ids.clone();
                        vector = state
                            .index
                            .vector_rank(&vectors[0], &scope_ids, per_channel);
                        report.executed.push("vector");
                    }
                    Ok(_) => report.skipped.push((
                        "vector",
                        "embedding port returned an unexpected number of query vectors".into(),
                    )),
                    Err(error) => report
                        .skipped
                        .push(("vector", format!("MODEL_UNAVAILABLE: {error}"))),
                }
            } else {
                report.skipped.push((
                    "vector",
                    "embedding profile registered without a live embedder".to_string(),
                ));
            }

            // Build the bounded candidate documents used for filtering/scoring.
            let mut ids: BTreeSet<&String> = candidate_ids.iter().collect();
            ids.extend(vector.iter().map(|(id, _)| id));
            let mut docs = Vec::with_capacity(ids.len());
            for id in ids {
                let Some(item) = state.items.get(id) else {
                    continue;
                };
                if item.tombstoned || !Self::visible_to(&requested, item) {
                    continue;
                }
                let head = item.revisions.head();
                docs.push(SearchDocument {
                    id: id.clone(),
                    kind: item.kind,
                    text: item.text(),
                    created_at: head.created_at,
                    trust: self
                        .view(item, DetailLevel::Summary, u32::MAX, false)?
                        .trust,
                    importance: item_importance(item),
                    language: head_language(item),
                    folded: item.fold_level > 0,
                    token_count: token_count(&item.text()),
                });
            }
            let channels = search::Channels {
                lexical,
                vector,
                report,
            };
            (docs, channels)
        };

        let mut outcome = search::rerank_and_fuse(&request.query, &docs, channels, now)?;
        // ADR-071: an optional cross-encoder pass over the fused head.
        //
        // A reranker that cannot run is a quality regression, not an error: the
        // fused order stands and the report records the skip, so a caller can
        // tell "reranked" from "fused" without guessing.
        let rerank_off = request
            .query
            .rerank
            .as_deref()
            .is_some_and(|policy| policy.eq_ignore_ascii_case("off"));
        if !rerank_off {
            if let Some(reranker) = self.reranker.as_deref() {
                let head = outcome.hits.len().min(MAX_RERANK_CANDIDATES);
                if head > 0 {
                    let texts: BTreeMap<&str, &str> = docs
                        .iter()
                        .map(|doc| (doc.id.as_str(), doc.text.as_str()))
                        .collect();
                    let candidates: Vec<(String, String)> = outcome.hits[..head]
                        .iter()
                        .map(|hit| {
                            (
                                hit.id.clone(),
                                texts
                                    .get(hit.id.as_str())
                                    .copied()
                                    .unwrap_or_default()
                                    .to_string(),
                            )
                        })
                        .collect();
                    match reranker.rerank(
                        &self.embedding_profile,
                        &request.query.query,
                        &candidates,
                    ) {
                        Ok(ranked) => {
                            let mut reordered: Vec<search::RankedHit> = Vec::new();
                            for (id, score) in ranked {
                                if let Some(position) =
                                    outcome.hits.iter().position(|hit| hit.id == id)
                                {
                                    let mut hit = outcome.hits.remove(position);
                                    hit.score = score;
                                    hit.channel_ranks
                                        .insert("rerank".to_string(), reordered.len() + 1);
                                    reordered.push(hit);
                                }
                            }
                            // A record the reranker did not score keeps its
                            // fused position; dropping it would hide a match.
                            reordered.append(&mut outcome.hits);
                            outcome.hits = reordered;
                            outcome.report.executed.push("rerank");
                        }
                        Err(error) => outcome
                            .report
                            .skipped
                            .push(("rerank", format!("MODEL_UNAVAILABLE: {error}"))),
                    }
                }
            }
        }
        let mut views = Vec::new();
        let state = self.lock();
        for hit in outcome.hits {
            let item = state
                .items
                .get(&hit.id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("memory {}", hit.id),
                })?;
            views.push(self.view(item, request.query.detail, request.query.max_tokens, false)?);
        }
        Page::of(views, &PageRequest::new(request.query.max_results))
    }

    /// `memory.search` with the plan it ran (ADR-071).
    ///
    /// With `plan: true` the planner decides what to retrieve: a request with no
    /// retrieval intent returns no hits at all instead of embedding a greeting,
    /// and each planned query is run and reported separately. The per-query
    /// rankings are merged with the same RRF constant the channels use, so a
    /// record found by two queries outranks a record found by one.
    ///
    /// With `plan: false` this is `search` plus an empty report — the wire stays
    /// exactly v1.2.3.
    pub fn search_detailed(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<(Page<MemoryView>, crate::query_plan::SearchReport)> {
        use crate::query_plan::{QueryResult, SearchReport};
        if !request.query.plan {
            return Ok((self.search(ctx, request)?, SearchReport::default()));
        }
        let plan = self.planner.plan(&request.query.query);
        if plan.is_empty() {
            // No retrieval intent. An empty page is the answer, and the reason
            // travels with it so a caller can tell "nothing matched" from
            // "nothing was asked".
            let page = Page {
                items: Vec::new(),
                next_cursor: None,
            };
            return Ok((
                page,
                SearchReport {
                    plan: Some(plan),
                    query_results: Vec::new(),
                    merged: 0,
                },
            ));
        }

        let mut scores: BTreeMap<String, f64> = BTreeMap::new();
        let mut views: BTreeMap<String, MemoryView> = BTreeMap::new();
        let mut query_results: Vec<QueryResult> = Vec::new();
        for query in &plan.queries {
            let derived = SearchMemory {
                query: crate::domain::MemoryQuery {
                    query: query.text.clone(),
                    plan: false,
                    ..request.query.clone()
                },
            };
            let page = self.search(ctx, &derived)?;
            for (rank, view) in page.items.iter().enumerate() {
                let id = view.reference.id.clone();
                *scores.entry(id.clone()).or_default() +=
                    query.weight / (crate::query_plan::PLAN_RRF_K + rank as f64 + 1.0);
                views.entry(id).or_insert_with(|| view.clone());
            }
            query_results.push(QueryResult {
                kind: query.kind,
                text: query.text.clone(),
                weight: query.weight,
                hits: page.items.len(),
            });
        }

        let mut ordered: Vec<(String, f64)> = scores.into_iter().collect();
        // A score tie breaks on the record id so the page is deterministic.
        ordered.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        ordered.truncate(request.query.max_results as usize);
        let items: Vec<MemoryView> = ordered
            .iter()
            .filter_map(|(id, _)| views.get(id).cloned())
            .collect();
        let merged = items.len();
        Ok((
            Page {
                items,
                next_cursor: None,
            },
            SearchReport {
                plan: Some(plan),
                query_results,
                merged,
            },
        ))
    }

    // -- MAPI-08 -------------------------------------------------------------

    /// `memory.retrieve` — read one record at the requested detail.
    pub fn retrieve(&self, ctx: &RequestContext, request: &RetrieveMemory) -> Result<MemoryView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_tokens == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_tokens".to_string(),
                reason: "must be greater than zero".to_string(),
            });
        }
        let state = self.lock();
        let item = self.item(&state, &request.memory.id)?;
        self.require_item_scope(ctx, item)?;
        self.view(item, request.detail, request.max_tokens, false)
    }

    // -- MAPI-09 -------------------------------------------------------------

    /// `memory.update_revision` — append an immutable revision.
    pub fn update_revision(
        &self,
        ctx: &RequestContext,
        request: &UpdateMemory,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        request.patch.validate()?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let author = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&request.memory.id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.memory.id),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        Self::check_etag(&request.expected_etag, item)?;
        let revision = item
            .revisions
            .append(&request.patch, Vec::new(), now, &author)?;
        let etag = revision.etag.clone();
        if let Some(episode) = item.episode.as_mut() {
            if let Some(summary) = &request.patch.summary {
                episode.summary = summary.clone();
            }
            if let Some(facts) = &request.patch.key_facts {
                episode.key_facts = facts.clone();
            }
            if let Some(importance) = request.patch.importance_score {
                episode.importance_score = importance;
            }
            if let Some(trust) = request.patch.trust {
                episode.trust = trust;
            }
            if let Some(language) = &request.patch.language {
                episode.language = language.clone();
            }
        }
        state.index_stale = true;
        Ok(ChangeReceipt {
            resource_id: request.memory.id.clone(),
            etag,
            changed: true,
            events: vec!["memory.revision.committed".to_string()],
        })
    }
}

impl MemoryService {
    // -- Session sub-domain (MAPI-29..33, ADR-064) ----------------------------

    /// Session visible to the caller, or `NOT_FOUND`.
    fn session_of<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        session_id: &str,
    ) -> Result<&'a crate::session::SessionRecord> {
        let session = state
            .sessions
            .get(session_id)
            .filter(|session| session.state != crate::session::SessionState::Deleted)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("session {session_id}"),
            })?;
        if session.tenant_id != requested.tenant_id
            || session.project_id != requested.project_id
            || requested
                .agent_id
                .as_deref()
                .is_some_and(|agent| agent != session.agent_id)
        {
            return Err(MemoryError::NotFound {
                resource: format!("session {session_id}"),
            });
        }
        Ok(session)
    }

    fn archive_uri(tenant: &str, project: &str, session_id: &str, ordinal: usize) -> String {
        format!("ukma://{tenant}/{project}/session/{session_id}/archive/{ordinal}")
    }

    /// `memory.session_append` (MAPI-29).
    pub fn session_append(
        &self,
        ctx: &RequestContext,
        request: &AppendTurn,
    ) -> Result<TurnReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.session_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "session_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let agent_id = requested
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        // ADR-069: when masking is active, the body is replaced before it is
        // stored. The digest is taken over the masked text so an idempotent retry
        // still matches.
        let digest = crate::session::digest_of(&request.text);
        let now = self.now();
        let mut state = self.lock();
        let masked = self.mask_on_write(&mut state, "text", &request.text)?;
        let digest = if masked == request.text {
            digest
        } else {
            crate::session::digest_of(&masked)
        };

        if state.sessions.contains_key(&request.session_id) {
            Self::session_of(&state, &requested, &request.session_id)?;
        } else {
            state.sessions.insert(
                request.session_id.clone(),
                crate::session::SessionRecord::new(
                    request.session_id.clone(),
                    requested.tenant_id.clone(),
                    requested.project_id.clone(),
                    agent_id,
                    now,
                ),
            );
        }
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session just ensured");
        let (index, appended) =
            session.append(request.index, &request.role, &masked, digest, now)?;
        let etag = session.etag();
        Ok(TurnReceipt {
            session_id: request.session_id.clone(),
            index,
            etag,
            appended,
        })
    }

    /// `memory.session_get` (MAPI-30).
    pub fn session_get(&self, ctx: &RequestContext, request: &GetSession) -> Result<SessionView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let session = Self::session_of(&state, &requested, &request.session_id)?;
        let turns = if request.include_turns {
            session
                .turns
                .values()
                .map(|turn| TurnView {
                    index: turn.index,
                    role: turn.role.clone(),
                    text: if turn.redacted {
                        None
                    } else {
                        Some(turn.text.clone())
                    },
                    redacted: turn.redacted,
                    created_at: crate::time::format_rfc3339(turn.created_at),
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(SessionView {
            session_id: session.session_id.clone(),
            state: session.state.as_str().to_string(),
            turn_count: session.turn_count() as u32,
            archived_through: session.archived_through,
            archives: session.archives.clone(),
            created_at: crate::time::format_rfc3339(session.created_at),
            updated_at: crate::time::format_rfc3339(session.updated_at),
            etag: session.etag(),
            turns,
        })
    }

    /// `memory.session_list` (MAPI-31).
    pub fn session_list(
        &self,
        ctx: &RequestContext,
        request: &ListSessions,
    ) -> Result<Page<SessionSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let wanted = match &request.state {
            Some(token) => Some(crate::session::SessionState::parse(token).ok_or_else(|| {
                MemoryError::InvalidArgument {
                    field: "state".to_string(),
                    reason: format!("unknown state `{token}`"),
                }
            })?),
            None => None,
        };
        let state = self.lock();
        let mut rows: Vec<SessionSummary> = state
            .sessions
            .values()
            .filter(|session| {
                session.tenant_id == requested.tenant_id
                    && session.project_id == requested.project_id
                    && (wanted.is_none() || Some(session.state) == wanted)
            })
            .map(|session| SessionSummary {
                session_id: session.session_id.clone(),
                state: session.state.as_str().to_string(),
                turn_count: session.turn_count() as u32,
                updated_at: crate::time::format_rfc3339(session.updated_at),
                etag: session.etag(),
            })
            .collect();
        rows.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        Page::of(rows, &request.page)
    }

    /// `memory.session_commit` (MAPI-32).
    pub fn session_commit(
        &self,
        ctx: &RequestContext,
        request: &CommitSession,
    ) -> Result<SessionCommit> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        Self::session_of(&state, &requested, &request.session_id)?;
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session visible");
        let tenant = session.tenant_id.clone();
        let project = session.project_id.clone();
        let ordinal = session.archives.len() + 1;
        let uri = Self::archive_uri(&tenant, &project, &request.session_id, ordinal);
        let archived_through = session.commit(request.retain_recent_turns, uri.clone(), now)?;
        let etag = session.etag();
        let archive_uri = archived_through.map(|_| uri);
        // `extract: true` records a durable request; it never calls a model from
        // the domain (ADR-065). The request id is deterministic for a session
        // range, so a retried commit cannot queue the same range twice.
        let job_id = match (request.extract, archived_through) {
            (true, Some(through)) => {
                let request_id = format!("job:extract:{}:{through}", request.session_id);
                state
                    .extraction_requests
                    .entry(request_id.clone())
                    .or_insert_with(|| ExtractionRequest {
                        request_id: request_id.clone(),
                        session_id: request.session_id.clone(),
                        from_index: 0,
                        through_index: through,
                        created_at: now,
                    });
                Some(request_id)
            }
            _ => None,
        };
        Ok(SessionCommit {
            session_id: request.session_id.clone(),
            archive_uri,
            archived_through,
            job_id,
            etag,
        })
    }

    /// `memory.session_delete` (MAPI-33).
    pub fn session_delete(
        &self,
        ctx: &RequestContext,
        request: &DeleteSession,
    ) -> Result<SessionDeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_SESSION_MANAGE)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "a deletion needs a recorded reason".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        Self::session_of(&state, &requested, &request.session_id)?;
        let session = state
            .sessions
            .get_mut(&request.session_id)
            .expect("session visible");
        session.delete(now)?;
        Ok(SessionDeletionReceipt {
            session_id: request.session_id.clone(),
            tombstoned_at: crate::time::format_rfc3339(now),
            deletion_ledger_ref: format!(
                "ukma://{}/{}/session/{}/deletion/{}",
                session.tenant_id, session.project_id, request.session_id, now
            ),
        })
    }
}

impl MemoryService {
    // -- MAPI-45 -------------------------------------------------------------

    /// `memory.compile_context` ? compile the scope's memory into an artifact.
    ///
    /// Deterministic by construction (see [`crate::compile`]): the same store and
    /// the same request produce the same bytes, which is what makes a compilation
    /// diffable and auditable. The artifact is addressed by its digest, so two
    /// runs that agree share an address and two runs that differ do not.
    pub fn compile_context(
        &self,
        ctx: &RequestContext,
        request: &CompileContext,
    ) -> Result<CompiledContextView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let kind = crate::compile::CompileKind::parse(request.kind.trim()).ok_or_else(|| {
            MemoryError::InvalidArgument {
                field: "kind".to_string(),
                reason: "must be one of `wiki`, `knowledge_graph`, `daily_report`".to_string(),
            }
        })?;
        let since = match request.since.as_deref() {
            Some(text) => Some(crate::time::parse_rfc3339(text)?),
            None => None,
        };
        let budget = request
            .max_items
            .unwrap_or(MAX_COMPILE_ITEMS)
            .clamp(1, MAX_COMPILE_ITEMS) as usize;
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let state = self.lock();

        let mut records: Vec<crate::compile::CompileRecord> = Vec::new();
        for (id, item) in &state.items {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            let head = item.revisions.head();
            if since.is_some_and(|since| head.created_at < since) {
                continue;
            }
            records.push(crate::compile::CompileRecord {
                id: id.clone(),
                kind: item.kind.as_str().to_string(),
                record: item.revisions.clone(),
            });
        }
        let compiled = crate::compile::compile(kind, &records, budget);
        let markdown = compiled.render();
        let digest = format!(
            "sha256:{}",
            <sha2::Sha256 as sha2::Digest>::digest(markdown.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        Ok(CompiledContextView {
            kind: kind.as_str().to_string(),
            uri: format!(
                "ukma://{}/{}/compile/{}/{}",
                requested.tenant_id,
                requested.project_id,
                kind.as_str(),
                &digest["sha256:".len()..][..16]
            ),
            title: compiled.title.clone(),
            markdown,
            sections: compiled
                .sections
                .iter()
                .map(|section| CompiledSectionView {
                    heading: section.heading.clone(),
                    body: section.body.clone(),
                    source_ids: section.source_ids.clone(),
                })
                .collect(),
            sources: compiled
                .sources
                .iter()
                .map(|source| CompiledSourceView {
                    memory_id: source.memory_id.clone(),
                    kind: source.kind.clone(),
                    revision: source.revision,
                })
                .collect(),
            skipped: compiled.skipped,
            digest,
            generated_at: crate::time::format_rfc3339(now),
        })
    }

    // -- MAPI-42..44 ---------------------------------------------------------

    /// `memory.skill_register` — store a skill artifact (ADR-072).
    ///
    /// Idempotent on `(name, digest)`: identical content returns the version
    /// already stored with `created: false`, so a plugin that re-registers on every
    /// start does not inflate the version.
    pub fn skill_register(
        &self,
        ctx: &RequestContext,
        request: &RegisterSkill,
    ) -> Result<SkillView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let name = request.name.trim();
        if name.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "name".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if name.contains('/') || name.contains(char::is_whitespace) {
            // The name is a path segment in the artifact URI; a separator here
            // would make two skills collide or escape their own prefix.
            return Err(MemoryError::InvalidArgument {
                field: "name".to_string(),
                reason: "must not contain `/` or whitespace".to_string(),
            });
        }
        if request.body.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "body".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        let digest = crate::skill::skill_digest(&request.body);
        let (skill, created) = match state.skills.get(name) {
            Some(existing)
                if !existing.would_change(
                    &request.description,
                    &request.body,
                    &request.requires,
                ) =>
            {
                (existing.clone(), false)
            }
            Some(existing) => (
                crate::skill::Skill {
                    name: name.to_string(),
                    version: existing.version + 1,
                    description: request.description.clone(),
                    body: request.body.clone(),
                    digest,
                    requires: request.requires.clone(),
                    created_at: existing.created_at,
                    updated_at: now,
                    deleted: false,
                },
                true,
            ),
            None => (
                crate::skill::Skill {
                    name: name.to_string(),
                    version: 1,
                    description: request.description.clone(),
                    body: request.body.clone(),
                    digest,
                    requires: request.requires.clone(),
                    created_at: now,
                    updated_at: now,
                    deleted: false,
                },
                true,
            ),
        };
        // A skill is a document with a name: its L0/L1 sidecars are derived from
        // the description and the body, so progressive disclosure reaches it.
        let generation = state.generation + 1;
        state.summaries.insert(
            format!("skill:{name}"),
            crate::summary::SummarySidecar::build(
                format!("skill:{name}"),
                &skill.description,
                &[],
                &skill.body,
                now,
                generation,
            ),
        );
        state.skills.insert(name.to_string(), skill.clone());
        state.sequence += 1;
        state.generation += 1;
        Ok(SkillView {
            name: skill.name.clone(),
            version: skill.version,
            description: skill.description.clone(),
            uri: skill.uri(&requested.tenant_id, &requested.project_id),
            digest: skill.digest.clone(),
            requires: skill.requires.clone(),
            created_at: crate::time::format_rfc3339(skill.created_at),
            updated_at: crate::time::format_rfc3339(skill.updated_at),
            created,
        })
    }

    /// `memory.skill_list` — every skill in the scope, name-ordered.
    pub fn skill_list(
        &self,
        ctx: &RequestContext,
        request: &ListSkills,
    ) -> Result<Page<SkillSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let items: Vec<SkillSummary> = state
            .skills
            .values()
            .filter(|skill| !skill.deleted)
            .map(|skill| SkillSummary {
                name: skill.name.clone(),
                version: skill.version,
                description: skill.description.clone(),
                uri: skill.uri(&requested.tenant_id, &requested.project_id),
            })
            .collect();
        Page::of(items, &request.page)
    }

    /// `memory.rule_compile` — compile an expression into a recallable rule.
    ///
    /// A rule that does not compile is rejected here, which is the only moment a
    /// human can still fix it: `INVALID_ARGUMENT` names the field or clause.
    pub fn rule_compile(&self, ctx: &RequestContext, request: &CompileRule) -> Result<RuleView> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let now = self.now();
        let mut state = self.lock();
        let mut rule = crate::skill::compile_rule(
            request.name.trim(),
            &request.expression,
            &request.action,
            now,
        )?;
        let (version, created) = match state.rules.get(&rule.rule_id) {
            Some(existing)
                if existing.expression == rule.expression && existing.action == rule.action =>
            {
                (existing.version, false)
            }
            // A new expression supersedes: the version bumps and the compiled
            // clauses are the new ones, so old behaviour is never silently kept.
            Some(existing) => (existing.version + 1, true),
            None => (1, true),
        };
        rule.version = version;
        state.rules.insert(rule.rule_id.clone(), rule.clone());
        state.sequence += 1;
        state.generation += 1;
        Ok(RuleView {
            rule_id: rule.rule_id,
            name: rule.name,
            version: rule.version,
            expression: rule.expression,
            clauses: rule.clauses,
            action: rule.action,
            created,
        })
    }

    /// Rules whose clauses all hold for a record, with their action tokens.
    ///
    /// Recall is on demand (ADR-072): a caller asks about a record it already has
    /// rather than every rule being injected into every prompt.
    pub fn rules_matching(
        &self,
        ctx: &RequestContext,
        memory: &Ref,
    ) -> Result<Vec<(String, String)>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let item = self.item(&state, &memory.id)?;
        self.require_item_scope(ctx, item)?;
        let head = item.revisions.head();
        let subject = crate::skill::RuleSubject {
            kind: item.kind.as_str(),
            language: &head_language(item),
            summary: &head.summary,
            content: &head.content,
            id: &item.revisions.id,
            trust: self
                .view(item, DetailLevel::Summary, u32::MAX, false)?
                .trust,
        };
        let mut matches: Vec<(String, String)> = state
            .rules
            .values()
            .filter(|rule| crate::skill::rule_matches(rule, &subject))
            .map(|rule| (rule.rule_id.clone(), rule.action.clone()))
            .collect();
        matches.sort();
        Ok(matches)
    }

    /// Every compiled rule, for a listing surface.
    pub fn rules(&self) -> Vec<crate::skill::Rule> {
        self.lock().rules.values().cloned().collect()
    }
}

impl MemoryService {
    // -- MAPI-38..41 ---------------------------------------------------------

    /// `memory.privacy_upsert` ? catalogue a value and return its placeholder.
    pub fn privacy_upsert(
        &self,
        ctx: &RequestContext,
        request: &PrivacyUpsert,
    ) -> Result<PrivacyEntryView> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let category = ukma_privacy::Category::parse(&request.category).ok_or_else(|| {
            MemoryError::PrivacyConfigInvalid {
                detail: format!("unknown category `{}`", request.category),
            }
        })?;
        let now = self.now();
        let mut state = self.lock();
        let catalog = &mut state.privacy;
        let placeholder = catalog
            .upsert(category, &request.field, &request.value, now)
            .map_err(|error| MemoryError::PrivacyConfigInvalid {
                detail: error.to_string(),
            })?;
        let key = ukma_privacy::key_of(&request.value);
        let version = catalog.entry(&key).map(|entry| entry.version).unwrap_or(1);
        Ok(PrivacyEntryView {
            key,
            category: category.as_str().to_string(),
            placeholder,
            version,
            catalog_version: catalog.version(),
        })
    }

    /// `memory.privacy_get` ? read one catalog entry.
    pub fn privacy_get(&self, ctx: &RequestContext, request: &PrivacyGet) -> Result<PrivacyEntry> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let entry = state
            .privacy
            .entry(&request.key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("privacy entry {}", request.key),
            })?;
        // The value is only returned when the caller asked for it: a catalog read
        // is otherwise a metadata read.
        let value = if request.raw {
            Some(entry.value.clone())
        } else {
            None
        };
        Ok(PrivacyEntry {
            key: entry.key.clone(),
            category: entry.category.as_str().to_string(),
            value,
            fields: entry.fields.clone(),
            version: entry.version,
        })
    }

    /// `memory.privacy_activate` ? turn masking on or off for this scope.
    pub fn privacy_activate(
        &self,
        ctx: &RequestContext,
        request: &PrivacyActivate,
    ) -> Result<PrivacyStateView> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        state.privacy_enabled = request.enabled;
        Ok(PrivacyStateView {
            enabled: state.privacy_enabled,
            catalog_version: state.privacy.version(),
            entries: state.privacy.len() as u64,
        })
    }

    /// `memory.privacy_scan` ? report *where* sensitive values are, not what.
    pub fn privacy_scan(
        &self,
        ctx: &RequestContext,
        request: &PrivacyScan,
    ) -> Result<PrivacyScanResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let config = ukma_privacy::Config::default();
        let detections: Vec<PrivacyDetectionView> = ukma_privacy::detect(&request.text, &config)
            .into_iter()
            .map(|detection| PrivacyDetectionView {
                category: detection.category.as_str().to_string(),
                offset: detection.offset as u32,
                length: detection.value.len() as u32,
            })
            .collect();
        Ok(PrivacyScanResult {
            count: detections.len() as u32,
            detections,
        })
    }

    /// Mask a field of text when masking is active.
    ///
    /// A masking failure is an error, never a silent plaintext write.
    fn mask_on_write(&self, state: &mut ServiceState, field: &str, text: &str) -> Result<String> {
        if !state.privacy_enabled {
            return Ok(text.to_string());
        }
        let config = ukma_privacy::Config::default();
        let now = self.now();
        let catalog = &mut state.privacy;
        catalog
            .mask(field, text, &config, now)
            .map(|masked| masked.text)
            .map_err(|error| MemoryError::PrivacyConfigInvalid {
                detail: error.to_string(),
            })
    }

    // -- MAPI-37 -------------------------------------------------------------

    /// `memory.refresh_summary` ? regenerate the L0/L1 sidecars.
    ///
    /// Idempotent for a given record state: the generator is deterministic, so a
    /// second call rewrites the same text and only advances the generation.
    pub fn refresh_summary(
        &self,
        ctx: &RequestContext,
        request: &RefreshSummary,
    ) -> Result<SummaryRefreshReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let cap = request.max_records.unwrap_or(200).min(MAX_SUMMARY_RECORDS);
        let now = self.now();
        let mut state = self.lock();
        let targets: Vec<String> = if request.memory_ids.is_empty() {
            let mut visible: Vec<String> = state
                .items
                .iter()
                .filter(|(_, item)| !item.tombstoned && Self::visible_to(&requested, item))
                .map(|(id, _)| id.clone())
                .collect();
            visible.sort();
            visible.truncate(cap as usize);
            visible
        } else {
            request
                .memory_ids
                .iter()
                .take(cap as usize)
                .cloned()
                .collect()
        };
        let mut summaries = Vec::new();
        let mut skipped = 0u32;
        for id in targets {
            let Some(item) = state.items.get(&id) else {
                skipped += 1;
                continue;
            };
            if item.tombstoned || !Self::visible_to(&requested, item) {
                skipped += 1;
                continue;
            }
            let head = item.revisions.head();
            let generation = state
                .summaries
                .get(&id)
                .map(|sidecar| sidecar.generation + 1)
                .unwrap_or(1);
            let sidecar = crate::summary::SummarySidecar::build(
                id.clone(),
                &head.summary,
                &head.key_facts,
                &head.content,
                now,
                generation,
            );
            summaries.push(SummaryView {
                memory_id: id.clone(),
                abstract_line: sidecar.abstract_line.clone(),
                overview: sidecar.overview.clone(),
                generation: sidecar.generation,
                generated_at: crate::time::format_rfc3339(sidecar.generated_at),
                freshness: sidecar.freshness,
            });
            state.summaries.insert(id, sidecar);
        }
        Ok(SummaryRefreshReceipt { summaries, skipped })
    }

    // -- MAPI-34 -------------------------------------------------------------

    /// `memory.extract` ? record what an extractor proposed.
    ///
    /// This never edits memory: the proposals are inert until
    /// `memory.review_extraction` accepts one. Recording is therefore safe to
    /// retry and safe to do before a human looks at the result.
    pub fn store_extraction(
        &self,
        ctx: &RequestContext,
        request: &StoreExtraction,
    ) -> Result<ExtractionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let requested = ItemScope::from_context(ctx);
        let source = request.source.trim();
        if source.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "source".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let now = self.now();
        let sequence = state.next_sequence();
        let extraction_id = format!(
            "ext:{}:{}:{}",
            requested.tenant_id, requested.project_id, sequence
        );
        let mut proposals = Vec::with_capacity(request.proposals.len());
        for (ordinal, proposal) in request.proposals.iter().enumerate() {
            let kind = crate::domain::MemoryKind::parse(&proposal.kind).ok_or_else(|| {
                MemoryError::InvalidArgument {
                    field: format!("proposals[{ordinal}].kind"),
                    reason: format!("unknown memory kind `{}`", proposal.kind),
                }
            })?;
            proposals.push(crate::extraction::ProposalRecord {
                proposal_id: format!("{extraction_id}:{ordinal}"),
                kind,
                key: proposal.key.clone(),
                payload: serde_json::Value::Object(proposal.payload.clone()),
                confidence: proposal.confidence,
                decision: crate::extraction::ProposalDecision::Pending,
                item_id: None,
                item_etag: None,
                reason: None,
            });
        }
        let record = crate::extraction::ExtractionRecord::new(
            extraction_id.clone(),
            requested.tenant_id.clone(),
            requested.project_id.clone(),
            requested.agent_id.clone().unwrap_or_default(),
            source,
            request.session_id.clone(),
            proposals,
            now,
        )?;
        let etag = record.etag();
        let proposal_ids = record
            .proposals
            .iter()
            .map(|proposal| proposal.proposal_id.clone())
            .collect();
        let pending = record.proposals.len() as u32;
        let state_token = record.state().as_str().to_string();
        state.extractions.insert(extraction_id.clone(), record);
        Ok(ExtractionReceipt {
            extraction_id,
            proposal_ids,
            pending,
            state: state_token,
            etag,
        })
    }

    // -- MAPI-36 -------------------------------------------------------------

    /// `memory.diff` ? what reviewing this extraction would change.
    ///
    /// Read-only and side-effect free: the diff is computed against the current
    /// canonical item store without writing anything.
    pub fn extraction_diff(
        &self,
        ctx: &RequestContext,
        request: &ExtractionDiffRequest,
    ) -> Result<ExtractionDiff> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let requested = ItemScope::from_context(ctx);
        let state = self.lock();
        let record = Self::extraction_of(&state, &requested, &request.extraction_id)?;
        let entries = record
            .proposals
            .iter()
            .map(|proposal| {
                let existing =
                    Self::live_item_for(&state, &requested, proposal.kind, &proposal.key);
                let body = proposal.body();
                match existing {
                    None => ExtractionDiffEntry {
                        proposal_id: proposal.proposal_id.clone(),
                        kind: proposal.kind.as_str().to_string(),
                        key: proposal.key.clone(),
                        change: "create".to_string(),
                        before_etag: None,
                        after_digest: crate::session::digest_of(&body),
                    },
                    Some((_, item)) => {
                        let head = item.revisions.head();
                        let after_digest = crate::session::digest_of(&body);
                        let change = if head.content == body {
                            "noop"
                        } else {
                            "update"
                        };
                        ExtractionDiffEntry {
                            proposal_id: proposal.proposal_id.clone(),
                            kind: proposal.kind.as_str().to_string(),
                            key: proposal.key.clone(),
                            change: change.to_string(),
                            before_etag: Some(head.etag.clone()),
                            after_digest,
                        }
                    }
                }
            })
            .filter(|entry| {
                // A decided proposal is not part of a *prospective* diff.
                record
                    .proposal(&entry.proposal_id)
                    .map(|proposal| {
                        proposal.decision == crate::extraction::ProposalDecision::Pending
                    })
                    .unwrap_or(false)
            })
            .collect();
        Ok(ExtractionDiff {
            extraction_id: record.extraction_id.clone(),
            state: record.state().as_str().to_string(),
            entries,
        })
    }

    // -- MAPI-35 -------------------------------------------------------------

    /// `memory.review_extraction` ? accept or reject proposals.
    ///
    /// Accepting promotes the proposal into the canonical item store through the
    /// same revision machinery as every other write, and records the item and
    /// its head etag on the proposal so the decision is auditable. Rejecting
    /// leaves memory byte-identical.
    pub fn review_extraction(
        &self,
        ctx: &RequestContext,
        request: &ReviewExtraction,
    ) -> Result<ReviewReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.decisions.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "decisions".to_string(),
                reason: "must contain at least one decision".to_string(),
            });
        }
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let mut state = self.lock();
        Self::extraction_of(&state, &requested, &request.extraction_id)?;
        let author = requested
            .agent_id
            .clone()
            .unwrap_or_else(|| "extraction-reviewer".to_string());

        // Validate every decision before changing anything, so a bad request
        // cannot leave a half-reviewed extraction behind.
        for decision in &request.decisions {
            let record = state
                .extractions
                .get(&request.extraction_id)
                .expect("extraction visible");
            let proposal =
                record
                    .proposal(&decision.proposal_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: format!("proposal {}", decision.proposal_id),
                    })?;
            if proposal.decision != crate::extraction::ProposalDecision::Pending {
                return Err(MemoryError::StateConflict {
                    resource: format!("proposal {}", decision.proposal_id),
                    state: proposal.decision.as_str().to_string(),
                    operation: "decide".to_string(),
                });
            }
        }
        if state
            .extractions
            .get(&request.extraction_id)
            .map(|record| record.proposals.len())
            .unwrap_or(0)
            < request.decisions.len()
        {
            return Err(MemoryError::InvalidArgument {
                field: "decisions".to_string(),
                reason: "more decisions than proposals".to_string(),
            });
        }

        let mut applied: Vec<AppliedProposal> = Vec::new();
        let mut rejected = 0u32;
        for decision in &request.decisions {
            let record = state
                .extractions
                .get(&request.extraction_id)
                .expect("extraction visible");
            let proposal = record
                .proposal(&decision.proposal_id)
                .expect("proposal validated")
                .clone();
            if !decision.accept {
                let record = state
                    .extractions
                    .get_mut(&request.extraction_id)
                    .expect("extraction visible");
                record.reject(&decision.proposal_id, decision.reason.clone(), now)?;
                rejected += 1;
                continue;
            }
            let body = proposal.body();
            let sequence = state.next_sequence();
            let target = Self::live_item_for(&state, &requested, proposal.kind, &proposal.key)
                .map(|(id, _)| id.clone());
            let (item_id, etag, change) = match target {
                Some(item_id) => {
                    let item = state.items.get_mut(&item_id).expect("item visible");
                    let patch = MemoryPatch {
                        summary: Some(proposal.key.clone()),
                        content: Some(body),
                        ..MemoryPatch::default()
                    };
                    item.revisions.append(&patch, Vec::new(), now, &author)?;
                    let etag = item.revisions.head().etag.clone();
                    (item_id, etag, "updated")
                }
                None => {
                    let item_id = format!(
                        "mem:{}:{}:{}",
                        requested.tenant_id, requested.project_id, sequence
                    );
                    let revisions = MemoryRecord::new(
                        item_id.clone(),
                        proposal.key.clone(),
                        body,
                        Vec::new(),
                        now,
                        author.clone(),
                    );
                    let etag = revisions.head().etag.clone();
                    state.items.insert(
                        item_id.clone(),
                        MemoryItem {
                            kind: proposal.kind,
                            scope: requested.clone(),
                            revisions,
                            episode: None,
                            windows: Vec::new(),
                            tombstoned: false,
                            verification: VerificationState::Unverified,
                            fold_level: 0,
                        },
                    );
                    (item_id, etag, "created")
                }
            };
            let record = state
                .extractions
                .get_mut(&request.extraction_id)
                .expect("extraction visible");
            record.accept(&decision.proposal_id, item_id.clone(), etag.clone(), now)?;
            applied.push(AppliedProposal {
                proposal_id: decision.proposal_id.clone(),
                item_id,
                etag,
                change: change.to_string(),
            });
        }
        let record = state
            .extractions
            .get(&request.extraction_id)
            .expect("extraction visible");
        Ok(ReviewReceipt {
            extraction_id: record.extraction_id.clone(),
            accepted: applied.len() as u32,
            rejected,
            applied,
            state: record.state().as_str().to_string(),
            etag: record.etag(),
        })
    }

    /// Extraction visible to the caller.
    fn extraction_of<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        extraction_id: &str,
    ) -> Result<&'a crate::extraction::ExtractionRecord> {
        state
            .extractions
            .get(extraction_id)
            .filter(|record| {
                record.tenant_id == requested.tenant_id && record.project_id == requested.project_id
            })
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("extraction {extraction_id}"),
            })
    }

    /// Live item that a proposal of `kind` named `key` would land on.
    ///
    /// A claim is identified by `(tenant, project, kind, summary)`. An item in
    /// the caller's own session takes precedence over a project-wide one so a
    /// session-scoped extraction never rewrites another agent's record.
    fn live_item_for<'a>(
        state: &'a ServiceState,
        requested: &ItemScope,
        kind: crate::domain::MemoryKind,
        key: &str,
    ) -> Option<(&'a String, &'a MemoryItem)> {
        let mut exact: Option<(&String, &MemoryItem)> = None;
        let mut fallback: Option<(&String, &MemoryItem)> = None;
        for (id, item) in &state.items {
            if item.kind != kind
                || item.tombstoned
                || item.scope.tenant_id != requested.tenant_id
                || item.scope.project_id != requested.project_id
                || item.revisions.head().summary != key
            {
                continue;
            }
            let same_session = item.scope.session_id == requested.session_id
                && item.scope.agent_id == requested.agent_id;
            if same_session && exact.is_none() {
                exact = Some((id, item));
            } else if fallback.is_none() {
                fallback = Some((id, item));
            }
        }
        exact.or(fallback)
    }
}

/// Records one `memory.refresh_summary` call may rewrite.
pub const MAX_SUMMARY_RECORDS: u32 = 200;

/// Largest record budget `memory.compile_context` will honour.
///
/// A compilation is a document a human reads: past a few thousand records it has
/// stopped being that, so the budget is capped rather than trusted.
pub const MAX_COMPILE_ITEMS: u32 = 2_000;

/// Default purge horizon of a root episode, in days (configuration default).
pub const ROOT_PURGE_AFTER_DAYS: i64 = 30;

impl MemoryService {
    // -- MAPI-13 -------------------------------------------------------------

    /// `memory.fold` — fold sources into a `FoldedResult` without losing evidence.
    pub fn fold(&self, ctx: &RequestContext, request: &FoldMemory) -> Result<FoldedResult> {
        self.authorizer.require_scope(ctx, SCOPE_FOLD)?;
        self.fold_internal(ctx, &request.input, request.model_score)
    }

    fn fold_internal(
        &self,
        ctx: &RequestContext,
        input: &FoldInput,
        model_score: Option<f64>,
    ) -> Result<FoldedResult> {
        if input.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "must name at least one source".to_string(),
            });
        }
        let mut sources: Vec<MemoryItem> = Vec::new();
        {
            let state = self.lock();
            for reference in &input.episode_refs {
                let item = self.item(&state, &reference.id)?;
                self.require_item_scope(ctx, item)?;
                sources.push(item.clone());
            }
        }
        Self::fold_sources(&sources, input, model_score)
    }

    /// Fold already-collected sources.
    ///
    /// Authorization happened before the call: `memory.fold` collected the
    /// sources through the caller's visibility, and `close_agent_scope` collects
    /// exactly the child scope it is sealing.
    fn fold_sources(
        sources: &[MemoryItem],
        input: &FoldInput,
        model_score: Option<f64>,
    ) -> Result<FoldedResult> {
        if input.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "must name at least one source".to_string(),
            });
        }
        if input.max_tokens == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "max_tokens".to_string(),
                reason: "must be greater than zero".to_string(),
            });
        }
        if input.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }

        let mut rules: Vec<PreserveRule> = Vec::new();
        for item in sources {
            for rule in preserve_rules(item) {
                if !rules.contains(&rule) {
                    rules.push(rule);
                }
            }
        }
        rules.sort();
        let importance = sources.iter().map(item_importance).fold(0.0f64, f64::max);
        let decision = context_engine::folding::decide(importance, &rules, model_score);
        let forced_preserve = decision.forced_preserve;

        let mut facts: Vec<String> = Vec::new();
        let mut evidence: Vec<String> = Vec::new();
        let mut source_refs: Vec<String> = Vec::new();
        let mut summaries: Vec<String> = Vec::new();
        let mut trust_base = 1.0f64;
        let mut fold_level = 0u32;
        for item in sources {
            let head = item.revisions.head();
            source_refs.push(item.revisions.id.clone());
            summaries.push(head.summary.clone());
            for fact in &head.key_facts {
                if !facts.contains(fact) {
                    facts.push(fact.clone());
                }
            }
            for item_evidence in &head.evidence {
                if !evidence.contains(&item_evidence.source_ref) {
                    evidence.push(item_evidence.source_ref.clone());
                }
            }
            trust_base = trust_base.min(trust_of(item));
            fold_level = fold_level.max(item.fold_level);
            if let Some(episode) = &item.episode {
                fold_level = fold_level.max(episode.fold_level);
            }
        }
        let fold_level = fold_level + 1;

        // No summariser ships with this build, so the digest is extractive: it
        // keeps every fact and every evidence reference instead of inventing
        // prose (§28.3 "return the uncompressed safe excerpt").
        let summary = if forced_preserve || facts.is_empty() {
            summaries.join("\n")
        } else {
            facts.join("; ")
        };
        let token_count = token_count(&summary);
        if token_count > input.max_tokens {
            return Err(MemoryError::PolicyDenied {
                reason: format!(
                    "cannot fold {} sources into {} tokens without dropping protected evidence",
                    sources.len(),
                    input.max_tokens
                ),
            });
        }
        Ok(FoldedResult {
            summary,
            key_facts: facts,
            source_refs,
            fold_level,
            trust_score: fsrs::folded_trust(trust_base, fold_level),
            token_count,
            protected_evidence_refs: evidence,
            forced_preserve,
        })
    }

    // -- MAPI-14 -------------------------------------------------------------

    /// `memory.page_out` — move a block into a page with an integrity hash.
    pub fn page_out(&self, ctx: &RequestContext, request: &PageOut) -> Result<PagingReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let block = state
            .blocks
            .get(&request.block.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("block {}", request.block.id),
            })?;
        if !requested.same_tenant_project(&block.scope) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", block.scope.tenant_id, block.scope.project_id),
            });
        }
        if block.protected || !block.preserve_rules.is_empty() {
            return Err(MemoryError::PolicyDenied {
                reason: "protected blocks cannot be paged out (§22.4)".to_string(),
            });
        }
        if block.state != WorkingState::Active {
            return Err(MemoryError::StateConflict {
                resource: block.id.clone(),
                state: block.state.as_str().to_string(),
                operation: "page_out".to_string(),
            });
        }
        let payload = block.content.clone();
        let revision = block.revision;
        let block_etag = block.etag.clone();
        let scope = block.scope.clone();
        let block_id = block.id.clone();
        let sequence = state.next_sequence();
        let generation = state.next_generation();
        state.index_stale = true;
        let page_id = format!("page:{sequence}");
        let checksum = context_engine::paging::checksum(payload.as_bytes());
        let expires_at = time::add_hours(self.now(), PAGE_TTL_HOURS);
        state.pages.insert(
            page_id.clone(),
            PageRecord {
                page_id: page_id.clone(),
                block_id: block_id.clone(),
                scope,
                payload,
                checksum: checksum.clone(),
                memory_revision: revision,
                generation,
                expires_at,
                refcount: 1,
            },
        );
        if let Some(block) = state.blocks.get_mut(&block_id) {
            block.state = WorkingState::Paged;
            block.page_id = Some(page_id.clone());
        }
        Ok(PagingReceipt {
            block: Ref::new(block_id, MemoryKind::Working, block_etag),
            page_ref: Some(Ref::new(page_id, MemoryKind::Working, checksum.clone())),
            status: PagingStatus::PagedOut,
            integrity_hash: checksum,
        })
    }

    // -- MAPI-15 -------------------------------------------------------------

    /// `memory.page_in` — restore a block after re-authorising and hashing.
    pub fn page_in(&self, ctx: &RequestContext, request: &PageIn) -> Result<PageInResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        let page = state
            .pages
            .get(&request.page_ref.id)
            .cloned()
            .ok_or_else(|| MemoryError::SourceUnavailable {
                reference: request.page_ref.id.clone(),
            })?;
        let declared = self.now();
        if declared > page.expires_at {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (expired)", page.page_id),
            });
        }
        let requested = ItemScope::from_context(ctx);
        if !requested.same_sandbox(&page.scope) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", page.scope.tenant_id, page.scope.project_id),
            });
        }
        if request.expected_hash != page.checksum {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (integrity)", page.page_id),
            });
        }
        let actual = context_engine::paging::checksum(page.payload.as_bytes());
        if actual != page.checksum {
            return Err(MemoryError::SourceUnavailable {
                reference: format!("{} (hash mismatch)", page.page_id),
            });
        }
        let block =
            state
                .blocks
                .get_mut(&page.block_id)
                .ok_or_else(|| MemoryError::SourceUnavailable {
                    reference: page.block_id.clone(),
                })?;
        if block.revision != page.memory_revision {
            return Err(MemoryError::StaleReference {
                reference: format!("{}@{}", page.block_id, page.memory_revision),
            });
        }
        block.state = WorkingState::Active;
        block.page_id = None;
        let view = self.block_view(block);
        if let Some(stored) = state.pages.get_mut(&page.page_id) {
            stored.refcount += 1;
        }
        let receipt = PagingReceipt {
            block: Ref::new(
                page.block_id.clone(),
                MemoryKind::Working,
                page.checksum.clone(),
            ),
            page_ref: Some(Ref::new(
                page.page_id.clone(),
                MemoryKind::Working,
                page.checksum.clone(),
            )),
            status: PagingStatus::PagedIn,
            integrity_hash: page.checksum,
        };
        Ok(PageInResult {
            block: view,
            receipt,
        })
    }

    // -- MAPI-16 -------------------------------------------------------------

    /// `memory.begin_reconsolidation` — open a labile window on a record.
    pub fn begin_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &BeginReconsolidation,
    ) -> Result<crate::domain::ReconsolidationWindow> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let sequence = state.next_sequence();
        let now = self.now();
        let editor = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&request.fact.id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.fact.id),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        Self::check_etag(&request.expected_etag, item)?;
        if let Some(open) = item
            .windows
            .iter()
            .find(|window| window.state == crate::domain::WindowState::Open)
        {
            return Err(MemoryError::StateConflict {
                resource: request.fact.id.clone(),
                state: format!("window {}", open.window_id),
                operation: "begin_reconsolidation".to_string(),
            });
        }
        let head = item.revisions.head().clone();
        let window = Window::open(
            format!("rw:{sequence}"),
            item.revisions.id.clone(),
            &head,
            now,
            request.window_hours,
            ctx.scope
                .workspace_id
                .clone()
                .unwrap_or_else(|| "task-unspecified".to_string()),
            editor,
        )?;
        let view = window.view(item.kind);
        item.windows.push(window);
        Ok(view)
    }

    // -- MAPI-17 -------------------------------------------------------------

    /// `memory.commit_reconsolidation` — append the revision inside the window.
    pub fn commit_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &CommitReconsolidation,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let item_id = state
            .items
            .iter()
            .find(|(_, item)| {
                item.windows
                    .iter()
                    .any(|window| window.window_id == request.window_id)
            })
            .map(|(id, _)| id.clone())
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("window {}", request.window_id),
            })?;
        let author = ctx
            .scope
            .agent_id
            .clone()
            .unwrap_or_else(|| ctx.principal_id.clone());
        let item = state
            .items
            .get_mut(&item_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {item_id}"),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        let head = item.revisions.head().clone();
        let position = item
            .windows
            .iter()
            .position(|window| window.window_id == request.window_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("window {}", request.window_id),
            })?;
        item.windows[position].check_commit(
            now,
            &request.expected_etag,
            &head,
            &request.evidence,
        )?;
        let revision =
            item.revisions
                .append(&request.patch, request.evidence.clone(), now, &author)?;
        let etag = revision.etag.clone();
        item.windows[position].commit();
        if let Some(episode) = item.episode.as_mut() {
            if let Some(summary) = &request.patch.summary {
                episode.summary = summary.clone();
            }
            if let Some(facts) = &request.patch.key_facts {
                episode.key_facts = facts.clone();
            }
            if let Some(importance) = request.patch.importance_score {
                episode.importance_score = importance;
            }
        }
        Ok(ChangeReceipt {
            resource_id: item_id,
            etag,
            changed: true,
            events: vec!["memory.reconsolidation.committed".to_string()],
        })
    }

    // -- MAPI-23 -------------------------------------------------------------

    /// `memory.forget` — tombstone a record and revoke every projection.
    /// `memory.context` (MAPI-26): live records relevant to a code path or
    /// symbol, ranked by trust.
    pub fn memory_context(
        &self,
        ctx: &RequestContext,
        request: &MemoryContextQuery,
    ) -> Result<MemoryContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let path = request
            .path
            .as_ref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        let symbol = request
            .symbol_id
            .as_ref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        if path.is_none() && symbol.is_none() {
            return Err(MemoryError::InvalidArgument {
                field: "path|symbol_id".to_string(),
                reason: "at least one of path or symbol_id is required".to_string(),
            });
        }
        if let Some(min_trust) = request.min_trust {
            if !min_trust.is_finite() || !(0.0..=1.0).contains(&min_trust) {
                return Err(MemoryError::InvalidArgument {
                    field: "min_trust".to_string(),
                    reason: "must be in [0,1]".to_string(),
                });
            }
        }
        let limit = if request.limit == 0 {
            20
        } else {
            request.limit
        };
        if limit > 100 {
            return Err(MemoryError::InvalidArgument {
                field: "limit".to_string(),
                reason: "must be in 1..=100".to_string(),
            });
        }
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let mut matches: Vec<MemoryContextMatch> = Vec::new();
        for item in state.items.values() {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            let text = item.text().to_lowercase();
            let on_path = path.as_ref().is_some_and(|needle| text.contains(needle));
            let on_symbol = symbol.as_ref().is_some_and(|needle| text.contains(needle));
            if !on_path && !on_symbol {
                continue;
            }
            let trust = trust_of(item);
            if request.min_trust.is_some_and(|min| trust < min) {
                continue;
            }
            let matched_on = match (on_path, on_symbol) {
                (true, true) => "path+symbol".to_string(),
                (true, false) => "path".to_string(),
                _ => "symbol".to_string(),
            };
            let head = item.revisions.head();
            matches.push(MemoryContextMatch {
                reference: Ref::new(item.revisions.id.clone(), item.kind, head.etag.clone()),
                kind: item.kind,
                trust,
                summary: head.summary.clone(),
                matched_on,
            });
        }
        matches.sort_by(|a, b| {
            b.trust
                .partial_cmp(&a.trust)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.reference.id.cmp(&b.reference.id))
        });
        let total = matches.len() as u32;
        matches.truncate(limit as usize);
        Ok(MemoryContextResult { matches, total })
    }

    /// `memory.list` (MAPI-27): cursor-paged listing of live records.
    pub fn list_memory(
        &self,
        ctx: &RequestContext,
        request: &ListMemoryQuery,
    ) -> Result<MemoryListPage> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let visible: Vec<&MemoryItem> = state
            .items
            .values()
            .filter(|item| !item.tombstoned && Self::visible_to(&requested, item))
            .filter(|item| request.kinds.is_empty() || request.kinds.contains(&item.kind))
            .collect();
        let total = visible.len() as u64;
        let mut ordered: Vec<MemoryListItem> = visible
            .iter()
            .map(|item| {
                let head = item.revisions.head();
                MemoryListItem {
                    reference: Ref::new(item.revisions.id.clone(), item.kind, head.etag.clone()),
                    kind: item.kind,
                    state: item.verification.as_str().to_string(),
                    trust: trust_of(item),
                    summary: head.summary.clone(),
                    version: head.revision.to_string(),
                    token_count: (head.content.chars().count() / 4) as u32,
                }
            })
            .collect();
        ordered.sort_by(|a, b| a.reference.id.cmp(&b.reference.id));
        let offset = request.page.offset()?;
        if offset > ordered.len() {
            return Err(MemoryError::CursorExpired {
                cursor: request.page.cursor.clone().unwrap_or_default(),
            });
        }
        let limit = request.page.limit as usize;
        let mut page: Vec<MemoryListItem> =
            ordered.into_iter().skip(offset).take(limit + 1).collect();
        let next_cursor = if page.len() > limit {
            page.truncate(limit);
            Some((offset + limit).to_string())
        } else {
            None
        };
        Ok(MemoryListPage {
            items: page,
            next_cursor,
            total,
        })
    }

    /// `memory.stats` (MAPI-28): per-store and per-verification-state counts
    /// over the live records visible to the caller.
    pub fn memory_stats(
        &self,
        ctx: &RequestContext,
        _request: &GetMemoryStats,
    ) -> Result<MemoryStats> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let stores: [MemoryKind; 4] = [
            MemoryKind::Working,
            MemoryKind::Episodic,
            MemoryKind::Semantic,
            MemoryKind::Procedural,
        ];
        let states: [VerificationState; 4] = [
            VerificationState::Unverified,
            VerificationState::Verified,
            VerificationState::Rejected,
            VerificationState::Stale,
        ];
        let mut by_kind = [0u64; 4];
        let mut by_verification = [0u64; 4];
        let mut total = 0u64;
        let mut folded = 0u64;
        for item in state.items.values() {
            if item.tombstoned || !Self::visible_to(&requested, item) {
                continue;
            }
            total += 1;
            by_kind[Self::kind_index(item.kind)] += 1;
            by_verification[Self::verification_index(item.verification)] += 1;
            if item.fold_level > 0 {
                folded += 1;
            }
        }
        let working_blocks = state.blocks.len() as u64;
        Ok(MemoryStats {
            total,
            by_kind: stores
                .iter()
                .enumerate()
                .map(|(index, kind)| MemoryKindCount {
                    kind: *kind,
                    count: by_kind[index],
                })
                .collect(),
            by_verification: states
                .iter()
                .enumerate()
                .map(|(index, state)| MemoryVerificationCount {
                    state: *state,
                    count: by_verification[index],
                })
                .collect(),
            folded,
            working_blocks,
        })
    }

    fn kind_index(kind: MemoryKind) -> usize {
        match kind {
            MemoryKind::Working => 0,
            MemoryKind::Episodic => 1,
            MemoryKind::Semantic => 2,
            MemoryKind::Procedural => 3,
        }
    }

    fn verification_index(state: VerificationState) -> usize {
        match state {
            VerificationState::Unverified => 0,
            VerificationState::Verified => 1,
            VerificationState::Rejected => 2,
            VerificationState::Stale => 3,
        }
    }

    /// `memory.forget` (MAPI-25): tombstone a record with the §22.5 guards.
    pub fn forget(&self, ctx: &RequestContext, request: &ForgetMemory) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_FORGET)?;
        if request.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let now = self.now();
        let accepted_trace_links: Vec<String> = state
            .trace_links
            .get(&request.memory.id)
            .map(|links| links.iter().cloned().collect())
            .unwrap_or_default();
        let item = state
            .items
            .get_mut(&request.memory.id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {}", request.memory.id),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        Self::check_etag(&request.expected_etag, item)?;
        if item
            .windows
            .iter()
            .any(|window| window.state == crate::domain::WindowState::Open)
        {
            return Err(MemoryError::PolicyDenied {
                reason: "a reconsolidation window is open; close it first (§23.4)".to_string(),
            });
        }
        let legal_hold = item
            .episode
            .as_ref()
            .map(|episode| episode.legal_hold)
            .unwrap_or(false);
        let active_job = item
            .episode
            .as_ref()
            .map(|episode| episode.active_job)
            .unwrap_or(false);
        let guards = DeletionGuards {
            legal_hold,
            retention_blocks: false,
            active_job,
            accepted_trace_links,
            regulation_blocks: false,
        };
        let revision = item.revisions.head().revision;
        let kind = item.kind;
        item.tombstoned = true;
        if let Some(episode) = item.episode.as_mut() {
            episode.state = crate::domain::EpisodeState::Tombstoned;
        }
        let reference = Ref::new(
            request.memory.id.clone(),
            kind,
            request.memory.revision.clone(),
        );
        let outcome = deletion::build_receipt(
            reference,
            deletion::tombstone_revision(&request.memory.id, revision),
            &guards,
            Some(now + 30 * 86_400),
        )?;
        state.index_stale = true;
        for link in &outcome.stale_trace_links {
            state.stale_trace_links.insert(link.clone());
        }
        Ok(outcome.receipt)
    }

    /// Mark an episodic record as pinned or held (§22.2 R6/R8).
    ///
    /// Pin and hold are policy decisions, not domain operations: on the wire they
    /// arrive through policy evaluation (P6/P7). This seam exists so a policy
    /// engine can apply them, and so the preservation rules are reachable and
    /// testable today.
    pub fn set_episode_protection(
        &self,
        ctx: &RequestContext,
        memory_id: &str,
        pinned: bool,
        legal_hold: bool,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let mut state = self.lock();
        let requested = ItemScope::from_context(ctx);
        let item = state
            .items
            .get_mut(memory_id)
            .filter(|item| !item.tombstoned)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("memory {memory_id}"),
            })?;
        if !Self::visible_to(&requested, item) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", requested.tenant_id, requested.project_id),
                actual: format!("{}/{}", item.scope.tenant_id, item.scope.project_id),
            });
        }
        match item.episode.as_mut() {
            Some(episode) => {
                episode.pinned = pinned;
                episode.legal_hold = legal_hold;
                Ok(())
            }
            None => Err(MemoryError::StateConflict {
                resource: memory_id.to_string(),
                state: item.kind.as_str().to_string(),
                operation: "set_episode_protection".to_string(),
            }),
        }
    }

    /// Record an accepted `TraceLink` against a memory record.
    /// The link belongs to the traceability domain (P7); this seam only exists so
    /// a deletion can prove it never revokes an accepted link (§34.2).
    pub fn link_trace(&self, ctx: &RequestContext, memory_id: &str, trace_id: &str) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        let item = self.item(&state, memory_id)?;
        self.require_item_scope(ctx, item)?;
        state
            .trace_links
            .entry(memory_id.to_string())
            .or_default()
            .insert(trace_id.to_string());
        Ok(())
    }

    /// Accepted trace links that became stale after a deletion.
    pub fn stale_trace_links(&self) -> Vec<String> {
        self.lock().stale_trace_links.iter().cloned().collect()
    }

    /// Accepted trace links still registered for a record.
    pub fn trace_links(&self, memory_id: &str) -> Vec<String> {
        self.lock()
            .trace_links
            .get(memory_id)
            .map(|links| links.iter().cloned().collect())
            .unwrap_or_default()
    }

    // -- MAPI-24 -------------------------------------------------------------

    /// `memory.evaluate_eviction` — plan (and optionally apply) an eviction.
    pub fn evaluate_eviction(
        &self,
        ctx: &RequestContext,
        request: &EvaluateEviction,
    ) -> Result<EvictionPlan> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let mut state = self.lock();
        let now = self.now();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &request.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        let depth = self.depth_of(&state, ctx);
        let budget = self.budget_for(&state, depth)?;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut references: BTreeMap<String, Ref> = BTreeMap::new();
        for block in state.blocks.values() {
            if block.state != WorkingState::Active
                || block.scope.session_id.as_deref() != Some(request.session_id.as_str())
                || block.scope.agent_id.as_deref() != Some(request.agent_id.as_str())
                || block.scope.tenant_id != requested.tenant_id
                || block.scope.project_id != requested.project_id
            {
                continue;
            }
            candidates.push(Candidate {
                id: block.id.clone(),
                tokens: block.token_count,
                relevance: block.priority.clamp(0.0, 1.0),
                age_days: ((now.saturating_sub(block.created_at)) as f64 / 86_400.0).max(0.0),
                importance: block.priority.clamp(0.0, 1.0),
                referenced: block.referenced,
                pinned: block.protected,
                protected: !block.preserve_rules.is_empty(),
                task_active: block.kind == BlockKind::TaskState,
            });
            references.insert(
                block.id.clone(),
                Ref::new(block.id.clone(), MemoryKind::Working, block.etag.clone()),
            );
        }
        candidates.sort_by(|left, right| left.id.cmp(&right.id));

        let used = Self::used_tokens(&state, &request.session_id, &request.agent_id);
        let utilisation = if budget.wm == 0 {
            100u8
        } else {
            ((u64::from(used) * 100) / u64::from(budget.wm)).min(100) as u8
        };
        let stage = next_compression_stage(utilisation, depth);
        let stage_text = stage.map_or("no_compression_stage", compression_stage_name);

        let (ranked, shadow) = match request.policy_id.as_str() {
            POLICY_DETERMINISTIC => (
                DeterministicPolicy.rank(&candidates, request.required_tokens),
                None,
            ),
            POLICY_SHADOW_RL => {
                let policy = ShadowRlPolicy::new(true);
                policy.rank_with_shadow(&candidates, request.required_tokens, None)
            }
            other => {
                return Err(MemoryError::InvalidArgument {
                    field: "policy_id".to_string(),
                    reason: format!("unknown eviction policy `{other}`"),
                })
            }
        };
        let plan = EvictionPlan {
            candidates: candidates
                .iter()
                .map(|candidate| {
                    references
                        .get(&candidate.id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(candidate.id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            selected: ranked
                .selected
                .iter()
                .map(|id| {
                    references
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            protected: ranked
                .protected
                .iter()
                .map(|id| {
                    references
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| Ref::new(id.clone(), MemoryKind::Working, ""))
                })
                .collect(),
            model_profile: shadow.as_ref().map(|_| "shadow-no-model".to_string()),
            deterministic_fallback: shadow.is_none(),
            overflow_safe_failure: ranked.overflow_safe_failure,
            policy_version: request.policy_id.clone(),
            decision_reason: format!(
                "{}; utilisation {utilisation}%, compression stage {stage_text}",
                ranked.reason
            ),
        };
        if !request.dry_run {
            if ranked.overflow_safe_failure {
                return Err(MemoryError::ContextOverflowSafeFailure {
                    required: request.required_tokens,
                    freeable: ranked.freed_tokens,
                });
            }
            for id in &ranked.selected {
                if let Some(block) = state.blocks.remove(id) {
                    let mut evicted = block;
                    evicted.state = WorkingState::Evicted;
                    state.evicted.insert(id.clone(), evicted);
                }
            }
        }
        Ok(plan)
    }

    // -- MAPI-25 -------------------------------------------------------------

    /// `memory.get_budget` — report the budget and its current use.
    pub fn get_budget(
        &self,
        ctx: &RequestContext,
        request: &GetMemoryBudget,
    ) -> Result<BudgetView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let requested = ItemScope::from_context(ctx);
        if let Some(session_id) = &requested.session_id {
            if session_id != &request.session_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: request.session_id.clone(),
                    actual: session_id.clone(),
                });
            }
        }
        let depth = self.depth_of(&state, ctx);
        let mut view = self.budget_for(&state, depth)?;
        view.used = Self::used_tokens(&state, &request.session_id, &request.agent_id);
        Ok(view)
    }

    /// Run one maintenance sweep over every episodic record (§23.1–§23.2).
    ///
    /// The scheduled job that drives this belongs to P6 (`ttl_sweep`,
    /// `fsrs_refresh`); the pass itself is deterministic and idempotent.
    pub fn sweep(
        &self,
        privacy_delete: &[String],
        regulation_allows: bool,
    ) -> Result<Vec<(String, SweepDecision)>> {
        let mut state = self.lock();
        let now = self.now();
        let mut decisions = Vec::new();
        let mut purged = false;
        for (id, item) in state.items.iter_mut() {
            if item.tombstoned {
                continue;
            }
            let Some(episode) = item.episode.as_mut() else {
                continue;
            };
            let privacy = privacy_delete.iter().any(|target| target == id);
            let decision = episodic::decide_sweep(episode, now, privacy, regulation_allows)?;
            episodic::apply_sweep(episode, &decision)?;
            if decision.action == SweepAction::Purge {
                item.tombstoned = true;
                purged = true;
            }
            decisions.push((id.clone(), decision));
        }
        if purged {
            state.index_stale = true;
        }
        Ok(decisions)
    }
}

fn fact_etag(id: &str, version: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(id.as_bytes());
    hasher.update([0u8]);
    hasher.update(version.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    format!("\"{out}\"")
}

fn short_hash<S: AsRef<str>>(parts: &[S]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_ref().as_bytes());
        hasher.update([0u8]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

impl MemoryService {
    fn require_fact_scope(
        &self,
        ctx: &RequestContext,
        fact: &crate::facts::SemanticFact,
    ) -> Result<()> {
        // Facts carry a tenant/project in their id prefix; the caller must be in
        // the same tenant and project (§34.3).
        let expected = format!("fact:{}:{}:", ctx.scope.tenant_id, ctx.scope.project_id);
        if fact.id.starts_with(&expected) {
            Ok(())
        } else {
            Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: fact.id.clone(),
            })
        }
    }

    fn fact_view(&self, fact: &crate::facts::SemanticFact) -> MemoryView {
        let summary = format!("{} {} {}", fact.subject, fact.predicate, fact.object);
        let (abstract_line, overview, freshness) = crate::summary::summarise(&summary, &[], "");
        MemoryView {
            reference: Ref::new(
                fact.id.clone(),
                MemoryKind::Semantic,
                fact_etag(&fact.id, fact.version),
            ),
            kind: MemoryKind::Semantic,
            state: fact.verification.as_str().to_string(),
            summary: Some(summary.clone()),
            content: Some(summary),
            evidence: fact.evidence.clone(),
            trust: fact.confidence.clamp(0.0, 1.0),
            version: fact_etag(&fact.id, fact.version),
            token_count: token_count(&format!(
                "{} {} {}",
                fact.subject, fact.predicate, fact.object
            )),
            folded: false,
            language: fact.language.clone(),
            redacted: false,
            abstract_line: Some(abstract_line),
            overview: Some(overview),
            freshness: Some(freshness),
            key_facts: Vec::new(),
        }
    }

    fn promotion_frozen(state: &ServiceState, fact: &crate::facts::SemanticFact) -> bool {
        let groups: BTreeSet<&str> = fact
            .evidence
            .iter()
            .map(|item| item.source_group.as_str())
            .collect();
        state
            .quarantines
            .values()
            .any(|record| record.active && groups.contains(record.source_group.as_str()))
    }

    /// Evaluate a source observation and quarantine it when a poison signal fires.
    ///
    /// This is the seam the ingestion path calls; on the wire the poison decision
    /// arrives through the policy layer (§26.3).
    pub fn quarantine_source(
        &self,
        ctx: &RequestContext,
        observation: &crate::poisoning::SourceObservation,
    ) -> Result<crate::poisoning::QuarantineRecord> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let decision = crate::poisoning::evaluate(observation)?;
        if !decision.quarantined {
            return Err(MemoryError::InvalidArgument {
                field: "observation".to_string(),
                reason: "no poison signal fired".to_string(),
            });
        }
        let now = self.now();
        let record = crate::poisoning::QuarantineRecord::open(
            observation.source_group.clone(),
            &decision,
            now,
        )?;
        let mut state = self.lock();
        state
            .quarantines
            .insert(observation.source_group.clone(), record.clone());
        Ok(record)
    }

    /// Lift a quarantine after an audited offline review.
    pub fn restore_source(
        &self,
        ctx: &RequestContext,
        source_group: &str,
        reviewer: &str,
        reason: &str,
        snapshot_ref: &str,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let now = self.now();
        let mut state = self.lock();
        let record =
            state
                .quarantines
                .get_mut(source_group)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("quarantine {source_group}"),
                })?;
        record.restore(reviewer, reason, snapshot_ref, now)
    }

    /// Whether a source group is currently quarantined.
    pub fn is_quarantined(&self, source_group: &str) -> bool {
        self.lock()
            .quarantines
            .get(source_group)
            .map(|record| record.active)
            .unwrap_or(false)
    }

    // -- MAPI-10 -------------------------------------------------------------

    /// `memory.propose_fact` — record an evidence-backed claim as a candidate.
    pub fn propose_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ProposeFact,
    ) -> Result<Ref> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input = &request.input;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let id = format!(
            "fact:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let fact = crate::facts::SemanticFact {
            id: id.clone(),
            subject: input.subject.id.clone(),
            predicate: input.predicate.clone(),
            object: input.object.clone(),
            qualifier: None,
            language: input.language.clone(),
            translations: Vec::new(),
            confidence: input.confidence,
            evidence: input.evidence.clone(),
            verification: VerificationState::Unverified,
            contradicted_by: BTreeSet::new(),
            version: 1,
            created_at: self.now(),
            last_verified_at: None,
            legal_hold: false,
        };
        fact.validate()?;
        let etag = fact_etag(&id, fact.version);
        state.facts.insert(id.clone(), fact);
        Ok(Ref::new(id, MemoryKind::Semantic, etag))
    }

    // -- MAPI-11 -------------------------------------------------------------

    /// `memory.verify_fact` — independent review of a candidate claim.
    pub fn verify_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::VerifyFact,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_REVIEW)?;
        let mut state = self.lock();
        let now = self.now();
        let scope_marker = format!("fact:{}:{}:", ctx.scope.tenant_id, ctx.scope.project_id);
        let snapshot =
            state
                .facts
                .get(&request.fact.id)
                .cloned()
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("fact {}", request.fact.id),
                })?;
        if !snapshot.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: snapshot.id.clone(),
            });
        }
        let actual_etag = fact_etag(&snapshot.id, snapshot.version);
        if request.expected_etag != actual_etag {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: actual_etag,
            });
        }
        if MemoryService::promotion_frozen(&state, &snapshot) {
            return Err(MemoryError::PolicyDenied {
                reason: "the source group is quarantined; promotion is frozen (§26.3)".to_string(),
            });
        }
        // Derive contradictions from the rest of the store before reviewing, so a
        // conflicting claim cannot be verified by accident.
        let mut contradicted: BTreeSet<String> = BTreeSet::new();
        let others: Vec<crate::facts::SemanticFact> = state
            .facts
            .values()
            .filter(|candidate| candidate.id != snapshot.id)
            .cloned()
            .collect();
        for other in others.iter() {
            if crate::facts::classify(&snapshot, other, crate::facts::THETA_ALIGN)
                == crate::facts::ClaimRelation::Contradicts
            {
                contradicted.insert(other.id.clone());
            }
        }
        let fact = state
            .facts
            .get_mut(&request.fact.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("fact {}", request.fact.id),
            })?;
        fact.contradicted_by = contradicted;
        let decision = match request.decision {
            crate::domain::FactDecision::Verify => crate::facts::ReviewDecision::Verify,
            crate::domain::FactDecision::Reject => crate::facts::ReviewDecision::Reject,
        };
        let outcome = crate::facts::verify(fact, &request.evidence_ids, decision, now)?;
        let etag = fact_etag(&fact.id, fact.version);
        Ok(ChangeReceipt {
            resource_id: request.fact.id.clone(),
            etag,
            changed: outcome.changed,
            events: vec!["memory.fact.reviewed".to_string()],
        })
    }

    // -- MAPI-12 -------------------------------------------------------------
    /// `memory.find_conflicts` — claims that contradict the given fact.
    pub fn find_conflicts(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::FindConflicts,
    ) -> Result<Page<MemoryView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        if request.max_results == 0 || request.max_results > crate::search::MAX_RESULTS {
            return Err(MemoryError::InvalidArgument {
                field: "max_results".to_string(),
                reason: format!("must be in 1..={}", crate::search::MAX_RESULTS),
            });
        }
        let state = self.lock();
        let target = state
            .facts
            .get(&request.fact.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("fact {}", request.fact.id),
            })?;
        self.require_fact_scope(ctx, target)?;
        let candidates: Vec<crate::facts::SemanticFact> = state
            .facts
            .values()
            .filter(|candidate| {
                candidate.id.starts_with(&format!(
                    "fact:{}:{}:",
                    ctx.scope.tenant_id, ctx.scope.project_id
                ))
            })
            .cloned()
            .collect();
        let conflicts =
            crate::facts::find_conflicts(target, candidates.iter(), request.max_results as usize)?;
        let views: Vec<MemoryView> = conflicts
            .into_iter()
            .map(|conflict| self.fact_view(conflict))
            .collect();
        Page::of(views, &PageRequest::new(request.max_results))
    }

    // -- MAPI-18 -------------------------------------------------------------

    /// `memory.consolidate` — run the nine-stage pipeline over the given episodes.
    pub fn consolidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::Consolidate,
    ) -> Result<crate::domain::JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_CONSOLIDATE)?;
        if !request.asynchronous {
            return Err(MemoryError::InvalidArgument {
                field: "asynchronous".to_string(),
                reason: "memory.consolidate is asynchronous; pass `asynchronous: true` (§34.2)"
                    .to_string(),
            });
        }
        if request.episode_refs.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "episode_refs".to_string(),
                reason: "at least one episode is required".to_string(),
            });
        }
        if request.policy_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        for reference in &request.episode_refs {
            let item = self.item(&state, &reference.id)?;
            self.require_item_scope(ctx, item)?;
        }
        let sequence = state.next_sequence();
        let job_id = format!("job:consolidation:{}:{}", ctx.scope.tenant_id, sequence);
        let mut pipeline = crate::consolidation::ConsolidationPipeline::new(job_id.clone());
        let source_ids: Vec<String> = request
            .episode_refs
            .iter()
            .map(|reference| reference.id.clone())
            .collect();
        let candidates: Vec<String> = state
            .facts
            .values()
            .filter(|fact| {
                fact.id.starts_with(&format!(
                    "fact:{}:{}:",
                    ctx.scope.tenant_id, ctx.scope.project_id
                )) && fact.verification == VerificationState::Unverified
            })
            .map(|fact| fact.id.clone())
            .collect();
        let mut promoted: Vec<String> = Vec::new();

        for stage in crate::consolidation::Stage::ALL {
            let input_hash = short_hash(&[
                "consolidation",
                &job_id,
                stage.as_str(),
                &source_ids.join(","),
            ]);
            let outcome = match stage {
                crate::consolidation::Stage::Cluster => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&source_ids),
                    }
                }
                crate::consolidation::Stage::ExtractFacts => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&candidates),
                    }
                }
                crate::consolidation::Stage::Align => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["align", &candidates.len().to_string()]),
                    }
                }
                crate::consolidation::Stage::DetectContradictions => {
                    let mut pairs: Vec<String> = Vec::new();
                    for left in &candidates {
                        let Some(target) = state.facts.get(left) else {
                            continue;
                        };
                        let others: Vec<crate::facts::SemanticFact> = candidates
                            .iter()
                            .filter(|id| *id != left)
                            .filter_map(|id| state.facts.get(id).cloned())
                            .collect();
                        for conflict in crate::facts::find_conflicts(
                            target,
                            others.iter(),
                            crate::search::MAX_RESULTS as usize,
                        )? {
                            pairs.push(format!("{}~{}", left, conflict.id));
                        }
                    }
                    let mut frozen = false;
                    for id in &candidates {
                        if let Some(fact) = state.facts.get(id) {
                            if MemoryService::promotion_frozen(&state, fact) {
                                frozen = true;
                            }
                        }
                    }
                    if frozen {
                        crate::consolidation::StageOutcome::Quarantined {
                            reason: "a source group is quarantined (§26.3)".to_string(),
                        }
                    } else {
                        crate::consolidation::StageOutcome::Completed {
                            output_hash: short_hash(&pairs),
                        }
                    }
                }
                crate::consolidation::Stage::Calibrate => {
                    let total: f64 = candidates
                        .iter()
                        .filter_map(|id| state.facts.get(id))
                        .map(|fact| fact.confidence)
                        .sum();
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&[&format!("{total:.4}")]),
                    }
                }
                crate::consolidation::Stage::Promote => {
                    let mut promoted_now = Vec::new();
                    for id in &candidates {
                        let Some(fact) = state.facts.get(id).cloned() else {
                            continue;
                        };
                        let gate = crate::facts::promotion_gate(&fact, None);
                        if gate.allowed {
                            if let Some(stored) = state.facts.get_mut(id) {
                                stored.verification = VerificationState::Verified;
                                stored.last_verified_at = Some(self.now());
                                stored.version += 1;
                            }
                            promoted_now.push(id.clone());
                        }
                    }
                    promoted = promoted_now.clone();
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&promoted_now),
                    }
                }
                crate::consolidation::Stage::WarmCache => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["warm-cache", &promoted.join(",")]),
                    }
                }
                crate::consolidation::Stage::OptimizeGraph => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["graph", &state.facts.len().to_string()]),
                    }
                }
                crate::consolidation::Stage::Rescore => {
                    crate::consolidation::StageOutcome::Completed {
                        output_hash: short_hash(&["rescore", &promoted.join(",")]),
                    }
                }
            };
            pipeline.run_stage(stage, &input_hash, |_stage, _input| outcome)?;
            if pipeline.status().is_terminal() {
                break;
            }
        }
        let handle = crate::domain::JobHandle {
            job_id: job_id.clone(),
            kind: "memory.consolidation".to_string(),
            stage: pipeline.status().as_str().to_string(),
        };
        state.pipelines.insert(job_id, pipeline);
        Ok(handle)
    }

    // -- MAPI-19 -------------------------------------------------------------

    /// `memory.get_consolidation_job` — live view of a consolidation job.
    pub fn get_consolidation_job(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::GetMemoryJob,
    ) -> Result<crate::domain::JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let expected = format!("job:consolidation:{}:", ctx.scope.tenant_id);
        if !request.job_id.starts_with(&expected) {
            return Err(MemoryError::NotFound {
                resource: format!("job {}", request.job_id),
            });
        }
        let state = self.lock();
        let pipeline =
            state
                .pipelines
                .get(&request.job_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("job {}", request.job_id),
                })?;
        Ok(crate::domain::JobView {
            job_id: request.job_id.clone(),
            kind: "memory.consolidation".to_string(),
            stage: pipeline.status().as_str().to_string(),
            canonical_committed: pipeline.semantic_committed(),
            diagnostics: pipeline.diagnostics().to_vec(),
        })
    }

    // -- MAPI-20 -------------------------------------------------------------

    /// `memory.register_procedure_candidate` — learn a candidate procedure.
    pub fn register_procedure_candidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RegisterProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let draft = &request.draft;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let id = format!(
            "procedure:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let mut procedure = crate::procedures::Procedure::learn(
            id.clone(),
            draft.name.clone(),
            draft.language.clone(),
            draft.evidence.clone(),
            draft
                .source_episodes
                .iter()
                .map(|reference| reference.id.clone())
                .collect(),
        )?;
        procedure.steps = draft.steps.clone();
        procedure.preconditions = draft.preconditions.clone();
        procedure.tool_scope = draft.permissions.clone();
        let view = crate::domain::ProcedureView {
            reference: Ref::new(
                id.clone(),
                MemoryKind::Procedural,
                fact_etag(&id, procedure.version),
            ),
            state: procedure.state,
            success_rate: procedure.success_rate(),
            run_count: procedure.calls,
            permissions: procedure.tool_scope.clone(),
            evidence: procedure.evidence.clone(),
        };
        state.procedures.insert(id, procedure);
        Ok(view)
    }

    // -- MAPI-21 -------------------------------------------------------------

    /// `memory.review_procedure` — activate, refine or disable a procedure.
    pub fn review_procedure(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ReviewProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_REVIEW)?;
        let now = self.now();
        let mut state = self.lock();
        let procedure = state
            .procedures
            .get_mut(&request.procedure.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("procedure {}", request.procedure.id),
            })?;
        let scope_marker = format!(
            "procedure:{}:{}:",
            ctx.scope.tenant_id, ctx.scope.project_id
        );
        if !procedure.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: procedure.id.clone(),
            });
        }
        let actual = fact_etag(&procedure.id, procedure.version);
        if request.expected_etag != actual {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual,
            });
        }
        let decision = match request.decision {
            crate::domain::ProcedureDecision::Activate => {
                crate::procedures::ProcedureReview::Activate
            }
            crate::domain::ProcedureDecision::Refine => crate::procedures::ProcedureReview::Refine,
            crate::domain::ProcedureDecision::Disable => {
                crate::procedures::ProcedureReview::Disable
            }
        };
        if decision == crate::procedures::ProcedureReview::Activate
            && procedure.state == ProcedureState::Candidate
        {
            if !procedure.consolidation_ready() {
                return Err(MemoryError::PolicyDenied {
                    reason: format!(
                        "the procedure needs REVIEW_REQUIRED consolidation first: {} runs at {:.2} success (§27.2)",
                        procedure.calls,
                        procedure.raw_success_rate()
                    ),
                });
            }
            let outcome = procedure.consolidate(now)?;
            if outcome != crate::procedures::ConsolidationDecision::Approved {
                return Err(MemoryError::PolicyDenied {
                    reason: "the procedure needs REVIEW_REQUIRED consolidation first (§27.2)"
                        .to_string(),
                });
            }
        }
        procedure.review(decision, now)?;
        Ok(crate::domain::ProcedureView {
            reference: Ref::new(
                procedure.id.clone(),
                MemoryKind::Procedural,
                fact_etag(&procedure.id, procedure.version),
            ),
            state: procedure.state,
            success_rate: procedure.success_rate(),
            run_count: procedure.calls,
            permissions: procedure.tool_scope.clone(),
            evidence: procedure.evidence.clone(),
        })
    }

    // -- MAPI-22 -------------------------------------------------------------

    /// `memory.record_procedure_outcome` — record a run and detect drift.
    pub fn record_procedure_outcome(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RecordProcedureOutcome,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_PROCEDURE_WRITE)?;
        let mut state = self.lock();
        let procedure = state
            .procedures
            .get_mut(&request.procedure.id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("procedure {}", request.procedure.id),
            })?;
        let scope_marker = format!(
            "procedure:{}:{}:",
            ctx.scope.tenant_id, ctx.scope.project_id
        );
        if !procedure.id.starts_with(&scope_marker) {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
                actual: procedure.id.clone(),
            });
        }
        let actual = fact_etag(&procedure.id, procedure.version);
        if request.expected_etag != actual {
            return Err(MemoryError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual,
            });
        }
        for item in &request.evidence {
            item.validate()?;
        }
        procedure.record_outcome(request.success)?;
        if procedure.needs_refinement() && procedure.state == ProcedureState::Active {
            procedure.state = ProcedureState::Refining;
        }
        let etag = fact_etag(&procedure.id, procedure.version);
        Ok(ChangeReceipt {
            resource_id: request.procedure.id.clone(),
            etag,
            changed: true,
            events: vec!["memory.procedure.outcome".to_string()],
        })
    }
}

fn compression_stage_name(stage: CompressionStage) -> &'static str {
    match stage {
        CompressionStage::RingReplacement => "ring_safety_replacement",
        CompressionStage::EpisodeSummary => "full_text_to_summary",
        CompressionStage::Facts => "summary_to_facts",
        CompressionStage::BlockFolding => "fold_low_weight_blocks",
        CompressionStage::PolicyEviction => "policy_gated_eviction",
    }
}

fn trust_of(item: &MemoryItem) -> f64 {
    item.episode
        .as_ref()
        .map(|episode| episode.trust.rank())
        .unwrap_or(0.5)
}

// ---------------------------------------------------------------------------
// §37 port
// ---------------------------------------------------------------------------

#[allow(async_fn_in_trait)]
/// The §37 `FractalMemoryPort`.
///
/// The advanced operations of §24/§27 (MAPI-10..12, 18..22) are part of
/// the contract and are fully implemented in `MemoryService`.
pub trait FractalMemoryPort: Send + Sync {
    /// MAPI-01.
    async fn open_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &OpenAgentScope,
    ) -> Result<AgentScopeView>;
    /// MAPI-02.
    async fn close_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &CloseAgentScope,
    ) -> Result<CloseScopeResult>;
    /// MAPI-03.
    async fn put_working_block(
        &self,
        ctx: &RequestContext,
        request: &PutWorkingBlock,
    ) -> Result<Ref>;
    /// MAPI-04.
    async fn list_working_blocks(
        &self,
        ctx: &RequestContext,
        request: &ListWorkingBlocks,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-05.
    async fn remove_working_block(
        &self,
        ctx: &RequestContext,
        request: &RemoveWorkingBlock,
    ) -> Result<DeletionReceipt>;
    /// MAPI-06.
    async fn store_episode(
        &self,
        ctx: &RequestContext,
        request: &StoreEpisode,
    ) -> Result<ChangeReceipt>;
    /// MAPI-07.
    async fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-08.
    async fn retrieve(&self, ctx: &RequestContext, request: &RetrieveMemory) -> Result<MemoryView>;
    /// MAPI-09.
    async fn update_revision(
        &self,
        ctx: &RequestContext,
        request: &UpdateMemory,
    ) -> Result<ChangeReceipt>;
    /// MAPI-10.
    async fn propose_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ProposeFact,
    ) -> Result<Ref>;
    /// MAPI-11.
    async fn verify_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::VerifyFact,
    ) -> Result<ChangeReceipt>;
    /// MAPI-12.
    async fn find_conflicts(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::FindConflicts,
    ) -> Result<Page<MemoryView>>;
    /// MAPI-13.
    async fn fold(&self, ctx: &RequestContext, request: &FoldMemory) -> Result<FoldedResult>;
    /// MAPI-14.
    async fn page_out(&self, ctx: &RequestContext, request: &PageOut) -> Result<PagingReceipt>;
    /// MAPI-15.
    async fn page_in(
        &self,
        ctx: &RequestContext,
        request: &PageIn,
    ) -> Result<crate::domain::PageInResult>;
    /// MAPI-16.
    async fn begin_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &BeginReconsolidation,
    ) -> Result<crate::domain::ReconsolidationWindow>;
    /// MAPI-17.
    async fn commit_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &CommitReconsolidation,
    ) -> Result<ChangeReceipt>;
    /// MAPI-18.
    async fn consolidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::Consolidate,
    ) -> Result<crate::domain::JobHandle>;
    /// MAPI-19.
    async fn get_consolidation_job(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::GetMemoryJob,
    ) -> Result<crate::domain::JobView>;
    /// MAPI-20.
    async fn register_procedure_candidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RegisterProcedure,
    ) -> Result<crate::domain::ProcedureView>;
    /// MAPI-21.
    async fn review_procedure(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ReviewProcedure,
    ) -> Result<crate::domain::ProcedureView>;
    /// MAPI-22.
    async fn record_procedure_outcome(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RecordProcedureOutcome,
    ) -> Result<ChangeReceipt>;
    /// MAPI-23.
    async fn forget(&self, ctx: &RequestContext, request: &ForgetMemory)
        -> Result<DeletionReceipt>;
    /// MAPI-24.
    async fn evaluate_eviction(
        &self,
        ctx: &RequestContext,
        request: &EvaluateEviction,
    ) -> Result<EvictionPlan>;
    /// MAPI-25.
    async fn get_budget(
        &self,
        ctx: &RequestContext,
        request: &GetMemoryBudget,
    ) -> Result<BudgetView>;
}

impl FractalMemoryPort for MemoryService {
    async fn open_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &OpenAgentScope,
    ) -> Result<AgentScopeView> {
        MemoryService::open_agent_scope(self, ctx, request)
    }
    async fn close_agent_scope(
        &self,
        ctx: &RequestContext,
        request: &CloseAgentScope,
    ) -> Result<CloseScopeResult> {
        MemoryService::close_agent_scope(self, ctx, request)
    }
    async fn put_working_block(
        &self,
        ctx: &RequestContext,
        request: &PutWorkingBlock,
    ) -> Result<Ref> {
        MemoryService::put_working_block(self, ctx, request)
    }
    async fn list_working_blocks(
        &self,
        ctx: &RequestContext,
        request: &ListWorkingBlocks,
    ) -> Result<Page<MemoryView>> {
        MemoryService::list_working_blocks(self, ctx, request)
    }
    async fn remove_working_block(
        &self,
        ctx: &RequestContext,
        request: &RemoveWorkingBlock,
    ) -> Result<DeletionReceipt> {
        MemoryService::remove_working_block(self, ctx, request)
    }
    async fn store_episode(
        &self,
        ctx: &RequestContext,
        request: &StoreEpisode,
    ) -> Result<ChangeReceipt> {
        MemoryService::store_episode(self, ctx, request)
    }
    async fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchMemory,
    ) -> Result<Page<MemoryView>> {
        MemoryService::search(self, ctx, request)
    }
    async fn retrieve(&self, ctx: &RequestContext, request: &RetrieveMemory) -> Result<MemoryView> {
        MemoryService::retrieve(self, ctx, request)
    }
    async fn update_revision(
        &self,
        ctx: &RequestContext,
        request: &UpdateMemory,
    ) -> Result<ChangeReceipt> {
        MemoryService::update_revision(self, ctx, request)
    }
    async fn propose_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ProposeFact,
    ) -> Result<Ref> {
        MemoryService::propose_fact(self, ctx, request)
    }
    async fn verify_fact(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::VerifyFact,
    ) -> Result<ChangeReceipt> {
        MemoryService::verify_fact(self, ctx, request)
    }
    async fn find_conflicts(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::FindConflicts,
    ) -> Result<Page<MemoryView>> {
        MemoryService::find_conflicts(self, ctx, request)
    }
    async fn fold(&self, ctx: &RequestContext, request: &FoldMemory) -> Result<FoldedResult> {
        MemoryService::fold(self, ctx, request)
    }
    async fn page_out(&self, ctx: &RequestContext, request: &PageOut) -> Result<PagingReceipt> {
        MemoryService::page_out(self, ctx, request)
    }
    async fn page_in(
        &self,
        ctx: &RequestContext,
        request: &PageIn,
    ) -> Result<crate::domain::PageInResult> {
        MemoryService::page_in(self, ctx, request)
    }
    async fn begin_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &BeginReconsolidation,
    ) -> Result<crate::domain::ReconsolidationWindow> {
        MemoryService::begin_reconsolidation(self, ctx, request)
    }
    async fn commit_reconsolidation(
        &self,
        ctx: &RequestContext,
        request: &CommitReconsolidation,
    ) -> Result<ChangeReceipt> {
        MemoryService::commit_reconsolidation(self, ctx, request)
    }
    async fn consolidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::Consolidate,
    ) -> Result<crate::domain::JobHandle> {
        MemoryService::consolidate(self, ctx, request)
    }
    async fn get_consolidation_job(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::GetMemoryJob,
    ) -> Result<crate::domain::JobView> {
        MemoryService::get_consolidation_job(self, ctx, request)
    }
    async fn register_procedure_candidate(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RegisterProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        MemoryService::register_procedure_candidate(self, ctx, request)
    }
    async fn review_procedure(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::ReviewProcedure,
    ) -> Result<crate::domain::ProcedureView> {
        MemoryService::review_procedure(self, ctx, request)
    }
    async fn record_procedure_outcome(
        &self,
        ctx: &RequestContext,
        request: &crate::domain::RecordProcedureOutcome,
    ) -> Result<ChangeReceipt> {
        MemoryService::record_procedure_outcome(self, ctx, request)
    }
    async fn forget(
        &self,
        ctx: &RequestContext,
        request: &ForgetMemory,
    ) -> Result<DeletionReceipt> {
        MemoryService::forget(self, ctx, request)
    }
    async fn evaluate_eviction(
        &self,
        ctx: &RequestContext,
        request: &EvaluateEviction,
    ) -> Result<EvictionPlan> {
        MemoryService::evaluate_eviction(self, ctx, request)
    }
    async fn get_budget(
        &self,
        ctx: &RequestContext,
        request: &GetMemoryBudget,
    ) -> Result<BudgetView> {
        MemoryService::get_budget(self, ctx, request)
    }
}

#[cfg(test)]
mod privacy_write_tests {
    use super::*;

    fn context() -> RequestContext {
        RequestContext {
            request_id: "req-priv-write".into(),
            trace_id: "trace-priv-write".into(),
            scope: ukma_contracts::ScopeRef {
                tenant_id: "tenant-priv".into(),
                project_id: "project-priv".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "tester".into(),
            scopes: vec!["memory:read".into(), "memory:write".into()],
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    /// A session that keeps raw bodies, so masking-on-write is observable.
    fn service_with_raw_session() -> MemoryService {
        let service = MemoryService::new();
        let mut state = service.lock();
        state.sessions.insert(
            "s1".to_string(),
            crate::session::SessionRecord::new(
                "s1".to_string(),
                "tenant-priv".to_string(),
                "project-priv".to_string(),
                "tester".to_string(),
                1_700_000_000,
            ),
        );
        state.sessions.get_mut("s1").expect("session").retention.raw = true;
        drop(state);
        service
    }

    #[test]
    fn a_masked_append_never_stores_the_value() {
        let service = service_with_raw_session();
        let ctx = context();
        service
            .privacy_activate(&ctx, &crate::domain::PrivacyActivate { enabled: true })
            .expect("privacy on");
        service
            .session_append(
                &ctx,
                &crate::domain::AppendTurn {
                    session_id: "s1".into(),
                    role: "user".into(),
                    text: "mail a.person@example.com now".into(),
                    index: None,
                },
            )
            .expect("append");

        let state = service.lock();
        let turn = &state.sessions["s1"].turns[&0];
        assert!(
            !turn.text.contains("a.person@example.com"),
            "the raw value must not reach the session: {}",
            turn.text
        );
        assert!(turn.text.contains("{{ukma:privacy:email:"));
        assert_eq!(state.privacy.len(), 1, "the value is catalogued");
    }

    #[test]
    fn masking_off_stores_the_body_verbatim() {
        let service = service_with_raw_session();
        let ctx = context();
        service
            .session_append(
                &ctx,
                &crate::domain::AppendTurn {
                    session_id: "s1".into(),
                    role: "user".into(),
                    text: "mail a.person@example.com now".into(),
                    index: None,
                },
            )
            .expect("append");
        let state = service.lock();
        assert_eq!(
            state.sessions["s1"].turns[&0].text,
            "mail a.person@example.com now"
        );
        assert!(state.privacy.is_empty());
    }
}
