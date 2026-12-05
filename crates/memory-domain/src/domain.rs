//! Canonical memory types (§21, §34.1) and the request/response shapes of the
//! memory operations (§34.2).
//!
//! Wire forms follow §34.1 (`'working'|'episodic'|...`) rather than the §21.1
//! envelope example (`"WORKING"`): §34 is the normative catalog for the domain
//! API and §21.1 is an illustrative envelope. The mapping is recorded in
//! ADR-051 (D-01).

use serde::{Deserialize, Serialize};

use crate::summary::Freshness;
use std::fmt;

use crate::time::TimeError;

/// API/schema version carried by every memory object.
pub const SCHEMA_VERSION: &str = "1.2.3";
/// Highest number of automatic working-memory candidate blocks per turn (§21.2).
pub const MAX_BLOCKS_PER_TURN: u32 = 5;

/// Which memory store an item lives in (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    /// Working memory: session/agent scoped and budgeted.
    Working,
    /// Episodic memory: TTL and FSRS driven.
    Episodic,
    /// Semantic memory: versioned, evidence-backed facts.
    Semantic,
    /// Procedural memory: abstract procedures only, never tool grants.
    Procedural,
}

impl MemoryKind {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryKind::Working => "working",
            MemoryKind::Episodic => "episodic",
            MemoryKind::Semantic => "semantic",
            MemoryKind::Procedural => "procedural",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "working" => Some(MemoryKind::Working),
            "episodic" => Some(MemoryKind::Episodic),
            "semantic" => Some(MemoryKind::Semantic),
            "procedural" => Some(MemoryKind::Procedural),
            _ => None,
        }
    }
}

/// Working memory block state machine (§21.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkingState {
    /// Written but not yet visible to the agent.
    Staged,
    /// Visible and counted against the budget.
    Active,
    /// Paged out; only `page_in` restores it.
    Paged,
    /// Replaced by a `FoldedResult`.
    Folded,
    /// Dropped from working memory; the source may still be searchable.
    Evicted,
}

impl WorkingState {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            WorkingState::Staged => "staged",
            WorkingState::Active => "active",
            WorkingState::Paged => "paged",
            WorkingState::Folded => "folded",
            WorkingState::Evicted => "evicted",
        }
    }
}

/// Episodic memory lifecycle (§21.3).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeState {
    /// Live episode.
    Active,
    /// Summarised in place, source retained.
    Compressed,
    /// No longer in the active window but retained.
    Archived,
    /// Past its retention horizon; general queries stop, tombstone is pushed.
    Expired,
    /// Logically deleted.
    Tombstoned,
    /// Physically purged after every guard passed.
    Purged,
    /// Frozen by legal hold or explicit protection.
    Held,
}

impl EpisodeState {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            EpisodeState::Active => "active",
            EpisodeState::Compressed => "compressed",
            EpisodeState::Archived => "archived",
            EpisodeState::Expired => "expired",
            EpisodeState::Tombstoned => "tombstoned",
            EpisodeState::Purged => "purged",
            EpisodeState::Held => "held",
        }
    }

    /// Whether the state is reachable by a normal TTL transition.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            EpisodeState::Active | EpisodeState::Compressed | EpisodeState::Archived
        )
    }
}

/// Verification state of a memory record (§21.1 `verification_state`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationState {
    /// No independent verification yet.
    Unverified,
    /// Independently verified.
    Verified,
    /// Contradicted or rejected.
    Rejected,
    /// Verified once, but the source moved on.
    Stale,
}

impl VerificationState {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            VerificationState::Unverified => "unverified",
            VerificationState::Verified => "verified",
            VerificationState::Rejected => "rejected",
            VerificationState::Stale => "stale",
        }
    }
}

/// Trust columns of a memory object (§21.1, kept separate from authorization).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Trust {
    /// Reliability of the asserting source.
    pub source: f64,
    /// Confidence attributed to the indirect agent.
    pub agent: f64,
    /// Confidence of the extractor that produced the record.
    pub extraction: f64,
}

impl Default for Trust {
    fn default() -> Self {
        Self {
            source: 0.5,
            agent: 0.5,
            extraction: 0.5,
        }
    }
}

impl Trust {
    /// Validate that every column is a bounded probability.
    pub fn validate(&self) -> Result<()> {
        for (name, value) in [
            ("trust.source", self.source),
            ("trust.agent", self.agent),
            ("trust.extraction", self.extraction),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(MemoryError::InvalidArgument {
                    field: name.to_string(),
                    reason: format!("must be in [0,1], got {value}"),
                });
            }
        }
        Ok(())
    }

    /// Combined, bounded ranking signal. Never an authorization decision.
    pub fn rank(&self) -> f64 {
        ((self.source + self.agent + self.extraction) / 3.0).clamp(0.0, 1.0)
    }
}

/// Kind of working memory block (§21.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryBlockKind"))]
pub enum BlockKind {
    /// What the task currently is.
    TaskState,
    /// Output of a tool call.
    ToolOutput,
    /// Recent conversation content.
    RecentMessage,
    /// Context the agent asked to keep.
    ActiveContext,
    /// Result of folding a sub-agent scope.
    FoldedResult,
}

impl BlockKind {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            BlockKind::TaskState => "task_state",
            BlockKind::ToolOutput => "tool_output",
            BlockKind::RecentMessage => "recent_message",
            BlockKind::ActiveContext => "active_context",
            BlockKind::FoldedResult => "folded_result",
        }
    }
}

/// Episode type (§21.3).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeType {
    /// One conversation turn.
    ConversationTurn,
    /// One tool execution.
    ToolExecution,
    /// A reflection episode.
    Reflection,
    /// An episode synthesised from a sub-agent.
    FoldedSubagent,
}

/// Outcome of the work an episode records (§21.3).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeOutcome {
    /// Finished successfully.
    Success,
    /// Partially finished.
    Partial,
    /// Failed.
    Failure,
}

/// Requested response detail (§34.1 `MemoryQuery.detail`).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailLevel {
    /// Identification only.
    Title,
    /// L0: a single line (ADR-067).
    Abstract,
    /// L1: a bounded overview paragraph (ADR-067).
    Overview,
    /// Key facts only.
    Facts,
    /// Summary plus evidence references.
    Summary,
    /// Full authorised content.
    Full,
}

impl DetailLevel {
    /// Whether the level may return the record body.
    pub fn includes_content(self) -> bool {
        matches!(self, DetailLevel::Full)
    }

    /// Whether the level is answered from an L0/L1 sidecar.
    pub fn is_sidecar(self) -> bool {
        matches!(self, DetailLevel::Abstract | DetailLevel::Overview)
    }
}

/// State of a reconsolidation window (§23.4, §34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    /// Accepting a patch until `labile_until`.
    Open,
    /// Patch committed inside the window.
    Committed,
    /// Closed by the owner without a patch.
    Cancelled,
    /// Closed by time.
    Expired,
}

impl WindowState {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            WindowState::Open => "open",
            WindowState::Committed => "committed",
            WindowState::Cancelled => "cancelled",
            WindowState::Expired => "expired",
        }
    }
}

/// State of one index projection after a deletion (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionState {
    /// Revocation not yet attempted.
    Pending,
    /// Revoked.
    Cleared,
    /// Revocation failed and must be retried.
    Failed,
}

/// State of the cache invalidation step of a deletion (§34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheInvalidation {
    /// Not yet attempted.
    Pending,
    /// Every cache entry dropped.
    Complete,
    /// At least one cache entry could not be dropped.
    Failed,
}

/// One projection entry of a [`DeletionReceipt`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionStatus {
    /// Projection name, for example `lexical_index`.
    pub name: String,
    /// Whether that projection has been revoked.
    pub state: ProjectionState,
}

/// Address of one memory record.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryRef"))]
pub struct Ref {
    /// Memory id.
    pub id: String,
    /// Store the id belongs to.
    pub kind: MemoryKind,
    /// Revision or content tag the caller observed.
    pub revision: String,
}

impl Ref {
    /// Build a reference.
    pub fn new(id: impl Into<String>, kind: MemoryKind, revision: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            revision: revision.into(),
        }
    }
}

/// Evidence supporting a claim (§21.1 `provenance_refs`, §34.1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", schemars(rename = "MemoryEvidence"))]
pub struct Evidence {
    /// Evidence id.
    pub evidence_id: String,
    /// Where the evidence came from, for example `artifact:sha256:...`.
    pub source_ref: String,
    /// Confidence the extractor assigned to this piece of evidence.
    pub confidence: f64,
    /// Independent source group used for promotion counting (§27.1).
    pub source_group: String,
}

impl Evidence {
    /// Validate the bounded confidence.
    pub fn validate(&self) -> Result<()> {
        if self.evidence_id.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "evidence_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(MemoryError::InvalidArgument {
                field: "evidence.confidence".to_string(),
                reason: format!("must be in [0,1], got {}", self.confidence),
            });
        }
        Ok(())
    }
}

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

/// `memory.session_delete` response (MAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDeletionReceipt {
    /// Session that was tombstoned.
    pub session_id: String,
    /// Instant the tombstone was written.
    pub tombstoned_at: String,
    /// Deletion-ledger entry that keeps the action auditable.
    pub deletion_ledger_ref: String,
}

// Session sub-domain (ADR-064, MAPI-29..33)

/// `memory.session_append` request (MAPI-29).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppendTurn {
    /// Session to append to.
    pub session_id: String,
    /// `user`, `assistant`, `tool` or `system`.
    pub role: String,
    /// Turn body.
    pub text: String,
    /// Explicit index; `None` appends at the end.
    pub index: Option<u32>,
}

/// `memory.session_append` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnReceipt {
    /// Session id.
    pub session_id: String,
    /// Index the turn occupies.
    pub index: u32,
    /// Session etag after the append.
    pub etag: String,
    /// `false` when the identical turn was already present (idempotent retry).
    pub appended: bool,
}

/// `memory.session_get` request (MAPI-30).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSession {
    /// Session id.
    pub session_id: String,
    /// Include turn bodies (subject to the retention policy).
    #[serde(default)]
    pub include_turns: bool,
}

/// One turn as returned by `memory.session_get`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnView {
    /// Index.
    pub index: u32,
    /// Role.
    pub role: String,
    /// Body when retained and requested.
    pub text: Option<String>,
    /// Whether the body was withheld.
    pub redacted: bool,
    /// Creation instant.
    pub created_at: String,
}

/// `memory.session_get` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionView {
    /// Session id.
    pub session_id: String,
    /// `active`, `archived` or `deleted`.
    pub state: String,
    /// Live turn count.
    pub turn_count: u32,
    /// Highest archived index, when any commit happened.
    pub archived_through: Option<u32>,
    /// Archive artifact references.
    pub archives: Vec<String>,
    /// Creation instant.
    pub created_at: String,
    /// Last mutation instant.
    pub updated_at: String,
    /// Session etag.
    pub etag: String,
    /// Turns, when requested.
    pub turns: Vec<TurnView>,
}

/// `memory.session_list` request (MAPI-31).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSessions {
    /// Only sessions in this state.
    pub state: Option<String>,
    /// Page request.
    pub page: PageRequest,
}

/// One row of `memory.session_list`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Session id.
    pub session_id: String,
    /// State token.
    pub state: String,
    /// Live turn count.
    pub turn_count: u32,
    /// Last mutation instant.
    pub updated_at: String,
    /// Session etag.
    pub etag: String,
}

/// `memory.session_commit` request (MAPI-32).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSession {
    /// Session to archive.
    pub session_id: String,
    /// Turns to keep live; `None` archives every turn.
    pub retain_recent_turns: Option<u32>,
    /// Request memory extraction for the archived range (M9-S04).
    #[serde(default)]
    pub extract: bool,
}

/// `memory.session_commit` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCommit {
    /// Session id.
    pub session_id: String,
    /// Archive artifact reference, when a commit happened.
    pub archive_uri: Option<String>,
    /// Highest archived index, when a commit happened.
    pub archived_through: Option<u32>,
    /// Extraction job id, when `extract` was requested (M9-S04).
    pub job_id: Option<String>,
    /// Session etag after the commit.
    pub etag: String,
}

/// `memory.session_delete` request (MAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteSession {
    /// Session to tombstone.
    pub session_id: String,
    /// Reason, recorded in the deletion ledger.
    pub reason: String,
}

// M9-S18-T5: the privacy wire types live in `domain_privacy.rs`; they are
// re-exported here so every `crate::domain::Privacy*` path is unchanged.
pub use crate::domain_privacy::{
    PrivacyActivate, PrivacyConfigView, PrivacyDetectionView, PrivacyEntry, PrivacyEntryView,
    PrivacyGet, PrivacyRuleView, PrivacyScan, PrivacyScanResult, PrivacyStateView, PrivacyUpsert,
};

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

/// `memory.skill_list` request (MAPI-43).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListSkills {
    /// Page request.
    pub page: PageRequest,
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

/// `memory.diff` request (MAPI-36).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractionDiffRequest {
    /// Extraction to diff against current memory.
    pub extraction_id: String,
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

/// Result of folding (§34.1, §21.5).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoldedResult {
    /// Summary text.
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

/// Outcome of a paging operation.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagingStatus {
    /// The block left working memory.
    PagedOut,
    /// The block came back.
    PagedIn,
    /// The page could not be opened.
    Unavailable,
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

/// Sub-agent lifecycle (§26.4).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Starting up.
    Starting,
    /// Executing.
    Running,
    /// Waiting on the parent or a tool.
    Waiting,
    /// Finished successfully.
    Completed,
    /// Finished partially.
    Partial,
    /// Failed.
    Failed,
    /// Cancelled by the parent.
    Cancelled,
    /// Exceeded `subagent_timeout`.
    TimedOut,
    /// Producing the folded result.
    Folding,
    /// Folded and immutable.
    Sealed,
    /// Eligible for cleanup.
    CleanupEligible,
}

impl AgentStatus {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            AgentStatus::Starting => "starting",
            AgentStatus::Running => "running",
            AgentStatus::Waiting => "waiting",
            AgentStatus::Completed => "completed",
            AgentStatus::Partial => "partial",
            AgentStatus::Failed => "failed",
            AgentStatus::Cancelled => "cancelled",
            AgentStatus::TimedOut => "timed_out",
            AgentStatus::Folding => "folding",
            AgentStatus::Sealed => "sealed",
            AgentStatus::CleanupEligible => "cleanup_eligible",
        }
    }

    /// Terminal statuses that may enter `folding`.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            AgentStatus::Completed
                | AgentStatus::Partial
                | AgentStatus::Failed
                | AgentStatus::Cancelled
                | AgentStatus::TimedOut
        )
    }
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

/// One page of results.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    /// Items.
    pub items: Vec<T>,
    /// Cursor for the next page.
    pub next_cursor: Option<String>,
}

impl<T> Page<T> {
    /// Build a page from the full ordered result set.
    pub fn of(items: Vec<T>, request: &PageRequest) -> Result<Self> {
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
        Ok(Self {
            items: page,
            next_cursor,
        })
    }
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

/// Patch applied by `memory.update_revision` / `commit_reconsolidation`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryPatch {
    /// Replacement summary.
    pub summary: Option<String>,
    /// Replacement body.
    pub content: Option<String>,
    /// Replacement key facts.
    pub key_facts: Option<Vec<String>>,
    /// Replacement trust columns.
    pub trust: Option<Trust>,
    /// Replacement language.
    pub language: Option<String>,
    /// Replacement importance.
    pub importance_score: Option<f64>,
}

impl MemoryPatch {
    /// Whether the patch would change anything.
    pub fn is_empty(&self) -> bool {
        self.summary.is_none()
            && self.content.is_none()
            && self.key_facts.is_none()
            && self.trust.is_none()
            && self.language.is_none()
            && self.importance_score.is_none()
    }

    /// Validate the bounded fields.
    pub fn validate(&self) -> Result<()> {
        if let Some(trust) = &self.trust {
            trust.validate()?;
        }
        if let Some(importance) = self.importance_score {
            if !importance.is_finite() || !(0.0..=1.0).contains(&importance) {
                return Err(MemoryError::InvalidArgument {
                    field: "importance_score".to_string(),
                    reason: format!("must be in [0,1], got {importance}"),
                });
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Operation requests / responses
// ---------------------------------------------------------------------------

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

/// Review decision of `memory.verify_fact` (§34.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactDecision {
    /// Accept the claim.
    Verify,
    /// Reject the claim.
    Reject,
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

/// Procedure lifecycle state (§27.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureState {
    /// Learned but not yet extracted into a recipe.
    Learn,
    /// Candidate recipe, not usable.
    Candidate,
    /// Approved by consolidation, not yet activated.
    Consolidated,
    /// Approved for application.
    Active,
    /// Under refinement.
    Refining,
    /// Disabled by policy.
    Disabled,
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

/// Review decision of `memory.review_procedure` (§34.2).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureDecision {
    /// Activate the procedure.
    Activate,
    /// Send it back for refinement.
    Refine,
    /// Disable it.
    Disable,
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

/// Every failure mode of the memory domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryError {
    /// Malformed argument.
    InvalidArgument {
        /// Field.
        field: String,
        /// Reason.
        reason: String,
    },
    /// The record is unknown in the bound revision.
    NotFound {
        /// What was not found.
        resource: String,
    },
    /// The caller lacks a required scope.
    Forbidden {
        /// Missing scope.
        required_scope: String,
    },
    /// The record belongs to another tenant, project, agent or session.
    CrossScopeDenied {
        /// Requested scope.
        requested: String,
        /// Owning scope.
        actual: String,
    },
    /// Optimistic concurrency mismatch.
    EtagMismatch {
        /// Expected.
        expected: String,
        /// Actual.
        actual: String,
    },
    /// The caller reused an idempotency key with different arguments.
    IdempotencyConflict {
        /// The reused key.
        key: String,
    },
    /// A mutating operation needs evidence it did not get.
    EvidenceRequired {
        /// Operation that needs it.
        operation: String,
    },
    /// The requested write does not fit the agent budget.
    ContextBudgetExceeded {
        /// Requested tokens.
        requested: u32,
        /// Remaining budget.
        remaining: u32,
    },
    /// `C_usable` is below the 4096 token floor.
    InsufficientContextBudget {
        /// `C_usable`.
        available: u32,
        /// Floor.
        floor: u32,
    },
    /// The deterministic policy could not free enough tokens safely.
    ContextOverflowSafeFailure {
        /// Tokens required.
        required: u32,
        /// Tokens the policy could free.
        freeable: u32,
    },
    /// A policy forbids the operation.
    PolicyDenied {
        /// Why.
        reason: String,
    },
    /// The record was already deleted (idempotent delete surface).
    AlreadyDeleted {
        /// What is already gone.
        resource: String,
    },
    /// Retention or legal hold forbids the deletion.
    DeletionBlocked {
        /// Why.
        reason: String,
    },
    /// The referenced revision or page is gone.
    StaleReference {
        /// Reference.
        reference: String,
    },
    /// The page payload is unavailable or fails its integrity check.
    SourceUnavailable {
        /// Reference.
        reference: String,
    },
    /// The record is not in a state that allows the operation.
    StateConflict {
        /// Record.
        resource: String,
        /// Current state.
        state: String,
        /// Operation.
        operation: String,
    },
    /// Page cursor is invalid.
    CursorExpired {
        /// Cursor.
        cursor: String,
    },
    /// A result set or candidate scan exceeded its configured limit.
    ResourceLimit {
        /// Detail.
        detail: String,
    },
    /// Too many concurrent sub-agents.
    ResourceExhausted {
        /// Detail.
        detail: String,
    },
    /// The privacy catalog configuration is inconsistent.
    PrivacyConfigInvalid {
        /// Detail.
        detail: String,
    },
    /// Encryption was requested but no key or backend is configured.
    EncryptionUnavailable {
        /// Detail.
        detail: String,
    },
    /// An extraction could not be produced or applied.
    ExtractionFailed {
        /// Stage that failed (`llm`, `schema`, `apply`).
        stage: String,
        /// Detail.
        reason: String,
    },
    /// A model or profile is required but not available.
    ModelUnavailable {
        /// Profile.
        profile: String,
    },
    /// The capability is registered but not implemented by this build.
    CapabilityUnavailable {
        /// Capability name.
        capability: String,
    },
    /// A timestamp could not be interpreted or is out of range.
    InvalidInstant {
        /// Detail.
        detail: String,
    },
    /// A `ukma://` write targeted the read-only `code` domain (ADR-080).
    NamespacePathReadOnly {
        /// The path.
        path: String,
    },
    /// An external live MCP server is unreachable (ADR-081, fail-closed).
    LiveUnreachable {
        /// The node.
        node_id: String,
    },
    /// A non-read-only live tool was invoked without confirmation (ADR-081).
    LiveInvokeDenied {
        /// The node.
        node_id: String,
        /// The tool.
        tool_name: String,
    },
}

impl MemoryError {
    /// Registered v1.2.3 error code.
    pub fn code(&self) -> &'static str {
        match self {
            MemoryError::InvalidArgument { .. } | MemoryError::InvalidInstant { .. } => {
                "INVALID_ARGUMENT"
            }
            MemoryError::NotFound { .. } => "NOT_FOUND",
            MemoryError::Forbidden { .. } => "FORBIDDEN",
            MemoryError::CrossScopeDenied { .. } => "CROSS_SCOPE_DENIED",
            MemoryError::EtagMismatch { .. } => "ETAG_MISMATCH",
            MemoryError::IdempotencyConflict { .. } => "IDEMPOTENCY_CONFLICT",
            MemoryError::EvidenceRequired { .. } => "EVIDENCE_REQUIRED",
            MemoryError::ContextBudgetExceeded { .. } => "CONTEXT_BUDGET_EXCEEDED",
            MemoryError::InsufficientContextBudget { .. } => "INSUFFICIENT_CONTEXT_BUDGET",
            MemoryError::ContextOverflowSafeFailure { .. } => "CONTEXT_OVERFLOW_SAFE_FAILURE",
            MemoryError::PolicyDenied { .. } => "POLICY_DENIED",
            MemoryError::AlreadyDeleted { .. } => "ALREADY_DELETED",
            MemoryError::DeletionBlocked { .. } => "DELETION_BLOCKED",
            MemoryError::StaleReference { .. } => "STALE_REFERENCE",
            MemoryError::SourceUnavailable { .. } => "SOURCE_UNAVAILABLE",
            MemoryError::StateConflict { .. } => "LINK_STATE_CONFLICT",
            MemoryError::CursorExpired { .. } => "CURSOR_EXPIRED",
            MemoryError::ResourceLimit { .. } => "RESOURCE_LIMIT",
            MemoryError::ResourceExhausted { .. } => "RESOURCE_EXHAUSTED",
            MemoryError::ExtractionFailed { .. } => "EXTRACTION_FAILED",
            MemoryError::PrivacyConfigInvalid { .. } => "PRIVACY_CONFIG_INVALID",
            MemoryError::EncryptionUnavailable { .. } => "ENCRYPTION_UNAVAILABLE",
            MemoryError::ModelUnavailable { .. } => "MODEL_UNAVAILABLE",
            MemoryError::CapabilityUnavailable { .. } => "CAPABILITY_UNAVAILABLE",
            MemoryError::NamespacePathReadOnly { .. } => "NAMESPACE_PATH_RO",
            MemoryError::LiveUnreachable { .. } => "LIVE_UNREACHABLE",
            MemoryError::LiveInvokeDenied { .. } => "LIVE_INVOKE_DENIED",
        }
    }

    /// Whether retrying the same request may succeed.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            MemoryError::SourceUnavailable { .. }
                | MemoryError::ResourceExhausted { .. }
                | MemoryError::ResourceLimit { .. }
        )
    }
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::InvalidArgument { field, reason } => write!(f, "{field}: {reason}"),
            MemoryError::NotFound { resource } => write!(f, "{resource} not found"),
            MemoryError::ExtractionFailed { stage, reason } => {
                write!(f, "extraction failed at {stage}: {reason}")
            }
            MemoryError::PrivacyConfigInvalid { detail } => {
                write!(f, "privacy configuration: {detail}")
            }
            MemoryError::EncryptionUnavailable { detail } => {
                write!(f, "encryption unavailable: {detail}")
            }
            MemoryError::Forbidden { required_scope } => {
                write!(f, "missing scope {required_scope}")
            }
            MemoryError::CrossScopeDenied { requested, actual } => {
                write!(f, "scope {requested} cannot access {actual}")
            }
            MemoryError::EtagMismatch { expected, actual } => {
                write!(f, "etag mismatch: expected {expected}, found {actual}")
            }
            MemoryError::IdempotencyConflict { key } => {
                write!(f, "idempotency key {key} was reused with different arguments")
            }
            MemoryError::EvidenceRequired { operation } => {
                write!(f, "{operation} requires evidence")
            }
            MemoryError::ContextBudgetExceeded {
                requested,
                remaining,
            } => write!(f, "need {requested} tokens, {remaining} remain"),
            MemoryError::InsufficientContextBudget { available, floor } => {
                write!(f, "C_usable {available} is below the {floor} floor")
            }
            MemoryError::ContextOverflowSafeFailure { required, freeable } => write!(
                f,
                "cannot free {required} tokens without touching protected content ({freeable} freeable)"
            ),
            MemoryError::PolicyDenied { reason } => write!(f, "policy denied: {reason}"),
            MemoryError::AlreadyDeleted { resource } => {
                write!(f, "{resource} was already deleted")
            }
            MemoryError::DeletionBlocked { reason } => write!(f, "deletion blocked: {reason}"),
            MemoryError::StaleReference { reference } => write!(f, "{reference} is stale"),
            MemoryError::SourceUnavailable { reference } => {
                write!(f, "{reference} is unavailable")
            }
            MemoryError::StateConflict {
                resource,
                state,
                operation,
            } => write!(f, "{resource} is {state} and cannot {operation}"),
            MemoryError::CursorExpired { cursor } => write!(f, "cursor {cursor} expired"),
            MemoryError::ResourceLimit { detail } => write!(f, "resource limit: {detail}"),
            MemoryError::ResourceExhausted { detail } => write!(f, "resource exhausted: {detail}"),
            MemoryError::ModelUnavailable { profile } => {
                write!(f, "no model available for `{profile}`")
            }
            MemoryError::CapabilityUnavailable { capability } => {
                write!(f, "{capability} is not implemented by this build")
            }
            MemoryError::InvalidInstant { detail } => write!(f, "invalid instant: {detail}"),
            MemoryError::NamespacePathReadOnly { path } => {
                write!(f, "{path} is in the read-only code domain")
            }
            MemoryError::LiveUnreachable { node_id } => {
                write!(f, "the server of {node_id} is unreachable")
            }
            MemoryError::LiveInvokeDenied { node_id, tool_name } => {
                write!(f, "{node_id}:{tool_name} is not read-only and was not confirmed")
            }
        }
    }
}

impl std::error::Error for MemoryError {}

impl From<crate::fsrs::FsrsError> for MemoryError {
    fn from(error: crate::fsrs::FsrsError) -> Self {
        MemoryError::InvalidArgument {
            field: "fsrs".to_string(),
            reason: error.to_string(),
        }
    }
}

impl From<TimeError> for MemoryError {
    fn from(error: TimeError) -> Self {
        MemoryError::InvalidInstant {
            detail: error.to_string(),
        }
    }
}

impl From<context_engine::BudgetError> for MemoryError {
    fn from(error: context_engine::BudgetError) -> Self {
        match error {
            context_engine::BudgetError::InsufficientContextBudget { c_usable } => {
                MemoryError::InsufficientContextBudget {
                    available: u32::try_from(c_usable).unwrap_or(0),
                    floor: context_engine::B_FLOOR,
                }
            }
            context_engine::BudgetError::ContextBudgetExceeded { limit, requested } => {
                MemoryError::ContextBudgetExceeded {
                    requested,
                    remaining: limit,
                }
            }
            context_engine::BudgetError::InvalidArgument { field, reason } => {
                MemoryError::InvalidArgument {
                    field: field.to_string(),
                    reason,
                }
            }
        }
    }
}

/// Result alias.
pub type Result<T> = std::result::Result<T, MemoryError>;

// ---------------------------------------------------------------------------
// Phase 8 gap closure: MAPI-26..28 (context, list, stats)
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

/// `memory.list` request: live records, optionally per store, cursor-paged.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListMemoryQuery {
    /// Stores to list; empty means all stores.
    pub kinds: Vec<MemoryKind>,
    /// Cursor page.
    pub page: PageRequest,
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

/// `memory.stats` request (empty payload).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemoryStats;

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

/// `namespace.remove` request (ADR-080).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamespaceRemove {
    /// The resource to remove.
    pub resource: NamespaceRef,
    /// CAS precondition: must match the resource's etag when present.
    pub expected_etag: Option<String>,
}

// ---------------------------------------------------------------------------
// Phase 10: live context domain (ADR-081)
// ---------------------------------------------------------------------------

/// Transport to an external live MCP server (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveTransport {
    /// Standard input/output.
    Stdio,
    /// HTTP.
    Http,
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

/// `live.sync` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSync {
    /// Node whose catalog to re-sync.
    pub node_id: String,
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

/// `live.find` request (ADR-081).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveFind {
    /// Query terms.
    pub query: String,
    /// Maximum matches, `1..=200`.
    pub limit: u32,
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

/// A peer grant's permission (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerPermission {
    /// Read access to the shared path.
    Read,
    /// Read and write access.
    ReadWrite,
}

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

/// A grant's lifecycle state (ADR-097).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PeerGrantState {
    /// In force.
    Active,
    /// Revoked.
    Revoked,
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

/// The detected format of an imported history file (ADR-098).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryFormat {
    /// A Claude-Code style file: a JSON array of `{role, content}` objects.
    ClaudeCode,
    /// Plain JSONL: one JSON object per line, each a turn.
    GenericJsonl,
    /// A JSON document: an array of turn objects or a single turn object.
    Json,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_kind_wire_form_is_lowercase_per_section_34() {
        assert_eq!(
            serde_json::to_string(&MemoryKind::Episodic).unwrap(),
            "\"episodic\""
        );
        assert_eq!(
            serde_json::to_string(&WorkingState::Paged).unwrap(),
            "\"paged\""
        );
        assert_eq!(
            serde_json::to_string(&EpisodeState::Tombstoned).unwrap(),
            "\"tombstoned\""
        );
        assert_eq!(
            serde_json::to_string(&AgentStatus::TimedOut).unwrap(),
            "\"timed_out\""
        );
        assert_eq!(
            serde_json::to_string(&PagingStatus::PagedOut).unwrap(),
            "\"paged_out\""
        );
    }

    #[test]
    fn agent_status_reports_terminal_states() {
        for status in [
            AgentStatus::Completed,
            AgentStatus::Partial,
            AgentStatus::Failed,
            AgentStatus::Cancelled,
            AgentStatus::TimedOut,
        ] {
            assert!(status.is_terminal(), "{}", status.as_str());
        }
        for status in [
            AgentStatus::Starting,
            AgentStatus::Running,
            AgentStatus::Waiting,
            AgentStatus::Folding,
            AgentStatus::Sealed,
            AgentStatus::CleanupEligible,
        ] {
            assert!(!status.is_terminal(), "{}", status.as_str());
        }
    }

    #[test]
    fn trust_validation_rejects_out_of_range_columns() {
        assert!(Trust::default().validate().is_ok());
        let bad = Trust {
            source: 1.5,
            ..Trust::default()
        };
        assert_eq!(bad.validate().unwrap_err().code(), "INVALID_ARGUMENT");
        let nan = Trust {
            agent: f64::NAN,
            ..Trust::default()
        };
        assert!(nan.validate().is_err());
        assert!((Trust::default().rank() - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn evidence_requires_id_and_bounded_confidence() {
        let good = Evidence {
            evidence_id: "e1".into(),
            source_ref: "artifact:sha256:aa".into(),
            confidence: 0.8,
            source_group: "doc-a".into(),
        };
        assert!(good.validate().is_ok());
        let mut bad = good.clone();
        bad.evidence_id = "  ".into();
        assert!(bad.validate().is_err());
        let mut bad = good;
        bad.confidence = 1.1;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn page_of_paginates_and_reports_the_next_cursor() {
        let request = PageRequest::new(2);
        let page = Page::of(vec![1, 2, 3], &request).unwrap();
        assert_eq!(page.items, vec![1, 2]);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
        let second = Page::of(
            vec![1, 2, 3],
            &PageRequest {
                cursor: Some("2".into()),
                limit: 2,
            },
        )
        .unwrap();
        assert_eq!(second.items, vec![3]);
        assert_eq!(second.next_cursor, None);
        assert_eq!(
            Page::of(
                vec![1],
                &PageRequest {
                    cursor: Some("9".into()),
                    limit: 2
                }
            )
            .unwrap_err()
            .code(),
            "CURSOR_EXPIRED"
        );
        assert_eq!(
            Page::of(vec![1], &PageRequest::new(0)).unwrap_err().code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn error_codes_match_the_registry() {
        assert_eq!(
            MemoryError::DeletionBlocked {
                reason: "hold".into()
            }
            .code(),
            "DELETION_BLOCKED"
        );
        assert_eq!(
            MemoryError::CapabilityUnavailable {
                capability: "memory.consolidate".into()
            }
            .code(),
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            MemoryError::StateConflict {
                resource: "fact".into(),
                state: "verified".into(),
                operation: "verify".into()
            }
            .code(),
            "LINK_STATE_CONFLICT"
        );
        assert!(MemoryError::SourceUnavailable {
            reference: "page:1".into()
        }
        .retryable());
        assert!(!MemoryError::EtagMismatch {
            expected: "a".into(),
            actual: "b".into()
        }
        .retryable());
    }

    #[test]
    fn memory_patch_detects_emptiness_and_validates_bounds() {
        assert!(MemoryPatch::default().is_empty());
        let patch = MemoryPatch {
            summary: Some("s".into()),
            ..MemoryPatch::default()
        };
        assert!(!patch.is_empty());
        assert!(patch.validate().is_ok());
        let bad = MemoryPatch {
            importance_score: Some(-0.1),
            ..MemoryPatch::default()
        };
        assert_eq!(bad.validate().unwrap_err().code(), "INVALID_ARGUMENT");
    }
}
