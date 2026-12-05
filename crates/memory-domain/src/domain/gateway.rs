//! Gateway domain types (Phase 12 S01, ADR-101).
//!
//! The upstream registry: named upstream model providers that the gateway
//! (Phase 12 S02) routes requests through. An upstream's API key is
//! encrypted at rest (INV-18) and is never rendered in a view or a log
//! (log hygiene); the view reports only `has_api_key`. `gateway.upstream_test`
//! probes `base_url` and classifies the outcome as `ok` / `unreachable` /
//! `auth_failed` with the observed latency. `gateway.upstream_import_vlm`
//! exports the S11-S01 model-port environment configuration
//! (`UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL`) as one
//! upstream (the OpenViking `import-vlm` semantics).

use serde::{Deserialize, Serialize};

/// `gateway.upstream_create` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamCreate {
    /// Stable identifier, unique within (tenant, project).
    pub identifier: String,
    /// The upstream's base URL (e.g. an OpenAI-compatible root).
    pub base_url: String,
    /// The API key; encrypted at rest, never rendered (INV-18).
    pub api_key: Option<String>,
    /// Model aliases this upstream serves.
    pub model_aliases: Vec<String>,
    /// Capability tags (e.g. `chat`, `embeddings`, `vlm`).
    pub capability_tags: Vec<String>,
}

/// `gateway.upstream_create` response (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamCreateReceipt {
    /// The upstream (the API key is never rendered).
    pub upstream: UpstreamView,
    /// Whether the call created it or was an idempotent no-op.
    pub created: bool,
}

/// `gateway.upstream_list` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpstreamList {}

/// `gateway.upstream_list` response (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamListResult {
    /// The upstreams, sorted by identifier.
    pub upstreams: Vec<UpstreamView>,
}

/// `gateway.upstream_get` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamGet {
    /// The upstream to fetch.
    pub identifier: String,
}

/// `gateway.upstream_test` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamTest {
    /// The upstream to probe.
    pub identifier: String,
    /// An optional model alias to include in the probe.
    pub model: Option<String>,
}

/// `gateway.upstream_update` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamUpdate {
    /// The upstream to update.
    pub identifier: String,
    /// A new base URL.
    pub base_url: Option<String>,
    /// A new API key (encrypted at rest).
    pub api_key: Option<String>,
    /// New model aliases.
    pub model_aliases: Option<Vec<String>>,
    /// New capability tags.
    pub capability_tags: Option<Vec<String>>,
}

/// `gateway.upstream_delete` request (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamDelete {
    /// The upstream to delete.
    pub identifier: String,
}

/// `gateway.upstream_delete` response (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamDeleteReceipt {
    /// Whether this call deleted it or was an idempotent no-op (already
    /// deleted).
    pub deleted: bool,
}

/// `gateway.upstream_update` response (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamUpdateReceipt {
    /// The upstream after the update (the API key is never rendered).
    pub upstream: UpstreamView,
}

/// `gateway.upstream_import_vlm` request (ADR-101): the S11-S01 model-port
/// environment configuration is exported under `identifier`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamImportVlm {
    /// The identifier of the imported upstream.
    pub identifier: String,
}

/// The probe classification (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpstreamTestOutcome {
    /// The base URL answered and the credential was accepted (or no
    /// credential is required).
    Ok,
    /// The base URL did not answer (connection refused / timeout).
    Unreachable,
    /// The base URL answered but rejected the credential (401/403).
    AuthFailed,
}

/// `gateway.upstream_test` response (ADR-101).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamTestResult {
    /// The classification.
    pub outcome: UpstreamTestOutcome,
    /// The observed probe latency in milliseconds.
    pub latency_ms: u64,
    /// When the probe ran (RFC3339).
    pub checked_at: String,
}

/// The wire view of an upstream (ADR-101): the API key is never rendered,
/// only whether one is set (log hygiene, INV-18).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamView {
    /// The stable identifier.
    pub identifier: String,
    /// The base URL.
    pub base_url: String,
    /// The model aliases.
    pub model_aliases: Vec<String>,
    /// The capability tags.
    pub capability_tags: Vec<String>,
    /// Whether an API key is set (the key itself is never rendered).
    pub has_api_key: bool,
    /// When the upstream was created (RFC3339).
    pub created_at: String,
    /// When the upstream was last updated (RFC3339).
    pub updated_at: String,
    /// The most recent probe, if one ran.
    pub last_test: Option<UpstreamTestResult>,
}

// ---------------------------------------------------------------------------
// Context profiles (Phase 12 S02, ADR-102)
// ---------------------------------------------------------------------------

/// `gateway.profile_upsert` request (ADR-102). A context profile is a
/// named routing policy: the capability tags select the upstream, the
/// fallback chain orders its successors, the token budget is a
/// per-request hard cap (never auto-escalated, never silently
/// downgraded) and the timeout bounds each hop.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileUpsert {
    /// Stable identifier, unique within (tenant, project).
    pub identifier: String,
    /// The capability tags this profile serves (e.g. `chat`, `vlm`).
    pub capability_tags: Vec<String>,
    /// The selected upstream's identifier (must be registered).
    pub primary_upstream: String,
    /// The ordered fallback upstreams (must be registered; the primary
    /// may not appear here; no duplicates - the chain must be cycle-free).
    pub fallback_chain: Vec<String>,
    /// The per-request token budget (a hard cap; must be > 0).
    pub token_budget: u64,
    /// The per-hop timeout in seconds (must be > 0).
    pub timeout_seconds: u64,
}

/// `gateway.profile_upsert` response (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileUpsertReceipt {
    /// The profile.
    pub profile: ProfileView,
    /// Whether the call created it or was an idempotent no-op.
    pub created: bool,
}

/// `gateway.profile_list` request (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileList {}

/// `gateway.profile_list` response (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileListResult {
    /// The profiles, sorted by identifier.
    pub profiles: Vec<ProfileView>,
}

/// `gateway.profile_get` request (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileGet {
    /// The profile to fetch.
    pub identifier: String,
}

/// `gateway.profile_get` response (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileGetResult {
    /// The profile.
    pub profile: ProfileView,
}

/// `gateway.profile_delete` request (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDelete {
    /// The profile to delete.
    pub identifier: String,
}

/// `gateway.profile_delete` response (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDeleteReceipt {
    /// Whether this call deleted it or was an idempotent no-op (already
    /// deleted).
    pub deleted: bool,
}

/// `gateway.overview` request (ADR-102): the read-only merge of the
/// OpenViking access / guides / overview semantics.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverviewRequest {}

/// The per-upstream usage summary of `gateway.overview` (ADR-102): the
/// S04 data plane feeds it; until then the counters are honest zeros.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamUsage {
    /// The upstream's identifier.
    pub upstream: String,
    /// The routed request count.
    pub requests: u64,
    /// The failed request count (unreachable / budget / timeout).
    pub failures: u64,
    /// The 50th percentile latency in milliseconds.
    pub p50_ms: u64,
    /// The 95th percentile latency in milliseconds.
    pub p95_ms: u64,
    /// The 99th percentile latency in milliseconds.
    pub p99_ms: u64,
}

/// `gateway.overview` response (ADR-102): the caller's permissions, the
/// deployment warnings (fail-closed naming, INV-06) and the per-upstream
/// usage summary.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverviewResult {
    /// The caller's scopes.
    pub caller_permissions: Vec<String>,
    /// The deployment warnings; each names what is missing (fail-closed,
    /// INV-06): no upstream, no profile, the encryption backend off.
    pub deployment_warnings: Vec<String>,
    /// The per-upstream usage summary (honest zeros until the S04 data
    /// plane feeds it).
    pub usage: Vec<UpstreamUsage>,
}

/// The wire view of a context profile (ADR-102).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileView {
    /// The stable identifier.
    pub identifier: String,
    /// The capability tags this profile serves.
    pub capability_tags: Vec<String>,
    /// The selected upstream's identifier.
    pub primary_upstream: String,
    /// The ordered fallback upstreams.
    pub fallback_chain: Vec<String>,
    /// The per-request token budget (hard cap).
    pub token_budget: u64,
    /// The per-hop timeout in seconds.
    pub timeout_seconds: u64,
    /// When the profile was created (RFC3339).
    pub created_at: String,
    /// When the profile was last updated (RFC3339).
    pub updated_at: String,
}

/// The budget/timeout policy decision of the executor (ADR-102): the S04
/// data plane checks a request against it before routing.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetDecision {
    /// The request is within budget and may be routed.
    Allow,
    /// The request exceeds the budget and is hard-refused: never
    /// auto-escalated, never silently downgraded.
    Refuse,
}
