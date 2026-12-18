//! Canonical Code Intelligence request/response types (§32.1) and the port
//! input/output shapes used by the 13 code operations (CAPI-01..13).
//!
//! These are domain types, not wire types: the wire envelopes live in
//! `ukma-contracts` and are validated against `contracts/schema/v1`. Nothing
//! here imports a database SDK.

use serde::{Deserialize, Serialize};

use crate::{CodeEdge, CodeEdgeKind, CodeLocation, Symbol, SymbolKind};

/// Which revision of a repository a request is bound to (`§32.1 RepoRevision`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRevision {
    /// Repository resource id.
    pub repository_id: String,
    /// Version control system; only `git` is supported today.
    pub vcs: String,
    /// Full commit SHA the request is bound to.
    pub commit_sha: String,
    /// Optional tree SHA.
    pub tree_sha: Option<String>,
    /// What to do when the worktree is dirty.
    pub dirty_policy: DirtyPolicy,
}

impl RepoRevision {
    /// Git revision bound to `commit_sha` that rejects dirty worktrees.
    pub fn git(repository_id: &str, commit_sha: &str) -> Self {
        Self {
            repository_id: repository_id.to_string(),
            vcs: "git".to_string(),
            commit_sha: commit_sha.to_string(),
            tree_sha: None,
            dirty_policy: DirtyPolicy::Reject,
        }
    }

    /// Validate the shape of the revision reference.
    pub fn validate(&self) -> crate::CodeResult<()> {
        if self.repository_id.trim().is_empty() {
            return Err(crate::CodeError::InvalidArgument {
                field: "repository_id",
                reason: "must be non-empty".into(),
            });
        }
        if self.vcs != "git" {
            return Err(crate::CodeError::InvalidArgument {
                field: "vcs",
                reason: format!("`{}` is not supported; only `git`", self.vcs),
            });
        }
        if !is_full_sha(&self.commit_sha) {
            return Err(crate::CodeError::InvalidArgument {
                field: "commit_sha",
                reason: "must be a full 40-character hex SHA".into(),
            });
        }
        Ok(())
    }
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Dirty-worktree handling (§32.1 `dirty_policy`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirtyPolicy {
    /// Refuse to analyze a dirty worktree.
    Reject,
    /// Analyze the dirty content and record it as a snapshot.
    Snapshot,
}

/// One source file of a repository snapshot.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    /// Repository-relative path with `/` separators.
    pub path: String,
    /// File content.
    pub content: String,
}

impl SourceFile {
    /// New file.
    pub fn new(path: &str, content: &str) -> Self {
        Self {
            path: path.to_string(),
            content: content.to_string(),
        }
    }

    /// Language identifier derived from the file extension.
    pub fn language(&self) -> Option<String> {
        let extension = self.path.rsplit('.').next()?;
        crate::LanguageRegistry::new()
            .by_extension(extension)
            .map(|entry| entry.language.clone())
    }
}

/// A resolved source snapshot for one revision (§4.1: never a floating branch).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSnapshot {
    /// Commit the snapshot was taken from.
    pub commit_sha: String,
    /// Files in repository order.
    pub files: Vec<SourceFile>,
    /// Whether uncommitted local changes were included.
    pub dirty: bool,
}

/// A page request (§31.4). `limit` is bounded; `cursor` is opaque.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodePageRequest"))]
pub struct PageRequest {
    /// Opaque cursor from a previous page.
    pub cursor: Option<String>,
    /// Maximum items to return (1..=200).
    pub limit: u32,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            cursor: None,
            limit: 50,
        }
    }
}

impl PageRequest {
    /// Largest page a single response may return.
    pub const MAX_LIMIT: u32 = 200;

    /// Page request with an explicit limit.
    pub fn new(limit: u32) -> Self {
        Self {
            cursor: None,
            limit,
        }
    }

    /// Validate the limit range.
    pub fn validate(&self) -> crate::CodeResult<()> {
        if self.limit == 0 || self.limit > Self::MAX_LIMIT {
            return Err(crate::CodeError::InvalidArgument {
                field: "page.limit",
                reason: format!("must be in 1..={}", Self::MAX_LIMIT),
            });
        }
        Ok(())
    }

    /// Cursor offset, if any.
    pub fn offset(&self) -> crate::CodeResult<usize> {
        match &self.cursor {
            None => Ok(0),
            Some(cursor) => cursor
                .parse::<usize>()
                .map_err(|_| crate::CodeError::CursorExpired {
                    cursor: cursor.clone(),
                }),
        }
    }
}

/// One page of results (canonical shared definition in `ukma-types`,
/// re-exported so the public path `code_intelligence::domain::Page` is
/// unchanged).
pub use ukma_types::Page;

/// Build a page from the full ordered result set plus the request.
///
/// Domain-bound: it validates against this domain's [`PageRequest`] and
/// fails with [`crate::CodeError`], so it cannot live on the shared
/// [`Page`] (the orphan rule forbids inherent methods on a foreign type).
pub fn build_page<T>(items: Vec<T>, request: &PageRequest) -> crate::CodeResult<Page<T>> {
    let offset = request.offset()?;
    if offset > items.len() {
        return Err(crate::CodeError::CursorExpired {
            cursor: request.cursor.clone().unwrap_or_default(),
        });
    }
    let limit = request.limit as usize;
    let mut page: Vec<T> = items.into_iter().skip(offset).take(limit + 1).collect();
    let next_cursor = if page.len() > limit {
        page.truncate(limit);
        Some((offset + limit).to_string())
    } else {
        None
    };
    Ok(Page {
        items: page,
        next_cursor,
    })
}

/// Honesty level of a route destination (ADR-079 / INV-11).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteLevel {
    /// The destination is a string literal read directly from the source.
    RouteLiteral,
    /// The destination is computed (a call, a template literal, a
    /// concatenation): never resolved, never guessed (INV-11).
    RouteInferred,
}

/// A framework route declaration bound to a handler symbol, when it
/// resolved (ADR-079).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteBinding {
    /// Framework id (or `navigation` for a navigation link).
    pub framework: String,
    /// HTTP method, or `*`.
    pub method: String,
    /// URL pattern (a literal, or the best-effort text of a computed path).
    pub url_pattern: String,
    /// The handler symbol id, when the handler resolved.
    pub handler_id: Option<String>,
    /// Honesty level (INV-11).
    pub level: RouteLevel,
    /// `true` only when the destination is a literal and the handler (when
    /// read) resolved to a symbol.
    pub resolved: bool,
    /// Repository-relative path of the declaration.
    pub file: String,
    /// 1-based line of the declaration.
    pub line: u32,
}

/// Request: list the framework route bindings of one revision (`CAPI-34`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRoutesQuery {
    /// Repository identity.
    pub repository_id: String,
    /// The revision to read (content-addressed).
    pub revision: String,
    /// Only bindings whose `url_pattern` starts with this prefix.
    pub url_prefix: Option<String>,
    /// Only bindings of this framework id.
    pub framework: Option<String>,
    /// Paging.
    pub page: PageRequest,
}

/// Handle returned by an accepted analysis job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodeJobHandle"))]
pub struct JobHandle {
    /// Job id.
    pub job_id: String,
    /// Job kind (`code.analyze_repository`).
    pub kind: String,
    /// Stage at the time the handle was produced.
    pub stage: String,
    /// Optimistic concurrency token of the job's state at the time the
    /// handle was produced. Pass it back as `expected_etag` to
    /// `code.cancel_analysis_job`; a stale one is rejected with
    /// `ETAG_MISMATCH` (§32.2).
    pub etag: String,
}

/// Live view of a job (`JobView` in §32.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodeJobView"))]
pub struct JobView {
    /// Job id.
    pub job_id: String,
    /// Job kind.
    pub kind: String,
    /// Canonical stage name.
    pub stage: String,
    /// Whether canonical data was committed. Never inferred from `stage`
    /// alone (§40.4).
    pub canonical_committed: bool,
    /// Reference to the authoritative manifest, available only after commit.
    pub result_ref: Option<String>,
    /// Diagnostics collected while running.
    pub diagnostics: Vec<String>,
    /// Optimistic concurrency token of the job's state at the time the
    /// view was produced. It rotates on every stage transition, so a
    /// `code.cancel_analysis_job` carrying a stale one is rejected with
    /// `ETAG_MISMATCH` (§32.2).
    pub etag: String,
}

/// Request: start (or join) a repository analysis (`CAPI-01`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyzeRepository {
    /// Revision to analyze.
    pub revision: RepoRevision,
    /// Parser profile the caller requires.
    pub parser_profile: String,
    /// Include globs (empty means "everything the parser supports").
    pub include_globs: Vec<String>,
    /// Exclude globs.
    pub exclude_globs: Vec<String>,
    /// Callers must pass `true`; a synchronous contract would hide job state.
    pub asynchronous: bool,
}

/// Request: read a job (`CAPI-02`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodeGetJob"))]
pub struct GetJob {
    /// Job id.
    pub job_id: String,
}

/// Request: cancel a job (`CAPI-03`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodeCancelJob"))]
pub struct CancelJob {
    /// Job id.
    pub job_id: String,
    /// Reason recorded on the job.
    pub reason: String,
}

/// Request: get one symbol by id (`CAPI-04`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSymbol {
    /// Symbol id.
    pub symbol_id: String,
}

/// Request: symbol search (`CAPI-05`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA).
    pub revision: String,
    /// Case-insensitive substring matched against name and qualified name.
    pub query: String,
    /// Restrict to these kinds (empty means all).
    pub kinds: Vec<SymbolKind>,
    /// Restrict to this path glob.
    pub path_glob: Option<String>,
    /// Restrict to this language.
    pub language: Option<String>,
    /// Page.
    pub page: PageRequest,
}

/// Request: references to a symbol (`CAPI-06`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceQuery {
    /// Symbol id whose references are wanted.
    pub symbol_id: String,
    /// Include the declaration itself.
    pub include_declaration: bool,
    /// Restrict to these edge kinds (empty means every kind).
    pub relation_kinds: Vec<CodeEdgeKind>,
    /// Page.
    pub page: PageRequest,
}

/// Direction of a traversal (`§32.1 TraversalQuery.direction`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Callers / incoming edges.
    In,
    /// Callees / outgoing edges.
    Out,
}

/// Request: bounded traversal of the code graph (`CAPI-07/08/09`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraversalQuery {
    /// Start symbol.
    pub symbol_id: String,
    /// Direction.
    pub direction: Direction,
    /// Edge kinds to follow (empty means every kind).
    pub edge_kinds: Vec<CodeEdgeKind>,
    /// Maximum hops.
    pub max_depth: u32,
    /// Maximum visited nodes.
    pub max_nodes: u32,
    /// Page over the collected edges.
    pub page: PageRequest,
}

/// Request: impact analysis (`CAPI-10`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactQuery {
    /// Changed symbols.
    pub changed: Vec<String>,
    /// Revision the analysis is bound to.
    pub revision: String,
    /// Edge kinds to follow (empty means calls/references/implements).
    pub edge_kinds: Vec<CodeEdgeKind>,
    /// Maximum hops.
    pub max_depth: u32,
    /// Maximum visited nodes.
    pub max_nodes: u32,
    /// Whether test candidates should be reported.
    pub include_test_candidates: bool,
}

/// Result of `code.analyze_impact` (`§32.1 ImpactReport`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImpactReport {
    /// Impacted symbol ids, ordered by distance then id.
    pub impacted: Vec<String>,
    /// One edge path per impacted symbol, from a changed symbol.
    pub paths: Vec<Vec<CodeEdge>>,
    /// Symbols that look like tests.
    pub test_candidates: Vec<String>,
    /// Call edges that could not be resolved and were therefore not followed.
    pub unresolved_dynamic_calls: u32,
    /// `complete` only when nothing was truncated and no dynamic call was seen.
    pub completeness: String,
    /// Evidence for the report itself.
    pub evidence_ids: Vec<String>,
}

/// Architecture tier of a symbol, derived from its file path, language and
/// name (no stored metadata is required).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// UI layer (`.vue`, `.razor`, `ui/`, `components/`, …).
    Ui,
    /// Service layer (`services/`, `api/`, handlers, controllers, routes).
    Service,
    /// Domain layer (default: business logic not matched by a rule above).
    Domain,
    /// Persistence layer (`db/`, `migrations/`, SQL, MyBatis mappers, DAOs).
    Persistence,
    /// Infrastructure (Dockerfiles, `k8s/`, `helm/`, CI, deploy).
    Infra,
}

/// Classification of how a cross-tier symbol is affected.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TierImpact {
    /// Directly depends on the changed symbol.
    Direct,
    /// Depends through a chain of two or more hops.
    Indirect,
    /// Depends via a hard dependency edge (a breaking change propagates).
    Breaking,
}

/// `code.affected_cross_tier` request (W-3.3): which symbols in OTHER
/// tiers are affected when `target` changes, as a single cross-tier BFS.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrossTierQuery {
    /// Repository the query runs against.
    pub repository_id: String,
    /// Revision to query.
    pub revision: String,
    /// The changed symbol: an id first, then a unique name match.
    pub target: String,
    /// Tiers to exclude from the report (wire name `tiers`; the walk
    /// still expands through them so the effect keeps propagating).
    #[serde(default, rename = "tiers", skip_serializing_if = "Vec::is_empty")]
    pub skip_tiers: Vec<Tier>,
}

/// One affected symbol in another tier.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossTierImpact {
    /// The tier of the affected symbol (always different from the target's).
    pub tier: Tier,
    /// The affected symbol's id (when resolution is exact).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// The affected symbol's file path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// How the symbol is affected.
    pub impact: TierImpact,
}

/// `code.affected_cross_tier` result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrossTierResult {
    /// The changed symbol that was resolved (id when resolvable, else the
    /// name that was queried).
    pub target: String,
    /// Affected symbols in other tiers (deduplicated, deterministic order).
    pub affected: Vec<CrossTierImpact>,
    /// The distinct tiers that are affected (sorted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers_affected: Vec<Tier>,
}

/// Request: assemble edit context (`CAPI-11`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditContextQuery {
    /// Caller intent, recorded for audit.
    pub intent: String,
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA).
    pub revision: String,
    /// Symbols whose source is wanted.
    pub target_refs: Vec<String>,
    /// Hard token budget.
    pub max_tokens: u32,
}

/// One block of `EditContextResult`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBlock {
    /// Symbol the block belongs to.
    pub symbol_id: String,
    /// Source text of the symbol's definition.
    pub content: String,
    /// Estimated tokens.
    pub token_count: u32,
    /// Evidence ids.
    pub evidence_ids: Vec<String>,
}

/// Result of `code.get_edit_context` (`§32.1 EditContextResult`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditContextResult {
    /// Included blocks, in request order.
    pub blocks: Vec<ContextBlock>,
    /// Sum of the block token counts.
    pub total_tokens: u32,
    /// Whether anything was dropped.
    pub truncation: bool,
    /// Symbols that did not fit the budget.
    pub omitted_refs: Vec<String>,
}

/// Change kind between two revisions.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Present only in the new revision.
    Added,
    /// Present only in the old revision.
    Removed,
    /// Present in both with a different signature or span.
    Modified,
}

/// One entry of `code.compare_revisions`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeChange {
    /// Change classification.
    pub change_kind: ChangeKind,
    /// Old symbol, when present.
    pub old_symbol: Option<Symbol>,
    /// New symbol, when present.
    pub new_symbol: Option<Symbol>,
    /// Evidence ids.
    pub evidence_ids: Vec<String>,
}

/// Request: diff two revisions (`CAPI-12`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRevisionDiff {
    /// Repository.
    pub repository_id: String,
    /// Old revision.
    pub from_revision: String,
    /// New revision.
    pub to_revision: String,
    /// Page.
    pub page: PageRequest,
}

/// Request: invalidate a revision (`CAPI-13`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvalidateCodeRevision {
    /// Repository.
    pub repository_id: String,
    /// Revision to invalidate.
    pub revision: String,
    /// Reason recorded on the receipt.
    pub reason: String,
    /// Optimistic concurrency token of the revision index.
    pub expected_etag: String,
}

/// Receipt of a mutation.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "CodeChangeReceipt"))]
pub struct ChangeReceipt {
    /// Resource affected.
    pub resource_id: String,
    /// New resource etag.
    pub etag: String,
    /// Whether anything actually changed.
    pub changed: bool,
    /// Events that would be published for this change.
    pub events: Vec<String>,
}

/// One resolved reference location.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceLocation {
    /// Symbol that owns the reference site.
    pub symbol_id: String,
    /// Where the reference is written.
    pub location: CodeLocation,
    /// Edge kind.
    pub kind: CodeEdgeKind,
}

// ---------------------------------------------------------------------------
// Parity operations (CodeGraph gap closure, spec v1.2.3)
//
// These operations close the CodeGraph feature-parity gap. Their wire shapes
// are preliminary candidates like the rest of v1; every operation is bound to
// the same registry, scope and error-code closed set as the CAPI operations.
// ---------------------------------------------------------------------------

/// Caller intent for context assembly (`get_ai_context` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextIntent {
    /// Why the code is written: definitions, docs, related symbols.
    Explain,
    /// What a modification touches: source, callers, dependants, tests.
    Modify,
    /// What to inspect when it misbehaves: callers, error handling, hints.
    Debug,
    /// How the code is exercised: tests, references, coverage candidates.
    Test,
}

/// Request: intent-aware context assembly (`get_ai_context` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiContextQuery {
    /// Caller intent.
    pub intent: ContextIntent,
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias such as `@cwd`).
    pub revision: String,
    /// Symbols to build the context around.
    pub target_refs: Vec<String>,
    /// Hard token budget.
    pub max_tokens: u32,
}

/// One section of an [`AiContextResult`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiContextSection {
    /// Section name (`definition`, `callers`, `callees`, `imports`, `tests`,
    /// `debug_hints`).
    pub section: String,
    /// Rendered content.
    pub content: String,
    /// Estimated tokens of the content.
    pub token_count: u32,
}

/// Result of `get_ai_context`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiContextResult {
    /// The intent the sections were selected for.
    pub intent: ContextIntent,
    /// Sections in assembly order, within the token budget.
    pub sections: Vec<AiContextSection>,
    /// Total estimated tokens across sections.
    pub token_total: u32,
    /// Whether the budget cut the context short.
    pub truncated: bool,
}

/// Request: curated cross-codebase context for a natural-language query
/// (`get_curated_context` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratedContextQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Natural-language query.
    pub query: String,
    /// Maximum matched symbols to include (1..=25).
    pub max_results: u32,
}

/// One scored match of a curated context query.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuratedMatch {
    /// Matched symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// Symbol kind.
    pub kind: crate::SymbolKind,
    /// Language.
    pub language: String,
    /// Normalised hybrid score (0..=1, keyword + semantic).
    pub score: f64,
    /// A short signature or docstring snippet.
    pub snippet: String,
}

/// Result of `get_curated_context`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuratedContext {
    /// The query that was answered.
    pub query: String,
    /// Top matches by hybrid score.
    pub matches: Vec<CuratedMatch>,
    /// Rendered context sections, one per match.
    pub sections: Vec<String>,
}

/// Request: cyclomatic complexity with breakdown (`analyze_complexity` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComplexityQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Symbols to measure; empty means every function-like symbol.
    pub symbol_ids: Vec<String>,
    /// Maximum reports when `symbol_ids` is empty (1..=100).
    pub max_results: u32,
}

/// One measured function (`analyze_complexity` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComplexityReport {
    /// Measured symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// Cyclomatic number: 1 + decision points.
    pub cyclomatic: u32,
    /// Branching constructs (if/else, conditional operators).
    pub branches: u32,
    /// Loop constructs (for/while/do, match arms counted as branches).
    pub loops: u32,
    /// Maximum nesting depth of control structures.
    pub nesting: u32,
    /// Exception handling constructs (try/catch/except/panic recovery).
    pub exceptions: u32,
    /// Early returns.
    pub early_returns: u32,
    /// `low` (<=10), `moderate` (11..=20) or `high` (>20).
    pub verdict: String,
}

/// Request: circular import/dependency detection (`find_circular_deps` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircularDepsQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Edge kinds to build the module graph from (empty means
    /// `imports` + `depends_on`).
    pub edge_kinds: Vec<CodeEdgeKind>,
    /// Page.
    pub page: PageRequest,
}

/// One detected cycle, at module (file) granularity.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircularDependency {
    /// Files in the cycle; the lexicographically smallest first, no repeat
    /// of the first element at the end.
    pub files: Vec<String>,
    /// The edge kinds the cycle is built from.
    pub edge_kinds: Vec<CodeEdgeKind>,
}

/// Request: most-called functions (`find_hot_paths` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPathsQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Maximum ranked functions (1..=100).
    pub max_results: u32,
}

/// One ranked hot path.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPath {
    /// Ranked symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// Number of distinct transitive callers.
    pub transitive_caller_count: u32,
    /// Number of direct callers.
    pub direct_caller_count: u32,
}

/// Request: unused import detection (`find_dead_imports` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadImportsQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Page.
    pub page: PageRequest,
}

/// One import with no observable use in the bound revision.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadImport {
    /// Importing file.
    pub importer_file: String,
    /// Imported module or symbol (as recorded on the edge).
    pub target: String,
    /// Identity of the import edge.
    pub edge_id: String,
}

/// Request: per-directory summary (`get_module_summary` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleSummaryQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Only modules under this path prefix (empty means the root grouping).
    pub path_prefix: Option<String>,
    /// Page.
    pub page: PageRequest,
}

/// One language count inside a [`ModuleSummary`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageCount {
    /// Language identifier.
    pub language: String,
    /// Symbols in that language.
    pub count: u32,
}

/// One directory summary.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleSummary {
    /// Directory path (the module identity).
    pub module: String,
    /// Files in the directory.
    pub file_count: u32,
    /// Symbols defined in the directory.
    pub symbol_count: u32,
    /// Function-like symbols.
    pub function_count: u32,
    /// Language breakdown.
    pub languages: Vec<LanguageCount>,
    /// The five most complex functions of the directory.
    pub top_complex_functions: Vec<ComplexityReport>,
}

/// Where a pattern may match (`search_by_pattern` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternScope {
    /// Symbol names only.
    Name,
    /// Signatures only.
    Signature,
    /// Function bodies only.
    Body,
    /// Doc comments only.
    Doc,
    /// Every field (default).
    All,
}

/// Request: regex search over code (`search_by_pattern` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternSearchQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Rust regex pattern.
    pub pattern: String,
    /// Which fields to search.
    pub scope: PatternScope,
    /// Page.
    pub page: PageRequest,
}

/// One pattern hit.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternMatch {
    /// Symbol the hit belongs to.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// Which field matched (`name`, `signature`, `body`, `doc`).
    pub matched_field: String,
    /// 1-based line of the match (0 for name matches).
    pub line: u32,
    /// Short snippet around the match.
    pub snippet: String,
}

/// Request: error-handling search (`search_by_error` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorSearchQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Error type names to look for; empty means every error-handling site.
    pub error_types: Vec<String>,
    /// Page.
    pub page: PageRequest,
}

/// One error-handling hit.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorMatch {
    /// Symbol the site belongs to.
    pub symbol_id: String,
    /// `throws`, `catches` or `handles`.
    pub role: String,
    /// The matched error type or keyword.
    pub matched: String,
    /// 1-based line.
    pub line: u32,
}

/// Request: search by signature shape (`find_by_signature` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Exact parameter count (top-level commas).
    pub param_count: Option<u32>,
    /// Return type substring (`-> T`, `: T` tails).
    pub return_type: Option<String>,
    /// Required modifier keywords (`pub`, `static`, `async`, `const`,
    /// `private`, ...).
    pub modifiers: Vec<String>,
    /// Page.
    pub page: PageRequest,
}

/// Request: entry point detection (`find_entry_points` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryPointsQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Page.
    pub page: PageRequest,
}

/// One detected entry point.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryPoint {
    /// Entry point symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// `main`, `test` or `root_callable`.
    pub kind: String,
    /// Language.
    pub language: String,
}

/// Request: related test detection (`find_related_tests` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTestsQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Symbol whose tests are wanted.
    pub symbol_id: String,
    /// Page.
    pub page: PageRequest,
}

/// One test that exercises a symbol.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTest {
    /// Test symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// How the relationship was established (edge ids / name match).
    pub evidence: Vec<String>,
}

/// One file for partial indexing (`index_files` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexFile {
    /// Repo-relative path, `/` separators.
    pub path: String,
    /// Full file content.
    pub content: String,
}

/// Request: add/update specific files without a full re-index
/// (`index_files` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexFiles {
    /// Repository the files are added to.
    pub repository_id: String,
    /// Base revision to extend (commit SHA or a registered alias).
    pub base_revision: String,
    /// Files to add or replace (by path).
    pub files: Vec<IndexFile>,
    /// Parser profile.
    pub parser_profile: String,
}

/// The revision produced by `index_files`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedRevision {
    /// New content-addressed revision id (40-char hex).
    pub revision: String,
    /// The base revision it extends.
    pub base_revision: String,
    /// Files in the request that were indexed.
    pub indexed_files: u32,
    /// Total files in the new revision.
    pub total_files: u32,
    /// Always true: the base revision is never a clean commit boundary here.
    pub dirty: bool,
}

/// Request: parse one source file without indexing it (`CAPI-39`).
///
/// The file is parsed in isolation: no revision is read or written, so the
/// operation is a pure read over caller-supplied content. The `language`
/// field overrides the extension-derived language when set; an absent
/// language and an unrecognised extension are both named refusals.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseFile {
    /// Path of the source file (`/` separators; its extension names the
    /// language when `language` is absent).
    pub path: String,
    /// Full file content.
    pub content: String,
    /// Explicit language, overriding the extension derivation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Output format of `pr_context`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrContextFormat {
    /// Ready-to-post markdown (GitHub Action parity).
    Markdown,
    /// Structured data only.
    Json,
}

/// Request: one-call PR/change review (`pr_context` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrContextQuery {
    /// Repository the review is bound to.
    pub repository_id: String,
    /// Revision the change is measured against.
    pub base_revision: String,
    /// Revision containing the change (usually the `@cwd` worktree).
    pub head_revision: String,
    /// Output format.
    pub format: PrContextFormat,
    /// Impact traversal depth (1..=5).
    pub max_depth: u32,
    /// Impact traversal node cap (1..=1000).
    pub max_nodes: u32,
}

/// Result of `pr_context`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrContextReport {
    /// Ready-to-post markdown when `format` is `markdown` (empty for `json`).
    pub summary: String,
    /// Changed symbol ids (signature or body change).
    pub changed: Vec<String>,
    /// Symbols impacted by the change (blast radius), ordered by distance.
    pub impacted: Vec<String>,
    /// Changed symbols with no related test candidate.
    pub test_gaps: Vec<String>,
    /// Complexity of the changed functions.
    pub complexity: Vec<ComplexityReport>,
    /// Changed symbols whose signature changed.
    pub signature_changes: Vec<String>,
    /// Changed symbols whose body changed (signature unchanged).
    pub body_changes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Gap-closure operations (Phase 8, additive only)
// ---------------------------------------------------------------------------

/// Request: implementors of a symbol (`find_implementors` parity, CAPI-14).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindImplementorsQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// The interface/trait whose implementors are wanted.
    pub target_symbol_id: String,
    /// Page.
    pub page: PageRequest,
}

/// One implementor of the queried symbol (CAPI-14).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImplementorMatch {
    /// Implementing symbol.
    pub symbol_id: String,
    /// Simple name.
    pub name: String,
    /// Language identifier.
    pub language: String,
    /// Evidence for the match (edge evidence ids).
    pub evidence: Vec<String>,
}

/// Kind filter for dead-code detection (CAPI-43).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeadCodeKind {
    /// Free functions and methods.
    Function,
    /// Classes, structs, traits, interfaces and enums.
    Class,
    /// Variables, constants and fields.
    Variable,
    /// Import declarations whose target is never used.
    Import,
}

/// Request: dead-code detection (CAPI-43).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadCodeQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Kind filter; `None` means every kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DeadCodeKind>,
    /// Page.
    pub page: PageRequest,
}

/// One dead-code finding (CAPI-43).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadCodeItem {
    /// The kind of the dead item.
    pub kind: DeadCodeKind,
    /// Simple name (module path for dead imports).
    pub symbol: String,
    /// File where the symbol is defined (or the import lives).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 1-based line of the definition (or import).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Direction of a parameter data-flow trace (CAPI-44).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowDirection {
    /// Follow calls away from the start symbol (callee to its callees).
    Forward,
    /// Follow calls toward the start symbol (callee to its callers).
    Backward,
}

/// Request: parameter data-flow tracing (CAPI-44).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterFlowQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Start symbol (id or unique name).
    pub symbol: String,
    /// The parameter name to trace.
    pub parameter: String,
    /// Trace direction; `None` means forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<FlowDirection>,
}

/// One flow hop (CAPI-44).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowStep {
    /// The symbol the flow leaves.
    pub from_symbol: String,
    /// The symbol the flow enters.
    pub to_symbol: String,
    /// The call site file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The 1-based call site line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Response: parameter data-flow report (CAPI-44).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterFlowResult {
    /// The start symbol, as queried.
    pub symbol: String,
    /// The parameter, as queried.
    pub parameter: String,
    /// The flow hops in traversal order.
    pub flows: Vec<FlowStep>,
    /// The chain leaves where the flow ends.
    #[serde(default)]
    pub sinks: Vec<String>,
}

/// Request: bounded free traversal (`traverse_graph` parity, CAPI-15).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraverseQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Start symbol.
    pub start_symbol_id: String,
    /// Direction to follow.
    pub direction: Direction,
    /// Edge kinds to follow (empty means every kind except `defines`).
    pub edge_kinds: Vec<CodeEdgeKind>,
    /// Maximum hops (1..=32).
    pub max_depth: u32,
    /// Maximum visited nodes (1..=10000).
    pub max_nodes: u32,
    /// Page over the collected edges.
    pub page: PageRequest,
}

/// Result of `code.traverse` (CAPI-15).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraverseResult {
    /// The collected (deduplicated, sorted) edges, paged.
    pub edges: Page<CodeEdge>,
    /// Symbols visited (including the start symbol).
    pub visited_count: u32,
    /// True when the `max_nodes` cap stopped the traversal early.
    pub truncated: bool,
}

/// Request: one symbol with its full detail (`get_detailed_symbol` parity,
/// CAPI-16).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetDetailedSymbolQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// The symbol.
    pub symbol_id: String,
}

/// One referenced symbol (id + name) in a detailed view (CAPI-16).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolRef {
    /// Symbol id.
    pub id: String,
    /// Simple name.
    pub name: String,
}

/// Result of `code.get_detailed_symbol` (CAPI-16): the symbol plus its
/// complexity and direct call relationships.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetailedSymbol {
    /// The symbol itself.
    pub symbol: Symbol,
    /// Complexity, present for function/method kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complexity: Option<ComplexityReport>,
    /// Symbols that call this one (direct `calls` incoming edges).
    pub callers: Vec<SymbolRef>,
    /// Symbols this one calls (direct `calls` outgoing edges).
    pub callees: Vec<SymbolRef>,
    /// Total direct caller count.
    pub caller_count: u32,
    /// Total direct callee count.
    pub callee_count: u32,
}

/// Request: index every source-snapshot file under a path prefix
/// (`index_directory` parity, CAPI-17).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexDirectory {
    /// Repository the files are added to.
    pub repository_id: String,
    /// Base revision to extend (commit SHA or a registered alias).
    pub base_revision: String,
    /// Only files whose path starts with this prefix (e.g. `src/lib/`).
    pub path_prefix: String,
    /// Parser profile.
    pub parser_profile: String,
}

/// Request: export the code graph of a revision (CAPI-18).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportGraphQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Export format wire name (`dot`, `json`, `csv`, `triples`).
    pub format: String,
    /// Edge kinds to include (empty means every kind).
    pub edge_kinds: Vec<CodeEdgeKind>,
    /// Cap on exported nodes (1..=10000); edges touching dropped nodes are
    /// dropped too. `0` means no cap.
    pub max_nodes: u32,
}

/// Result of `code.export_graph` (CAPI-18).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphExport {
    /// The format wire name that was used.
    pub format: String,
    /// The rendered graph.
    pub content: String,
    /// Nodes in the export.
    pub node_count: u32,
    /// Edges in the export.
    pub edge_count: u32,
    /// True when the `max_nodes` cap dropped nodes.
    pub truncated: bool,
}

/// Module name match mode for `code.find_importers` (CAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportMatchMode {
    /// Exact equality.
    Exact,
    /// `imported_module` starts with the query.
    Prefix,
    /// Case-sensitive substring (the default).
    #[default]
    Contains,
    /// Case-insensitive substring.
    Fuzzy,
}

/// Request: reverse import lookup by module name (`code.find_importers`,
/// CAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindImportersQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Module name to search for.
    pub module_name: String,
    /// Match mode (default `contains`).
    #[serde(default)]
    pub match_mode: ImportMatchMode,
    /// Page.
    pub page: PageRequest,
}

/// One importing file of a module (CAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterMatch {
    /// File that imports the module (repository-relative path).
    pub importer_file: String,
    /// Module name as written in the import declaration.
    pub imported_module: String,
    /// 1-based line of the import declaration.
    pub line: u32,
    /// Evidence ids of the import edge.
    pub evidence: Vec<String>,
}

/// Request: find modules by what they import (`code.find_by_imports`,
/// CAPI-42).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindByImportsQuery {
    /// Repository the query is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// Module/symbol that importers are matched against.
    pub imported: String,
    /// Maximum items to return (defaults to 50).
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One importing module (`code.find_by_imports`, CAPI-42).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSource {
    /// File that imports the module (repository-relative path).
    pub file: String,
    /// 1-based line of the import declaration.
    pub line: u32,
    /// Module name as written in the import declaration.
    pub imported: String,
}

/// `code.graph_status` (CAPI-35, S03, ADR-092).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GraphStatusQuery {
    /// Restrict the counts to one repository.
    #[serde(default)]
    pub repository_id: Option<String>,
}

/// The shared graph's state (CAPI-35, S03, ADR-092).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphStatusView {
    /// The queried repository (when a filter was given).
    pub repository_id: Option<String>,
    /// The backing store (`memory`, `sqlite`, `postgres`).
    pub backend: String,
    /// Revisions in the store.
    pub persisted_revisions: u64,
    /// Revisions currently served in memory.
    pub in_memory_revisions: u64,
    /// `persisted_revisions - in_memory_revisions`, floored at zero (a
    /// saturated approximation, not an exact pending count).
    pub pending_restore: u64,
    /// Restores served since this process started.
    pub restored_revisions: u64,
    /// Nodes restored.
    pub restored_nodes: u64,
    /// Edges restored.
    pub restored_edges: u64,
    /// Outbox entries awaiting an ack.
    pub outbox_pending: u64,
}

// -- P3 wire shapes (W-3.7 git mining; W-1.2 contract batch) -----------------

/// Request: read-context assembly for a file/symbol (`get_read_context`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetReadContextQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// File path to assemble context for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Symbol to center the context on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// Expansion depth for references/imports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_depth: Option<u32>,
}

/// Response: assembled read context.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadContextResult {
    /// The file the context was assembled for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    /// Assembled context block (rendered).
    pub context: String,
    /// Symbols in the assembled block.
    #[serde(default)]
    pub symbols: Vec<String>,
    /// References resolved into the block.
    #[serde(default)]
    pub references: Vec<String>,
    /// Imports resolved into the block.
    #[serde(default)]
    pub imports: Vec<String>,
}

/// Request: branch rescan (`branch_rescan`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRescanQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// The branch to rescan.
    pub branch: String,
}

/// Response: branch rescan report.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRescanResult {
    /// The rescanned branch.
    pub branch: String,
    /// Files that changed on the branch.
    pub files_changed: Vec<String>,
    /// Symbols added on the branch.
    #[serde(default)]
    pub symbols_added: Vec<String>,
    /// Symbols removed on the branch.
    #[serde(default)]
    pub symbols_removed: Vec<String>,
}

/// The kind of a classified change row (`change_classify`; a distinct
/// taxonomy from [`ChangeKind`], which classifies symbol-level diffs).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassifyChangeKind {
    /// The path was added.
    Added,
    /// The path was modified.
    Modified,
    /// The path was removed.
    Removed,
    /// The path was renamed.
    Renamed,
}

/// The risk level of a change classification.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// No risk.
    None,
    /// Low risk.
    Low,
    /// Medium risk.
    Medium,
    /// High risk.
    High,
}

/// Request: change classification between two revisions (`change_classify`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeClassifyQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// The base revision.
    pub base_revision: String,
    /// The head revision.
    pub head_revision: String,
    /// Optional path filter.
    #[serde(default)]
    pub paths: Vec<String>,
}

/// One classified change row.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEntry {
    /// The changed file path.
    pub file: String,
    /// The change kind.
    pub change_kind: ClassifyChangeKind,
    /// Symbols touched by the change.
    #[serde(default)]
    pub symbols: Vec<String>,
}

/// Response: change classification report.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeClassifyResult {
    /// The classified changes.
    pub changes: Vec<ChangeEntry>,
    /// The overall risk level.
    pub risk_level: RiskLevel,
    /// Modules affected by the changes.
    #[serde(default)]
    pub affected_modules: Vec<String>,
}

/// The kind of a git-history mining run.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MineKind {
    /// Hotspot mining (most-touched paths).
    Hotspots,
    /// Churn mining (add+delete volume per path).
    Churn,
    /// Ownership mining (author share per path).
    Ownership,
}

/// Request: git-history mining (`mining_history`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningHistoryQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// Revision (commit SHA or a registered alias).
    pub revision: String,
    /// The mining kind.
    pub mine_kind: MineKind,
    /// Maximum entries to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One mined history row.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiningEntry {
    /// The mined subject (path or author).
    pub subject: String,
    /// The mining kind the row belongs to.
    pub kind: MineKind,
    /// The mined score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// Response: git-history mining report.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiningHistoryResult {
    /// The mining kind the report was produced for.
    pub mine_kind: MineKind,
    /// The mined rows.
    pub entries: Vec<MiningEntry>,
    /// A human-readable summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Request: per-file history mining (`mining_history_file`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningHistoryFileQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// The file path to mine.
    pub path: String,
    /// Optional lower time bound (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// Maximum entries to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One per-file history row.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryEntry {
    /// The commit revision.
    pub revision: String,
    /// The commit author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The commit timestamp (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// The commit message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Lines added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<u64>,
    /// Lines deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletions: Option<u64>,
}

/// Response: per-file history mining report.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningHistoryFileResult {
    /// The mined file path.
    pub path: String,
    /// Total commits touching the file.
    pub total_commits: u64,
    /// The per-file history rows.
    pub entries: Vec<FileHistoryEntry>,
}

/// The field a git-history search matches against.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistorySearchField {
    /// Match the commit message.
    Message,
    /// Match the commit author.
    Author,
    /// Match the commit identifier.
    Commit,
}

/// Request: git-history search (`search_git_history`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHistorySearchQuery {
    /// Repository the request is bound to.
    pub repository_id: String,
    /// The search query.
    pub query: String,
    /// The field to match against; `None` means every field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<HistorySearchField>,
    /// Maximum matches to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One git-history match.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHistoryMatch {
    /// The matched commit revision.
    pub revision: String,
    /// The commit author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The commit timestamp (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    /// The commit message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The field that matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_field: Option<HistorySearchField>,
}

// -- Gap-filling batch (cross-project agent coverage, 2026-12-17) -----------

/// `code.list_file_tree` (CAPI-57): the indexed file tree with per-file
/// symbol counts and per-language totals (CodeGraph `files` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeQuery {
    /// The repository the request is bound to.
    pub repository_id: String,
    /// The revision (commit SHA or a registered alias).
    pub revision: String,
    /// Restrict the tree to one root directory (repository-relative).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// Maximum directory depth to expand (0 = the root level only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
}

/// One file in the indexed tree (`code.list_file_tree`, CAPI-57).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeEntry {
    /// Repository-relative path.
    pub path: String,
    /// Language inferred from the file extension.
    pub language: String,
    /// Indexed symbols defined in this file.
    pub symbol_count: u64,
}

/// Per-language file counts over the returned files (CAPI-57).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeLanguageCount {
    /// Language name.
    pub language: String,
    /// Indexed files of this language.
    pub files: u64,
}

/// The indexed file tree (`code.list_file_tree`, CAPI-57).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeResult {
    /// The queried repository.
    pub repository_id: String,
    /// The queried revision.
    pub revision: String,
    /// The root the tree was restricted to (when given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// Indexed files returned.
    pub file_count: u64,
    /// Whether the revision holds files the filters excluded.
    pub truncated: bool,
    /// Per-language counts over the returned files.
    pub languages: Vec<FileTreeLanguageCount>,
    /// The indexed files, path-ordered.
    pub files: Vec<FileTreeEntry>,
}

/// `code.control_flow` (CAPI-58): the deterministic control-flow view of one
/// function (the registered keyword heuristic family, ADR-058).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlFlowQuery {
    /// The repository the request is bound to.
    pub repository_id: String,
    /// The revision (commit SHA or a registered alias).
    pub revision: String,
    /// The function or method name to trace.
    pub symbol: String,
    /// Cap on blocks returned (1..=1000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_blocks: Option<u32>,
}

/// One basic block of the control-flow view (CAPI-58).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CfgBlock {
    /// Block id (`b0`, `b1`, ...).
    pub id: String,
    /// Block kind (`entry` / `normal` / `branch` / `loop` / `exit`).
    pub kind: String,
    /// 1-based line of the first line in the block.
    pub line_start: u32,
    /// 1-based line of the last line in the block.
    pub line_end: u32,
    /// The keyword the block was minted for (branch/loop kinds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
}

/// One edge of the control-flow view (CAPI-58).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CfgEdge {
    /// Source block id.
    pub from: String,
    /// Target block id.
    pub to: String,
    /// Edge kind (`sequential` / `branch_true` / `branch_false` /
    /// `loop_back` / `exit`).
    pub kind: String,
}

/// The deterministic control-flow view of one function (CAPI-58).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlFlowReport {
    /// The traced symbol.
    pub symbol: String,
    /// Blocks returned.
    pub block_count: u32,
    /// Blocks present but not returned (the cap was reached).
    pub truncated: bool,
    /// Cyclomatic complexity of the traced function.
    pub cyclomatic: u32,
    /// `low` / `moderate` / `high`.
    pub verdict: String,
    /// The blocks, in program order.
    pub blocks: Vec<CfgBlock>,
    /// The edges between the returned blocks.
    pub edges: Vec<CfgEdge>,
}

/// `hooks.prompt_inject` (CAPI-62): the host prompt hook's structural
/// context (CodeGraph `prompt-hook` parity).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookPromptInjectQuery {
    /// The host prompt text the context is assembled for.
    pub prompt: String,
    /// The repository the request is bound to.
    pub repository_id: String,
    /// The revision (commit SHA or a registered alias).
    pub revision: String,
    /// Cap on the estimated context tokens (1..=8192).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context_tokens: Option<u32>,
}

/// The structural context injected for a host prompt (CAPI-62).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookPromptInjectResult {
    /// Whether any context block was produced.
    pub injected: bool,
    /// The context blocks (signature + location, deterministic order).
    pub context_blocks: Vec<String>,
    /// Estimated context tokens (4 chars per token).
    pub estimated_tokens: u64,
}
