//! Core domain enums, value types and the shared `MemoryError`/`Result`.

use super::*;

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

/// Context level (L0/L1/L2) for the layered context contract (tripstream
/// C1, ADR-090; a clean-room design port of the upstream
/// `ContextLevel` ABSTRACT=0 / OVERVIEW=1 / DETAIL=2, UKMA names per D4).
///
/// **Wire-identity invariant:** this type is defined identically in
/// both `memory-domain` and `document-intelligence`; the wire
/// generator's definition-dedup check fails the build when the two
/// diverge.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextLevel {
    /// L0: a single line (an abstract, at most 200 chars).
    Abstract,
    /// L1: a bounded overview paragraph (at most 1000 chars).
    Overview,
    /// L2: the full content (detail).
    Detail,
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
    /// A gateway upstream (or its credential material) is unavailable
    /// (Phase 12 S01, ADR-101): the configuration is missing, the probe
    /// could not run, or the encryption backend is off. Fail-closed
    /// (INV-06/INV-18): the absence is named, never silently degraded.
    GatewayUnavailable {
        /// What is unavailable, named explicitly.
        detail: String,
    },
    /// A per-request token budget was exceeded (Phase 12 S02, ADR-102):
    /// the request is hard-refused, never auto-escalated and never
    /// silently downgraded.
    BudgetExceeded {
        /// The budget that was exceeded, named explicitly.
        detail: String,
    },
    /// `UPSTREAM_UNREACHABLE`: the selected upstream could not be reached
    /// (connect / timeout) on a gateway proxy call (Phase 12 ADR-104).
    UpstreamUnreachable {
        /// The unreachable chain, named explicitly.
        detail: String,
    },
    /// `SNAPSHOT_RESTORE_INCOMPLETE`: a snapshot restore could not complete
    /// (S05, ADR-106, fail-closed) because one or more URIs pinned by the
    /// snapshot were unavailable, so the restore was aborted and no partial
    /// state was applied (INV-19).
    SnapshotRestoreIncomplete {
        /// The unavailable URIs, named explicitly.
        detail: String,
    },
    /// A metadata key used the reserved `ukma.*` prefix — owned by the
    /// deployment (Phase 12, ADR-108/ADR-109). A schema violation, not a
    /// content judgement (maps to `INVALID_SCHEMA`).
    ReservedPrefix {
        /// The offending key.
        key: String,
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
            MemoryError::GatewayUnavailable { .. } => "GATEWAY_UNAVAILABLE",
            MemoryError::BudgetExceeded { .. } => "BUDGET_EXCEEDED",
            MemoryError::UpstreamUnreachable { .. } => "UPSTREAM_UNREACHABLE",
            MemoryError::SnapshotRestoreIncomplete { .. } => "SNAPSHOT_RESTORE_INCOMPLETE",
            MemoryError::ReservedPrefix { .. } => "INVALID_SCHEMA",
        }
    }

    /// Whether retrying the same request may succeed.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            MemoryError::SourceUnavailable { .. }
                | MemoryError::ResourceExhausted { .. }
                | MemoryError::ResourceLimit { .. }
                | MemoryError::GatewayUnavailable { .. }
                | MemoryError::UpstreamUnreachable { .. }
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
                // The fields carry whatever the denial compared — a
                // tenant/project pair or a session/agent identity — so the
                // message must not claim both are "scopes".
                write!(f, "cross-scope denial: requested `{requested}`, actual `{actual}`")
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
            MemoryError::GatewayUnavailable { detail } => {
                write!(f, "gateway is unavailable: {detail}")
            }
            MemoryError::BudgetExceeded { detail } => write!(f, "budget exceeded: {detail}"),
            MemoryError::UpstreamUnreachable { detail } => {
                write!(f, "upstream unreachable: {detail}")
            }
            MemoryError::SnapshotRestoreIncomplete { detail } => {
                write!(f, "snapshot restore could not complete: {detail}")
            }
            MemoryError::ReservedPrefix { key } => {
                write!(f, "the reserved prefix `ukma.*` is deployment-owned: {key}")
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
