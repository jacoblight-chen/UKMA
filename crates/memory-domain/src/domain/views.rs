//! Read models: `*View` / `*Status` / `*Receipt` and summary types.

use super::*;

/// Summary view of a memory record (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryView {
    /// Address.
    pub reference: Ref,
    /// Store.
    pub kind: MemoryKind,
    /// State token of the owning store.
    pub state: String,
    /// Summary, when the requested detail allows it.
    pub summary: Option<String>,
    /// Body, only for [`DetailLevel::Full`].
    pub content: Option<String>,
    /// Evidence references.
    pub evidence: Vec<Evidence>,
    /// Bounded ranking trust.
    pub trust: f64,
    /// Revision of the returned record.
    pub version: String,
    /// Token count of the body.
    pub token_count: u32,
    /// Whether the record is a folded derivation.
    pub folded: bool,
    /// Language of the content (BCP-47).
    pub language: String,
    /// Whether the body was withheld by policy.
    pub redacted: bool,
    /// L0 sidecar, when the requested detail is `abstract` (ADR-067).
    pub abstract_line: Option<String>,
    /// L1 sidecar, when the requested detail is `overview` (ADR-067).
    pub overview: Option<String>,
    /// How much of the record the sidecar saw.
    pub freshness: Option<Freshness>,
    /// Key facts of the head revision.
    ///
    /// Exposed so a reader (grep, an L1 overview, a UI list) does not have to
    /// fetch the body to show what the record asserts.
    #[serde(default)]
    pub key_facts: Vec<String>,
}

/// One refreshed sidecar.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryView {
    /// Memory id.
    pub memory_id: String,
    /// L0 line.
    pub abstract_line: String,
    /// L1 overview.
    pub overview: String,
    /// Regeneration counter.
    pub generation: u64,
    /// Instant of regeneration (RFC 3339).
    pub generated_at: String,
    /// How much of the record the sidecar saw.
    pub freshness: Freshness,
}

/// `memory.refresh_summary` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRefreshReceipt {
    /// Refreshed sidecars.
    pub summaries: Vec<SummaryView>,
    /// Records skipped because they are not visible to the caller.
    pub skipped: u32,
}

/// `memory.user_signal_record` response (MAPI-54).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSignalReceipt {
    /// Memory item the signal was recorded on.
    pub memory_id: String,
    /// Value recorded (echoed).
    pub signal: crate::facts::UserSignalValue,
    /// Total signals now recorded on the item.
    pub signals_recorded: u32,
}

/// `memory.layers` response (tripstream C1, ADR-090): the L0/L1/L2 layers of
/// one memory record. L0/L1 are the deterministic sidecar derivation
/// (ADR-067); L2 is the record body. A `None` request level returns all
/// three; a `Some(level)` request returns only that layer (the others are
/// `None`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryLayersResult {
    /// The record read.
    pub memory_id: String,
    /// The requested level (echoed; `None` = all three).
    pub level: Option<ContextLevel>,
    /// L0: one line (at most 200 chars).
    pub abstract_line: Option<String>,
    /// L1: a bounded overview paragraph (at most 1000 chars).
    pub overview: Option<String>,
    /// L2: the full record body.
    pub content: Option<String>,
    /// Whether the body was withheld by policy.
    pub redacted: bool,
    /// How much of the record the L0/L1 sidecar saw.
    pub freshness: Option<Freshness>,
}

/// One section of a compiled context.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledSectionView {
    /// Heading.
    pub heading: String,
    /// Body (markdown).
    pub body: String,
    /// Records this section was built from.
    pub source_ids: Vec<String>,
}

/// One record a compilation cited.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledSourceView {
    /// Memory id.
    pub memory_id: String,
    /// Kind token.
    pub kind: String,
    /// Head revision cited.
    pub revision: u64,
}

/// A compiled context artifact.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledContextView {
    /// Shape compiled.
    pub kind: String,
    /// `ukma://` address of the artifact.
    pub uri: String,
    /// Title.
    pub title: String,
    /// The rendered artifact.
    pub markdown: String,
    /// Sections, in reading order.
    pub sections: Vec<CompiledSectionView>,
    /// Records cited, in id order.
    pub sources: Vec<CompiledSourceView>,
    /// Records in the window the budget did not reach.
    pub skipped: u32,
    /// `sha256:` of the rendered artifact.
    pub digest: String,
    /// When it was compiled (RFC 3339).
    pub generated_at: String,
}

/// One stored skill, as the wire sees it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillView {
    /// Name.
    pub name: String,
    /// Version.
    pub version: u64,
    /// One-line description.
    pub description: String,
    /// `ukma://` address of the artifact.
    pub uri: String,
    /// SHA-256 of the body.
    pub digest: String,
    /// Capability tokens.
    pub requires: Vec<String>,
    /// First registration (RFC 3339).
    pub created_at: String,
    /// Last content change (RFC 3339).
    pub updated_at: String,
    /// Whether this call created a new version.
    pub created: bool,
}

/// The full `SKILL.md` artifact of a registered skill (C5 tripstream,
/// ADR-091). Unlike `SkillView` (the register receipt) and `SkillSummary`
/// (a list row), this carries the **canonical body** — the text a caller
/// reads and follows as a procedure.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillDetail {
    /// Name.
    pub name: String,
    /// Version.
    pub version: u64,
    /// One-line description.
    pub description: String,
    /// The canonical `SKILL.md` body (artifact-backed when `body_ref` is
    /// set, else the inline body).
    pub body: String,
    /// `ukma://` address of the artifact.
    pub uri: String,
    /// SHA-256 of the body.
    pub digest: String,
    /// Capability tokens.
    pub requires: Vec<String>,
    /// First registration (RFC 3339).
    pub created_at: String,
    /// Last content change (RFC 3339).
    pub updated_at: String,
}

/// One row of a skill listing.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    /// Name.
    pub name: String,
    /// Version.
    pub version: u64,
    /// One-line description.
    pub description: String,
    /// `ukma://` address of the artifact.
    pub uri: String,
}

/// One hit of a `memory.skill_find` (Phase 12 S11, ADR-110).
///
/// Progressive disclosure: a find returns the **L0** line (the sidecar
/// abstract) plus the identity, never the body. A caller that wants the
/// full text fetches it by the `uri`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillFindHit {
    /// Name.
    pub name: String,
    /// Version.
    pub version: u64,
    /// `ukma://` address of the artifact.
    pub uri: String,
    /// L0 line (the sidecar abstract); empty when the skill has no
    /// description to summarise.
    pub abstract_line: String,
    /// Relevance score on `[0,1]` (cosine for the semantic arm, normalised
    /// overlap for the lexical arm).
    pub score: f64,
}

/// `memory.skill_find` response (Phase 12 S11, ADR-110).
///
/// `mode` is the honest label of the arm that produced the ranking:
/// `semantic` (an embedder ran) or `lexical` (offline / no embedder). A
/// caller can always tell which scoring produced the order.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillFindResult {
    /// The scoring arm: `semantic` | `lexical`.
    pub mode: String,
    /// The ranked hits, best first.
    pub hits: Vec<SkillFindHit>,
}

/// One validation violation (Phase 12 S11, ADR-110).
///
/// A document that fails validation is a **200 + `violations[]`** result,
/// not an error code: the violations are structured and machine-readable.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillViolation {
    /// The offending field (`name`, `description`, `frontmatter`, `size`).
    pub field: String,
    /// The stable violation code (`MISSING`, `MALFORMED`, `FORMAT`, `LIMIT`).
    pub code: String,
    /// A human-readable explanation.
    pub message: String,
}

/// `memory.skill_validate` response (Phase 12 S11, ADR-110).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillValidateResult {
    /// Whether the document passed every check.
    pub valid: bool,
    /// The structured violations; empty when `valid` is true.
    pub violations: Vec<SkillViolation>,
}

/// One entry of a skill's append-only change history (Phase 12 S11, ADR-110).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAuditEntry {
    /// The version this entry produced.
    pub version: u64,
    /// The writer (the scope's agent id, or the principal).
    pub writer: String,
    /// The instant of the write (RFC 3339).
    pub at: String,
    /// `registered` (a new skill) or `updated` (a version bump).
    pub action: String,
}

/// `memory.skill_audit` response (Phase 12 S11, ADR-110).
///
/// The history is append-only; ownership is the last writer (the `writer`
/// of the newest entry).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAuditResult {
    /// The skill name.
    pub name: String,
    /// The owner: the last writer (`None` when the history is empty).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The change history, oldest first.
    pub entries: Vec<SkillAuditEntry>,
}

/// One matched condition of a `memory.rule_search` hit (Phase 12 S12,
/// ADR-111): the structured `field` / `op` / `value` triple of a compiled
/// clause, so the caller can see *why* the rule matched.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCondition {
    /// The field the clause reads (wire token: `kind`, `language`,
    /// `summary`, `content`, `id` or `trust`).
    pub field: String,
    /// The comparison (wire token: `==`, `!=`, `>=`, `<=` or `contains`).
    pub op: String,
    /// The literal the clause compares against.
    pub value: String,
}

/// One hit of `memory.rule_search` (Phase 12 S12, ADR-111).
///
/// A hit carries provenance: the rule id, the compiled version and the
/// matched conditions, so a ranking answer is auditable — a rule that hit
/// on the deterministic arm scores `1.0`; a fuzzy-arm hit scores the
/// similarity in `(0.0, 1.0]`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleSearchHit {
    /// The stable rule id (`rule:{name}`).
    pub rule_id: String,
    /// The compiled version the provenance refers to.
    pub version: u64,
    /// `1.0` for a full clause match (every clause held for the query);
    /// the similarity score for a fuzzy-arm hit.
    pub score: f64,
    /// The matched conditions: the rule's clause triples (for a full
    /// match: the clauses that held; for a fuzzy hit: the conditions the
    /// similarity was computed against).
    pub matched_conditions: Vec<RuleCondition>,
}

/// `memory.rule_search` response (Phase 12 S12, ADR-111).
///
/// `mode` is the honest label of which arm produced the ranking:
/// `hybrid` when the fuzzy (semantic) arm ran (a `query.text` supplied
/// with a wired embedder), `deterministic` otherwise (including offline,
/// where the text is unused). No matching rule is not an error: it is a
/// `200` with empty `hits`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleSearchResult {
    /// `hybrid` or `deterministic`.
    pub mode: String,
    /// The hits, best first.
    pub hits: Vec<RuleSearchHit>,
}

/// A compiled rule, as the wire sees it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleView {
    /// Stable id (`rule:{name}`).
    pub rule_id: String,
    /// Name.
    pub name: String,
    /// Version, bumped when the expression changes.
    pub version: u64,
    /// The expression, kept so a reviewer can read what was compiled.
    pub expression: String,
    /// Clauses, all of which must hold.
    pub clauses: Vec<crate::skill::RuleClause>,
    /// Action token.
    pub action: String,
    /// The skill the action references, when one was supplied and validated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_ref: Option<String>,
    /// Whether this call produced a new version.
    pub created: bool,
}

/// One proposal inside a `memory.extract` request.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractionProposal {
    /// Memory kind: `working` | `episodic` | `semantic` | `procedural`.
    pub kind: String,
    /// Identity of the claim; becomes the summary when promoted.
    pub key: String,
    /// Structured payload; `content` is used as the body when present.
    pub payload: serde_json::Map<String, serde_json::Value>,
    /// Model confidence in `[0,1]`.
    pub confidence: f64,
    /// An authorized translation of the claim proposed by the extractor
    /// (§25.4). Carried through review and stored beside the claim, so an
    /// accepted translation becomes the first real producer of
    /// `SemanticFact.translations`-shaped data on the item store. Optional;
    /// absent keeps the pre-existing shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<crate::extraction::TranslationProposal>,
}

/// `memory.extract` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionReceipt {
    /// Extraction id.
    pub extraction_id: String,
    /// Proposal ids, in extraction order.
    pub proposal_ids: Vec<String>,
    /// Proposals still awaiting review.
    pub pending: u32,
    /// Extraction state token.
    pub state: String,
    /// Extraction etag.
    pub etag: String,
}

/// `memory.review_extraction` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewReceipt {
    /// Extraction id.
    pub extraction_id: String,
    /// Proposals accepted by this call.
    pub accepted: u32,
    /// Proposals rejected by this call.
    pub rejected: u32,
    /// Memory items created or updated by this call.
    pub applied: Vec<AppliedProposal>,
    /// Extraction state token after the review.
    pub state: String,
    /// Extraction etag after the review.
    pub etag: String,
}

/// A proposal that was promoted into memory.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedProposal {
    /// The proposal that was accepted.
    pub proposal_id: String,
    /// Memory item it was applied to.
    pub item_id: String,
    /// Head etag of that item after the write.
    pub etag: String,
    /// `created` or `updated`.
    pub change: String,
}

/// `memory.diff` response: what reviewing the extraction would change.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionDiff {
    /// Extraction id.
    pub extraction_id: String,
    /// Extraction state token.
    pub state: String,
    /// One entry per undecided proposal.
    pub entries: Vec<ExtractionDiffEntry>,
}

/// One line of an extraction diff.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionDiffEntry {
    /// Proposal this entry describes.
    pub proposal_id: String,
    /// Memory kind token.
    pub kind: String,
    /// Identity of the claim.
    pub key: String,
    /// `create` | `update` | `noop` | `decided`.
    pub change: String,
    /// Head etag of the matching memory item, when there is one.
    pub before_etag: Option<String>,
    /// Digest of the body the proposal would write.
    pub after_digest: String,
}

/// Result of folding (§34.1, §21.5).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldedResult {
    /// Summary text. Always the primary-language digest, so a single-language
    /// consumer keeps working unchanged (§4.7).
    pub summary: String,
    /// Facts that survived the fold.
    pub key_facts: Vec<String>,
    /// Sources the summary derives from.
    pub source_refs: Vec<String>,
    /// Fold depth; each fold increments it.
    pub fold_level: u32,
    /// `T_orig * exp(-0.15 * fold_level)` bounded to `[0,1]`.
    pub trust_score: f64,
    /// Tokens in the summary.
    pub token_count: u32,
    /// Evidence that must never be dropped.
    pub protected_evidence_refs: Vec<String>,
    /// Whether safety rules forced a lossless result.
    pub forced_preserve: bool,
    /// Secondary-language summaries of the fold (§4.7). Empty in this build:
    /// folding has no translation producer, so a monolingual fold degrades to
    /// an empty list and [`Self::summary`] stays the only text. Additive —
    /// absent serialises as the pre-existing shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary_secondary: Vec<FoldedSummaryVariant>,
    /// Share of folded sources per language, in `[0,1]` and summing to 1
    /// (§4.7 language-distribution analysis). Computed from the sources' own
    /// language tags; empty only when there are no sources, which folding
    /// refuses. Additive field.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub language_distribution: std::collections::BTreeMap<String, f64>,
    /// The largest group in [`Self::language_distribution`]; ties break
    /// alphabetically so the choice is deterministic. `None` when there is
    /// no distribution (no sources), which folding refuses. Additive field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dominant_language: Option<String>,
}

/// One language variant of a folded summary (§4.7).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldedSummaryVariant {
    /// BCP-47 language of the variant.
    pub language: String,
    /// Summary text in that language.
    pub text: String,
}

/// Receipt of a paging operation (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagingReceipt {
    /// Block that was paged.
    pub block: Ref,
    /// Page that now holds it.
    pub page_ref: Option<Ref>,
    /// Outcome token.
    pub status: PagingStatus,
    /// `sha256:` hash of the paged payload.
    pub integrity_hash: String,
}

/// Delegation grant handed to a sub-agent (§26.4, §34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentScopeGrant {
    /// Parent agent.
    pub parent_agent_id: String,
    /// Child agent instance.
    pub child_agent_id: String,
    /// Session the grant is bound to.
    pub session_id: String,
    /// Task the child works on.
    pub task_id: String,
    /// Depth the child will run at.
    pub depth: u32,
    /// Scopes the child may use; must be a subset of the parent's.
    pub allowed_scopes: Vec<String>,
    /// Tools the child may use; must be a subset of the parent's.
    pub allowed_tools: Vec<String>,
    /// Expiry of the grant.
    pub expires_at: String,
    /// Context tokens the child may use.
    pub max_context_tokens: u32,
}

/// View of an open agent scope.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentScopeView {
    /// Scope id.
    pub scope_id: String,
    /// Instant the scope expires.
    pub expires_at: String,
}

/// Result of closing an agent scope.
///
/// Only the folded result, its evidence references and a status cross the
/// agent boundary (§26.4): full episodes and working memory never do.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloseScopeResult {
    /// Whether the scope was open and is now closed.
    pub closed: bool,
    /// Folded hand-over to the parent, when a fold was requested.
    pub folded_result: Option<FoldedResult>,
    /// Terminal status of the child agent.
    pub status: AgentStatus,
    /// Evidence the parent may look up.
    pub evidence_refs: Vec<String>,
}

/// Receipt of a deletion (forget or working-block removal) (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletionReceipt {
    /// Memory that was deleted.
    pub memory: Ref,
    /// Revision that carries the tombstone.
    pub tombstone_revision: String,
    /// Per-projection revocation.
    pub projections: Vec<ProjectionStatus>,
    /// Cache invalidation state.
    pub cache_invalidation: CacheInvalidation,
    /// When the backup copy expires, if a backup exists.
    pub backup_expiry_at: Option<String>,
    /// Whether a legal hold kept any authority from being touched.
    pub legal_hold: bool,
}

/// One page of results (canonical shared definition in `ukma-types`,
/// re-exported so the public path `memory_domain::domain::views::Page` is
/// unchanged).
pub use ukma_types::Page;

/// Build a page from the full ordered result set.
///
/// Domain-bound: it validates against this domain's [`PageRequest`] and
/// fails with [`MemoryError`], so it cannot live on the shared [`Page`]
/// (the orphan rule forbids inherent methods on a foreign type).
pub fn build_page<T>(items: Vec<T>, request: &PageRequest) -> Result<Page<T>> {
    request.validate()?;
    let offset = request.offset()?;
    if offset > items.len() {
        return Err(MemoryError::CursorExpired {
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

/// Bookkeeping receipt of a mutation.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryChangeReceipt"))]
pub struct ChangeReceipt {
    /// Resource affected.
    pub resource_id: String,
    /// New etag.
    pub etag: String,
    /// Whether anything changed.
    pub changed: bool,
    /// Events a gateway must publish.
    pub events: Vec<String>,
}

/// Handle of an accepted asynchronous job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryJobHandle"))]
pub struct JobHandle {
    /// Job id.
    pub job_id: String,
    /// Job kind.
    pub kind: String,
    /// Stage when the handle was produced.
    pub stage: String,
}

/// Live view of an asynchronous job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryJobView"))]
pub struct JobView {
    /// Job id.
    pub job_id: String,
    /// Job kind.
    pub kind: String,
    /// Current stage.
    pub stage: String,
    /// Whether the canonical data was committed.
    pub canonical_committed: bool,
    /// Diagnostics.
    pub diagnostics: Vec<String>,
}

/// View of a procedure (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcedureView {
    /// Address.
    pub reference: Ref,
    /// Lifecycle state.
    pub state: ProcedureState,
    /// Observed success rate in `[0,1]`.
    pub success_rate: f64,
    /// Number of observed runs.
    pub run_count: u32,
    /// Permissions required from the host (never granted by memory).
    pub permissions: Vec<String>,
    /// Evidence.
    pub evidence: Vec<Evidence>,
}

/// Budget view (§10.2, §22.1, MAPI-25).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetView {
    /// `W_model`.
    pub model_context: u32,
    /// `C_usable`.
    pub available: u32,
    /// `B_eff(depth)`.
    pub agent_budget: u32,
    /// Working memory share.
    pub wm: u32,
    /// Core knowledge share.
    pub core: u32,
    /// Message ring share.
    pub ring: u32,
    /// Tokens currently used by active working blocks.
    pub used: u32,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// `memory.context` request: memories relevant to a code path or symbol.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryContextQuery {
    /// Code path to match (case-insensitive), e.g. `crates/memory-domain/src/service.rs`.
    pub path: Option<String>,
    /// Canonical symbol id to match (case-insensitive).
    pub symbol_id: Option<String>,
    /// Minimum ranking trust, in `[0,1]`.
    pub min_trust: Option<f64>,
    /// Maximum number of matches: `0` defaults to 20, maximum 100.
    pub limit: u32,
}

impl Default for MemoryContextQuery {
    fn default() -> Self {
        Self {
            path: None,
            symbol_id: None,
            min_trust: None,
            limit: 20,
        }
    }
}

/// One `memory.context` match.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryContextMatch {
    /// Address of the record.
    pub reference: Ref,
    /// Store the record lives in.
    pub kind: MemoryKind,
    /// Ranking trust of the record.
    pub trust: f64,
    /// Head summary.
    pub summary: String,
    /// Which query terms matched: `path`, `symbol` or `path+symbol`.
    pub matched_on: String,
}

/// `memory.context` result, ranked by trust (desc) then id (asc).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryContextResult {
    /// Matches within the limit.
    pub matches: Vec<MemoryContextMatch>,
    /// How many records matched before the limit.
    pub total: u32,
}

/// One entry of the `memory.list` page.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryListItem {
    /// Address of the record.
    pub reference: Ref,
    /// Store the record lives in.
    pub kind: MemoryKind,
    /// Verification state token.
    pub state: String,
    /// Ranking trust of the record.
    pub trust: f64,
    /// Head summary.
    pub summary: String,
    /// Head revision number.
    pub version: String,
    /// Estimated token count of the body.
    pub token_count: u32,
}

/// `memory.list` result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryListPage {
    /// The page of records, ordered by id.
    pub items: Vec<MemoryListItem>,
    /// Cursor for the next page.
    pub next_cursor: Option<String>,
    /// How many records matched the filter.
    pub total: u64,
}

/// One store breakdown of `memory.stats`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryKindCount {
    /// The store.
    pub kind: MemoryKind,
    /// Live records in the store.
    pub count: u64,
}

/// One verification-state breakdown of `memory.stats`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryVerificationCount {
    /// The verification state.
    pub state: VerificationState,
    /// Live records in the state.
    pub count: u64,
}

/// `memory.stats` result: visible, live records only.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryStats {
    /// Live records visible to the caller.
    pub total: u64,
    /// Per-store breakdown (all four stores, in fixed order).
    pub by_kind: Vec<MemoryKindCount>,
    /// Per-verification-state breakdown (all four states, in fixed order).
    pub by_verification: Vec<MemoryVerificationCount>,
    /// Records at fold level 1 or higher.
    pub folded: u64,
    /// Working memory blocks in the caller's sandbox.
    pub working_blocks: u64,
}

// ---------------------------------------------------------------------------
// Phase 10: writable `ukma://` namespace (ADR-080)
// ---------------------------------------------------------------------------

/// `namespace.write` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceWriteReceipt {
    /// The resource written.
    pub resource: NamespaceRef,
    /// The new etag.
    pub etag: String,
    /// The new revision.
    pub revision: String,
    /// Whether this is an idempotent replay of an earlier write.
    pub idempotent_replay: bool,
}

/// `namespace.edit` response: the identity of the resource after the edit.
/// `changed` is false when the content already matched the requested result
/// (nothing was written; the current identity is echoed).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceEditReceipt {
    /// The resource edited.
    pub resource: NamespaceRef,
    /// The etag after the edit (or the current one when unchanged).
    pub etag: String,
    /// The revision after the edit (or the current one when unchanged).
    pub revision: String,
    /// Whether a new revision was written.
    pub changed: bool,
    /// Whether this is an idempotent replay of an earlier edit.
    pub idempotent_replay: bool,
}

/// `namespace.move` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceMoveReceipt {
    /// The resource moved.
    pub source: NamespaceRef,
    /// The new address.
    pub target: NamespaceRef,
    /// The new etag.
    pub etag: String,
    /// The new revision.
    pub revision: String,
}

/// `namespace.copy` response (Phase 12, ADR-109).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceCopyReceipt {
    /// The subtree root copied.
    pub source: NamespaceRef,
    /// The subtree root's new location.
    pub target: NamespaceRef,
    /// The target root's etag (`None` when the source path was not itself a
    /// resource, so the target root does not exist).
    pub target_etag: Option<String>,
    /// The target root's revision (see `target_etag`).
    pub target_revision: Option<String>,
    /// The number of resources copied (the subtree node count).
    pub copied: u32,
    /// Whether this is an idempotent replay of an earlier copy.
    pub idempotent_replay: bool,
}

/// `namespace.mkdir` response (Phase 12, ADR-109).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceMkdirReceipt {
    /// The directory node.
    pub resource: NamespaceRef,
    /// The node's etag (the existing node's etag on a no-op re-create).
    pub etag: String,
    /// The node's revision.
    pub revision: String,
    /// Whether the node already existed (a no-op re-create).
    pub idempotent_replay: bool,
}

/// `namespace.set_attrs` response (Phase 12, ADR-109; the ADR-108 design).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceSetAttrsResult {
    /// The resource attributed.
    pub resource: NamespaceRef,
    /// The stored attribute count.
    pub attr_count: u32,
    /// The resource's etag (the minted etag of a changed write is the
    /// resource's etag from then on; a no-op leaves it unchanged).
    pub etag: String,
    /// Whether the stored attributes changed.
    pub changed: bool,
}

/// `namespace.get_attrs` response (Phase 12, ADR-109).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceGetAttrsResult {
    /// The resource read.
    pub resource: NamespaceRef,
    /// The stored attributes.
    pub attrs: std::collections::BTreeMap<String, String>,
    /// The stored attribute count.
    pub attr_count: u32,
    /// The resource's etag.
    pub etag: String,
}

/// `namespace.resolve` response (tripstream C2, ADR-089): the canonical form
/// of a `ukma://` URI. Aliases never appear in the canonical form.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceResolveResult {
    /// The canonical URI (`ukma://` + closed-domain segments; no `~`).
    pub canonical_uri: String,
    /// The domain segment (the first closed-domain segment).
    pub domain: String,
    /// Whether the address is a container (domain or sub-directory root).
    pub is_container: bool,
}

/// `namespace.classify` response (tripstream C2, ADR-089): the structural
/// classification of a canonical `ukma://` URI (pure; no I/O).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceClassifyResult {
    /// The non-empty path segments (the domain is `parts[0]`).
    pub parts: Vec<String>,
    /// The domain segment.
    pub domain: String,
    /// The index of the first content-collection segment for the domain
    /// (`None` when the domain has no content collection at that depth).
    pub content_index: Option<usize>,
    /// The content kind of the domain's collection (`memory` / `resource` /
    /// `skill`).
    pub context_kind: String,
    /// The address is the domain root (domain only).
    pub is_domain_root: bool,
    /// The address is a content-collection root (domain + collection only).
    pub is_content_root: bool,
}

/// `namespace.relative` response (tripstream C2, ADR-089): the slash-joined
/// suffix of `uri` under `root_uri` (empty when not nested).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceRelativeResult {
    /// The relative path (empty when `uri` is not nested under `root_uri`).
    pub relative_path: String,
}

/// A registered live context node.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveNodeView {
    /// Node id.
    pub node_id: String,
    /// Transport to the server.
    pub transport: LiveTransport,
    /// The external server's endpoint.
    pub endpoint: String,
    /// Tools in the discovered catalog.
    pub tool_count: u32,
    /// Last probe state: `reachable` / `unreachable`.
    pub status: String,
}

/// `live.status` response (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveNodeStatus {
    /// The probed node.
    pub node_id: String,
    /// Whether the server answered.
    pub reachable: bool,
    /// Tools in the node's catalog.
    pub tool_count: u32,
}

/// `live.sync` response (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSyncResult {
    /// The re-synced node.
    pub node_id: String,
    /// Tools in the fresh catalog.
    pub tool_count: u32,
    /// Mounts whose pinned tool changed.
    pub affected_mounts: Vec<String>,
}

/// One `live.find` match (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveToolMatch {
    /// The node the tool lives on.
    pub node_id: String,
    /// Tool name.
    pub tool_name: String,
    /// Tool description.
    pub description: String,
    /// Whether the tool executes without confirmation.
    pub read_only: bool,
    /// The scorer's score.
    pub score: f64,
}

/// `live.invoke` response (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveInvokeResult {
    /// The invoked node.
    pub node_id: String,
    /// The invoked tool.
    pub tool_name: String,
    /// Whether the invocation was served.
    pub ok: bool,
    /// Artifact ref of the result.
    pub result_ref: Option<String>,
}

/// A mounted live tool (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveMountView {
    /// Mount id.
    pub mount_id: String,
    /// The node the tool lives on.
    pub node_id: String,
    /// The pinned tool.
    pub tool_name: String,
    /// The `live/...` target.
    pub target: String,
    /// Whether the mount executes transparently.
    pub read_only: bool,
}

/// `peers.status` request (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerStatus {
    /// Grant to inspect.
    pub grant_id: String,
}

/// `peers.status` response (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerStatusView {
    /// The grant.
    pub grant: PeerGrant,
    /// Its lifecycle state.
    pub state: PeerGrantState,
}

// ---------------------------------------------------------------------------
// S11-S10: local history import (ADR-098)
// ---------------------------------------------------------------------------

/// One imported log-session group and where it landed (ADR-098).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedSessionRef {
    /// The session id inside the source log (or `default`).
    pub log_session_id: String,
    /// The memory session created for it.
    pub session_id: String,
    /// The episode created for it.
    pub episode_id: String,
    /// Turns imported into it.
    pub turn_count: u32,
}

/// Provenance of an import: what was imported from where, for whom (ADR-098).
///
/// **Deprecated alias (U8, W-2.4):** a special case of the single
/// `DerivationProvenance` record (`method = "merge"`, the imported content is
/// the input, `content_hash` is the `source_hash`, the importing session is
/// the `producer`). Kept for backward compatibility — do not use for new
/// derivations; record a `DerivationProvenance` instead.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportProvenance {
    /// The import key.
    pub import_key: String,
    /// Importing tenant.
    pub tenant_id: String,
    /// Importing project.
    pub project_id: String,
    /// sha256 of the imported content.
    pub content_hash: String,
    /// The detected format.
    pub format: HistoryFormat,
    /// Log-session groups imported.
    pub session_count: u32,
    /// Turns imported.
    pub turn_count: u32,
    /// One ref per imported group.
    pub sessions: Vec<ImportedSessionRef>,
    /// Instant the import was committed (Unix seconds).
    pub created_at: i64,
}

/// `memory.import_history` response (ADR-098).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryImportReceipt {
    /// The import key.
    pub import_key: String,
    /// Whether this import wrote anything (false on replay and preview).
    pub changed: bool,
    /// True when this was an idempotent replay of an earlier import.
    pub idempotent_replay: bool,
    /// The detected format.
    pub format: HistoryFormat,
    /// Log-session groups in the content.
    pub session_count: u32,
    /// Turns in the content.
    pub turn_count: u32,
    /// The memory sessions created (empty on preview and replay).
    pub session_ids: Vec<String>,
    /// sha256 of the imported content.
    pub content_hash: String,
    /// The provenance (None on preview).
    pub provenance: Option<ImportProvenance>,
}
