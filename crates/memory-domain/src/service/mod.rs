//! The memory service: working memory, episodic lifecycle, folding, eviction,
//! paging, reconsolidation, agent scopes and deletion.
//!
//! Operations implemented by this build (P5 scope): MAPI-01..09, 13..17, 23..25.
//! The advanced operations of §27/§24 (fact promotion, consolidation DAG,
//! procedures, multilingual alignment) are fully implemented.

mod maintenance;

pub use gateway::{
    AtRestEncryption, CipherEncryption, GatewayProxy, DEFAULT_GATEWAY_PORT, GATEWAY_PORT_ENV,
};
pub use maintenance::{
    ConsolidationCandidate, ConsolidationPort, MaintenanceReport, PackCompleted, TranslationSeed,
};

pub(crate) use std::collections::{BTreeMap, BTreeSet};
pub(crate) use std::sync::{Arc, Mutex, MutexGuard};

pub(crate) use context_engine::{
    allocate, b_eff, check_allocation, next_compression_stage, Candidate, CompressionStage,
    DeterministicPolicy, EvictionPolicy, PreserveRule, Reserves, ShadowRlPolicy,
};
pub(crate) use embedding_engine::EmbeddingPort;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use storage_ports::{ArtifactPort, OutboxEvent, OutboxPort, Retention};
pub(crate) use ukma_contracts::{RequestContext, ScopeRef};

use self::snapshot::SnapshotProjectState;
pub(crate) use crate::deletion::{self, DeletionGuards};
pub(crate) use crate::domain::{
    build_page, AbstractGenerate, AbstractGenerateResult, AbstractJob, AbstractJobStatus,
    AbstractStatus, AbstractStatusResult, AclGet, AclGetResult, AclPolicy, AclSet, AclSetResult,
    AclView, AgentScopeGrant, AgentScopeView, AgentStatus, AppendTurn, AppliedProposal,
    BeginReconsolidation, BlockKind, BudgetView, ChangeReceipt, CloseAgentScope, CloseScopeResult,
    CommitReconsolidation, CommitSession, CompileContext, CompileRule, CompiledContextView,
    CompiledSectionView, CompiledSourceView, ContextLevel, DeleteSession, DeletionReceipt,
    DetailLevel, EvaluateEviction, EvictionPlan, ExtractionDiff, ExtractionDiffEntry,
    ExtractionDiffRequest, ExtractionReceipt, FoldInput, FoldMemory, FoldedResult, ForgetMemory,
    GetMemoryBudget, GetMemoryStats, GetSession, ListMemoryQuery, ListSessions, ListSkills,
    ListWorkingBlocks, MemoryContextMatch, MemoryContextQuery, MemoryContextResult, MemoryError,
    MemoryKind, MemoryKindCount, MemoryLayers, MemoryLayersResult, MemoryListItem, MemoryListPage,
    MemoryPatch, MemoryStats, MemoryVerificationCount, MemoryView, MergeGate, MergeGateResult,
    OpenAgentScope, Page, PageIn, PageInResult, PageOut, PageRequest, PagingReceipt, PagingStatus,
    PrivacyActivate, PrivacyDetectionView, PrivacyEntry, PrivacyEntryView, PrivacyGet, PrivacyScan,
    PrivacyScanResult, PrivacyStateView, PrivacyUpsert, ProcedureState, PutWorkingBlock,
    RecallPolicySet, RecallPolicySetResult, Ref, RefreshSummary, RegisterSkill, Remember,
    RememberResult, RemoveWorkingBlock, RenderPathVars, RenderPathVarsResult, Result,
    RetrieveMemory, ReviewExtraction, ReviewReceipt, RuleCondition, RuleSearch, RuleSearchHit,
    RuleSearchResult, RuleView, SearchMemory, SessionAutoCommitPolicySet,
    SessionAutoCommitPolicySetResult, SessionCommit, SessionDeletionReceipt, SessionSummary,
    SessionView, SkillAudit, SkillAuditEntry, SkillAuditResult, SkillDetail, SkillFind,
    SkillFindHit, SkillFindResult, SkillGet, SkillSummary, SkillValidate, SkillValidateResult,
    SkillView, StoreEpisode, StoreExtraction, SummaryRefreshReceipt, SummaryView, Trust,
    TurnReceipt, TurnView, UpdateMemory, UserSignalReceipt, UserSignalRecord, ValiditySet,
    ValiditySetResult, VerificationState, WorkingState, RULE_SEARCH_MAX_RESULTS,
    SKILL_FIND_MAX_RESULTS,
};
pub(crate) use crate::episodic::{self, Episode, SweepAction, SweepDecision};
pub(crate) use crate::fsrs::{self, FsrsState};
pub(crate) use crate::reconsolidation::{MemoryRecord, Window};
pub(crate) use crate::scope::{self, ParentAuthority};
pub(crate) use crate::search::{self, SearchDocument};
pub(crate) use crate::time::{self, format_rfc3339};
use gateway::{GatewayKeyState, GatewayProfile, GatewayUpstream, UpstreamUsageState};
/// An LLM narrative author for `memory.compile_context` (ADR-065 / ADR-090).
/// The domain never calls a model itself (ADR-065). The port authors the
/// narrative over the cited sources `(id, kind, text)`; the structured
/// sections, sources and budget math stay deterministic, and the digest
/// always covers the markdown actually served. Fail-closed (INV-06): a
/// port error serves the deterministic rendering — a quality regression,
/// never a silent degradation.
pub trait CompileAuthorPort: Send + Sync {
    fn author(&self, sources: &[(String, String, String)]) -> Result<String>;
}

/// A translation cache the maintenance worker can warm without the domain
/// owning a model. `language` is the source language tag to warm.
///
/// History: OP-C1 (2026-12) recorded the port as deliberately unwired — no
/// implementation existed anywhere, so `translation_cache_warm` was
/// unavailable by design. **ML-A6 (2027-01, docs/UKMA_L0-L5_Multilingual_Plan.md)
/// adds the first implementation**: [`crate::translation_cache::InMemoryTranslationCache`],
/// fed by `memory.review_extraction`'s accepted translations. The absence of
/// an attached cache is still reported honestly (never a silent skip).
pub trait TranslationCachePort: Send + Sync {
    /// Warm the cache for `language` (the source language to count) from the
    /// approved translations the service offers (`seeds`) and the entries the
    /// cache already holds; returns the live entries counted for `language`.
    ///
    /// `seeds` is the canonical projection (`MemoryItem.translations`): a warm
    /// rebuilds the derived cache from it without an LLM (ML-A6). A cache that
    /// cannot hold seeds (a read-only double) may ignore them — the canonical
    /// `translations[]` stays the record.
    fn warm(&self, language: &str, now: i64, seeds: &[TranslationSeed]) -> Result<u64>;

    /// Record one accepted translation under its full key (ML-A6).
    ///
    /// The default is a **named refusal** (INV-06): a read-only cache never
    /// pretends to have written. Implementations that store entries override
    /// it; the producer (`review_extraction`) treats a refusal as "the cache
    /// is a derived projection" and keeps the canonical attachment.
    fn put(
        &self,
        _key: &crate::language::TranslationCacheKey,
        _translated: &str,
        _now: i64,
    ) -> Result<()> {
        Err(MemoryError::CapabilityUnavailable {
            capability: "translation cache write".into(),
        })
    }

    /// Read one entry back, or `None` when absent **or expired** (ML-A6).
    ///
    /// The default answers `Ok(None)`: a cache that never stored anything is
    /// honestly empty, never an error.
    fn get(
        &self,
        _key: &crate::language::TranslationCacheKey,
        _now: i64,
    ) -> Result<Option<String>> {
        Ok(None)
    }
}

/// Scope needed to read memory.
pub const SCOPE_READ: &str = "memory:read";
/// Scope needed for a tenant-wide (superuser) read.
///
/// A `tenant_wide` search/list relaxes the sandbox check to tenant/project so
/// a `None`-scoped reader (the admin / HTTP server) can see episodic and
/// working records from every sandbox in the tenant. Gated on this scope so a
/// normal sandboxed caller can never widen its own view by setting
/// `tenant_wide: true` without it (§26.4, §34.3).
pub const SCOPE_TENANT_ADMIN: &str = "memory:tenant_admin";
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
    /// FSRS retention histogram: records per gate (delete/compress/keep).
    /// Only populated when episodes carry stored FSRS state; empty otherwise.
    pub retention_histogram: Vec<(String, usize)>,
}
/// Archive/list/delete a conversation session (§34.2, ADR-064).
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
/// Scope needed to write a `ukma://` namespace resource (ADR-080).
pub const SCOPE_NAMESPACE_WRITE: &str = "namespace:write";
/// Scope needed to read the read-only virtual-FS namespace semantics
/// (tripstream C2, ADR-089).
pub const SCOPE_NAMESPACE_READ: &str = "namespace:read";
/// Scope needed to read the live context (ADR-081).
pub const SCOPE_LIVE_READ: &str = "live:read";
/// Scope needed to invoke the live context (ADR-081).
pub const SCOPE_LIVE_INVOKE: &str = "live:invoke";
/// Scope needed to share a namespace resource (ADR-097).
pub const SCOPE_PEERS_SHARE: &str = "peers:share";
/// Scope needed to list peer grants (ADR-097).
pub const SCOPE_PEERS_LIST: &str = "peers:list";
/// Scope needed to revoke a peer grant (ADR-097).
pub const SCOPE_PEERS_REVOKE: &str = "peers:revoke";
/// Scope needed to inspect a peer grant (ADR-097).
pub const SCOPE_PEERS_STATUS: &str = "peers:status";
/// Scope needed to read gateway upstreams (Phase 12 S01, ADR-101).
pub const SCOPE_GATEWAY_READ: &str = "gateway:read";
/// Scope needed to write gateway upstreams (Phase 12 S01, ADR-101).
pub const SCOPE_GATEWAY_WRITE: &str = "gateway:write";
/// Scope needed to reset capture or purge gateway-stored data (S03, ADR-103).
pub const SCOPE_GATEWAY_ADMIN: &str = "gateway:admin";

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
        let mut guard = ukma_types::lock::lock_recover(&self.now);
        *guard += seconds;
    }

    /// Set the clock.
    pub fn set(&self, seconds: i64) {
        let mut guard = ukma_types::lock::lock_recover(&self.now);
        *guard = seconds;
    }
}

impl MemoryClock for FixedClock {
    fn now(&self) -> i64 {
        *ukma_types::lock::lock_recover(&self.now)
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
    /// Authorized translations accepted through `memory.review_extraction`
    /// (§25.4). This is the first real producer of translation data on the
    /// item store: a translation is inert until a reviewer accepts the
    /// extraction that proposed it, and it never replaces the original text.
    /// Empty keeps the pre-existing shape (additive, wire-compatible).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub translations: Vec<crate::facts::Translation>,
    /// Append-only explicit user feedback (§3.5), written by
    /// `memory.user_signal_record`. Signals are ranking input for promotion
    /// review; they never rewrite content, verification or ACLs. Empty keeps
    /// the pre-existing shape (additive).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_signals: Vec<crate::facts::UserSignalEntry>,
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

    /// The indexed text of the item: its own text plus every accepted
    /// translation, so a query in the translation's language can retrieve the
    /// claim (FMA §5.2.5 lexical side, without the translation-max machinery
    /// that needs per-variant scoring). Translations are indexed as-is; the
    /// original is never replaced.
    fn indexed_text(&self) -> String {
        let mut text = self.text();
        for translation in &self.translations {
            text.push(' ');
            text.push_str(&translation.text);
        }
        text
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
    /// Stored review receipts for idempotent replay of
    /// `memory.review_extraction`, keyed by idempotency key. Persisted so a
    /// replay of the same key + params survives a restart.
    review_receipts: BTreeMap<String, ReviewReceipt>,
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
    /// L0/L1 sidecars (ADR-067): derived artefacts, persisted so a cold read
    /// of `detail` need not recompute them; the shown coverage stays auditable.
    summaries: BTreeMap<String, crate::summary::SummarySidecar>,
    /// `namespace:write` abstract-generation jobs (MAPI-38, ADR-055).
    abstract_jobs: BTreeMap<String, crate::domain::AbstractJob>,
    /// The recall policy (W-2.8, ADR-INT-014 U10): mode + fallback + version/etag.
    recall_policy: crate::domain::RecallPolicyState,
    /// `memory.remember` records (W-2.9, ADR-INT-014): keyed by the
    /// `(scope, kind, content)` fingerprint; one record per content (dedup).
    remembered: BTreeMap<String, crate::domain::RememberedMemory>,
    /// The session auto-commit policy (W-2.10, ADR-INT-014): enabled +
    /// trigger + min_turns + version/etag.
    session_auto_commit_policy: crate::domain::SessionAutoCommitPolicyState,
    /// Per-namespace ACLs (W-2.11, ADR-INT-002): keyed by the namespace
    /// ref; each entry holds the direct rules + policy + version/etag.
    /// Inheritance is by namespace-ref path prefix (deny-by-default).
    acl: BTreeMap<String, crate::domain::AclEntry>,
    /// Privacy catalog (ADR-069): the values a masked body refers to.
    privacy: ukma_privacy::Catalog,
    /// Masking policy for this scope (M9-S08-T7): look-for, never-mask, caller rules.
    privacy_config: ukma_privacy::Config,
    /// Whether new writes are masked in this scope.
    privacy_enabled: bool,
    /// Durable extraction requests raised by `memory.session_commit`
    /// (`extract: true`). The worker (M9-S05) drains these; the domain only
    /// records them so a commit is never a lost request.
    extraction_requests: BTreeMap<String, ExtractionRequest>,
    /// Writable `ukma://` namespace resources (ADR-080), keyed by
    /// `tenant|project|path`.
    namespaces: BTreeMap<String, NamespaceResource>,
    /// Peer grants (ADR-097), keyed by grant id.
    peer_grants: BTreeMap<String, crate::domain::PeerGrant>,
    /// Import provenance (ADR-098), keyed by import key. The key is the
    /// idempotency identity: same key + same content replay, same key with
    /// different content conflicts.
    imports: BTreeMap<String, crate::domain::ImportProvenance>,
    /// Seeded external live MCP servers (ADR-081), keyed by endpoint. An
    /// endpoint that is never seeded is unreachable (fail-closed).
    live_servers: BTreeMap<String, Vec<LiveToolSpec>>,
    /// Registered live context nodes (ADR-081), keyed by
    /// `tenant|project|node_id`.
    live_nodes: BTreeMap<String, LiveNode>,
    /// Mounted live tools (ADR-081), keyed by `tenant|project|mount_id`.
    live_mounts: BTreeMap<String, LiveMountRecord>,
    /// Gateway upstream registry (Phase 12 S01, ADR-101), keyed by
    /// `tenant|project|identifier`. The API key is sealed at rest (INV-18).
    gateway_upstreams: BTreeMap<String, GatewayUpstream>,
    /// Gateway context profiles (Phase 12 S02, ADR-102), keyed by
    /// `tenant|project|identifier`.
    gateway_profiles: BTreeMap<String, GatewayProfile>,
    /// Per-upstream usage (Phase 12 S02, ADR-102), keyed by
    /// `tenant|project|upstream`; fed by the S04 data plane.
    upstream_usage: BTreeMap<String, UpstreamUsageState>,
    /// Gateway keys (S03, ADR-103), keyed by `tenant|project|key`
    /// (sealed secret; never renders in a view or a log).
    gateway_keys: BTreeMap<String, GatewayKeyState>,
    /// Gateway capture privacy catalog (ADR-103): M9-S08 redaction.
    gateway_catalog: ukma_privacy::Catalog,
    /// Gateway capture privacy configuration (the default categories).
    gateway_privacy_config: ukma_privacy::Config,
    key_sequence: u64,
    /// Snapshot domain (S05, ADR-105/ADR-106), keyed by `tenant|project`.
    snapshot_projects: BTreeMap<String, SnapshotProjectState>,
    /// Skill change history (Phase 12 S11, ADR-110), keyed by skill name.
    /// Append-only: a `skill_register` appends one entry per new version.
    skill_audit_log: BTreeMap<String, Vec<SkillAuditRecord>>,
    /// The derived `memory.skill_find` projection (ADR-110): per live skill,
    /// the `name + description` text, its tokens and (when the profile is
    /// wired) its embedding. Rebuilt on demand; never canonical data.
    skill_index: crate::skill::SkillFindIndex,
    /// Set by every skill mutation; the next `skill_find` rebuilds once.
    skill_index_stale: bool,
    /// The derived `memory.rule_search` projection (ADR-111): per live
    /// rule, the rendered conditions text and (when the profile is
    /// wired) its embedding. Rebuilt on demand; never canonical data.
    rule_index: crate::skill::RuleSearchIndex,
    /// Set by every rule mutation; the next `rule_search` rebuilds once.
    rule_index_stale: bool,
    /// The gateway context window (tokens), set by `gateway.new_context`
    /// (CAPI-60); `None` until it is set for the first time.
    gateway_context_window: Option<u32>,
    /// The gateway context etag (the optimistic-concurrency token for
    /// `gateway.new_context`); rotated on every window write.
    gateway_context_etag: String,
    /// Handover notes recorded by `gateway.new_context` (CAPI-60),
    /// newest last; the previous context is handed over, never lost
    /// silently.
    gateway_handovers: Vec<crate::domain::HandoverNote>,
}

/// One append-only entry of a skill's change history (Phase 12 S11, ADR-110).
/// Stored as the canonical form (epoch instant); the wire view re-formats
/// the instant to RFC 3339.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SkillAuditRecord {
    /// The version this entry produced.
    version: u64,
    /// The writer (the scope's agent id, or the principal).
    writer: String,
    /// The instant of the write (epoch seconds).
    at: i64,
    /// `registered` (a new skill) or `updated` (a version bump).
    action: String,
}

/// A writable `ukma://` namespace resource (ADR-080; attributes per
/// Phase 12, ADR-109).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct NamespaceResource {
    /// Canonical path, e.g. `ukma://t/p/memory/entity-1`.
    path: String,
    /// Domain segment (`memory`, `session`, `skill`, `rule`, `document`,
    /// `live`).
    domain: String,
    /// Entity inside the domain.
    entity_id: String,
    /// Artifact ref of the content.
    content_ref: String,
    /// Optimistic-concurrency etag (covers content revision **and** the
    /// attributes revision, ADR-109: a metadata change moves the revision
    /// identity, mirroring ADR-108).
    etag: String,
    /// Content revision tag.
    revision: String,
    /// Owning tenant.
    tenant_id: String,
    /// Owning project.
    project_id: String,
    /// The agent that created the resource; `None` means tenant-shared
    /// (S11-S09, ADR-097).
    owner_agent_id: Option<String>,
    /// String→string attributes (ADR-109; the ADR-108 design).
    attrs: std::collections::BTreeMap<String, String>,
    /// The attributes revision (a changed attribute set advances it; a
    /// content write keeps it).
    attrs_revision: u64,
    /// The resource's detected language tag (ML-C2): set on a content write
    /// from a **decided** detection only (vocabulary or script-unique; an
    /// `und-*` candidate or an undetermined answer is never stored — the
    /// honest absence, which routes the vector to shard 0). Carried forward
    /// on move/copy (same content, same language). `#[serde(default)]` keeps
    /// pre-ML-C2 persisted resources loadable.
    #[serde(default)]
    language: Option<String>,
}

/// Read projection of a namespace resource (ADR-083 WebDAV surface).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamespaceEntry {
    /// Canonical path.
    pub path: String,
    /// Domain segment.
    pub domain: String,
    /// Entity inside the domain.
    pub entity_id: String,
    /// Artifact ref of the content.
    pub content_ref: String,
    /// Etag observed by the reader.
    pub etag: String,
    /// Revision observed by the reader.
    pub revision: String,
    /// The resource's attributes (ADR-109).
    pub attrs: std::collections::BTreeMap<String, String>,
    /// Whether the resource is a directory node (`mkdir`, ADR-109).
    pub is_collection: bool,
}

/// One tool of a live MCP server's catalog (ADR-081).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LiveToolSpec {
    /// Tool name.
    name: String,
    /// What the tool does.
    description: String,
    /// Whether the tool may execute without an explicit confirmation.
    read_only: bool,
}

/// A registered live context node (ADR-081).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LiveNode {
    /// Node id.
    node_id: String,
    /// `stdio` or `http`.
    transport: String,
    /// The external server's endpoint.
    endpoint: String,
    /// Last probe state: `reachable` / `unreachable`.
    status: String,
    /// The tool catalog discovered at register/sync.
    catalog: Vec<LiveToolSpec>,
    /// Owning tenant.
    tenant_id: String,
    /// Owning project.
    project_id: String,
}

/// A mounted live tool (ADR-081): a tool pinned under a `live/...` target
/// with provenance and a version that a catalog sync bumps.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LiveMountRecord {
    /// Mount id.
    mount_id: String,
    /// The node the tool lives on.
    node_id: String,
    /// The pinned tool.
    tool_name: String,
    /// The `live/...` namespace target.
    target: String,
    /// Whether the mount executes transparently.
    read_only: bool,
    /// `live.{node}.{tool}`.
    provenance: String,
    /// `v{n}`; bumped by a catalog sync that changes the pinned tool.
    version: String,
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
    /// Durable outbox for at-least-once domain event publication (ADR-066).
    /// When `None` (in-memory mode) events are not recorded.
    outbox: Option<Arc<dyn OutboxPort>>,
    /// The scope every outbox event is enqueued under.
    outbox_scope: Option<ScopeRef>,
    /// Audit trail of event enqueue failures (INV-06: never silently
    /// degrade). A failed enqueue never aborts the caller's mutation, but
    /// it is recorded here and returned to the caller.
    event_failures: Mutex<Vec<EventDeliveryFailure>>,
    /// Immutable artifact store. When `None` (in-memory mode) archived turn
    /// bodies are never scrubbed, because there is no durable copy (ADR-064).
    artifacts: Option<Arc<dyn ArtifactPort>>,
    /// Consolidation engine (ADR-065 port). When `None`, the `consolidation`
    /// job is honestly reported unavailable.
    consolidation: Option<Arc<dyn ConsolidationPort>>,
    /// Translation cache (ADR-065 port). When `None`, the
    /// `translation_cache_warm` job is honestly reported unavailable.
    translation_cache: Option<Arc<dyn TranslationCachePort>>,
    /// LLM narrative author for `memory.compile_context` (ADR-065 /
    /// ADR-090 port). When `None` the compilation is purely
    /// deterministic; a port error always falls back to the deterministic
    /// rendering (INV-06).
    compile_author: Option<Arc<dyn CompileAuthorPort>>,
    /// Calibrated score threshold for the planned-merge page (MC-RETRIEVE-04).
    /// A record is kept only if its merged RRF score is at least this fraction
    /// of the best record's score. `0.0` (the default) disables the floor and
    /// preserves exact v1 behaviour; a deployment calibrates it to its own
    /// score distribution. The ratio, not an absolute constant, is what makes
    /// it calibrated: the RRF scale is per-query, so a fixed number would not
    /// transfer. The best record always survives (it is 100% of itself).
    score_floor: f64,
    /// Vector store the namespace ops synchronise against (ADR-080 INV-12).
    /// `None` (in-memory mode) means no vector state exists to sync.
    vector: Option<Arc<dyn storage_ports::VectorPort>>,
    /// Profile every namespace vector is stored under (ADR-080).
    namespace_profile: String,
    /// At-rest sealing for gateway secrets (Phase 12 S01, ADR-101,
    /// INV-18). When `None`, a write that would seal an API key fails
    /// closed with `GATEWAY_UNAVAILABLE` (named, never plaintext).
    encryption: Option<Arc<dyn AtRestEncryption>>,
    /// Static injection content source for `namespace.bootstrap_inject`
    /// (W-2.15, ADR-INT-009). When `None`, the injection set is empty.
    bootstrap_source: Option<Arc<dyn self::bootstrap::BootstrapSource>>,
    /// CJK analyser for the retrieval index and query parsing (FC-C4 port).
    /// When `None`, CJK text keeps the historical single-character
    /// granularity; a composition-attached analyser upgrades both the indexed
    /// documents and the query tokens together (the two must never diverge).
    cjk_analyzer: Option<Arc<dyn crate::search::CjkAnalyzer>>,
    /// Diacritic folding for the retrieval index and the query path (ML-B7,
    /// `[language] folding`). Off by default. When on, the index folds document
    /// text and the query path folds the query, so `café` meets `cafe`; both
    /// sides are toggled together (the two must never diverge).
    fold: bool,
}

/// A recorded event enqueue failure (the INV-06 audit trail).
#[derive(Debug, Clone)]
pub struct EventDeliveryFailure {
    /// The event type that could not be enqueued.
    pub event_type: String,
    /// The aggregate the event belongs to.
    pub aggregate_ref: String,
    /// The revision the event was issued for.
    pub revision: u64,
    /// The outbox error that caused the failure.
    pub detail: String,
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
            outbox: None,
            outbox_scope: None,
            event_failures: Mutex::new(Vec::new()),
            artifacts: None,
            consolidation: None,
            translation_cache: None,
            compile_author: None,
            score_floor: 0.0,
            vector: None,
            namespace_profile: "namespace".to_string(),
            encryption: None,
            bootstrap_source: None,
            cjk_analyzer: None,
            fold: false,
        }
    }

    /// Attach the CJK analyser used by the retrieval index and the query
    /// parser (FC-C4). Wire this before the first write: the analyser is part
    /// of how documents are tokenized, and attaching it later would leave
    /// already-indexed tokens produced by a different segmentation.
    pub fn with_cjk_analyzer(mut self, analyzer: Arc<dyn crate::search::CjkAnalyzer>) -> Self {
        self.cjk_analyzer = Some(analyzer);
        self
    }

    /// Toggle diacritic folding for retrieval (ML-B7, `[language] folding`).
    ///
    /// Off by default. When on, the retrieval index folds document text and the
    /// query path folds the query, so an accented document meets a plain query
    /// (`café` ↔ `cafe`). Wire this before the first write and before the first
    /// search: the index and the query path must fold the same way, or their
    /// tokens stop matching. Enabling it later requires a full index rebuild to
    /// re-tokenize existing documents (the same contract as the CJK analyser).
    pub fn with_diacritic_fold(mut self, fold: bool) -> Self {
        self.fold = fold;
        self
    }

    /// Whether diacritic folding is enabled for this service's retrieval path
    /// (ML-B7). A status probe: the composition root and the operator's config
    /// check can read it back without touching the index.
    pub fn diacritic_fold(&self) -> bool {
        self.fold
    }

    /// The CJK analyser attached for retrieval (ML-D2): the status probe the
    /// capability surface (`system.capabilities`) projects. `None` is the
    /// historical single-character CJK granularity — the absence of an
    /// analyser, reported honestly rather than as a named one.
    pub fn cjk_analyzer(&self) -> Option<&Arc<dyn crate::search::CjkAnalyzer>> {
        self.cjk_analyzer.as_ref()
    }

    /// The active embedding profile when an embedder is wired (ML-D2): the
    /// capability surface projects this as the deployment's embedding model.
    /// `None` when no embedder is attached (lexical-only retrieval) — an
    /// honest absence, never a fabricated model name.
    pub fn embedding_model(&self) -> Option<&str> {
        if self.embedder.is_some() {
            Some(self.embedding_profile.as_str())
        } else {
            None
        }
    }

    /// Attach at-rest sealing for gateway secrets (Phase 12 S01, ADR-101,
    /// INV-18). Without it, a write that would seal an API key fails closed
    /// with `GATEWAY_UNAVAILABLE` (named, never plaintext).
    pub fn with_at_rest_encryption(mut self, port: Arc<dyn AtRestEncryption>) -> Self {
        self.encryption = Some(port);
        self
    }

    /// Attach the vector store the namespace ops synchronise against
    /// (ADR-080 INV-12): a write re-embeds, a move updates the uri, a
    /// remove deletes — and a sync failure fails the op and rolls back.
    pub fn with_vector(mut self, port: Arc<dyn storage_ports::VectorPort>) -> Self {
        self.vector = Some(port);
        self
    }

    /// Calibrate the score threshold for the planned-merge page
    /// (MC-RETRIEVE-04). `ratio` must be in `[0.0, 1.0]`; `0.0` disables the
    /// floor (the default, v1 behaviour). The floor is relative to the best
    /// record's merged score, so it adapts to each query's score scale.
    pub fn with_score_floor(mut self, ratio: f64) -> Self {
        assert!(
            (0.0..=1.0).contains(&ratio),
            "score floor ratio must be in [0.0, 1.0], got {ratio}"
        );
        self.score_floor = ratio;
        self
    }

    /// Attach a persistence backend (enables `flush()` and `restore()`).
    pub fn with_persistence(
        mut self,
        backend: Arc<dyn crate::persistence::PersistenceBackend>,
    ) -> Self {
        self.persistence = Some(backend);
        self
    }

    /// Attach a durable outbox under which domain events are published
    /// at-least-once (ADR-066). Without it, mutation events are not recorded
    /// (in-memory mode).
    pub fn with_outbox(mut self, port: Arc<dyn OutboxPort>, scope: ScopeRef) -> Self {
        self.outbox = Some(port);
        self.outbox_scope = Some(scope);
        self
    }

    /// Attach an immutable artifact store (ADR-064). With it, archived turn
    /// bodies are written to a durable artifact *before* they are scrubbed
    /// from the live session; without it, bodies are never scrubbed (no
    /// durable copy, so destroying them would lose data).
    pub fn with_artifacts(mut self, port: Arc<dyn ArtifactPort>) -> Self {
        self.artifacts = Some(port);
        self
    }

    /// Attach a consolidation engine (ADR-065 port). Enables the
    /// `consolidation` maintenance job; without it the job stays
    /// `CAPABILITY_UNAVAILABLE` (INV-06).
    pub fn with_consolidation(mut self, port: Arc<dyn ConsolidationPort>) -> Self {
        self.consolidation = Some(port);
        self
    }

    /// Attach a translation cache (ADR-065 port). Enables the
    /// `translation_cache_warm` maintenance job; without it the job stays
    /// `CAPABILITY_UNAVAILABLE` (INV-06).
    ///
    /// ML-A6 (2027-01, docs/UKMA_L0-L5_Multilingual_Plan.md) ships the first
    /// implementation — [`crate::translation_cache::InMemoryTranslationCache`]
    /// — and the composition root attaches it, so this setter has a production
    /// caller. The cache is a derived projection fed by
    /// `memory.review_extraction`'s accepted translations and rebuilt by
    /// `translation_cache_warm` from the canonical `translations[]`.
    pub fn with_translation_cache(mut self, port: Arc<dyn TranslationCachePort>) -> Self {
        self.translation_cache = Some(port);
        self
    }

    /// Attach an LLM narrative author (ADR-065 / ADR-090 port). Without it
    /// `memory.compile_context` is purely deterministic; with it the model
    /// authors the narrative over the cited sources, and any port error
    /// falls back to the deterministic rendering (INV-06).
    pub fn with_compile_author(mut self, port: Arc<dyn CompileAuthorPort>) -> Self {
        self.compile_author = Some(port);
        self
    }

    /// Whether a durable outbox is attached.
    pub fn is_evented(&self) -> bool {
        self.outbox.is_some()
    }

    /// Emit a `system.pack.completed` event for an export or import (ADR-066).
    /// A `None` outbox is an honest no-op (in-memory mode). A failed enqueue
    /// is recorded in [`Self::event_delivery_failures`] and returned to the
    /// caller (the pack handler logs it; the pack itself has succeeded).
    pub fn emit_pack_completed(&self, event: &PackCompleted<'_>) -> Result<()> {
        let payload = serde_json::json!({
            "pack_id": event.pack_id,
            "kind": event.kind,
            "direction": event.direction,
            "entries": event.entries,
            "digest": event.digest,
            "encrypted": event.encrypted,
            "revision": event.revision,
        });
        self.enqueue_event(
            "system.pack.completed",
            event.pack_id,
            event.revision,
            None,
            payload,
        )
    }

    /// Publish one registered domain event on the durable outbox.
    ///
    /// For the surfaces that share this service's outbox but are not memory
    /// mutations themselves — the OAuth broker (ADR-094) and the chat turn
    /// (ADR-093). The payload is closed (§40.6): identity and counters only,
    /// never user text. A `None` outbox is an honest no-op and a failed enqueue
    /// lands in [`Self::event_delivery_failures`], never aborting the caller.
    pub fn publish_event(
        &self,
        event_type: &str,
        aggregate_ref: &str,
        revision: u64,
        payload: serde_json::Value,
    ) {
        self.record_event(event_type, aggregate_ref, revision, None, payload);
    }

    /// Record one registered domain event on the durable outbox without
    /// aborting the caller's mutation.
    ///
    /// A `None` outbox is an honest no-op (in-memory mode). A failed enqueue
    /// never aborts the mutation (INV-06: never silently degrade): it is
    /// recorded in [`Self::event_delivery_failures`] for the maintenance
    /// worker and diagnostics, which is the surface the caller relies on.
    fn record_event(
        &self,
        event_type: &str,
        aggregate_ref: &str,
        revision: u64,
        idempotency_key: Option<String>,
        payload: serde_json::Value,
    ) {
        // The failure is recorded in the audit trail by `enqueue_event`;
        // the mutation stands and the caller's operation completes.
        drop(self.enqueue_event(
            event_type,
            aggregate_ref,
            revision,
            idempotency_key,
            payload,
        ));
    }

    /// Enqueue one registered domain event on the durable outbox.
    ///
    /// A `None` outbox is an honest no-op (in-memory mode). A failed enqueue
    /// is recorded in [`Self::event_delivery_failures`] (INV-06: never
    /// silently degrade) and returned to the caller.
    fn enqueue_event(
        &self,
        event_type: &str,
        aggregate_ref: &str,
        revision: u64,
        idempotency_key: Option<String>,
        payload: serde_json::Value,
    ) -> Result<()> {
        if let (Some(outbox), Some(scope)) = (&self.outbox, &self.outbox_scope) {
            let event = OutboxEvent {
                event_id: format!("{event_type}:{aggregate_ref}:{revision}"),
                event_type: event_type.to_string(),
                event_version: 1,
                aggregate_ref: aggregate_ref.to_string(),
                aggregate_revision: revision,
                payload,
                idempotency_key,
            };
            if let Err(error) = outbox.enqueue(scope, event) {
                ukma_types::lock::lock_recover(&self.event_failures).push(EventDeliveryFailure {
                    event_type: event_type.to_string(),
                    aggregate_ref: aggregate_ref.to_string(),
                    revision,
                    detail: format!("{error}"),
                });
                return Err(MemoryError::CapabilityUnavailable {
                    capability: "outbox".into(),
                });
            }
        }
        Ok(())
    }

    /// Whether a persistence backend is attached.
    pub fn is_persistent(&self) -> bool {
        self.persistence.is_some()
    }

    /// The audit trail of event enqueue failures (INV-06: never silently
    /// degrade). A failed enqueue never aborts a mutation; it is recorded
    /// here for the maintenance worker and diagnostics. Callers whose sole
    /// purpose is the event (e.g. `emit_pack_completed`) also receive the
    /// error and surface it (log).
    pub fn event_delivery_failures(&self) -> Vec<EventDeliveryFailure> {
        ukma_types::lock::lock_recover(&self.event_failures)
            .iter()
            .cloned()
            .collect()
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

    /// OP-D3 (2026-12-31): no caller in this workspace (dead_public.py); kept as surface.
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
        // M9-S11-T7: FSRS retention histogram from stored episode state.
        let mut delete_count = 0usize;
        let mut compress_count = 0usize;
        let mut keep_count = 0usize;
        for item in &live {
            if let Some(episode) = &item.episode {
                if let Ok(r) = fsrs::retrievability_at(
                    episode.last_review,
                    self.now(),
                    episode.fsrs.stability_days,
                ) {
                    match fsrs::retention_gate(r).unwrap() {
                        crate::fsrs::RetentionGate::DeleteCandidate => delete_count += 1,
                        crate::fsrs::RetentionGate::CompressCandidate => compress_count += 1,
                        crate::fsrs::RetentionGate::Keep => keep_count += 1,
                    }
                }
            }
        }
        let mut retention_histogram: Vec<(String, usize)> = Vec::new();
        if delete_count > 0 {
            retention_histogram.push(("delete_candidate".to_string(), delete_count));
        }
        if compress_count > 0 {
            retention_histogram.push(("compress_candidate".to_string(), compress_count));
        }
        if keep_count > 0 {
            retention_histogram.push(("keep".to_string(), keep_count));
        }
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
            retention_histogram,
        }
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (dead_public.py); kept as surface.
    /// Whether masking is on for this service.
    pub fn privacy_active(&self) -> bool {
        self.lock().privacy_enabled
    }

    /// How many records the retrieval index holds.
    pub fn index_documents(&self) -> u64 {
        self.lock().index.len() as u64
    }

    /// The profile id the retrieval index's vector channel was built for
    /// (`None` when the vector channel is off). ML-B8: exposed so an operator
    /// (and the same-dimension profile-switch test) can see which model the
    /// index currently embeds under; `rebuild_index` re-keys it when the active
    /// `embedding_profile` changes.
    pub fn index_vector_profile(&self) -> Option<String> {
        self.lock().index.vector_profile_id().map(str::to_string)
    }

    /// The published index generation (§31.5).
    ///
    /// Reported to the client as `index_generation` and named back by a strict
    /// read as `required_generation`: it advances only when the whole index is
    /// rebuilt, so a matching value means two reads saw the same index.
    pub fn index_generation(&self) -> String {
        self.lock().index.generation().to_string()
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
                    item.indexed_text(),
                )
            })
            .collect();
        docs.sort_by(|left, right| left.0.cmp(&right.0));

        let embeddings = match self.embedder.as_deref() {
            Some(port) if !docs.is_empty() => {
                let texts: Vec<String> = docs.iter().map(|entry| entry.4.clone()).collect();
                match port.embed(&self.embedding_profile, &texts) {
                    Ok(vectors) => Some(vectors),
                    Err(error) => {
                        // ADR-066: the lexical index still rebuilds, but the
                        // vector channel is missing — a projection failure that
                        // must be nameable, never a silent degradation.
                        let generation = state.index.generation();
                        self.record_event(
                            "index.projection.failed",
                            "index",
                            generation,
                            None,
                            serde_json::json!({
                                "stage": "embed",
                                "generation": generation,
                                "documents": docs.len(),
                                "detail": format!("{error}"),
                            }),
                        );
                        None
                    }
                }
            }
            _ => None,
        };

        if let Some(dimension) = embeddings
            .as_ref()
            .and_then(|vectors| vectors.first().map(Vec::len))
        {
            // ML-B8 (docs/UKMA_L0-L5_Multilingual_Plan.md): a model switch is a
            // profile switch. Two models can share a dimension (both 1024d:
            // `bge-m3-int8-1024` and `qwen3-embedding-0.6b-int8-1024`), so the
            // dimension-only condition below would NOT rebuild on a same-dim
            // switch and the index would keep embedding queries with the OLD
            // profile id. Compare the profile id too.
            let profile_switched =
                state.index.vector_profile_id() != Some(self.embedding_profile.as_str());
            if !state.index.has_vectors()
                || dimension != state.index.vector_dimension()
                || profile_switched
            {
                state.index =
                    crate::index::MemoryIndex::with_vectors(&self.embedding_profile, dimension)
                        .unwrap_or_default();
            }
        }

        // M9-S14-T6: include skill bodies in the index so `memory.search` can
        // find them. Each live skill contributes one document whose text is its
        // body (the SKILL.md content). Skills use the Procedural kind since
        // they are reusable procedures.
        for skill in state.skills.values() {
            if skill.deleted {
                continue;
            }
            docs.push((
                format!("skill:{}", skill.name),
                crate::domain::MemoryKind::Procedural,
                "tenant".to_string(),
                "project".to_string(),
                skill.body.clone(),
            ));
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
        // FC-C4: the analyser is part of the index's tokenization contract —
        // set it immediately before the full rebuild so every document in the
        // new generation is tokenized with the same analyser the query path
        // will use. ML-B7: folding rides the same contract — set it with the
        // analyser so indexed documents and query tokens fold the same way.
        state.index.set_cjk_analyzer(self.cjk_analyzer.clone());
        state.index.set_fold(self.fold);
        state.index.rebuild(rebuilt);
        // §5.2.5 per-translation max scoring: the concatenated `indexed_text`
        // stays the recall field (postings), while each language variant
        // becomes its own rank field so BM25 takes the maximum instead of a
        // blend. Documents without translations keep the single-field path.
        for (id, item) in state.items.iter() {
            if item.tombstoned || item.translations.is_empty() {
                continue;
            }
            let mut fields = vec![item.text()];
            for translation in &item.translations {
                fields.push(translation.text.clone());
            }
            let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
            state.index.set_rank_fields(id, &refs);
        }
        state.index_stale = false;
    }

    /// Rebuild the `memory.skill_find` projection from canonical state
    /// (Phase 12 S11, ADR-110).
    ///
    /// For each live skill it stores the projection text (name, description and
    /// — RM-E12 — the head of the body; see [`Self::skill_projection_text`]),
    /// its tokens (the lexical arm) and — when the embedding profile is wired —
    /// the text's embedding (the semantic arm). The corpus is embedded in
    /// one batch, never per query. A derived projection: rebuilt on demand,
    /// never persisted as canonical data.
    fn rebuild_skill_index(&self, state: &mut ServiceState) {
        let skills: Vec<&crate::skill::Skill> = state
            .skills
            .values()
            .filter(|skill| !skill.deleted)
            .collect();
        let texts: Vec<String> = skills
            .iter()
            .map(|skill| Self::skill_projection_text(skill))
            .collect();
        let embeddings: Option<Vec<Vec<f32>>> = match self.embedder.as_deref() {
            Some(port) if !texts.is_empty() => port.embed(&self.embedding_profile, &texts).ok(),
            _ => None,
        };
        let entries: std::collections::BTreeMap<String, crate::skill::SkillFindIndexEntry> = skills
            .iter()
            .enumerate()
            .map(|(position, skill)| {
                let text = Self::skill_projection_text(skill);
                // FC-C4: the skill projection and its query path must share
                // one analyser, or their tokens are not comparable.
                // ML-B7: they must also fold together when `[language] folding`
                // is on (the memory index and the skill index agree).
                let folded;
                let text_ref = if self.fold {
                    folded = storage_ports::fold_diacritics(&text);
                    &folded
                } else {
                    &text
                };
                let tokens = crate::search::tokenize_with(text_ref, self.cjk_analyzer.as_deref());
                let vector = embeddings
                    .as_ref()
                    .and_then(|vectors| vectors.get(position))
                    .cloned();
                (
                    skill.name.clone(),
                    crate::skill::SkillFindIndexEntry::new(text, tokens, vector),
                )
            })
            .collect();
        state.skill_index.replace_all(entries);
        state.skill_index_stale = false;
    }

    /// The text a skill is found by (RM-E12).
    ///
    /// `name + description` alone left the body — the part that says what the
    /// procedure actually does — unfindable through `memory.skill_find`. The
    /// head of the body joins the projection, bounded by
    /// [`crate::domain::SKILL_FIND_BODY_CHARS`] so a long `SKILL.md` cannot
    /// blow the single embedding batch. The body was masked on write
    /// (M9-S08-T8, `mask_on_write` in `skill_register`), so the projection
    /// inherits that masking and never carries the plaintext of a masked value.
    fn skill_projection_text(skill: &crate::skill::Skill) -> String {
        let mut text = format!("{} {}", skill.name, skill.description);
        let body: String = skill
            .body
            .chars()
            .take(crate::domain::SKILL_FIND_BODY_CHARS)
            .collect();
        if !body.trim().is_empty() {
            text.push(' ');
            text.push_str(&body);
        }
        text
    }

    /// Rebuild the `memory.rule_search` projection from canonical state
    /// (Phase 12 S12, ADR-111).
    ///
    /// For each live rule it stores the rendered conditions text and —
    /// when the embedding profile is wired — the text's embedding (the
    /// fuzzy arm). The corpus is embedded in one batch, never per query.
    /// A derived projection: rebuilt on demand, never persisted as
    /// canonical data.
    fn rebuild_rule_index(&self, state: &mut ServiceState) {
        let rules: Vec<&crate::skill::Rule> = state.rules.values().collect();
        let texts: Vec<String> = rules
            .iter()
            .map(|rule| crate::skill::describe_rule(rule))
            .collect();
        let embeddings: Option<Vec<Vec<f32>>> = match self.embedder.as_deref() {
            Some(port) if !texts.is_empty() => port.embed(&self.embedding_profile, &texts).ok(),
            _ => None,
        };
        let entries: Vec<(String, crate::skill::RuleSearchIndexEntry)> = rules
            .iter()
            .enumerate()
            .map(|(position, rule)| {
                let vector = embeddings
                    .as_ref()
                    .and_then(|vectors| vectors.get(position))
                    .cloned();
                (
                    rule.rule_id.clone(),
                    crate::skill::rule_search_index_entry(rule, vector),
                )
            })
            .collect();
        state.rule_index.replace_all(entries);
        state.rule_index_stale = false;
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
        ukma_types::lock::lock_recover(&self.state)
    }

    /// How many poisoned locks this process has recovered (OP-A2).
    ///
    /// The count is process-wide (`ukma_types::lock::poison_recovered_count`);
    /// the domain exposes it so a host can report "a lock was recovered after a
    /// panic; that write may not have landed" instead of hiding the incident
    /// (INV-06). It is a read of a counter, not a wire field.
    pub fn recovered_lock_count(&self) -> u64 {
        ukma_types::lock::poison_recovered_count()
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

    /// Tokens occupied by the active working blocks of ONE sandbox.
    ///
    /// RM-B2: the scan is bounded by tenant and project as well as by the
    /// session/agent pair — two tenants that both call their session
    /// `"default"` are two different sandboxes, and another tenant's blocks
    /// must never consume this tenant's working-memory budget.
    fn used_tokens(
        state: &ServiceState,
        tenant_id: &str,
        project_id: &str,
        session_id: &str,
        agent_id: &str,
    ) -> u32 {
        state
            .blocks
            .values()
            .filter(|block| {
                block.state == WorkingState::Active
                    && block.scope.tenant_id == tenant_id
                    && block.scope.project_id == project_id
                    && block.scope.session_id.as_deref() == Some(session_id)
                    && block.scope.agent_id.as_deref() == Some(agent_id)
            })
            .map(|block| block.token_count)
            .sum()
    }

    /// The turn counter key of one sandbox.
    ///
    /// RM-B2: tenant and project lead the key — a turn of tenant-a's session
    /// `s1` never advances (or expires) tenant-b's session `s1`.
    fn turn_key(tenant_id: &str, project_id: &str, session_id: &str, agent_id: &str) -> String {
        format!("{tenant_id}\u{1f}{project_id}\u{1f}{session_id}\u{1f}{agent_id}")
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

    /// Visibility for a tenant-wide (superuser) reader (MAPI-31).
    ///
    /// When `tenant_wide` is set, the sandbox check is relaxed to
    /// tenant/project so a `None`-scoped reader (the admin / HTTP server) can
    /// read episodic and working records from every sandbox in the tenant.
    /// Normal readers (`tenant_wide = false`) keep the strict per-session
    /// isolation (§26.4, §34.3). Semantic memory is always tenant-scoped.
    fn visible_to_scoped(requested: &ItemScope, item: &MemoryItem, tenant_wide: bool) -> bool {
        if tenant_wide {
            return requested.same_tenant_project(&item.scope);
        }
        Self::visible_to(requested, item)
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

    /// `memory.recall_policy_set` (W-2.8, ADR-INT-014 U10): set the recall
    /// policy. A write (`state_machine: update`, scope `memory:manage`,
    /// `concurrency: expected_etag`, `idempotency: required`). A present
    /// `expected_etag` that does not match the current policy's etag is a
    /// lost-update guard (ETAG_MISMATCH). A replay — same idempotency key
    /// plus the same `(mode, fallback_allowed)` — returns the original
    /// version without re-incrementing. This op's closed error set names no
    /// `IDEMPOTENCY_CONFLICT`, so a same-key different-fingerprint request
    /// is treated as a fresh set (the CAS still guards the write).
    pub fn recall_policy_set(
        &self,
        ctx: &RequestContext,
        request: &RecallPolicySet,
    ) -> Result<RecallPolicySetResult> {
        self.authorizer.require_scope(ctx, SCOPE_MANAGE)?;
        let mut state = self.lock();
        // Lost-update guard: a present `expected_etag` must match the
        // current policy's etag.
        if let Some(expected) = &ctx.expected_etag {
            let actual = state.recall_policy.etag.clone();
            if expected.as_str() != actual.as_str() {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        let fingerprint = request_fingerprint(
            "memory.recall_policy_set",
            &format!("{:?}|{:?}", request.mode, request.fallback_allowed),
        );
        // Idempotent replay: same key + same (mode, fallback) -> the
        // original version, without re-incrementing.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint == fingerprint {
                    let current_version = state.recall_policy.version;
                    let version = previous
                        .resource_id
                        .parse::<u32>()
                        .unwrap_or(current_version);
                    return Ok(RecallPolicySetResult {
                        mode: request.mode,
                        version,
                    });
                }
            }
        }
        // A fresh set: bump the version, apply the policy, mint a new etag.
        let version = state.recall_policy.version + 1;
        let etag = format!("recall-policy-v{version}");
        state.recall_policy.mode = request.mode;
        state.recall_policy.fallback_allowed = request.fallback_allowed.unwrap_or(false);
        state.recall_policy.version = version;
        state.recall_policy.etag = etag.clone();
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: version.to_string(),
                    etag,
                },
            );
        }
        Ok(RecallPolicySetResult {
            mode: request.mode,
            version,
        })
    }

    /// `memory.session_auto_commit_policy_set` (W-2.10, ADR-INT-014): set
    /// the session auto-commit policy. A write (`state_machine: update`,
    /// scope `memory:session_manage`, `concurrency: expected_etag`,
    /// `idempotency: required`). A present `expected_etag` that does not
    /// match the current policy's etag is a lost-update guard
    /// (ETAG_MISMATCH). A replay — same idempotency key plus the same
    /// `(enabled, trigger, min_turns)` — returns the original version without
    /// re-incrementing. This op's closed error set names no
    /// `IDEMPOTENCY_CONFLICT`, so a same-key different-fingerprint request
    /// is treated as a fresh set (the CAS still guards the write).
    pub fn session_auto_commit_policy_set(
        &self,
        ctx: &RequestContext,
        request: &SessionAutoCommitPolicySet,
    ) -> Result<SessionAutoCommitPolicySetResult> {
        self.authorizer.require_scope(ctx, SCOPE_SESSION_MANAGE)?;
        let mut state = self.lock();
        // Lost-update guard: a present `expected_etag` must match the
        // current policy's etag.
        if let Some(expected) = &ctx.expected_etag {
            let actual = state.session_auto_commit_policy.etag.clone();
            if expected.as_str() != actual.as_str() {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        let fingerprint = request_fingerprint(
            "memory.session_auto_commit_policy_set",
            &format!(
                "{}|{:?}|{:?}",
                request.enabled, request.trigger, request.min_turns
            ),
        );
        // Idempotent replay: same key + same (enabled, trigger, min_turns)
        // -> the original version, without re-incrementing.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint == fingerprint {
                    let current_version = state.session_auto_commit_policy.version;
                    let version = previous
                        .resource_id
                        .parse::<u32>()
                        .unwrap_or(current_version);
                    return Ok(SessionAutoCommitPolicySetResult {
                        enabled: request.enabled,
                        trigger: request.trigger,
                        version,
                    });
                }
            }
        }
        // A fresh set: bump the version, apply the policy, mint a new etag.
        let version = state.session_auto_commit_policy.version + 1;
        let etag = format!("session-auto-commit-policy-v{version}");
        state.session_auto_commit_policy.enabled = request.enabled;
        state.session_auto_commit_policy.trigger = request.trigger;
        state.session_auto_commit_policy.min_turns = request.min_turns;
        state.session_auto_commit_policy.version = version;
        state.session_auto_commit_policy.etag = etag.clone();
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: version.to_string(),
                    etag,
                },
            );
        }
        Ok(SessionAutoCommitPolicySetResult {
            enabled: request.enabled,
            trigger: request.trigger,
            version,
        })
    }

    /// The proper path prefixes of a namespace ref, ordered root-first
    /// (shortest to longest). For `a/b/c` → `["a", "a/b"]`.
    fn ancestor_prefixes(namespace_ref: &str) -> Vec<String> {
        let segments: Vec<&str> = namespace_ref.split('/').collect();
        let mut out = Vec::new();
        let mut prefix = String::new();
        for seg in segments.iter().take(segments.len().saturating_sub(1)) {
            if seg.is_empty() {
                continue;
            }
            if prefix.is_empty() {
                prefix = seg.to_string();
            } else {
                prefix = format!("{prefix}/{seg}");
            }
            out.push(prefix.clone());
        }
        out
    }

    /// Resolve the three states of a namespace ACL (W-2.11, ADR-INT-002):
    /// `direct` (set on the namespace), `inherited` (the direct rules of
    /// its ancestor prefixes, root-first), and `effective` (`direct` under
    /// `restricted`, otherwise `inherited ∪ direct`, deduped, order
    /// preserved; deny-by-default).
    fn acl_view(
        acl: &BTreeMap<String, crate::domain::AclEntry>,
        namespace_ref: &str,
        entry: &crate::domain::AclEntry,
    ) -> AclView {
        let direct = entry.direct.clone();
        let mut inherited: Vec<String> = Vec::new();
        for ancestor in Self::ancestor_prefixes(namespace_ref) {
            if let Some(parent) = acl.get(&ancestor) {
                for rule in &parent.direct {
                    if !inherited.contains(rule) {
                        inherited.push(rule.clone());
                    }
                }
            }
        }
        let effective = if entry.policy == AclPolicy::Restricted {
            direct.clone()
        } else {
            let mut eff = inherited.clone();
            for rule in &direct {
                if !eff.contains(rule) {
                    eff.push(rule.clone());
                }
            }
            eff
        };
        AclView {
            direct,
            inherited,
            effective,
        }
    }

    /// `namespace.acl_get` (W-2.11, ADR-INT-002): read a namespace's ACL.
    /// A read (`state_machine: read_only`, scope `namespace:read`,
    /// `concurrency: immutable_snapshot`). Returns the effective rules; a
    /// `viking://` ref is `INVALID_ARGUMENT`, an unknown namespace is
    /// `NOT_FOUND`.
    pub fn acl_get(&self, ctx: &RequestContext, request: &AclGet) -> Result<AclGetResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        if request.namespace_ref.starts_with("viking://") {
            return Err(MemoryError::InvalidArgument {
                field: "namespace_ref".into(),
                reason: "viking:// is a foreign scheme (D4: ukma:// only)".into(),
            });
        }
        let state = self.lock();
        // NOT_FOUND: an unknown namespace has no ACL (deny-by-default).
        let entry = state
            .acl
            .get(&request.namespace_ref)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.namespace_ref.clone(),
            })?;
        let view = Self::acl_view(&state.acl, &request.namespace_ref, entry);
        Ok(AclGetResult {
            namespace_ref: request.namespace_ref.clone(),
            rules: view.effective,
        })
    }

    /// `namespace.acl_set` (W-2.11, ADR-INT-002): set a namespace's direct
    /// ACL rules. A write (`state_machine: optimistic_etag`, scope
    /// `namespace:write`, `concurrency: expected_etag`, `idempotency:
    /// required`). A `viking://` ref is `INVALID_ARGUMENT`, a stale
    /// `expected_etag` is `ETAG_MISMATCH`, a same-key different-rules is
    /// `IDEMPOTENCY_CONFLICT`. Setting a namespace registers its ACL.
    pub fn acl_set(&self, ctx: &RequestContext, request: &AclSet) -> Result<AclSetResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        if request.namespace_ref.starts_with("viking://") {
            return Err(MemoryError::InvalidArgument {
                field: "namespace_ref".into(),
                reason: "viking:// is a foreign scheme (D4: ukma:// only)".into(),
            });
        }
        let mut state = self.lock();
        // Lost-update guard: a present `expected_etag` must match the
        // current ACL's etag.
        if let Some(expected) = &ctx.expected_etag {
            let actual = state
                .acl
                .get(&request.namespace_ref)
                .map(|e| e.etag.clone())
                .unwrap_or_default();
            if expected.as_str() != actual.as_str() {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        let fingerprint = request_fingerprint(
            "namespace.acl_set",
            &format!("{}|{:?}", request.namespace_ref, request.rules),
        );
        // Idempotent replay: same key + same (namespace, rules) -> the
        // original version, without re-incrementing.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint == fingerprint {
                    let version = previous.resource_id.parse::<u32>().unwrap_or(1);
                    return Ok(AclSetResult {
                        namespace_ref: request.namespace_ref.clone(),
                        rule_count: request.rules.len() as u32,
                        version,
                    });
                }
                return Err(MemoryError::IdempotencyConflict { key: key.clone() });
            }
        }
        // A fresh set: bump the version, apply the rules, mint a new etag.
        let version = state
            .acl
            .get(&request.namespace_ref)
            .map(|e| e.version + 1)
            .unwrap_or(1);
        let etag = format!("acl-{}-v{version}", request.namespace_ref);
        let mut entry =
            state
                .acl
                .get(&request.namespace_ref)
                .cloned()
                .unwrap_or(crate::domain::AclEntry {
                    direct: Vec::new(),
                    policy: AclPolicy::Inherit,
                    version: 0,
                    etag: String::new(),
                });
        entry.direct = request.rules.clone();
        entry.version = version;
        entry.etag = etag.clone();
        state.acl.insert(request.namespace_ref.clone(), entry);
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: version.to_string(),
                    etag,
                },
            );
        }
        Ok(AclSetResult {
            namespace_ref: request.namespace_ref.clone(),
            rule_count: request.rules.len() as u32,
            version,
        })
    }

    /// Render a Unix-second instant as a `YYYY-MM-DD` civil date
    /// (Howard Hinnant's `civil_from_days`).
    fn civil_date(unix_secs: i64) -> String {
        let days = unix_secs / 86_400;
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64; // [0, 146096]
        let yoe = (doe - doe / 1_461 + doe / 3_652 - doe / 14_609) / 365; // [0, 399]
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
        let mp = (5 * doy + 2) / 153; // [0, 11]
        let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
        let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
        let y = if m <= 2 { y + 1 } else { y };
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// Render a path template (W-2.12, ADR-INT-002): replace `{name}`
    /// placeholders with `vars[name]` (rendered recursively — a value may
    /// itself contain placeholders), and the built-in `{calendar:today}`
    /// with the supplied date string. An **unknown** variable is a named
    /// refusal (`INVALID_ARGUMENT`, non-silent); a **circular** reference
    /// is likewise refused.
    fn render_path(
        template: &str,
        vars: &std::collections::BTreeMap<String, String>,
        today: Option<&str>,
    ) -> Result<String> {
        let mut expanding = std::collections::HashSet::new();
        Self::render_fragment(template, vars, today, &mut expanding)
    }

    /// Recursively render one template fragment, tracking the variables
    /// currently being expanded (cycle detection via the `expanding` set).
    fn render_fragment(
        template: &str,
        vars: &std::collections::BTreeMap<String, String>,
        today: Option<&str>,
        expanding: &mut std::collections::HashSet<String>,
    ) -> Result<String> {
        let mut out = String::new();
        let mut in_placeholder = false;
        let mut buf = String::new();
        for ch in template.chars() {
            if in_placeholder {
                if ch == '}' {
                    let key = buf.clone();
                    buf.clear();
                    in_placeholder = false;
                    if key == "calendar:today" {
                        match today {
                            Some(t) => out.push_str(t),
                            None => out.push_str("{calendar:today}"),
                        }
                    } else {
                        // Unknown variable: named refusal (non-silent).
                        let value = vars.get(&key).ok_or_else(|| MemoryError::InvalidArgument {
                            field: format!("vars.{key}"),
                            reason: format!("unknown path variable `{{{key}}}`"),
                        })?;
                        // Circular reference: `key` is already being
                        // expanded higher on the stack.
                        if !expanding.insert(key.clone()) {
                            return Err(MemoryError::InvalidArgument {
                                field: format!("vars.{key}"),
                                reason: format!("circular path variable `{{{key}}}`"),
                            });
                        }
                        let rendered = Self::render_fragment(value, vars, today, expanding)?;
                        expanding.remove(&key);
                        out.push_str(&rendered);
                    }
                } else {
                    buf.push(ch);
                }
            } else if ch == '{' {
                in_placeholder = true;
                buf.clear();
            } else {
                out.push(ch);
            }
        }
        // A trailing, unterminated placeholder is left as literal text.
        if in_placeholder && !buf.is_empty() {
            out.push_str(&format!("{{{buf}}}"));
        }
        Ok(out)
    }

    /// `namespace.render_path_vars` (W-2.12, ADR-INT-002): render a path
    /// template with variables. A pure read (`state_machine: read_only`,
    /// scope `namespace:read`, no storage). `{name}` placeholders are
    /// substituted from `vars` (an unknown variable is a **named** refusal,
    /// not silent; a circular reference is refused); `{calendar:today}`
    /// is rendered server-side to the current date (`YYYY-MM-DD`).
    pub fn render_path_vars(
        &self,
        ctx: &RequestContext,
        request: &RenderPathVars,
    ) -> Result<RenderPathVarsResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        let today = Self::civil_date(self.clock.now());
        let rendered = Self::render_path(&request.template, &request.vars, Some(&today))?;
        Ok(RenderPathVarsResult { rendered })
    }

    /// `memory.remember` (W-2.9, ADR-INT-014): store a new memory. A create
    /// (`state_machine: create`, scope `memory:write`, `idempotency:
    /// required`, `concurrency: not_applicable`). The same
    /// `(scope, kind, content)` maps to exactly one record (dedup);
    /// re-recording it bumps its version. A replay (same idempotency key
    /// plus the same `(scope, kind, content)`) returns the original result;
    /// a same-key different-content is `IDEMPOTENCY_CONFLICT`.
    pub fn remember(&self, ctx: &RequestContext, request: &Remember) -> Result<RememberResult> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let mut state = self.lock();
        // The stored record's scope: the target scope when provided, else the
        // caller's — a foreign tenant/project is CROSS_SCOPE_DENIED.
        let scope = Self::remember_target_scope(ctx, request.scope.as_ref())?;
        let scope_key = format!("{}|{}", scope.tenant_id, scope.project_id);
        // Mask PII on write when privacy is enabled (M9-S08): the stored text
        // is the masked content, and the fingerprint covers it so a retry of
        // the same plaintext is still one request.
        let content = self.mask_on_write(&mut state, "content", &request.content)?;
        let fingerprint = request_fingerprint(
            "memory.remember",
            &format!("{}|{:?}|{}", scope_key, request.kind, content),
        );
        // Idempotency: a replay (same key + same content) returns the
        // original result; a same-key different-content is a conflict.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint == fingerprint {
                    return Ok(RememberResult {
                        memory_ref: previous.resource_id.clone(),
                        kind: request.kind,
                    });
                }
                return Err(MemoryError::IdempotencyConflict { key: key.clone() });
            }
        }
        // Dedup: the same (scope, kind, content) is one record; re-recording
        // bumps its version (the ref is stable).
        if let Some(existing) = state.remembered.get_mut(&fingerprint) {
            existing.version += 1;
            existing.confidence = request.confidence;
            return Ok(RememberResult {
                memory_ref: existing.memory_ref.clone(),
                kind: existing.kind,
            });
        }
        // A fresh record: mint the ref, store version 1.
        let seq = state.next_sequence();
        let memory_ref = format!("mem:{}:{}:{}", scope.tenant_id, scope.project_id, seq);
        state.remembered.insert(
            fingerprint.clone(),
            crate::domain::RememberedMemory {
                memory_ref: memory_ref.clone(),
                content: content.clone(),
                kind: request.kind,
                confidence: request.confidence,
                version: 1,
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: memory_ref.clone(),
                    etag: memory_ref.clone(),
                },
            );
        }
        Ok(RememberResult {
            memory_ref,
            kind: request.kind,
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

pub use bootstrap::{BootstrapSource, SoulSource};
pub use governance::MAX_COMPILE_ITEMS;
pub use lifecycle::FractalMemoryPort;

mod bootstrap;
mod fact_scope;
mod gateway;
mod governance;
mod import_history;
mod knowledge;
mod lifecycle;
mod live;
mod namespaces;
mod peers;
mod persistence_bridge;
mod search_ops;
mod sessions;
mod skills;
mod snapshot;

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
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: None,
                },
            )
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

    // M9-S08-T7: the policy is configurable through `memory.privacy_activate`.
    #[test]
    fn never_mask_is_settable_through_the_api() {
        let service = service_with_raw_session();
        let ctx = context();
        service
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: Some(crate::domain::PrivacyConfigView {
                        never_mask: Some(vec!["a.person@example.com".into()]),
                        ..Default::default()
                    }),
                },
            )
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
        assert_eq!(
            state.sessions["s1"].turns[&0].text, "mail a.person@example.com now",
            "an allow-listed value is never masked"
        );
        assert!(state.privacy.is_empty());
    }

    #[test]
    fn custom_rules_are_settable_through_the_api() {
        let service = service_with_raw_session();
        let ctx = context();
        service
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: Some(crate::domain::PrivacyConfigView {
                        custom_rules: Some(vec![crate::domain::PrivacyRuleView {
                            name: "acme".into(),
                            pattern: r"ACME-\d{4}".into(),
                        }]),
                        ..Default::default()
                    }),
                },
            )
            .expect("privacy on");
        service
            .session_append(
                &ctx,
                &crate::domain::AppendTurn {
                    session_id: "s1".into(),
                    role: "user".into(),
                    text: "ticket ACME-1234 is closed".into(),
                    index: None,
                },
            )
            .expect("append");
        let state = service.lock();
        assert!(state.sessions["s1"].turns[&0]
            .text
            .contains("{{ukma:privacy:custom:"));
        assert!(!state.sessions["s1"].turns[&0].text.contains("ACME-1234"));
    }

    #[test]
    fn an_invalid_custom_rule_is_refused_without_being_applied() {
        let service = service_with_raw_session();
        let ctx = context();
        let error = service
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: Some(crate::domain::PrivacyConfigView {
                        custom_rules: Some(vec![crate::domain::PrivacyRuleView {
                            name: "broken".into(),
                            pattern: "(".into(),
                        }]),
                        ..Default::default()
                    }),
                },
            )
            .expect_err("refused");
        assert_eq!(error.code(), "PRIVACY_CONFIG_INVALID");
        let state = service.lock();
        assert!(
            !state.privacy_enabled,
            "a refused activation changes nothing"
        );
        assert!(state.privacy_config.custom_rules.is_empty());
    }

    // M9-S08-T8: episode summaries and skill bodies are masked on write.
    #[test]
    fn episode_summaries_are_masked_on_write() {
        let service = MemoryService::new();
        let mut ctx = context();
        ctx.scope.session_id = Some("s1".into());
        ctx.scope.agent_id = Some("agent".into());
        service
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: None,
                },
            )
            .expect("privacy on");
        let receipt = service
            .store_episode(
                &ctx,
                &crate::domain::StoreEpisode {
                    input: crate::domain::EpisodeInput {
                        session_id: "s1".into(),
                        agent_id: "agent".into(),
                        agent_depth: 0,
                        episode_type: crate::domain::EpisodeType::ConversationTurn,
                        summary: "reach me at a.person@example.com".into(),
                        full_text_ref: None,
                        key_facts: Vec::new(),
                        outcome: crate::domain::EpisodeOutcome::Success,
                        importance_score: 0.5,
                        evidence: Vec::new(),
                        source_refs: Vec::new(),
                        language: String::new(),
                    },
                },
            )
            .expect("stored");
        let view = service
            .retrieve(
                &ctx,
                &crate::domain::RetrieveMemory {
                    memory: crate::domain::Ref::new(
                        receipt.resource_id,
                        crate::domain::MemoryKind::Episodic,
                        receipt.etag,
                    ),
                    detail: DetailLevel::Summary,
                    max_tokens: 512,
                },
            )
            .expect("retrieved");
        let summary = view.summary.expect("summary");
        assert!(!summary.contains("a.person@example.com"));
        assert!(summary.contains("{{ukma:privacy:email:"));
    }

    #[test]
    fn skill_bodies_are_masked_on_write() {
        let service = MemoryService::new();
        let ctx = context();
        // The skill surface needs the procedure-write scope.
        let mut ctx = ctx;
        ctx.scopes.push("memory:procedure_write".into());
        service
            .privacy_activate(
                &ctx,
                &crate::domain::PrivacyActivate {
                    enabled: true,
                    config: None,
                },
            )
            .expect("privacy on");
        service
            .skill_register(
                &ctx,
                &crate::domain::RegisterSkill {
                    name: "contact".into(),
                    description: "how to reach the team".into(),
                    body: "write to a.person@example.com".into(),
                    body_ref: None,
                    requires: Vec::new(),
                },
            )
            .expect("registered");
        let body = service.skill_body(&ctx, "contact").expect("body");
        assert!(!body.contains("a.person@example.com"));
        assert!(body.contains("{{ukma:privacy:email:"));
    }
}

#[cfg(test)]
mod compile_author_tests;

#[cfg(test)]
mod poison_recovery_tests;

#[cfg(test)]
mod privacy_key_facts_tests;
