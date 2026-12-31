//! Code Intelligence service: the ingestion pipeline (`P3-WP3`), the thirteen
//! code operations (`P3-WP4`) and impact / edit-context assembly (`P3-WP5`).
//!
//! Design notes that matter for the contract:
//! - The code index is a **derived projection** (§32.3). The authoritative
//!   artifacts are the source snapshot plus the analysis manifest, which are
//!   retained when a revision is invalidated (`stale-not-delete`).
//! - Symbol ids are version-scoped identities per §32.3:
//!   `sha256(repo, commit, path, qualified_name, kind, signature, span)`.
//!   A rename across revisions is therefore a *new* id, never an in-place
//!   replacement.
//! - Jobs use [`indexing_engine::JobManager`], so execution, commit and
//!   projection stay orthogonal (§40.4) and a cancel after the commit point can
//!   never undo canonical data.
//! - Dyn-free state: the service is a single-process reference implementation.
//!   `analyze_repository` drives a submitted job to completion inline; a worker
//!   replaces that call at P8 without changing the operation surface.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use embedding_engine::{BackendMode, EmbeddingPort};
use indexing_engine::{GenerationPointer, JobError, JobManager, Stage};
use sha2::{Digest, Sha256};
use ukma_contracts::{RequestContext, ScopeRef};

use crate::{FreshnessReport, IndexFreshness, ParseBudget, ParseBudgetState};

use crate::domain::{
    build_page, AiContextQuery, AiContextResult, AiContextSection, AnalyzeRepository, CancelJob,
    CfgBlock, CfgEdge, ChangeClassifyQuery, ChangeClassifyResult, ChangeEntry, ChangeKind,
    ChangeReceipt, CircularDependency, CircularDepsQuery, ClassifyChangeKind, CodeChange,
    CodeRevisionDiff, ComplexityQuery, ComplexityReport, ContextBlock, ContextIntent,
    ControlFlowQuery, ControlFlowReport, CrossTierImpact, CrossTierQuery, CrossTierResult,
    CuratedContext, CuratedContextQuery, CuratedMatch, DeadCodeItem, DeadCodeKind, DeadCodeQuery,
    DeadImport, DeadImportsQuery, DetailedSymbol, Direction, DirtyPolicy, EditContextQuery,
    EditContextResult, EntryPoint, EntryPointsQuery, ErrorMatch, ErrorSearchQuery,
    ExportGraphQuery, FileHistoryEntry, FileTreeEntry, FileTreeLanguageCount, FileTreeQuery,
    FileTreeResult, FindByImportsQuery, FindImplementorsQuery, FindImportersQuery, FlowDirection,
    FlowStep, GetDetailedSymbolQuery, GetJob, GetReadContextQuery, GetSymbol, GitHistoryMatch,
    GitHistorySearchQuery, GraphExport, GraphStatusQuery, GraphStatusView, HookPromptInjectQuery,
    HookPromptInjectResult, HotPath, HotPathsQuery, ImpactQuery, ImpactReport, ImplementorMatch,
    ImportMatchMode, ImportSource, ImporterMatch, IndexDirectory, IndexFile, IndexFiles,
    IndexedRevision, InvalidateCodeRevision, JobHandle, JobView, ListRoutesQuery, MineKind,
    MiningEntry, MiningHistoryFileQuery, MiningHistoryFileResult, MiningHistoryQuery,
    MiningHistoryResult, ModuleSummary, ModuleSummaryQuery, Page, PageRequest, ParameterFlowQuery,
    ParameterFlowResult, ParseFile, PatternMatch, PatternScope, PatternSearchQuery,
    PrContextFormat, PrContextQuery, PrContextReport, ReadContextResult, ReferenceLocation,
    ReferenceQuery, RelatedTest, RelatedTestsQuery, RepoRevision, RiskLevel, RouteBinding,
    SignatureQuery, SourceFile, SourceSnapshot, SymbolQuery, SymbolRef, Tier, TierImpact,
    TraversalQuery, TraverseQuery, TraverseResult,
};
use crate::persistence::{CodeGraphStore, PersistedCodeRevision, PERSISTED_REVISION_SCHEMA};
use crate::synthesis::SynthesizedEdge;
use crate::{
    CodeAnalysisManifest, CodeDiagnostic, CodeEdge, CodeEdgeKind, CodeError, CodeLocation,
    CodeResult, EdgeResolution, ParsedSource, ParserPort, SupportLevel, Symbol, SymbolKind,
};

/// Maximum traversal depth accepted by a bounded traversal.
pub const MAX_TRAVERSAL_DEPTH: u32 = 32;
/// Maximum number of nodes a bounded traversal may visit.
pub const MAX_TRAVERSAL_NODES: u32 = 10_000;
/// Reference token estimator: one token per four characters.
pub const CHARS_PER_TOKEN: u32 = 4;

/// Scope names used by the code operations (§41.1).
pub const SCOPE_READ: &str = "code:read";
/// Indexing scope.
pub const SCOPE_INDEX: &str = "code:index";
/// Index administration scope.
pub const SCOPE_INDEX_ADMIN: &str = "code:index_admin";

mod advanced;
mod analysis;
mod classify;
mod complexity;
mod context;
mod graph_ops;
mod impact;
mod indexing;
mod inmemory_sources;
mod mining;
mod outbox_replay;
mod queries;
mod revisions;
mod symbols;

pub use advanced::{FLOW_MAX_DEPTH, FLOW_MAX_NODES, MAX_DESCENDANTS};
pub use impact::{classify_tier, CROSS_TIER_MAX_DEPTH};
pub use inmemory_sources::{CodeAuthorizer, InMemorySources, ScopeAuthorizer, SwappableSources};
pub use outbox_replay::OutboxReplayReport;

// ---------------------------------------------------------------------------
// Source port
// ---------------------------------------------------------------------------

/// Read the source snapshot a revision resolves to (§4.1: a revision is a
/// commit, never a floating branch).
pub trait SourceSnapshotPort: Send + Sync {
    /// Resolve `revision` to its files.
    fn snapshot(&self, revision: &RepoRevision) -> CodeResult<SourceSnapshot>;

    /// Resolve a registered alias (for example `@cwd`) to the real revision
    /// id. The default is the identity, so sources without aliases are
    /// unaffected.
    fn resolve(&self, commit_sha: &str) -> String {
        commit_sha.to_string()
    }

    /// The files (path -> content) for a revision, when the source can expose
    /// them (used to populate the Pro corpus). The default is empty, so
    /// sources that do not expose file contents are unaffected.
    fn files_for(&self, _commit_sha: &str) -> Option<BTreeMap<String, String>> {
        None
    }

    /// Every revision id the source currently exposes (sorted), when the
    /// source can enumerate them. Used by the git-mining operations to
    /// walk a file's / a query's history across revisions. The default is
    /// empty, so sources that cannot enumerate revisions are unaffected.
    fn list_revisions(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Identity of one analyzed revision inside one tenant/project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RevisionKey {
    tenant_id: String,
    project_id: String,
    repository_id: String,
    commit_sha: String,
}

impl RevisionKey {
    fn new(scope: &ScopeRef, repository_id: &str, commit_sha: &str) -> Self {
        Self {
            tenant_id: scope.tenant_id.clone(),
            project_id: scope.project_id.clone(),
            repository_id: repository_id.to_string(),
            commit_sha: commit_sha.to_string(),
        }
    }

    fn label(&self) -> String {
        format!(
            "{}/{}/{}/{}",
            self.tenant_id, self.project_id, self.repository_id, self.commit_sha
        )
    }

    fn generation(&self, sequence: u64) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.label().as_bytes());
        hasher.update(sequence.to_le_bytes());
        format!(
            "gen-{:x}",
            &hasher.finalize()[..8]
                .iter()
                .fold(0u64, |acc, byte| (acc << 8) | u64::from(*byte))
        )
    }
}

/// One analyzed revision: the derived code index plus its authoritative manifest.
#[derive(Debug, Clone)]
pub(crate) struct RevisionIndex {
    scope: ScopeRef,
    repository_id: String,
    commit_sha: String,
    generation: String,
    etag: String,
    stale: bool,
    manifest: CodeAnalysisManifest,
    symbols: BTreeMap<String, Symbol>,
    edges: Vec<CodeEdge>,
    incoming: BTreeMap<String, Vec<usize>>,
    outgoing: BTreeMap<String, Vec<usize>>,
    sources: BTreeMap<String, String>,
    /// Cached path-ordered symbol ids (rebuilt when symbols change).
    sorted_symbol_ids: Vec<String>,
}

/// The synthesis view of one revision: the synthesized (non-literal) edges
/// with their honesty levels (ADR-087 / INV-11).
#[derive(Debug, Clone, Default)]
pub struct SynthesisView {
    /// The synthesized edges (every edge carries its level; `None` targets
    /// are unresolved by construction).
    pub edges: Vec<SynthesizedEdge>,
}

/// Default wall-clock budget for one synthesis pass over a revision.
pub const DEFAULT_SYNTHESIS_BUDGET_MS: u64 = 30_000;

impl RevisionIndex {
    fn rebuild_adjacency(&mut self) {
        self.incoming.clear();
        self.outgoing.clear();
        for (position, edge) in self.edges.iter().enumerate() {
            self.outgoing
                .entry(edge.source.clone())
                .or_default()
                .push(position);
            if let Some(target) = &edge.target {
                self.incoming
                    .entry(target.clone())
                    .or_default()
                    .push(position);
            }
        }
        self.rebuild_sorted_symbols();
    }

    fn rebuild_sorted_symbols(&mut self) {
        self.sorted_symbol_ids = self.symbols.keys().cloned().collect();
        self.sorted_symbol_ids.sort_by(|a, b| {
            let sa = &self.symbols[a];
            let sb = &self.symbols[b];
            (path_of(&sa.definition), &sa.qualified_name, a).cmp(&(
                path_of(&sb.definition),
                &sb.qualified_name,
                b,
            ))
        });
    }

    fn edge_at(&self, position: usize) -> &CodeEdge {
        &self.edges[position]
    }

    fn symbols_in_path_order(&self) -> Vec<&Symbol> {
        self.sorted_symbol_ids
            .iter()
            .filter_map(|id| self.symbols.get(id))
            .collect()
    }
}

fn path_of(location: &CodeLocation) -> &str {
    location
        .file_id
        .strip_prefix("file:")
        .unwrap_or(&location.file_id)
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct ServiceState {
    revisions: HashMap<String, RevisionIndex>,
    latest: HashMap<String, String>,
    jobs: JobManager,
    job_revisions: HashMap<String, String>,
    job_scopes: HashMap<String, ScopeRef>,
    job_requests: HashMap<String, AnalyzeRepository>,
    dedup: HashMap<String, String>,
    idempotency: HashMap<String, (String, String)>,
    generation: GenerationPointer,
    sequence: u64,
    /// Restores served since this process started (S03, ADR-092).
    restored_revisions: u64,
    /// Nodes restored.
    restored_nodes: u64,
    /// Edges restored.
    restored_edges: u64,
    /// `code.get_read_context` (CAPI-40, knowledge-unification 4.2):
    /// session dedup — a re-read of the same context (same principal,
    /// revision, target) is served from this cache, not re-rendered.
    read_context_cache: HashMap<String, ReadContextResult>,
}

impl ServiceState {
    fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
}

/// Reference implementation of the Code Intelligence domain service.
pub struct CodeIntelligenceService {
    parser: Arc<dyn ParserPort>,
    sources: Arc<dyn SourceSnapshotPort>,
    authorizer: Arc<dyn CodeAuthorizer>,
    state: Mutex<ServiceState>,
    search_policy: crate::search::SearchPolicy,
    /// Optional embedding port + selected profile (CodeGraph
    /// `--embedding-model` parity). `None` keeps the static embedder.
    embedder: Option<(Arc<dyn EmbeddingPort>, String)>,
    /// Effective mode after the RAM gate (`WithModel` or `GraphOnly`).
    backend_mode: BackendMode,
    /// The shared persistent graph (S03, ADR-092). `None` keeps the
    /// in-process-only shape: no restore, no persistence, and
    /// `code.graph_status` answers `CAPABILITY_UNAVAILABLE`.
    graph_store: Option<Arc<dyn CodeGraphStore>>,
    /// Wall-clock budget for one synthesis pass (configurable per deployment).
    synthesis_budget_ms: u64,
    /// W-3.11 (U7): the parse budget — worker recycling every
    /// `recycle_every` files, per-file parse timeout + cost budget, and the
    /// per-file transparent fallback (a file that trips a budget is skipped for
    /// that file only; the batch is not failed).
    parse_budget: Mutex<ParseBudget>,
    /// W-3.13 (U7): the index freshness policy — freshness classification, the
    /// catch-up gate (a lagging index refuses new questions), and the one-shot
    /// index-version warning. Answers carry `index_generation` + `staleness`.
    freshness: Mutex<IndexFreshness>,
    /// RM-E1: the durable domain-event sink (the same seam
    /// `document-intelligence` and `memory-domain` expose). `None` is the
    /// in-memory shape: no event leaves the process, and the operation still
    /// succeeds.
    outbox: Mutex<Option<Arc<dyn storage_ports::OutboxPort>>>,
}

impl std::fmt::Debug for CodeIntelligenceService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeIntelligenceService").finish()
    }
}

impl CodeIntelligenceService {
    /// Service over a parser port and a source port.
    pub fn new(parser: Arc<dyn ParserPort>, sources: Arc<dyn SourceSnapshotPort>) -> Self {
        Self {
            parser,
            sources,
            authorizer: Arc::new(ScopeAuthorizer),
            state: Mutex::new(ServiceState::default()),
            search_policy: crate::search::SearchPolicy::default(),
            embedder: None,
            backend_mode: BackendMode::WithModel,
            graph_store: None,
            synthesis_budget_ms: DEFAULT_SYNTHESIS_BUDGET_MS,
            parse_budget: Mutex::new(ParseBudget::with_defaults()),
            freshness: Mutex::new(IndexFreshness::new()),
            outbox: Mutex::new(None),
        }
    }

    /// RM-E1: wire the durable event sink.
    ///
    /// Without one the registered events (`code.analysis.accepted`,
    /// `code.analysis.cancelled`, `code.revision.stale`,
    /// `code.index.partial_committed`) are not published — the in-memory shape
    /// stays unchanged.
    pub fn with_outbox(mut self, outbox: Arc<dyn storage_ports::OutboxPort>) -> Self {
        self.outbox = Mutex::new(Some(outbox));
        self
    }

    /// RM-E1: attach the durable event sink after construction (the seam the
    /// production wiring uses). A second attach is refused — two sinks would
    /// split the event truth.
    pub fn attach_outbox(&self, outbox: Arc<dyn storage_ports::OutboxPort>) -> bool {
        let mut slot = ukma_types::lock::lock_recover(&self.outbox);
        if slot.is_some() {
            return false;
        }
        *slot = Some(outbox);
        true
    }

    /// RM-E1: publish one registered code event.
    ///
    /// A `None` outbox is an honest no-op; a refused enqueue never aborts the
    /// operation that already succeeded (INV-06). Payloads are closed (§40.6):
    /// ids, counts and stages, never a file's content.
    pub(super) fn publish(
        &self,
        scope: &ScopeRef,
        event_type: &str,
        aggregate_ref: &str,
        aggregate_revision: u64,
        payload: serde_json::Value,
    ) {
        if let Some(outbox) = self.outbox.lock().ok().and_then(|slot| slot.clone()) {
            let _ = outbox.enqueue(
                scope,
                storage_ports::OutboxEvent {
                    event_id: format!("{event_type}:{aggregate_ref}:{aggregate_revision}"),
                    event_type: event_type.to_string(),
                    event_version: 1,
                    aggregate_ref: aggregate_ref.to_string(),
                    aggregate_revision,
                    payload,
                    idempotency_key: None,
                },
            );
        }
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a service builder setter for the synthesis budget; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Override the wall-clock budget for one synthesis pass (milliseconds).
    pub fn with_synthesis_budget(mut self, budget_ms: u64) -> Self {
        self.synthesis_budget_ms = budget_ms;
        self
    }

    /// W-3.11: replace the parse budget (worker recycling + per-file parse
    /// timeout / cost budget).
    pub fn with_parse_budget(mut self, budget: ParseBudget) -> Self {
        self.parse_budget = Mutex::new(budget);
        self
    }

    /// W-3.11: the worker generation — the number of worker recycles performed
    /// (the observable recycling cycle).
    pub fn parse_worker_generation(&self) -> u64 {
        ukma_types::lock::lock_recover(&self.parse_budget).worker_generation()
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a whole-tree parse loop the incremental paths replaced; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// W-3.11: files parsed since the last worker recycle.
    pub fn parse_files_since_recycle(&self) -> u64 {
        ukma_types::lock::lock_recover(&self.parse_budget).files_since_recycle()
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a service builder setter for freshness scoring; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// W-3.13: replace the index freshness policy (test deployments).
    pub fn with_freshness(mut self, freshness: IndexFreshness) -> Self {
        self.freshness = Mutex::new(freshness);
        self
    }

    /// W-3.13 (U7): evaluate the freshness of a registered revision's index and
    /// return the report an answer carries (`index_generation` + `staleness`,
    /// the §20.2 read-contract shape). The catch-up gate refuses new questions
    /// while the index is lagging; the index-version warning is one-shot. This
    /// is the freshness observability for a read — it does not gate the read
    /// itself (a hard `IndexStale` refusal on a stale / mismatched generation is
    /// the separate, pre-existing `check_fresh` behavior).
    pub fn index_freshness_report(
        &self,
        ctx: &RequestContext,
        repository_id: &str,
        revision: &str,
    ) -> CodeResult<FreshnessReport> {
        let state = self.lock();
        let index = lookup_index(ctx, &state, repository_id, revision)?;
        let report = ukma_types::lock::lock_recover(&self.freshness).evaluate(
            &index.generation,
            ctx.required_generation.as_deref(),
            index.stale,
        );
        Ok(report)
    }

    /// Wire the shared persistent graph (S03, ADR-092). A revision then
    /// persists with the analysis and a matching persisted revision restores
    /// without re-parsing.
    pub fn with_graph_store(mut self, store: Arc<dyn CodeGraphStore>) -> Self {
        self.graph_store = Some(store);
        self
    }

    /// Replace the authorizer.
    pub fn with_authorizer(mut self, authorizer: Arc<dyn CodeAuthorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Set the search / embedding policy (CodeGraph `--split-identifiers`,
    /// `--full-body-embedding`, `--graph-only` parity).
    pub fn with_search_policy(mut self, policy: crate::search::SearchPolicy) -> Self {
        self.search_policy = policy;
        self
    }

    /// Set the embedding port + selected profile and the effective mode after
    /// the RAM gate (CodeGraph `--embedding-model` + `CODEGRAPH_SKIP_MEMORY_CHECK`
    /// parity). A `None` embedder keeps the static channel; an unavailable
    /// profile degrades the semantic channel to the static fallback.
    pub fn with_embedding_backend(
        mut self,
        embedder: Option<(Arc<dyn EmbeddingPort>, String)>,
        backend_mode: BackendMode,
    ) -> Self {
        self.embedder = embedder;
        self.backend_mode = backend_mode;
        self
    }

    /// The selected embedding profile id, if an embedder is wired.
    pub fn embedding_profile_id(&self) -> Option<&str> {
        self.embedder.as_ref().map(|(_, id)| id.as_str())
    }

    /// The effective mode after the RAM gate.
    pub fn backend_mode(&self) -> BackendMode {
        self.backend_mode
    }

    /// Whether the selected profile is usable (mode `WithModel` + the port
    /// reports the profile available).
    pub fn embedding_available(&self) -> bool {
        if self.backend_mode != BackendMode::WithModel {
            return false;
        }
        match &self.embedder {
            Some((port, id)) => port.model_available(id),
            None => true,
        }
    }

    fn lock(&self) -> MutexGuard<'_, ServiceState> {
        ukma_types::lock::lock_recover(&self.state)
    }

    /// The revision to process: a source-registered alias (for example
    /// `@cwd`) is resolved to its concrete revision id; anything else
    /// passes through unchanged.
    fn resolve_revision(&self, revision: &RepoRevision) -> RepoRevision {
        let sha = self.sources.resolve(&revision.commit_sha);
        if sha == revision.commit_sha {
            revision.clone()
        } else {
            RepoRevision {
                commit_sha: sha,
                ..revision.clone()
            }
        }
    }

    // -- CAPI-01 -------------------------------------------------------------
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn lookup_index<'a>(
    ctx: &RequestContext,
    state: &'a ServiceState,
    repository_id: &str,
    revision: &str,
) -> CodeResult<&'a RevisionIndex> {
    let key = RevisionKey::new(&ctx.scope, repository_id, revision).label();
    let index = state
        .revisions
        .get(&key)
        .ok_or_else(|| CodeError::NotFound {
            resource: format!("revision {revision} of repository {repository_id}"),
        })?;
    require_same_scope(ctx, &index.scope)?;
    Ok(index)
}

fn check_fresh(ctx: &RequestContext, index: &RevisionIndex) -> CodeResult<()> {
    if index.stale {
        return Err(CodeError::IndexStale {
            revision: index.commit_sha.clone(),
        });
    }
    if let Some(required) = &ctx.required_generation {
        if required != &index.generation {
            return Err(CodeError::IndexStale {
                revision: required.clone(),
            });
        }
    }
    Ok(())
}

fn require_same_scope(ctx: &RequestContext, scope: &ScopeRef) -> CodeResult<()> {
    let same_tenant = ctx.scope.tenant_id == scope.tenant_id;
    let same_project = ctx.scope.project_id == scope.project_id;
    if same_tenant && same_project {
        Ok(())
    } else {
        Err(CodeError::CrossScopeDenied {
            requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            actual: format!("{}/{}", scope.tenant_id, scope.project_id),
        })
    }
}

fn map_job_error(error: JobError) -> CodeError {
    match error {
        JobError::JobNotFound { job_id } => CodeError::JobNotFound { job_id },
        JobError::JobNotCancellable { job_id, .. } => CodeError::JobNotCancellable { job_id },
        JobError::StaleGeneration { requested } => CodeError::IndexStale {
            revision: requested,
        },
        JobError::InvalidTransition { .. } => CodeError::InvalidArgument {
            field: "job.stage",
            reason: error.to_string(),
        },
    }
}

fn advance_to(state: &mut ServiceState, job_id: &str, target: Stage) -> CodeResult<()> {
    loop {
        let stage = state.jobs.get(job_id).map_err(map_job_error)?.stage;
        if stage == target {
            return Ok(());
        }
        state.jobs.advance(job_id).map_err(map_job_error)?;
    }
}

fn check_bounds(max_depth: u32, max_nodes: u32) -> CodeResult<()> {
    if max_depth == 0 || max_depth > MAX_TRAVERSAL_DEPTH {
        return Err(CodeError::ResourceLimit {
            detail: format!("max_depth must be in 1..={MAX_TRAVERSAL_DEPTH}"),
        });
    }
    if max_nodes == 0 || max_nodes > MAX_TRAVERSAL_NODES {
        return Err(CodeError::ResourceLimit {
            detail: format!("max_nodes must be in 1..={MAX_TRAVERSAL_NODES}"),
        });
    }
    Ok(())
}

/// Deterministically map an arbitrary stable string (a symbol id, or
/// `source|target` for an edge) to a graph-engine [`CanonicalId`]. The
/// mapping is a SHA-256 prefix, so the same id always renders the same
/// canonical id — the export stays stable across calls (PROP-03).
fn canonical_id(kind: graph_engine::ids::IdKind, key: &str) -> graph_engine::ids::CanonicalId {
    let digest = Sha256::digest(key.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    graph_engine::ids::CanonicalId::from_parts(kind, graph_engine::ids::Ulid(bytes))
}

fn options_fingerprint(include_globs: &[String], exclude_globs: &[String]) -> String {
    let mut hasher = Sha256::new();
    for glob in include_globs {
        hasher.update(b"i:");
        hasher.update(glob.as_bytes());
    }
    for glob in exclude_globs {
        hasher.update(b"e:");
        hasher.update(glob.as_bytes());
    }
    let digest = hasher.finalize();
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn repository_latest_key(scope: &ScopeRef, repository_id: &str) -> String {
    format!("{}/{}/{}", scope.tenant_id, scope.project_id, repository_id)
}

fn discover<'a>(
    snapshot: &'a SourceSnapshot,
    include_globs: &[String],
    exclude_globs: &[String],
) -> Vec<&'a SourceFile> {
    let mut files: Vec<&SourceFile> = snapshot
        .files
        .iter()
        .filter(|file| {
            let included = include_globs.is_empty()
                || include_globs
                    .iter()
                    .any(|glob| glob_match(glob, &file.path));
            let excluded = exclude_globs
                .iter()
                .any(|glob| glob_match(glob, &file.path));
            included && !excluded
        })
        .collect();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

/// Minimal glob matcher supporting `**`, `*` and `?` (no character classes).
pub(crate) fn glob_match(pattern: &str, path: &str) -> bool {
    fn inner(pattern: &[u8], path: &[u8]) -> bool {
        if pattern.is_empty() {
            return path.is_empty();
        }
        match pattern[0] {
            b'*' => {
                if pattern.get(1) == Some(&b'*') {
                    let rest = &pattern[2..];
                    let rest = rest.strip_prefix(b"/").unwrap_or(rest);
                    if rest == path {
                        return true;
                    }
                    for index in 0..=path.len() {
                        if inner(rest, &path[index..]) {
                            return true;
                        }
                    }
                    false
                } else {
                    for index in 0..=path.len() {
                        if inner(&pattern[1..], &path[index..]) {
                            return true;
                        }
                    }
                    false
                }
            }
            b'?' => !path.is_empty() && inner(&pattern[1..], &path[1..]),
            byte => !path.is_empty() && path[0] == byte && inner(&pattern[1..], &path[1..]),
        }
    }
    inner(pattern.as_bytes(), path.as_bytes())
}

fn slice_lines(content: &str, line_start: u32, line_end: u32) -> String {
    if content.is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = content.lines().collect();
    let start = line_start.saturating_sub(1) as usize;
    let end = (line_end as usize).min(lines.len());
    if start >= end {
        return String::new();
    }
    lines[start..end].join("\n")
}

fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count() as u32;
    chars.div_ceil(CHARS_PER_TOKEN)
}

fn looks_like_test(symbol: &Symbol) -> bool {
    let path = path_of(&symbol.definition).to_ascii_lowercase();
    let name = symbol.name.to_ascii_lowercase();
    path.contains("/tests/")
        || path.starts_with("tests/")
        || path.ends_with("_test.rs")
        || path.ends_with("_test.go")
        || path.ends_with("_test.py")
        || path.contains("/test_")
        || name.starts_with("test_")
        || name.starts_with("test")
        || symbol.qualified_name.contains("::tests::")
}

/// The directory (module) a file path belongs to; root files map to `""`.
fn module_directory(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(prefix, _)| prefix)
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `main` entry point (documented heuristic, ADR-058).
fn is_main_function(symbol: &Symbol) -> bool {
    let name = symbol.name.to_ascii_lowercase();
    let qualified = symbol.qualified_name.to_ascii_lowercase();
    name == "main" || qualified.ends_with(".main") || qualified.ends_with("::main")
}

/// Max brace/paren depth of a source slice (nesting heuristic).
fn max_brace_depth(text: &str) -> usize {
    let mut max = 0usize;
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        max = max.max(depth);
    }
    max
}

/// Keyword-based cyclomatic complexity with breakdown (registered heuristic,
/// ADR-058).
fn complexity_report(symbol: &Symbol, body: &str) -> ComplexityReport {
    let lower = body.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let count =
        |word: &str| -> u32 { words.iter().filter(|candidate| **candidate == word).count() as u32 };
    let branches = count("if")
        + count("elif")
        + count("else")
        + count("match")
        + count("switch")
        + count("case")
        + count("when");
    let loops = count("for") + count("while") + count("do") + count("loop") + count("foreach");
    let exceptions = count("try")
        + count("catch")
        + count("except")
        + count("panic")
        + count("raise")
        + count("throw")
        + count("recover");
    let early_returns = count("return");
    let nesting = max_brace_depth(body) as u32;
    let cyclomatic = 1u32.saturating_add(branches).saturating_add(loops);
    let verdict = if cyclomatic <= 10 {
        "low"
    } else if cyclomatic <= 20 {
        "moderate"
    } else {
        "high"
    };
    ComplexityReport {
        symbol_id: symbol.id.clone(),
        name: symbol.name.clone(),
        cyclomatic,
        branches,
        loops,
        nesting,
        exceptions,
        early_returns,
        verdict: verdict.to_string(),
    }
}

/// Up to `max` names of the incoming edges of `kind`.
fn incoming_names(
    index: &RevisionIndex,
    symbol_id: &str,
    kind: CodeEdgeKind,
    max: usize,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(positions) = index.incoming.get(symbol_id) {
        for position in positions {
            if index.edges[*position].kind != kind {
                continue;
            }
            if let Some(source) = index.symbols.get(&index.edges[*position].source) {
                names.push(source.name.clone());
                if names.len() >= max {
                    break;
                }
            }
        }
    }
    names
}

/// Join with ", " or a fallback for the empty list.
fn join_or(fallback: &str, items: &[String]) -> String {
    if items.is_empty() {
        fallback.to_string()
    } else {
        items.join(", ")
    }
}

/// Error-handling hints of a function body (documented heuristic).
fn error_hints_of(body: &str) -> Vec<String> {
    let mut hints: Vec<String> = Vec::new();
    for line in body.lines() {
        let lower = line.to_ascii_lowercase();
        for keyword in ["panic", "throw", "raise", "except", "catch"] {
            if let Some(position) = lower.find(keyword) {
                let rest = line[position + keyword.len()..].trim_start();
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                hints.push(if name.is_empty() {
                    format!("{keyword} site")
                } else {
                    format!("{keyword} {name}")
                });
                break;
            }
        }
    }
    hints.dedup();
    hints
}

/// Up to `max` names of tests related to a symbol (name/file heuristic).
fn related_test_names(index: &RevisionIndex, symbol_id: &str, max: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(target) = index.symbols.get(symbol_id) {
        let target_name = target.name.to_ascii_lowercase();
        for test in index.symbols.values().filter(|s| looks_like_test(s)) {
            if test.name.to_ascii_lowercase().contains(&target_name)
                || test
                    .qualified_name
                    .to_ascii_lowercase()
                    .contains(&target_name)
                || path_of(&test.definition) == path_of(&target.definition)
            {
                names.push(test.name.clone());
                if names.len() >= max {
                    break;
                }
            }
        }
    }
    names
}

/// `(top-level parameter count, return type text)` of a declaration
/// signature (documented heuristic, ADR-058).
fn signature_shape(signature: &str) -> (u32, String) {
    let open = signature.find('(');
    let close = signature.rfind(')');
    match (open, close) {
        (Some(open), Some(close)) if close > open => {
            let inner = &signature[open + 1..close];
            let mut params = 0u32;
            let mut depth = 0usize;
            let mut started = false;
            for ch in inner.chars() {
                match ch {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => {
                        params += 1;
                        started = false;
                    }
                    c if c.is_alphanumeric() => started = true,
                    _ => {}
                }
            }
            if started {
                params += 1;
            }
            let rest = signature[close + 1..].trim();
            let return_text = rest.strip_prefix("->").map(str::trim).unwrap_or(rest);
            (params, return_text.to_string())
        }
        _ => (0, String::new()),
    }
}

/// Symbol-id diff of two revision indexes: `(changed, signature_changes,
/// body_changes)`, all sorted and deduplicated.
fn symbol_diff_ids(
    from: &RevisionIndex,
    to: &RevisionIndex,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let key_of = |symbol: &Symbol| -> (String, String, String) {
        (
            path_of(&symbol.definition).to_string(),
            symbol.qualified_name.clone(),
            format!("{:?}", symbol.kind),
        )
    };
    let from_map: BTreeMap<(String, String, String), &Symbol> =
        from.symbols.values().map(|s| (key_of(s), s)).collect();
    let to_map: BTreeMap<(String, String, String), &Symbol> =
        to.symbols.values().map(|s| (key_of(s), s)).collect();
    let mut changed: Vec<String> = Vec::new();
    let mut signature_changes: Vec<String> = Vec::new();
    let mut body_changes: Vec<String> = Vec::new();
    for (key, old) in &from_map {
        match to_map.get(key) {
            None => changed.push(old.id.clone()),
            Some(new) => {
                if old.signature != new.signature || old.definition != new.definition {
                    changed.push(new.id.clone());
                    if old.signature != new.signature {
                        signature_changes.push(new.id.clone());
                    } else {
                        body_changes.push(new.id.clone());
                    }
                }
            }
        }
    }
    for (key, new) in &to_map {
        if !from_map.contains_key(key) {
            changed.push(new.id.clone());
        }
    }
    changed.sort();
    changed.dedup();
    signature_changes.sort();
    signature_changes.dedup();
    body_changes.sort();
    body_changes.dedup();
    (changed, signature_changes, body_changes)
}

/// Ready-to-post markdown for `pr_context`.
fn render_pr_markdown(
    base: &str,
    head: &str,
    changed: &[String],
    impacted: &[String],
    test_gaps: &[String],
    signature_changes: &[String],
) -> String {
    let mut markdown = String::new();
    markdown.push_str("# PR Context (UKMA)\n\n");
    markdown.push_str(&format!("- Base: `{base}`\n"));
    markdown.push_str(&format!("- Head: `{head}`\n"));
    markdown.push_str(&format!("- Changed symbols: {}\n", changed.len()));
    markdown.push_str(&format!("- Impacted symbols: {}\n\n", impacted.len()));
    if !signature_changes.is_empty() {
        markdown.push_str(&format!(
            "## Signature changes\n\n{}\n\n",
            signature_changes
                .iter()
                .map(|id| format!("- `{id}`"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    markdown.push_str("## Changed\n\n");
    for id in changed.iter().take(25) {
        markdown.push_str(&format!("- `{id}`\n"));
    }
    if changed.len() > 25 {
        markdown.push_str(&format!("- … and {} more\n", changed.len() - 25));
    }
    markdown.push_str("\n## Impacted (blast radius)\n\n");
    for id in impacted.iter().take(25) {
        markdown.push_str(&format!("- `{id}`\n"));
    }
    if impacted.len() > 25 {
        markdown.push_str(&format!("- … and {} more\n", impacted.len() - 25));
    }
    if test_gaps.is_empty() {
        markdown
            .push_str("\n## Test coverage\n\nAll changed symbols have a related test candidate.\n");
    } else {
        markdown.push_str("\n## Test gaps\n\n");
        for id in test_gaps {
            markdown.push_str(&format!("- `{id}`\n"));
        }
    }
    markdown
}

/// Validate a repo-relative file path (no `..`, no leading `/`).
fn validate_file_path(path: &str) -> CodeResult<()> {
    if path.trim().is_empty() {
        return Err(CodeError::InvalidArgument {
            field: "files.path",
            reason: "must be non-empty".into(),
        });
    }
    if path.starts_with('/') {
        return Err(CodeError::InvalidArgument {
            field: "files.path",
            reason: "must be repo-relative".into(),
        });
    }
    if path.split('/').any(|segment| segment == "..") {
        return Err(CodeError::InvalidArgument {
            field: "files.path",
            reason: "must not contain `..` segments".into(),
        });
    }
    Ok(())
}

/// DFS cycle detection: every back edge found on the search stack is
/// recorded as a canonicalised cycle (lexicographically smallest first).
fn visit_cycles(
    root: &str,
    graph: &BTreeMap<String, Vec<String>>,
    stack: &mut Vec<String>,
    visited: &mut std::collections::BTreeSet<String>,
    found: &mut Vec<Vec<String>>,
) {
    let mut on_stack: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    visited.insert(root.to_string());
    on_stack.insert(root.to_string());
    stack.push(root.to_string());
    loop {
        let node = stack.last().expect("stack is non-empty").clone();
        let neighbours = graph.get(&node).cloned().unwrap_or_default();
        let mut descended = false;
        for neighbour in neighbours {
            if on_stack.contains(&neighbour) {
                let position = stack
                    .iter()
                    .position(|item| item == &neighbour)
                    .expect("back-edge target is on the stack");
                let cycle: Vec<String> = stack[position..].to_vec();
                let smallest = cycle.iter().min().expect("cycle is non-empty").clone();
                let offset = cycle
                    .iter()
                    .position(|item| item == &smallest)
                    .expect("smallest is in the cycle");
                let mut rotated: Vec<String> = cycle[offset..].to_vec();
                rotated.extend(cycle[..offset].iter().cloned());
                if !found.contains(&rotated) {
                    found.push(rotated);
                }
                continue;
            }
            if !visited.contains(&neighbour) {
                visited.insert(neighbour.clone());
                on_stack.insert(neighbour.clone());
                stack.push(neighbour.clone());
                descended = true;
                break;
            }
        }
        if !descended {
            on_stack.remove(&node);
            stack.pop();
            if stack.is_empty() {
                return;
            }
        }
    }
}

/// §32.3 version-scoped symbol identity.
fn version_scoped_id(
    revision: &RepoRevision,
    location: &CodeLocation,
    qualified_name: &str,
    kind: SymbolKind,
    signature: Option<&str>,
) -> String {
    let mut hasher = Sha256::new();
    for part in [
        revision.repository_id.as_str(),
        revision.commit_sha.as_str(),
        path_of(location),
        qualified_name,
        &format!("{kind:?}"),
        signature.unwrap_or(""),
        &location.line_start.to_string(),
        &location.line_end.to_string(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0x1f]);
    }
    let digest = hasher.finalize();
    let hex: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sym:v1:{hex}")
}

/// Fold one parsed file into the revision index, remapping parser-local ids to
/// §32.3 version-scoped ids.
fn index_parsed(
    revision: &RepoRevision,
    parsed: &ParsedSource,
    symbols: &mut BTreeMap<String, Symbol>,
    edges: &mut Vec<CodeEdge>,
) -> BTreeMap<String, String> {
    let mut remap: BTreeMap<String, String> = BTreeMap::new();
    for symbol in &parsed.symbols {
        let id = version_scoped_id(
            revision,
            &symbol.definition,
            &symbol.qualified_name,
            symbol.kind,
            symbol.signature.as_deref(),
        );
        remap.insert(symbol.id.clone(), id.clone());
        let mut stored = symbol.clone();
        stored.id = id;
        stored.evidence_ids = symbol
            .evidence_ids
            .iter()
            .map(|evidence| format!("{}|{}", parsed.content_hash, evidence))
            .collect();
        symbols.insert(stored.id.clone(), stored);
    }
    for edge in &parsed.edges {
        let Some(source) = remap.get(&edge.source).cloned() else {
            continue;
        };
        let target = edge
            .target
            .as_ref()
            .and_then(|target| remap.get(target).cloned())
            .filter(|target| target != &source);
        let resolution = if target.is_some() {
            edge.resolution
        } else {
            EdgeResolution::Unresolved
        };
        edges.push(CodeEdge {
            source,
            target,
            kind: edge.kind,
            resolution,
            confidence: edge.confidence,
            import_path: edge.import_path.clone(),
            evidence_ids: edge
                .evidence_ids
                .iter()
                .map(|evidence| format!("{}|{}", parsed.content_hash, evidence))
                .collect(),
        });
    }
    remap
}

// ---------------------------------------------------------------------------
// §37 port surface
// ---------------------------------------------------------------------------

/// The §37 domain port (CAPI-01..13). The async signature is the normative one;
/// this implementation is non-blocking and delegates to the inherent methods so
/// a gateway can await it without a runtime-specific blocking adapter.
#[allow(async_fn_in_trait)]
pub trait CodeIntelligencePort: Send + Sync {
    /// CAPI-01.
    async fn analyze_repository(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
    ) -> CodeResult<JobHandle>;
    /// CAPI-02.
    async fn get_analysis_job(&self, ctx: &RequestContext, request: &GetJob)
        -> CodeResult<JobView>;
    /// CAPI-03.
    async fn cancel_analysis_job(
        &self,
        ctx: &RequestContext,
        request: &CancelJob,
    ) -> CodeResult<JobView>;
    /// CAPI-04.
    async fn get_symbol(&self, ctx: &RequestContext, request: &GetSymbol) -> CodeResult<Symbol>;
    /// CAPI-05.
    async fn find_symbols(
        &self,
        ctx: &RequestContext,
        request: &SymbolQuery,
    ) -> CodeResult<Page<Symbol>>;
    /// CAPI-06.
    async fn find_references(
        &self,
        ctx: &RequestContext,
        request: &ReferenceQuery,
    ) -> CodeResult<Page<ReferenceLocation>>;
    /// CAPI-07.
    async fn query_callers(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>>;
    /// CAPI-08.
    async fn query_callees(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>>;
    /// CAPI-09.
    async fn query_dependencies(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>>;
    /// CAPI-10.
    async fn analyze_impact(
        &self,
        ctx: &RequestContext,
        request: &ImpactQuery,
    ) -> CodeResult<ImpactReport>;
    /// CAPI-11.
    async fn get_edit_context(
        &self,
        ctx: &RequestContext,
        request: &EditContextQuery,
    ) -> CodeResult<EditContextResult>;
    /// CAPI-12.
    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &CodeRevisionDiff,
    ) -> CodeResult<Page<CodeChange>>;
    /// CAPI-13.
    async fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateCodeRevision,
    ) -> CodeResult<ChangeReceipt>;
}

impl CodeIntelligencePort for CodeIntelligenceService {
    async fn analyze_repository(
        &self,
        ctx: &RequestContext,
        request: &AnalyzeRepository,
    ) -> CodeResult<JobHandle> {
        CodeIntelligenceService::analyze_repository(self, ctx, request)
    }

    async fn get_analysis_job(
        &self,
        ctx: &RequestContext,
        request: &GetJob,
    ) -> CodeResult<JobView> {
        CodeIntelligenceService::get_analysis_job(self, ctx, request)
    }

    async fn cancel_analysis_job(
        &self,
        ctx: &RequestContext,
        request: &CancelJob,
    ) -> CodeResult<JobView> {
        CodeIntelligenceService::cancel_analysis_job(self, ctx, request)
    }

    async fn get_symbol(&self, ctx: &RequestContext, request: &GetSymbol) -> CodeResult<Symbol> {
        CodeIntelligenceService::get_symbol(self, ctx, request)
    }

    async fn find_symbols(
        &self,
        ctx: &RequestContext,
        request: &SymbolQuery,
    ) -> CodeResult<Page<Symbol>> {
        CodeIntelligenceService::find_symbols(self, ctx, request)
    }

    async fn find_references(
        &self,
        ctx: &RequestContext,
        request: &ReferenceQuery,
    ) -> CodeResult<Page<ReferenceLocation>> {
        CodeIntelligenceService::find_references(self, ctx, request)
    }

    async fn query_callers(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        CodeIntelligenceService::query_callers(self, ctx, request)
    }

    async fn query_callees(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        CodeIntelligenceService::query_callees(self, ctx, request)
    }

    async fn query_dependencies(
        &self,
        ctx: &RequestContext,
        request: &TraversalQuery,
    ) -> CodeResult<Page<CodeEdge>> {
        CodeIntelligenceService::query_dependencies(self, ctx, request)
    }

    async fn analyze_impact(
        &self,
        ctx: &RequestContext,
        request: &ImpactQuery,
    ) -> CodeResult<ImpactReport> {
        CodeIntelligenceService::analyze_impact(self, ctx, request)
    }

    async fn get_edit_context(
        &self,
        ctx: &RequestContext,
        request: &EditContextQuery,
    ) -> CodeResult<EditContextResult> {
        CodeIntelligenceService::get_edit_context(self, ctx, request)
    }

    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &CodeRevisionDiff,
    ) -> CodeResult<Page<CodeChange>> {
        CodeIntelligenceService::compare_revisions(self, ctx, request)
    }

    async fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateCodeRevision,
    ) -> CodeResult<ChangeReceipt> {
        CodeIntelligenceService::invalidate_revision(self, ctx, request)
    }
}
