//! Memory operation request types and remaining core shapes.

use super::*;

/// The largest `max_results` a `memory.skill_find` request may return
/// (Phase 12 S11, ADR-110). A find is a bounded shortlist, not a corpus
/// dump — a caller that wants every skill uses `memory.skill_list`.
pub const SKILL_FIND_MAX_RESULTS: u32 = 50;
/// The maximum hits of `memory.rule_search` (Phase 12 S12, ADR-111).
pub const RULE_SEARCH_MAX_RESULTS: u32 = 50;
/// How much of a skill's body enters the `memory.skill_find` projection
/// (RM-E12, characters).
///
/// The body is what a skill *is*, so a word that appears only there must be
/// findable; but the projection is also embedded in one batch, so a long
/// `SKILL.md` cannot be indexed whole without bounding the batch. The head of
/// the body is the part that names the procedure.
pub const SKILL_FIND_BODY_CHARS: usize = 4_096;

/// `memory.refresh_summary` request (MAPI-37).
///
/// Regenerates the L0/L1 sidecars (ADR-067). An empty `memory_ids` refreshes
/// every live record the caller can see; the response reports what was written.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshSummary {
    /// Records to refresh; empty means every visible live record.
    #[serde(default)]
    pub memory_ids: Vec<String>,
    /// Cap on the records refreshed in one call.
    #[serde(default)]
    pub max_records: Option<u32>,
}

/// `memory.user_signal_record` request (MAPI-54).
///
/// Explicit user feedback on one memory item (§3.5 `user_signal`). Signals are
/// append-only ranking input: they never rewrite content, verification state
/// or ACLs.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserSignalRecord {
    /// Memory item the feedback is about.
    pub memory_id: String,
    /// Feedback value: `positive` | `negative` | `absent`.
    pub signal: crate::facts::UserSignalValue,
    /// Optional operator note recorded with the signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `memory.compile_context` request (MAPI-45, M9-S16).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompileContext {
    /// `wiki` / `knowledge_graph` / `daily_report`.
    pub kind: String,
    /// Only records created at or after this instant (RFC 3339).
    pub since: Option<String>,
    /// Record budget; the default applies when omitted.
    pub max_items: Option<u32>,
}

/// `memory.skill_register` request (MAPI-42).
///
/// Registration is idempotent on `(name, digest)`: identical content returns the
/// version already stored, and only new content bumps one (ADR-072).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterSkill {
    /// Unique name inside the scope.
    pub name: String,
    /// One-line description.
    pub description: String,
    /// `SKILL.md` content. When `body_ref` is set, this is a fallback/summary.
    pub body: String,
    /// M9-S14-T5: reference to the skill body in an ArtifactStore.
    #[serde(default)]
    pub body_ref: Option<String>,
    /// Capability tokens the skill needs.
    #[serde(default)]
    pub requires: Vec<String>,
}

/// `memory.skill_list` request (MAPI-43).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListSkills {
    /// Page request.
    pub page: PageRequest,
}

/// `memory.skill_find` request (Phase 12 S11, ADR-110).
///
/// A hybrid retrieval over the registered skills' **name + description + the
/// head of the body** (RM-E12; the body was what the search could not reach):
/// semantic when an embedder is wired, lexical when offline. The chosen arm
/// is reported honestly in the result (`mode: semantic | lexical`) — a caller
/// can never mistake a lexical ranking for a semantic one.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillFind {
    /// The free-text query.
    pub query: String,
    /// Maximum hits to return; bounded by [`SKILL_FIND_MAX_RESULTS`].
    #[serde(default = "default_skill_find_max_results")]
    pub max_results: u32,
}

fn default_skill_find_max_results() -> u32 {
    10
}

/// `memory.skill_get` request (C5 tripstream, ADR-091).
///
/// The describe capability: fetch the full `SKILL.md` text by name. It
/// closes the "fetch by the `uri`" gap left by `SkillFindHit`'s
/// progressive disclosure (a find returns the L0 line only).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillGet {
    /// The skill name to fetch.
    pub name: String,
}

/// `memory.skill_validate` request (Phase 12 S11, ADR-110).
///
/// A deterministic schema validation of a `SKILL.md` document (frontmatter
/// `name` / `description`, the name format, the size cap). The outcome is a
/// structured violations list returned as **200 + `violations[]`** — a
/// document that fails validation is a normal result, not an error code.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillValidate {
    /// The `SKILL.md` content, including its YAML frontmatter.
    pub body: String,
}

/// `memory.skill_audit` request (Phase 12 S11, ADR-110).
///
/// Reads the append-only change history of one registered skill: who wrote
/// each version, when, and whether it was a registration or an update.
/// Ownership is the last writer.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillAudit {
    /// The skill name.
    pub name: String,
}

/// The document `memory.rule_search` evaluates the compiled rules against
/// (Phase 12 S12, ADR-111).
///
/// A clause over a field the query does not supply is undecidable, and a
/// hit requires *every* clause to hold: an undecidable clause therefore
/// keeps its rule out of the hits (fail-closed, INV-06). `text` is the
/// free-text arm — it engages the hybrid (semantic) arm only when an
/// embedder is wired; offline it is unused and the result is labeled
/// `mode: deterministic`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSearchQuery {
    /// Memory kind token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// BCP-47 language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Summary text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Body text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Record id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Ranking trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<f64>,
    /// Free text for the fuzzy arm (the hybrid arm runs only when an
    /// embedder is wired; offline it is unused and the mode says so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `memory.rule_search` request (Phase 12 S12, ADR-111).
///
/// Deterministic condition evaluation over the recallable conditions
/// produced by `rule_compile`: a rule is a hit when *every* clause holds
/// for the query document. When `query.text` is supplied and an embedder
/// is wired, the fuzzy arm also ranks rules by the similarity of the text
/// to the rule's rendered conditions (`mode: hybrid`); usable without an
/// LLM (the deterministic arm stands alone, labeled `mode: deterministic`).
/// Every hit carries provenance: the rule id, the compiled version and the
/// matched conditions.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSearch {
    /// The document to evaluate the compiled rules against.
    pub query: RuleSearchQuery,
    /// Maximum hits to return; bounded by [`RULE_SEARCH_MAX_RESULTS`].
    #[serde(default = "default_rule_search_max_results")]
    pub max_results: u32,
    /// Minimum recall score (W-2.14, ADR-INT-002): a rule is recalled only
    /// when its score is at or above this. Default 0.65.
    #[serde(default = "default_rule_search_threshold")]
    pub threshold: f64,
}

fn default_rule_search_max_results() -> u32 {
    10
}

fn default_rule_search_threshold() -> f64 {
    0.65
}

/// `memory.rule_compile` request (MAPI-44).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompileRule {
    /// Unique name inside the scope.
    pub name: String,
    /// Expression: `field op literal` clauses joined by `&&`.
    pub expression: String,
    /// Action token the caller interprets.
    pub action: String,
    /// Optional skill the action references (M9-S14-T7). When set, the action
    /// is a `skill:<name>` reference and the named skill must already be
    /// registered in the same scope; an unknown or deleted skill is refused at
    /// compile time, so a rule never recalls against a skill that does not
    /// exist.
    #[serde(default)]
    pub skill_ref: Option<String>,
}

/// `memory.extract` request (MAPI-34).
///
/// Records what an extractor *proposed*. Recording never edits memory: the
/// proposals are inert until `memory.review_extraction` accepts one.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreExtraction {
    /// Where the proposals came from: `session`, `document` or `manual`.
    pub source: String,
    /// Session the proposals were extracted from, when there is one.
    pub session_id: Option<String>,
    /// Proposals in extraction order.
    pub proposals: Vec<ExtractionProposal>,
}

/// `memory.review_extraction` request (MAPI-35).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewExtraction {
    /// Extraction to review.
    pub extraction_id: String,
    /// One decision per proposal.
    pub decisions: Vec<ExtractionReviewDecision>,
}

/// One review decision.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractionReviewDecision {
    /// Proposal to decide.
    pub proposal_id: String,
    /// `true` promotes the proposal into memory.
    pub accept: bool,
    /// Optional reason, recorded with a rejection.
    pub reason: Option<String>,
}

/// `memory.diff` request (MAPI-36).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractionDiffRequest {
    /// Extraction to diff against current memory.
    pub extraction_id: String,
}

/// Search request (§34.1 `MemoryQuery`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryQuery {
    /// Free-text query.
    pub query: String,
    /// Stores to search.
    pub kinds: Vec<MemoryKind>,
    /// Optional language filter (BCP-47).
    pub language: Option<String>,
    /// Only records created at or after this instant.
    pub after: Option<String>,
    /// Only records created at or before this instant.
    pub before: Option<String>,
    /// Minimum ranking trust, in `[0,1]`.
    pub min_trust: Option<f64>,
    /// Maximum number of results.
    pub max_results: u32,
    /// Requested detail.
    pub detail: DetailLevel,
    /// Token budget for the response.
    pub max_tokens: u32,
    /// Rerank policy (ADR-071): `auto` (default) or `off`.
    ///
    /// `off` skips the vector channel, so a caller that only wants lexical
    /// matching does not pay for a query embedding.
    #[serde(default)]
    pub rerank: Option<String>,
    /// Restrict the search to these `ukma://` namespaces (ADR-067).
    ///
    /// An empty list means "the caller's own namespace". Entries are
    /// `tenant/project` or `tenant` prefixes.
    #[serde(default)]
    pub namespaces: Vec<String>,
    /// Plan the request before retrieving (ADR-071).
    ///
    /// Defaults to `false`, which is exactly v1.2.3 behaviour: the request
    /// string is used as the query verbatim.
    #[serde(default)]
    pub plan: bool,
    /// Tenant-wide (superuser) search (MAPI-31).
    ///
    /// When `true`, the sandbox check is relaxed to tenant/project, so a
    /// `None`-scoped reader (the admin / HTTP server) can see episodic and
    /// working records from every sandbox in the tenant. Normal readers keep
    /// the strict per-session isolation (§26.4, §34.3); only a caller that
    /// explicitly opts in widens the view.
    #[serde(default)]
    pub tenant_wide: bool,
}

/// Input of `memory.put_working_block` (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkingBlockInput {
    /// Session the block belongs to.
    pub session_id: String,
    /// Agent the block belongs to.
    pub agent_id: String,
    /// Block kind.
    pub block_type: BlockKind,
    /// Block content.
    pub content: String,
    /// BCP-47 language.
    pub language: String,
    /// Priority in `[0,1]`.
    pub priority: f64,
    /// Whether the block is pinned by the user (§22.2 R6).
    pub protected: bool,
    /// Optional turn-based expiry.
    pub expires_after_turns: Option<u32>,
}

/// Input of `memory.store_episode` (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EpisodeInput {
    /// Session id.
    pub session_id: String,
    /// Agent id.
    pub agent_id: String,
    /// Delegation depth of the writing agent.
    pub agent_depth: u32,
    /// Episode type.
    pub episode_type: EpisodeType,
    /// Summary text.
    pub summary: String,
    /// Reference to the full text artifact, if any.
    pub full_text_ref: Option<String>,
    /// Key facts.
    pub key_facts: Vec<String>,
    /// Outcome.
    pub outcome: EpisodeOutcome,
    /// Sources the episode derives from.
    pub source_refs: Vec<String>,
    /// Importance in `[0,1]`.
    pub importance_score: f64,
    /// BCP-47 language.
    pub language: String,
    /// Evidence supporting the episode.
    pub evidence: Vec<Evidence>,
}

/// Input of `memory.fold` (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldInput {
    /// Episodes (or blocks) to fold.
    pub episode_refs: Vec<Ref>,
    /// Policy that authorises the fold.
    pub policy_id: String,
    /// Token ceiling of the result.
    pub max_tokens: u32,
    /// Agent the folded result belongs to.
    pub target_agent_id: String,
}

/// Reconsolidation window (§23.4, §34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconsolidationWindow {
    /// Fact the window applies to.
    pub fact: Ref,
    /// Window id.
    pub window_id: String,
    /// Instant the window closes for writes.
    pub expires_at: String,
    /// Window state.
    pub state: WindowState,
}

/// Cursor page request (§31.4).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryPageRequest"))]
pub struct PageRequest {
    /// Opaque cursor.
    pub cursor: Option<String>,
    /// Maximum items.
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
    /// Largest page a response may return.
    pub const MAX_LIMIT: u32 = 200;

    /// Page request with a limit.
    pub fn new(limit: u32) -> Self {
        Self {
            cursor: None,
            limit,
        }
    }

    /// Validate the limit.
    pub fn validate(&self) -> Result<()> {
        if self.limit == 0 || self.limit > Self::MAX_LIMIT {
            return Err(MemoryError::InvalidArgument {
                field: "page.limit".to_string(),
                reason: format!("must be in 1..={}", Self::MAX_LIMIT),
            });
        }
        Ok(())
    }

    /// Cursor offset.
    pub fn offset(&self) -> Result<usize> {
        match &self.cursor {
            None => Ok(0),
            Some(cursor) => cursor
                .parse::<usize>()
                .map_err(|_| MemoryError::CursorExpired {
                    cursor: cursor.clone(),
                }),
        }
    }
}

/// `memory.open_agent_scope` (MAPI-01).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenAgentScope {
    /// Delegation grant.
    pub grant: AgentScopeGrant,
}

/// `memory.close_agent_scope` (MAPI-02).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseAgentScope {
    /// Scope to close.
    pub scope_id: String,
    /// Why it is being closed.
    pub reason: String,
    /// Whether the child should hand a folded result to the parent.
    pub fold_on_close: bool,
}

/// `memory.put_working_block` (MAPI-03).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PutWorkingBlock {
    /// Block to write.
    pub input: WorkingBlockInput,
    /// Whether the block was auto-generated by the runtime this turn.
    pub automatic: bool,
}

/// `memory.list_working_blocks` (MAPI-04).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListWorkingBlocks {
    /// Session to list.
    pub session_id: String,
    /// Agent to list.
    pub agent_id: String,
    /// Page request.
    pub page: PageRequest,
}

/// `memory.remove_working_block` (MAPI-05).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveWorkingBlock {
    /// Block to remove.
    pub block: Ref,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.store_episode` (MAPI-06).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreEpisode {
    /// Episode to store.
    pub input: EpisodeInput,
}

/// `memory.search` (MAPI-07).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchMemory {
    /// Query.
    pub query: MemoryQuery,
}

/// `memory.retrieve` (MAPI-08).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrieveMemory {
    /// Record to retrieve.
    pub memory: Ref,
    /// Requested detail.
    pub detail: DetailLevel,
    /// Token ceiling of the response.
    pub max_tokens: u32,
}

/// `memory.update_revision` (MAPI-09).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateMemory {
    /// Record to update.
    pub memory: Ref,
    /// Patch to apply.
    pub patch: MemoryPatch,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.validity_set` request (W-2.3, ADR-INT-004 U2): set the bi-temporal
/// validity of a memory record.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValiditySet {
    /// The record to set validity on.
    pub memory_ref: String,
    /// The valid-time state: is the claim applicable?
    pub applicable: bool,
    /// Why the validity was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The expected revision (`revision_exact` precondition).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
}

/// `memory.validity_set` result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValiditySetResult {
    /// The record the validity was set on.
    pub memory_ref: String,
    /// The valid-time state that was set.
    pub applicable: bool,
    /// The item revision the validity was asserted against.
    pub revision: u64,
}

/// `namespace.abstract_generate` (MAPI-38): triggers a namespace semantic
/// abstract-generation job. The job runs the deterministic `semantic`
/// processor (context budgets, deterministic sampling, freshness decision) and
/// completes synchronously; `namespace.abstract_status` reads back its state.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstractGenerate {
    /// The namespace to abstract.
    pub namespace_ref: String,
}

/// Result of `namespace.abstract_generate`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstractGenerateResult {
    /// Identifier of the submitted job.
    pub job_id: String,
}

/// `namespace.abstract_status` (MAPI-38): the state of an
/// abstract-generation job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstractStatus {
    /// Job to inspect.
    pub job_id: String,
}

/// Lifecycle state of an abstract-generation job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AbstractJobStatus {
    /// Queued, not yet started.
    Pending,
    /// In flight.
    Running,
    /// Finished.
    Completed,
    /// Failed.
    Failed,
}

/// Result of `namespace.abstract_status`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstractStatusResult {
    /// The job that was inspected.
    pub job_id: String,
    /// Its current state.
    pub status: AbstractJobStatus,
}

/// A stored abstract-generation job (internal state, not a wire shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstractJob {
    /// Job identifier.
    pub job_id: String,
    /// The namespace the job abstracts.
    pub namespace_ref: String,
    /// Current state.
    pub status: AbstractJobStatus,
    /// When the job was created.
    pub created_at: i64,
}

/// `memory.merge_gate` (U9 merge safety, ADR-INT-014 / §4.14): gate a
/// proposed merge of `candidate_fact_ids` into the target claim. Read-only
/// (registry `events: []`); the verdict enforces the assertable U9 invariants
/// — the target claim is preserved (a drop or a generalize-replace both
/// remove it from the merged set), the merged confidence is not below the
/// target's (no weaken), and every candidate fact shares the target's
/// identity (no cross-identity merge).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeGate {
    /// The target claim (its fact id) to merge into.
    pub target_ref: String,
    /// The proposed merged set of fact ids.
    pub candidate_fact_ids: Vec<String>,
    /// The proposed merged confidence, when the merge re-scores the claim.
    pub candidate_confidence: Option<f64>,
}

/// `memory.merge_gate` response: the merge-gate verdict.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeGateResult {
    /// The target that was gated.
    pub target_ref: String,
    /// Whether the merge is allowed (all U9 invariants hold).
    pub allowed: bool,
    /// Whether the merged set drops the target claim (drop / generalize).
    pub facts_reduced: bool,
    /// Whether the merged confidence is below the target's (weaken).
    pub confidence_reduced: bool,
}

/// Recall policy mode (W-2.8, ADR-INT-014 U10).
///
/// `exact_identity` recalls only exact-identity memories and (absent
/// `fallback_allowed`) never falls back to a relevance search; `relevance`
/// recalls by BM25 / cosine / RRF.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RecallMode {
    /// Exact-identity recall (deterministic; no fallback by default).
    ExactIdentity,
    /// Relevance recall (BM25 / cosine / RRF).
    Relevance,
}

/// `memory.recall_policy_set` (W-2.8, ADR-INT-014 U10): set the recall policy.
///
/// A write (`state_machine: update`, scope `memory:manage`,
/// `concurrency: expected_etag`, `idempotency: required`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallPolicySet {
    /// The recall mode. Required.
    pub mode: RecallMode,
    /// Whether a miss may fall back to the other mode. Absent defaults to
    /// `false` (no fallback — `exact_identity` never falls back by default).
    pub fallback_allowed: Option<bool>,
}

/// `memory.recall_policy_set` response: acknowledgement of the set policy.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallPolicySetResult {
    /// The mode now in force.
    pub mode: RecallMode,
    /// The policy version (monotonic; 0 = never set).
    pub version: u32,
}

/// The stored recall policy (internal state, not a wire shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallPolicyState {
    /// The current mode.
    pub mode: RecallMode,
    /// Whether fallback is allowed.
    pub fallback_allowed: bool,
    /// Monotonic version (0 = never set).
    pub version: u32,
    /// The etag for CAS (empty until the first set).
    pub etag: String,
}

impl Default for RecallPolicyState {
    fn default() -> Self {
        Self {
            mode: RecallMode::ExactIdentity,
            fallback_allowed: false,
            version: 0,
            etag: String::new(),
        }
    }
}

/// The kind of a `memory.remember` record (W-2.9, ADR-INT-014): the wire
/// `kind` enum is exactly `episodic | semantic | procedural` (no `working`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RememberKind {
    /// Episodic memory.
    Episodic,
    /// Semantic memory.
    Semantic,
    /// Procedural memory.
    Procedural,
}

/// `memory.remember` (W-2.9, ADR-INT-014): store a new memory. A create
/// (`state_machine: create`, scope `memory:write`, `idempotency: required`,
/// `concurrency: not_applicable`). The same `(scope, kind, content)` maps to
/// exactly one record (dedup); re-recording it bumps its version.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Remember {
    /// The memory content. Required.
    pub content: String,
    /// The kind of memory. Required.
    pub kind: RememberKind,
    /// Confidence in [0,1].
    pub confidence: Option<f64>,
    /// Target scope (defaults to the caller's scope). The wire shape is the
    /// local two-field `ScopeRef` (tenant/project; the published contract
    /// shape, W-1.2), lifted to the caller's full scope by the service.
    pub scope: Option<traceability_engine::domain::ScopeRef>,
}

/// `memory.remember` response: the stored memory acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RememberResult {
    /// The stored memory's ref.
    pub memory_ref: String,
    /// The kind of the stored memory.
    pub kind: RememberKind,
}

/// A stored `memory.remember` record (internal state, not a wire shape).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RememberedMemory {
    /// The memory ref.
    pub memory_ref: String,
    /// The content.
    pub content: String,
    /// The kind.
    pub kind: RememberKind,
    /// The confidence, when provided.
    pub confidence: Option<f64>,
    /// The version (1 on first store; bumped on each re-recording).
    pub version: u32,
}

/// When a session auto-commits (W-2.10, ADR-INT-014): the wire `trigger`
/// enum is exactly `turn_end | session_end | explicit`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SessionAutoCommitTrigger {
    /// Commit at the end of every turn.
    TurnEnd,
    /// Commit at the end of the session.
    SessionEnd,
    /// Commit only on explicit request.
    Explicit,
}

/// `memory.session_auto_commit_policy_set` (W-2.10, ADR-INT-014): set the
/// session auto-commit policy. A write (`state_machine: update`, scope
/// `memory:session_manage`, `concurrency: expected_etag`, `idempotency:
/// required`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAutoCommitPolicySet {
    /// Whether auto-commit is enabled. Required.
    pub enabled: bool,
    /// When to commit. Required.
    pub trigger: SessionAutoCommitTrigger,
    /// Minimum turns before a commit is attempted (absent = no minimum).
    pub min_turns: Option<i64>,
}

/// `memory.session_auto_commit_policy_set` response: acknowledgement of the
/// set policy.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAutoCommitPolicySetResult {
    /// Whether auto-commit is now enabled.
    pub enabled: bool,
    /// The trigger now in force.
    pub trigger: SessionAutoCommitTrigger,
    /// The policy version (monotonic; 0 = never set).
    pub version: u32,
}

/// The stored session auto-commit policy (internal state, not a wire
/// shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAutoCommitPolicyState {
    /// Whether auto-commit is enabled.
    pub enabled: bool,
    /// When to commit.
    pub trigger: SessionAutoCommitTrigger,
    /// Minimum turns before a commit is attempted (absent = no minimum).
    pub min_turns: Option<i64>,
    /// Monotonic version (0 = never set).
    pub version: u32,
    /// The etag for CAS (empty until the first set).
    pub etag: String,
}

impl Default for SessionAutoCommitPolicyState {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: SessionAutoCommitTrigger::SessionEnd,
            min_turns: None,
            version: 0,
            etag: String::new(),
        }
    }
}

/// A namespace ACL policy (W-2.11, ADR-INT-002): whether a namespace
/// inherits its parent's rules. `inherit` (the default) means the
/// effective ACL is `inherited ∪ direct`; `restricted` means the
/// effective ACL is `direct` only (no inheritance). The wire does not
/// expose the policy in v1 (absent ⇒ `inherit`); `restricted` is a
/// reserved extension.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AclPolicy {
    /// Inherit the parent namespace's rules (effective = inherited ∪ direct).
    Inherit,
    /// Restrict to this namespace's own rules (effective = direct).
    Restricted,
}

/// `namespace.acl_get` (W-2.11, ADR-INT-002): read a namespace's ACL. A
/// read (`state_machine: read_only`, scope `namespace:read`,
/// `concurrency: immutable_snapshot`). Returns the **effective** rules
/// (inherited ∪ direct, deduped, order preserved); a `viking://` ref is
/// `INVALID_ARGUMENT`, an unknown namespace is `NOT_FOUND`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclGet {
    /// The namespace ref (a `ukma://` path). Required.
    pub namespace_ref: String,
}

/// `namespace.acl_get` response: the effective ACL rules.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclGetResult {
    /// The namespace ref.
    pub namespace_ref: String,
    /// The effective rules (inherited ∪ direct; deny-by-default).
    pub rules: Vec<String>,
}

/// `namespace.acl_set` (W-2.11, ADR-INT-002): set a namespace's direct
/// ACL rules. A write (`state_machine: optimistic_etag`, scope
/// `namespace:write`, `concurrency: expected_etag`, `idempotency:
/// required`). A `viking://` ref is `INVALID_ARGUMENT`, an unknown
/// namespace is `NOT_FOUND`, a stale `expected_etag` is
/// `ETAG_MISMATCH`, a same-key different-rules is
/// `IDEMPOTENCY_CONFLICT`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclSet {
    /// The namespace ref (a `ukma://` path). Required.
    pub namespace_ref: String,
    /// The direct rules to set. Required.
    pub rules: Vec<String>,
}

/// `namespace.acl_set` response: the set acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclSetResult {
    /// The namespace ref.
    pub namespace_ref: String,
    /// The number of direct rules now set.
    pub rule_count: u32,
    /// The ACL version (monotonic).
    pub version: u32,
}

/// A stored namespace ACL (internal state, not a wire shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclEntry {
    /// The direct rules (set on this namespace itself).
    pub direct: Vec<String>,
    /// Whether this namespace inherits its parent's rules.
    pub policy: AclPolicy,
    /// Monotonic version (1 on the first set; bumped on each set).
    pub version: u32,
    /// The etag for CAS (empty until the first set).
    pub etag: String,
}

/// The three states of a namespace ACL (W-2.11, ADR-INT-002): the
/// `direct` rules (set on the namespace itself), the `inherited` rules
/// (the direct rules of the namespace's ancestor prefixes, ordered
/// root-first), and the `effective` rules (`direct` under `restricted`,
/// otherwise `inherited ∪ direct`, deduped, order preserved;
/// deny-by-default).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclView {
    /// The rules set on the namespace itself.
    pub direct: Vec<String>,
    /// The rules inherited from the namespace's ancestors.
    pub inherited: Vec<String>,
    /// The rules that actually apply (the effective ACL).
    pub effective: Vec<String>,
}

/// `namespace.render_path_vars` (W-2.12, ADR-INT-002): render a path
/// template with variables. A pure read (`state_machine: read_only`,
/// scope `namespace:read`, no storage). `{name}` placeholders are
/// substituted from `vars` (absent ⇒ left as-is); the built-in
/// `{calendar:today}` is rendered server-side to the current date
/// (`YYYY-MM-DD`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderPathVars {
    /// The path template (`{name}` placeholders). Required.
    pub template: String,
    /// The named variables to substitute. Absent = empty.
    #[serde(default)]
    pub vars: std::collections::BTreeMap<String, String>,
}

/// `namespace.render_path_vars` response: the rendered path.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderPathVarsResult {
    /// The rendered path.
    pub rendered: String,
}

/// `namespace.glob` request (W-2.13, ADR-INT-002): glob-match over the
/// namespace path tree (read-only; storage `MetadataStore`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceGlob {
    /// The glob pattern, matched against the full canonical path
    /// (`*` / `?` / `**`; a run of `*` matches any run of characters).
    pub pattern: String,
    /// Optional root: only nodes whose path is under this root are
    /// candidates. Absent = the whole own-scope tree.
    pub root: Option<String>,
}

/// `namespace.glob` response (W-2.13, ADR-INT-002).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceGlobResult {
    /// The matching canonical namespace paths (sorted).
    pub matches: Vec<String>,
    /// The number of matches.
    pub count: u32,
}

/// One block of the `namespace.bootstrap_inject` static injection set
/// (W-2.15, ADR-INT-009).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapBlock {
    /// The block name: `agents` / `soul` / `tools` / `identity` /
    /// `profile` / `skill_catalog` / `memory_catalog`.
    pub name: String,
    /// The block content.
    pub content: String,
    /// Whether this block counts against the token budget. SOUL is
    /// appended in full and is out-of-budget (`in_budget: false`).
    pub in_budget: bool,
}

/// `namespace.bootstrap_inject` request (W-2.15, ADR-INT-009): assemble the
/// static injection set for a new conversation (AGENTS/SOUL/TOOLS/IDENTITY +
/// profile + skill catalog + memory catalog) within a 4000-token budget;
/// SOUL is appended in full and is out-of-budget. An upsert
/// (`state_machine: upsert_versioned`, scope `namespace:write`, idempotency
/// required, concurrency `expected_etag`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapInject {
    /// The target namespace ref.
    pub namespace_ref: String,
    /// The token budget for profile + skill catalog + memory catalog
    /// (default 4000).
    #[serde(default = "default_bootstrap_budget")]
    pub budget: u32,
    /// CAS precondition: must match the current etag when present.
    pub expected_etag: Option<String>,
}

fn default_bootstrap_budget() -> u32 {
    4000
}

/// `namespace.bootstrap_inject` response (W-2.15, ADR-INT-009).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapInjectResult {
    /// The namespace.
    pub namespace_ref: String,
    /// Whether an injection block was produced (at least one non-empty block).
    pub injected: bool,
    /// The blocks, in injection order.
    pub blocks: Vec<BootstrapBlock>,
    /// Tokens consumed by the in-budget blocks (profile + skill + memory).
    pub budget_used: u32,
    /// The content revision tag of the upserted artifact.
    pub revision: String,
    /// The optimistic-concurrency etag of the upserted artifact.
    pub etag: String,
    /// The SOUL provenance: `remote` (soul.md read within 5s) /
    /// `local_fallback` (timeout → local) / `absent` (timeout + empty local).
    pub soul_provenance: String,
}

/// `memory.layers` request (tripstream C1, ADR-090): the L0/L1/L2 layers of
/// one memory record. `None` level returns all three layers.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryLayers {
    /// Record to read.
    pub memory: Ref,
    /// The requested level (`None` = all three).
    pub level: Option<ContextLevel>,
}

/// `memory.fold` (MAPI-13).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldMemory {
    /// Fold input.
    pub input: FoldInput,
    /// Optional model score for the fold level; absent means deterministic.
    pub model_score: Option<f64>,
}

/// `memory.page_out` (MAPI-14).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageOut {
    /// Block to page out.
    pub block: Ref,
    /// Policy authorising the paging.
    pub policy_id: String,
}

/// `memory.page_in` (MAPI-15).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageIn {
    /// Page reference.
    pub page_ref: Ref,
    /// Hash the caller expects.
    pub expected_hash: String,
}

/// Result of `memory.page_in`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageInResult {
    /// Restored block.
    pub block: MemoryView,
    /// Paging receipt.
    pub receipt: PagingReceipt,
}

/// `memory.begin_reconsolidation` (MAPI-16).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeginReconsolidation {
    /// Fact whose window opens.
    pub fact: Ref,
    /// Caller's etag.
    pub expected_etag: String,
    /// Window length in hours; defaults to 4 and is clamped to 1..=12.
    pub window_hours: Option<f64>,
}

/// `memory.commit_reconsolidation` (MAPI-17).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommitReconsolidation {
    /// Window to commit.
    pub window_id: String,
    /// Patch to apply.
    pub patch: MemoryPatch,
    /// Evidence supporting the change.
    pub evidence: Vec<Evidence>,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.forget` (MAPI-23).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetMemory {
    /// Record to delete.
    pub memory: Ref,
    /// Why it is deleted.
    pub reason: String,
    /// Caller's etag.
    pub expected_etag: String,
}

/// Input of `memory.propose_fact` (§34.1, MAPI-10 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticFactInput {
    /// Subject of the claim.
    pub subject: Ref,
    /// Predicate.
    pub predicate: String,
    /// Object of the claim.
    pub object: String,
    /// BCP-47 language of the claim.
    pub language: String,
    /// Evidence that supports the claim.
    pub evidence: Vec<Evidence>,
    /// Confidence in `[0,1]`.
    pub confidence: f64,
}

/// `memory.propose_fact` (MAPI-10 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposeFact {
    /// Claim to propose.
    pub input: SemanticFactInput,
}

/// `memory.verify_fact` (MAPI-11 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyFact {
    /// Claim under review.
    pub fact: Ref,
    /// Independent evidence used for the decision.
    pub evidence_ids: Vec<String>,
    /// Decision.
    pub decision: FactDecision,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.find_conflicts` (MAPI-12 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindConflicts {
    /// Claim to compare against.
    pub fact: Ref,
    /// Maximum number of conflicts to return.
    pub max_results: u32,
}

/// `memory.consolidate` (MAPI-18 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Consolidate {
    /// Episodes to consolidate.
    pub episode_refs: Vec<Ref>,
    /// Pipeline policy.
    pub policy_id: String,
    /// Must be `true`: consolidation is asynchronous (§34.2).
    pub asynchronous: bool,
}

/// `memory.get_consolidation_job` (MAPI-19 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemoryJob {
    /// Job id.
    pub job_id: String,
}

/// Draft of a procedure (§34.1, MAPI-20 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcedureDraft {
    /// Procedure name.
    pub name: String,
    /// Preconditions.
    pub preconditions: Vec<String>,
    /// Steps.
    pub steps: Vec<String>,
    /// Evidence.
    pub evidence: Vec<Evidence>,
    /// Permissions the procedure needs from the host.
    pub permissions: Vec<String>,
    /// Episodes the procedure was learned from.
    pub source_episodes: Vec<Ref>,
    /// BCP-47 language.
    pub language: String,
}

/// `memory.register_procedure_candidate` (MAPI-20 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterProcedure {
    /// Draft to register.
    pub draft: ProcedureDraft,
}

/// `memory.review_procedure` (MAPI-21 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewProcedure {
    /// Procedure under review.
    pub procedure: Ref,
    /// Decision.
    pub decision: ProcedureDecision,
    /// Evidence used for the decision.
    pub evidence_ids: Vec<String>,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.record_procedure_outcome` (MAPI-22 — implemented in P6).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordProcedureOutcome {
    /// Procedure that ran.
    pub procedure: Ref,
    /// Whether the run succeeded.
    pub success: bool,
    /// Evidence of the run.
    pub evidence: Vec<Evidence>,
    /// Caller's etag.
    pub expected_etag: String,
}

/// `memory.evaluate_eviction` (MAPI-24).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluateEviction {
    /// Agent whose working memory is evaluated.
    pub agent_id: String,
    /// Session that holds the blocks.
    pub session_id: String,
    /// Policy id: `deterministic-v1` or a shadow policy id.
    pub policy_id: String,
    /// Whether to only plan.
    pub dry_run: bool,
    /// Tokens that must be freed.
    pub required_tokens: u32,
}

/// Plan produced by `memory.evaluate_eviction`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvictionPlan {
    /// Every candidate considered.
    pub candidates: Vec<Ref>,
    /// Blocks the policy selected.
    pub selected: Vec<Ref>,
    /// Candidates that may never be evicted.
    pub protected: Vec<Ref>,
    /// Model profile behind the proposal, when one ran.
    pub model_profile: Option<String>,
    /// Whether the deterministic policy was authoritative.
    pub deterministic_fallback: bool,
    /// Whether the policy could not free enough without touching protected work.
    pub overflow_safe_failure: bool,
    /// Stable policy identifier.
    pub policy_version: String,
    /// Why the plan looks the way it does.
    pub decision_reason: String,
}

/// `memory.get_budget` (MAPI-25).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemoryBudget {
    /// Agent whose budget is reported.
    pub agent_id: String,
    /// Session whose budget is reported.
    pub session_id: String,
}

/// `memory.list` request: live records, optionally per store, cursor-paged.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListMemoryQuery {
    /// Stores to list; empty means all stores.
    pub kinds: Vec<MemoryKind>,
    /// Cursor page.
    pub page: PageRequest,
    /// Tenant-wide (superuser) list (MAPI-31).
    ///
    /// When `true`, the sandbox check is relaxed to tenant/project, so a
    /// `None`-scoped reader (the admin / HTTP server) can list episodic and
    /// working records from every sandbox in the tenant. Normal readers keep
    /// the strict per-session isolation (§26.4, §34.3).
    #[serde(default)]
    pub tenant_wide: bool,
}

/// `memory.stats` request (empty payload).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemoryStats;

/// A `ukma://` resource address (ADR-080 §1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceRef {
    /// Canonical path, e.g. `ukma://t/p/memory/entity-1`.
    pub path: String,
    /// Domain segment (`memory`, `session`, `skill`, `rule`, `document`,
    /// `live` — `code` is read-only).
    pub domain: String,
    /// Entity inside the domain.
    pub entity_id: String,
}

/// `namespace.write` request (ADR-080).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceWrite {
    /// Resource to write.
    pub resource: NamespaceRef,
    /// Artifact ref of the new content.
    pub content_ref: String,
    /// CAS precondition: must match the current etag when present.
    pub expected_etag: Option<String>,
}

/// `namespace.edit` request: a targeted search-and-replace edit of a
/// resource's text content (the OpenViking `edit` parity). `old_string` must
/// match the current content exactly once — or more than once with
/// `replace_all` — and the patched content becomes the resource's new
/// revision through the same write path as `namespace.write` (ACL, CAS,
/// idempotency, events and vector sync all apply; the resource's attributes
/// are preserved).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceEdit {
    /// Resource to edit.
    pub resource: NamespaceRef,
    /// The exact text to find (must be non-empty).
    pub old_string: String,
    /// The text that replaces it (empty deletes the match).
    pub new_string: String,
    /// Replace every occurrence instead of requiring uniqueness.
    pub replace_all: bool,
    /// CAS precondition: must match the current etag when present.
    pub expected_etag: Option<String>,
}

/// `namespace.move` request (ADR-080).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceMove {
    /// The resource to move.
    pub source: NamespaceRef,
    /// The new address.
    pub target: NamespaceRef,
    /// CAS precondition: must match the source's etag when present.
    pub expected_etag: Option<String>,
}

/// `namespace.remove` request (ADR-080).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceRemove {
    /// The resource to remove.
    pub resource: NamespaceRef,
    /// CAS precondition: must match the resource's etag when present.
    pub expected_etag: Option<String>,
}

/// `namespace.copy` request (Phase 12, ADR-109): deep-copy the subtree under
/// `source` to `target` (content + index + revision; the target gains a fresh
/// revision root; a re-copy overwrites the target).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceCopy {
    /// The subtree root to copy (every resource whose path is `source.path`
    /// or below it).
    pub source: NamespaceRef,
    /// The target address (the subtree root's new location).
    pub target: NamespaceRef,
    /// CAS precondition: must match the source root's etag when present (a
    /// source that is not itself a resource has no etag).
    pub expected_etag: Option<String>,
}

/// `namespace.mkdir` request (Phase 12, ADR-109): create an explicit
/// directory node (an empty directory is stat-able / ls-able).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceMkdir {
    /// The directory node to create.
    pub resource: NamespaceRef,
    /// CAS precondition: must match the existing resource's etag when the
    /// path already holds a resource.
    pub expected_etag: Option<String>,
}

/// `namespace.set_attrs` request (Phase 12, ADR-109; the ADR-108 design):
/// replace a resource's string→string attributes (an empty map clears them;
/// values are at most 4 KiB; the `ukma.*` prefix is reserved).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceSetAttrs {
    /// The resource to attribute.
    pub resource: NamespaceRef,
    /// The full attribute map (replace semantics).
    pub attrs: std::collections::BTreeMap<String, String>,
    /// CAS precondition: must match the resource's etag when present.
    pub expected_etag: Option<String>,
}

/// `namespace.get_attrs` request (Phase 12, ADR-109).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceGetAttrs {
    /// The resource to read.
    pub resource: NamespaceRef,
}

/// `namespace.resolve` request (tripstream C2, ADR-089): canonicalise a
/// `ukma://` URI and resolve the `~` home alias at the request boundary.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceResolve {
    /// The URI to canonicalise (the `~` home alias is accepted only here;
    /// the canonical form never contains it).
    pub uri: String,
    /// The calling principal (the agent id) — required when the URI uses
    /// the `~` alias (a `~` without a principal fails closed).
    pub principal: Option<String>,
}

/// `namespace.classify` request (tripstream C2, ADR-089): classify a
/// canonical `ukma://` URI structurally (no I/O).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceClassify {
    /// The URI to classify.
    pub uri: String,
}

/// `namespace.relative` request (tripstream C2, ADR-089): the path of
/// `uri` under `root_uri` (empty when not nested).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceRelative {
    /// The root URI (the base of the relative path).
    pub root_uri: String,
    /// The URI to make relative to the root.
    pub uri: String,
}

// ---------------------------------------------------------------------------
// Phase 10: live context domain (ADR-081)
// ---------------------------------------------------------------------------

/// `live.register` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveRegister {
    /// Node id.
    pub node_id: String,
    /// Transport to the server.
    pub transport: LiveTransport,
    /// The external server's endpoint.
    pub endpoint: String,
    /// Arguments for a stdio server.
    pub args: Vec<String>,
}

/// `live.unregister` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveUnregister {
    /// Node to remove.
    pub node_id: String,
}

/// `live.list` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveList {
    /// Optional node id filter.
    pub node_id: Option<String>,
}

/// `live.status` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveStatus {
    /// Node to probe.
    pub node_id: String,
}

/// `live.sync` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSync {
    /// Node whose catalog to re-sync.
    pub node_id: String,
}

/// `live.find` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveFind {
    /// Query terms.
    pub query: String,
    /// Maximum matches, `1..=200`.
    pub limit: u32,
}

/// `live.invoke` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveInvoke {
    /// Node to invoke on.
    pub node_id: String,
    /// Tool to run.
    pub tool_name: String,
    /// Artifact ref of the invocation arguments.
    pub args_ref: Option<String>,
    /// The confirmation flag a non-read-only tool requires.
    pub confirm: bool,
}

/// `live.mount` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveMount {
    /// Node the tool lives on.
    pub node_id: String,
    /// Tool to pin.
    pub tool_name: String,
    /// The `live/...` target.
    pub target: String,
    /// Whether the mount executes transparently.
    pub read_only: bool,
}

/// `live.mounts` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveMounts {
    /// Optional node id filter.
    pub node_id: Option<String>,
}

/// `live.unmount` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveUnmount {
    /// Mount to remove.
    pub mount_id: String,
}

// ---------------------------------------------------------------------------
// S11-S09: agent-to-agent sharing (ADR-097)
// ---------------------------------------------------------------------------

/// A peer grant: an ACL entry on a `ukma://` path (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerGrant {
    /// Deterministic grant id.
    pub grant_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Owning project.
    pub project_id: String,
    /// The shared path.
    pub path: String,
    /// The agent that owns the resource.
    pub owner_agent_id: String,
    /// The agent the grant is for.
    pub grantee_agent_id: String,
    /// The permission.
    pub permission: PeerPermission,
    /// When the grant was created (RFC3339).
    pub created_at: String,
    /// When the grant was revoked; `None` while active.
    pub revoked_at: Option<String>,
}

/// `peers.list` response (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerGrantList {
    /// The caller's grants, sorted by `grant_id`.
    pub grants: Vec<PeerGrant>,
}

/// `peers.share` request (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerShare {
    /// The resource to share (must be owned by the caller).
    pub resource: NamespaceRef,
    /// The agent to share it with.
    pub grantee_agent_id: String,
    /// The permission to grant.
    pub permission: PeerPermission,
}

/// `peers.share` response (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerShareReceipt {
    /// The grant.
    pub grant: PeerGrant,
    /// Whether this is an idempotent replay of an earlier share.
    pub idempotent_replay: bool,
}

/// `peers.list` request (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerList {
    /// The agent to list grants for; defaults to the calling agent.
    pub agent_id: Option<String>,
}

/// `peers.revoke` request (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerRevoke {
    /// Grant to revoke.
    pub grant_id: String,
}

/// `peers.revoke` response (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerRevokeReceipt {
    /// The revoked grant.
    pub grant: PeerGrant,
    /// Whether this is an idempotent no-op (already revoked).
    pub idempotent_replay: bool,
}

/// `memory.import_history` request (ADR-098).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryImport {
    /// Stable key identifying this import; the idempotency identity.
    pub import_key: String,
    /// The history file content (JSON or JSONL).
    pub content: String,
    /// Parse only: no writes, the key is not consumed.
    #[serde(default)]
    pub preview: bool,
}
