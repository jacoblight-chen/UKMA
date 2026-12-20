//! P4/P5 wire shapes (W-1.2 contract batch; implementations land in P4/P5).
//!
//! Split out of `core.rs` to keep each domain module under the 2,000-line
//! architecture ceiling (`tests/architecture.rs`, plan §P4c).

use super::*;

/// `memory.code_link` request: link a memory to a code symbol via a
/// TraceLink projection (ADR-INT-004, U1).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryCodeLink {
    /// The memory record reference.
    pub memory_ref: String,
    /// The code symbol reference.
    pub code_ref: String,
    /// The link kind.
    pub kind: MemoryCodeLinkKind,
    /// The link confidence on `[0,1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

/// The kind of a memory code link.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryCodeLinkKind {
    /// The memory implements the code.
    Implements,
    /// The memory references the code.
    References,
}

/// `memory.code_unlink` request: remove a memory-code link.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCodeUnlink {
    /// The link to remove.
    pub link_id: String,
    /// The removal reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `memory.code_link` / `memory.code_unlink` response: link acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkAck {
    /// The link id.
    pub link_id: String,
    /// The link state.
    pub state: LinkState,
}

/// The state of a link acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// Proposed (TAPI-01).
    Proposed,
    /// Validated.
    Validated,
    /// Accepted.
    Accepted,
    /// Rejected.
    Rejected,
    /// Stale.
    Stale,
    /// Revoked.
    Revoked,
}

/// `gateway.compact` request: compact gateway session context.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayCompact {
    /// The gateway session reference.
    pub session_ref: String,
    /// The compaction threshold (fraction of the window).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// The context window (tokens).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

/// `gateway.compact` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayCompactResult {
    /// The gateway session reference.
    pub session_ref: String,
    /// Whether the context was compacted.
    pub compacted: bool,
    /// Tokens before compaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_before: Option<u64>,
    /// Tokens after compaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_after: Option<u64>,
}

/// `gateway.replay` request: replay gateway session turns.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayReplay {
    /// The gateway session reference.
    pub session_ref: String,
    /// The first turn to replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_turn: Option<u64>,
    /// The last turn to replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_turn: Option<u64>,
}

/// `gateway.replay` response: replayed gateway events.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayReplayResult {
    /// The replayed event payloads.
    pub events: Vec<String>,
    /// `events.len()`.
    pub count: u64,
}

/// `gateway.save` request: save gateway session state.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewaySave {
    /// The gateway session reference.
    pub session_ref: String,
    /// The content to save.
    pub content: String,
}

/// `gateway.save` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewaySaveResult {
    /// The gateway session reference.
    pub session_ref: String,
    /// Whether the state was saved.
    pub saved: bool,
}

/// The gateway recall policy mode (U10).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GatewayRecallMode {
    /// Exact task identity (no fallback).
    ExactIdentity,
    /// Relevance with a threshold.
    Relevance,
    /// Recall disabled.
    Off,
}

/// `gateway.recall_policy_set` request: set the gateway recall policy.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayRecallPolicySet {
    /// The recall mode.
    pub mode: GatewayRecallMode,
    /// The recall budget (tokens).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
}

/// `gateway.recall_policy_set` response: gateway policy acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayPolicyAck {
    /// The recall mode.
    pub mode: GatewayRecallMode,
    /// The policy version.
    pub version: u64,
}

/// The host an agent-log ingestion adapter reads from (ADR-INT-010).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestHost {
    /// The Claude Code host.
    ClaudeCode,
    /// The Codex host.
    Codex,
    /// The Cursor host.
    Cursor,
    /// The Hermes host.
    Hermes,
    /// The Mimo host.
    Mimo,
    /// The OpenClaw host.
    Openclaw,
    /// The Opencode host.
    Opencode,
    /// The Workbuddy host.
    Workbuddy,
}

/// The cursor base a log source resumes from (ADR-INT-010).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorBase {
    /// A JSONL byte-offset cursor.
    JsonlByteOffset,
    /// A SQLite `(time, id)` cursor (read-only).
    SqliteTimeId,
}

/// `hooks.ingest_source` request: ingest a host log source (ADR-INT-010).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookIngestSource {
    /// The host adapter to read.
    pub host: IngestHost,
    /// The log source reference.
    pub source_ref: String,
    /// The cursor base the source resumes from.
    pub cursor_base: CursorBase,
    /// The cursor to resume from (opaque, base-dependent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// The per-batch read limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_limit: Option<u64>,
}

/// `hooks.ingest_source` response: host log ingestion result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookIngestSourceResult {
    /// The log source reference.
    pub source_ref: String,
    /// Whether any event was ingested.
    pub ingested: bool,
    /// The events read in this batch.
    pub read_count: u64,
    /// The cursor to resume from next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_cursor: Option<String>,
}

/// `mcp_tool.register` request: register an MCP tool (ADR-INT-008 track C).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolRegister {
    /// The tool name.
    pub name: String,
    /// The tool description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The declared capabilities.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// `mcp_tool.register` / `mcp_tool.unregister` response: registry
/// acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolAck {
    /// The tool reference.
    pub tool_ref: String,
    /// Whether the tool is registered.
    pub registered: bool,
}

/// `mcp_tool.find` request: find MCP tools.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpToolFind {
    /// The search query.
    pub query: Option<String>,
    /// The filter expression.
    pub filter: Option<String>,
}

/// `mcp_tool.find` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolFindResult {
    /// The matching tool references.
    pub tools: Vec<String>,
    /// `tools.len()`.
    pub count: u64,
}

/// `mcp_tool.invoke` request: invoke a registered MCP tool.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolInvoke {
    /// The tool to invoke.
    pub tool_ref: String,
    /// The invocation arguments.
    #[serde(default)]
    pub args: serde_json::Value,
}

/// `mcp_tool.invoke` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolInvokeResult {
    /// The invoked tool reference.
    pub tool_ref: String,
    /// The invocation result payload.
    #[serde(default)]
    pub result: serde_json::Value,
    /// Whether the invocation succeeded.
    pub ok: bool,
}

/// `mcp_tool.unregister` request: unregister an MCP tool.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolUnregister {
    /// The tool to unregister.
    pub tool_ref: String,
    /// The removal reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `skill.create` request: create a skill definition (TC2, ADR-INT-008).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCreate {
    /// The skill name.
    pub name: String,
    /// The skill description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The skill body (SKILL.md).
    pub body: String,
    /// The initial version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
}

/// `skill.create` / `skill.update` / `skill.remove` response: lifecycle
/// acknowledgement.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAck {
    /// The skill reference.
    pub skill_ref: String,
    /// The resulting version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
}

/// `skill.update` request: update a skill definition.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillUpdate {
    /// The skill to update.
    pub skill_ref: String,
    /// The new skill body.
    pub body: String,
    /// The new version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
}

/// `skill.remove` request: remove a skill definition.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRemove {
    /// The skill to remove.
    pub skill_ref: String,
    /// The removal reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `skill.read` request: read a skill.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRead {
    /// The skill to read.
    pub skill_ref: String,
}

/// `skill.read` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillReadResult {
    /// The skill reference.
    pub skill_ref: String,
    /// The skill name.
    pub name: String,
    /// The skill body.
    pub body: String,
    /// The skill version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
}

/// `skill.list` request: list skills.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillList {
    /// The filter expression.
    pub filter: Option<String>,
}

/// `skill.list` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillListResult {
    /// The skill references.
    pub skills: Vec<String>,
    /// `skills.len()`.
    pub count: u64,
}

/// `system.run_tool` request: run a tool one-shot. The `graph_only` flag
/// restricts the read to the graph projection (embeddings skipped).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunTool {
    /// The tool to run.
    pub tool_ref: String,
    /// The tool arguments.
    #[serde(default)]
    pub args: serde_json::Value,
    /// Restrict the read to the graph projection.
    #[serde(default)]
    pub graph_only: bool,
}

/// `system.run_tool` response: one-shot tool run result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunToolResult {
    /// The tool that ran.
    pub tool_ref: String,
    /// Whether the run succeeded.
    pub ok: bool,
    /// The run result payload.
    #[serde(default)]
    pub result: serde_json::Value,
    /// Wall-clock duration (milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// The output form a compile run produces (the skill determines it).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompileOutputMode {
    /// An LLM wiki.
    LlmWiki,
    /// A knowledge graph.
    KnowledgeGraph,
    /// A daily report.
    DailyReport,
    /// A distillation.
    Distillation,
}

/// The status of a compile job.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompileJobStatus {
    /// Submitted.
    Submitted,
    /// Running.
    Running,
    /// Completed.
    Completed,
    /// Failed.
    Failed,
}

/// `compile.compile` request: LLM-layer skill-driven compilation
/// (map/shuffle/reduce/finalize, best-effort; C4 hash-conditional write).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compile {
    /// The skill driving the output form.
    pub skill_ref: String,
    /// The source content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The output mode.
    pub output_mode: CompileOutputMode,
    /// Hash-conditional write (skip the write when the hash is unchanged).
    #[serde(default)]
    pub hash_conditional: bool,
}

/// `compile.compile` response: skill-driven compilation job result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompileResult {
    /// The job reference.
    pub job_ref: String,
    /// The job status.
    pub status: CompileJobStatus,
    /// The output artifact reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_artifact: Option<String>,
    /// The content hash (hash-conditional write key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Wall-clock duration (milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Warnings raised during the compile.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// The consolidation strategy (in-place memory compile).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsolidationStrategy {
    /// Merge duplicates.
    MergeDuplicates,
    /// Fold redundant entries.
    FoldRedundant,
    /// Discard stale entries.
    DiscardStale,
}

/// `compile.memory_consolidate` request: in-place memory consolidation.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileMemoryConsolidate {
    /// The consolidation scope.
    pub scope: String,
    /// The strategy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<ConsolidationStrategy>,
    /// In-place mode (no queue re-throw; the audit is preserved).
    #[serde(default)]
    pub in_place: bool,
}

/// `compile.memory_consolidate` response: in-place consolidation result.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileMemoryConsolidateResult {
    /// Entries affected.
    pub affected: u64,
    /// Entries merged.
    #[serde(default)]
    pub merged: u64,
    /// Entries discarded.
    #[serde(default)]
    pub discarded: u64,
    /// Warnings raised during the consolidation.
    #[serde(default)]
    pub warnings: Vec<String>,
}

// -- Gap-filling batch (cross-project agent coverage, 2026-12-17) -----------

/// `namespace.read` (CAPI-59): read one or more namespace nodes by URI
/// (a read projection, `namespace:read`-gated; 1..=64 URIs per call).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceReadQuery {
    /// The `ukma://` URIs to read.
    pub uris: Vec<String>,
}

/// One node read by `namespace.read` (CAPI-59). The content body lives
/// behind the `content_ref` (the ADR-080 design); the read returns the
/// node's identity, revision, and attributes.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceReadItem {
    /// The queried URI.
    pub uri: String,
    /// Domain segment (`memory`, `session`, `skill`, `rule`, `document`,
    /// `live`).
    pub domain: String,
    /// Entity inside the domain.
    pub entity_id: String,
    /// Artifact ref of the content (the body lives behind it).
    pub content_ref: String,
    /// Whether the node is a directory.
    pub is_collection: bool,
    /// Content revision observed by the reader.
    pub revision: String,
    /// Etag observed by the reader.
    pub etag: String,
    /// The resource's attributes (ADR-109).
    pub attrs: std::collections::BTreeMap<String, String>,
}

/// `namespace.read` response: the nodes read, in query order.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceReadResult {
    /// The nodes, in query order (an absent node is a named `NOT_FOUND`,
    /// not a skipped entry).
    pub items: Vec<NamespaceReadItem>,
}

/// The handover note recorded when the gateway context window is reset
/// (CAPI-60; the previous window's context is handed over, never lost
/// silently).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverNote {
    /// Why the context was reset.
    pub reason: String,
    /// Free-form handover notes.
    #[serde(default)]
    pub notes: Vec<String>,
    /// The next steps for the new context.
    #[serde(default)]
    pub next_steps: Vec<String>,
}

/// `gateway.new_context` (CAPI-60): reset the gateway context window and
/// record a handover note (an `update`; `gateway:write`,
/// `expected_etag`, idempotency required).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayNewContext {
    /// The handover note to record.
    pub handover: HandoverNote,
    /// The new context window (tokens); absent keeps the current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
}

/// `gateway.new_context` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayNewContextResult {
    /// The context window after the reset.
    pub window: u32,
    /// The window before the reset (absent when the window is set for
    /// the first time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_window: Option<u32>,
    /// Whether a handover note was recorded.
    pub handover_recorded: bool,
    /// The etag after the write.
    pub etag: String,
}

/// `gateway.context_remaining` (CAPI-61): the remaining context budget
/// (a read; empty input).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GatewayContextRemainingRequest {}

/// `gateway.context_remaining` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayContextRemaining {
    /// The configured context window (absent when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
    /// Estimated tokens in use (honest zero until a data plane feeds it).
    pub estimated_used_tokens: u64,
    /// Estimated tokens remaining (window - used; the window when unset).
    pub estimated_remaining_tokens: u64,
    /// User turns in the current context.
    pub user_message_count: u64,
    /// Seconds since the last user turn (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_seconds_ago: Option<u64>,
}

// -- kanban (W-1.4 Class-B, clean-room: the wire shapes of the five kanban
//    operations; the state machine lives in `ukma-mcp::handlers::kanban`) --

/// A card status (the columns of the board).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KanbanStatus {
    /// The card is open for claim.
    Open,
    /// The card is claimed (an owner is set).
    InProgress,
    /// The card awaits the user (Questions written, owner cleared).
    NeedsUser,
    /// The card is blocked.
    Blocked,
    /// The card is done (folded into the archive).
    Done,
    /// The card is cancelled (folded into the archive).
    Cancelled,
}

/// A card state transition (the closed verb set).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KanbanTransition {
    /// Claim the card (an owner is set).
    Claim,
    /// Hand the card back (owner cleared).
    Handoff,
    /// Mark the card as awaiting the user.
    NeedsUser,
    /// Mark the card as blocked.
    Blocked,
    /// Close the card (every Goal item checked, with evidence).
    Done,
    /// Cancel the card (folded into the archive).
    Cancelled,
}

/// One done-criterion checkbox of the `Goal` section.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanGoalItem {
    /// The criterion text.
    pub text: String,
    /// Whether the criterion is checked.
    pub done: bool,
}

/// One append-only archive entry (the fold record).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanArchiveEntry {
    /// The RFC 3339 instant of the fold.
    pub updated: String,
    /// The agent that folded the card.
    pub agent: String,
    /// The status before the fold.
    pub from: KanbanStatus,
    /// The status after the fold (`done` / `cancelled`).
    pub to: KanbanStatus,
    /// The fold note (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The card header fields.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardFrontmatter {
    /// The card id (the board-local slug).
    pub id: String,
    /// The one-line card title.
    pub title: String,
    /// The card status.
    pub status: KanbanStatus,
    /// The claim owner (absent when unclaimed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The board id the card lives on.
    pub board: String,
    /// The RFC 3339 instant of the last write.
    pub updated: String,
}

/// The card body sections (fixed order).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardSections {
    /// The done criteria (the `Goal` section).
    pub goal: Vec<KanbanGoalItem>,
    /// The context a cold reader needs (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// The recorded decisions.
    pub decisions: Vec<String>,
    /// The progress notes.
    pub progress: Vec<String>,
    /// The next actions.
    pub next: Vec<String>,
    /// The open questions.
    pub questions: Vec<String>,
    /// The log (capped to the ten most recent entries).
    pub log: Vec<String>,
}

/// A card: frontmatter + body sections + the append-only archive.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardView {
    /// The card header.
    pub frontmatter: KanbanCardFrontmatter,
    /// The card body sections.
    pub sections: KanbanCardSections,
    /// Whether the card was folded into the archive.
    pub archived: bool,
    /// The append-only archive (the fold records).
    pub archive: Vec<KanbanArchiveEntry>,
}

/// The per-card projection of a board.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardSummary {
    /// The card id (the board-local slug).
    pub card_id: String,
    /// The one-line card title.
    pub title: String,
    /// The card status.
    pub status: KanbanStatus,
    /// The claim owner (absent when unclaimed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// `kanban.board_create` request (KANBAN-01).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanBoardCreateRequest {
    /// The board id (the work isolation unit).
    pub board_id: String,
}

/// `kanban.board_create` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanBoardCreateResult {
    /// The board id.
    pub board_id: String,
    /// The number of cards on the board after the create.
    pub card_count: u64,
}

/// `kanban.board_list` request (KANBAN-02; a read; empty input).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KanbanBoardListRequest {}

/// One board in the `kanban.board_list` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanBoardEntry {
    /// The board id.
    pub board_id: String,
    /// The per-card projections.
    pub cards: Vec<KanbanCardSummary>,
}

/// `kanban.board_list` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanBoardListResult {
    /// The boards.
    pub boards: Vec<KanbanBoardEntry>,
}

/// `kanban.card_create` request (KANBAN-03).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardCreateRequest {
    /// The board id.
    pub board_id: String,
    /// The card id (the board-local slug).
    pub card_id: String,
    /// The one-line card title.
    pub title: String,
    /// The initial done criteria (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Vec<String>>,
}

/// `kanban.card_create` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardCreateResult {
    /// The board id.
    pub board_id: String,
    /// The card id.
    pub card_id: String,
    /// The card status after the create (`open`).
    pub status: KanbanStatus,
}

/// `kanban.card_get` request (KANBAN-04).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardGetRequest {
    /// The board id.
    pub board_id: String,
    /// The card id.
    pub card_id: String,
}

/// `kanban.card_get` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardGetResult {
    /// The board id.
    pub board_id: String,
    /// The card id.
    pub card_id: String,
    /// The card (frontmatter + sections + archive).
    pub card: KanbanCardView,
    /// The card's etag — the guard value for `kanban.card_transition`'s
    /// `expected_etag` (optimistic concurrency; a stale etag is refused
    /// with `ETAG_MISMATCH`).
    pub etag: String,
}

/// `kanban.card_transition` request (KANBAN-05).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardTransitionRequest {
    /// The board id.
    pub board_id: String,
    /// The card id.
    pub card_id: String,
    /// The transition verb (the closed set).
    pub transition: KanbanTransition,
    /// The claiming agent (`claim` requires it; absent otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The questions to write (`needs_user` requires them; absent otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub questions: Option<Vec<String>>,
    /// The transition note (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `kanban.card_transition` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanCardTransitionResult {
    /// The board id.
    pub board_id: String,
    /// The card id.
    pub card_id: String,
    /// The card status after the transition.
    pub status: KanbanStatus,
    /// The claim owner (absent when unclaimed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The RFC 3339 instant of the write.
    pub updated: String,
}
