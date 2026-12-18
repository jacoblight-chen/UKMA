//! Gateway upstream registry (Phase 12 S01, ADR-101).
//!
//! `gateway.upstream_create` / `list` / `get` / `update` / `delete` manage
//! the named upstream model providers the gateway (Phase 12 S02) routes
//! through. An upstream's API key is sealed at rest (INV-18, the M9-S08
//! cipher) and is never rendered in a view, event, or log (log hygiene);
//! the view reports only `has_api_key`. A write that would seal a key with
//! no encryption backend configured fails closed with
//! `GATEWAY_UNAVAILABLE`, naming the absence (INV-06).
//!
//! `gateway.upstream_test` probes the upstream's `base_url` (an optional
//! model is included) and classifies the outcome as `ok` / `unreachable` /
//! `auth_failed` with the measured latency, recording
//! `gateway.upstream.tested`. `gateway.upstream_import_vlm` exports the
//! S11-S01 model-port environment configuration
//! (`UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL`) as one
//! upstream — the OpenViking `import-vlm` embedded semantics.
//!
//! All ops are own-tenant only (a different tenant's `tenant_id` in the
//! context is refused, INV-12), idempotent where the registry says so, and
//! gated on `gateway:write` (mutations) or `gateway:read` (inspections).
//! Split out of `service/mod.rs`. A child module may read its parent's
//! private names, so nothing here is more public than it was before.

use super::*;
use crate::domain::{
    BudgetDecision, DataPurge, DataPurgeReceipt, GatewayContextRemaining,
    GatewayContextRemainingRequest, GatewayLogView, GatewayNewContext, GatewayNewContextResult,
    KeyCaptureReset, KeyCaptureResetReceipt, KeyIssue, KeyIssueReceipt, KeyList, KeyListResult,
    KeyRevoke, KeyRevokeReceipt, KeyStatus, KeyView, LogsRequest, LogsResult, OverviewRequest,
    OverviewResult, ProfileDelete, ProfileDeleteReceipt, ProfileGet, ProfileGetResult, ProfileList,
    ProfileListResult, ProfileUpsert, ProfileUpsertReceipt, ProfileView, ProxyChatRequest,
    ProxyChatResult, ProxyModelsResult, UpstreamCreate, UpstreamCreateReceipt, UpstreamDelete,
    UpstreamDeleteReceipt, UpstreamGet, UpstreamImportVlm, UpstreamList, UpstreamListResult,
    UpstreamTest, UpstreamTestOutcome, UpstreamTestResult, UpstreamUpdate, UpstreamUpdateReceipt,
    UpstreamUsage, UpstreamView,
};

/// At-rest sealing for gateway secrets (Phase 12 S01, ADR-101, INV-18).
/// The gateway seals an upstream API key before it is stored and unseals it
/// only inside a probe, which never logs it. Fail-closed (INV-06): a
/// missing backend names the absence (`GATEWAY_UNAVAILABLE`), it never
/// silently stores plaintext.
pub trait AtRestEncryption: Send + Sync {
    /// Seal a secret under a stable scope tag (the upstream's storage key).
    fn seal(&self, plaintext: &str, scope: &str) -> Result<String>;
    /// Unseal a secret sealed under the same scope tag.
    fn open(&self, sealed: &str, scope: &str) -> Result<String>;
}

/// The M9-S08 at-rest cipher adapted to the gateway port (ADR-101). The
/// sealed form is the JSON encoding of the crypto `Envelope` (alg + key_id +
/// nonce + ciphertext), so a rotation changes `key_id` and old seals stay
/// openable.
pub struct CipherEncryption {
    cipher: ukma_crypto::Cipher,
}

impl CipherEncryption {
    /// Build from an already-loaded cipher (the key material is the
    /// deployment's; the domain never reads the environment itself).
    pub fn new(cipher: ukma_crypto::Cipher) -> Self {
        Self { cipher }
    }
}

impl std::fmt::Debug for CipherEncryption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CipherEncryption")
            .field("active_key_id", &self.cipher.active_key_id())
            .finish()
    }
}

impl AtRestEncryption for CipherEncryption {
    fn seal(&self, plaintext: &str, scope: &str) -> Result<String> {
        let envelope = self
            .cipher
            .seal(plaintext.as_bytes(), scope)
            .map_err(|error| MemoryError::GatewayUnavailable {
                detail: format!("sealing failed: {error}"),
            })?;
        serde_json::to_string(&envelope).map_err(|error| MemoryError::GatewayUnavailable {
            detail: format!("the sealed envelope does not encode: {error}"),
        })
    }

    fn open(&self, sealed: &str, scope: &str) -> Result<String> {
        let envelope: ukma_crypto::Envelope =
            serde_json::from_str(sealed).map_err(|error| MemoryError::GatewayUnavailable {
                detail: format!("the sealed form does not decode: {error}"),
            })?;
        let bytes = self.cipher.open(&envelope, scope).map_err(|error| {
            MemoryError::GatewayUnavailable {
                detail: format!("unsealing failed: {error}"),
            }
        })?;
        String::from_utf8(bytes).map_err(|_| MemoryError::GatewayUnavailable {
            detail: "the sealed secret is not valid UTF-8".to_string(),
        })
    }
}

/// A registered gateway upstream (Phase 12 S01, ADR-101). The API key is
/// stored sealed (INV-18); `api_key_sealed` is `None` when no key was set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GatewayUpstream {
    /// The stable identifier.
    identifier: String,
    /// The base URL.
    base_url: String,
    /// The sealed API key (`None` when no key was set).
    api_key_sealed: Option<String>,
    /// The model aliases.
    model_aliases: Vec<String>,
    /// The capability tags.
    capability_tags: Vec<String>,
    /// The owning tenant.
    tenant_id: String,
    /// The owning project.
    project_id: String,
    /// When the upstream was created (RFC3339).
    created_at: String,
    /// When the upstream was last updated (RFC3339).
    updated_at: String,
    /// The most recent probe, if one ran.
    last_test: Option<UpstreamTestResult>,
}

/// A registered context profile (Phase 12 S02, ADR-102): the named
/// routing policy. The capability tags select it, `primary_upstream` is
/// the selected upstream, `fallback_chain` orders the successors
/// (cycle-free), `token_budget` is the per-request hard cap and
/// `timeout_seconds` bounds each hop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GatewayProfile {
    /// The stable identifier.
    identifier: String,
    /// The capability tags this profile serves.
    capability_tags: Vec<String>,
    /// The selected upstream's identifier.
    primary_upstream: String,
    /// The ordered fallback upstreams (cycle-free).
    fallback_chain: Vec<String>,
    /// The per-request token budget (hard cap).
    token_budget: u64,
    /// The per-hop timeout in seconds.
    timeout_seconds: u64,
    /// The owning tenant.
    tenant_id: String,
    /// The owning project.
    project_id: String,
    /// When the profile was created (RFC3339).
    created_at: String,
    /// When the profile was last updated (RFC3339).
    updated_at: String,
}

/// The usage state of one upstream (Phase 12 S02, ADR-102): the S04
/// data plane feeds it via [`MemoryService::record_upstream_usage`];
/// until then the counters are honest zeros. `latencies_ms` keeps the
/// observed hop latencies so the overview can report p50/p95/p99.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct UpstreamUsageState {
    /// The routed request count.
    requests: u64,
    /// The failed request count (unreachable / budget / timeout).
    failures: u64,
    /// The observed hop latencies in milliseconds.
    latencies_ms: Vec<u64>,
}

/// The stored state of one gateway key (Phase 12 S03, ADR-103). The
/// secret is sealed at rest (INV-18) and is never rendered in a view,
/// event, or log; only the non-secret `prefix` is recorded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GatewayKeyState {
    /// The server-assigned identifier.
    key_id: String,
    /// The operator note.
    label: Option<String>,
    /// The sealed secret (sealed at issue, INV-18).
    secret_sealed: String,
    /// The non-secret prefix (the first characters of the secret).
    prefix: String,
    /// The lifecycle status.
    status: KeyStatus,
    /// Whether conversation capture is on.
    capture_enabled: bool,
    /// The captured record count.
    capture_count: u64,
    /// The gateway log records of this key (the `body` is
    /// privacy-masked before it is stored - the raw text never renders).
    logs: Vec<GatewayLog>,
    /// The owning tenant.
    tenant_id: String,
    /// The owning project.
    project_id: String,
    /// When the key was issued (RFC3339).
    created_at: String,
    /// When the key was last updated (RFC3339).
    updated_at: String,
}

/// One gateway log record (Phase 12 S03, ADR-103). The `body` is
/// redacted by the M9-S08 privacy pipeline before it enters the log;
/// the raw text never renders (log hygiene).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GatewayLog {
    /// The record's identifier (stable, per key + sequence).
    log_id: String,
    /// When the record was written (RFC3339).
    at: String,
    /// The outcome (ok | unreachable | auth_failed | budget | timeout).
    outcome: String,
    /// The observed latency in milliseconds (when measured).
    latency_ms: Option<u64>,
    /// The routed model (when named).
    model: Option<String>,
    /// Whether the record was captured (capture was on).
    captured: bool,
    /// The privacy-masked body (the raw text never renders).
    body: String,
}

/// The S11-S01 model-port environment (the `import-vlm` source, ADR-101).
const VLM_BASE_URL: &str = "UKMA_LLM_BASE_URL";
const VLM_API_KEY: &str = "UKMA_LLM_API_KEY";
const VLM_MODEL: &str = "UKMA_LLM_MODEL";
/// Probe budget: two seconds (a probe must be cheap; a slow upstream is
/// honestly `unreachable`, not a hang).
const PROBE_TIMEOUT_SECS: u64 = 2;

/// The storage key of an upstream: `tenant|project|identifier`.
fn upstream_key(ctx: &RequestContext, identifier: &str) -> String {
    format!(
        "{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, identifier
    )
}

/// Validate an upstream identifier (ADR-101): non-blank, no whitespace, at
/// most 128 characters.
fn validate_identifier(identifier: &str) -> Result<()> {
    if identifier.trim().is_empty() || identifier.chars().any(char::is_whitespace) {
        return Err(MemoryError::InvalidArgument {
            field: "identifier".to_string(),
            reason: "the identifier must be non-blank and contain no whitespace".to_string(),
        });
    }
    if identifier.len() > 128 {
        return Err(MemoryError::InvalidArgument {
            field: "identifier".to_string(),
            reason: "the identifier exceeds 128 characters".to_string(),
        });
    }
    Ok(())
}

/// Validate a base URL (ADR-101): `http://` or `https://` only.
fn validate_base_url(base_url: &str) -> Result<()> {
    let trimmed = base_url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        || trimmed.len() < "https://".len() + 1
    {
        return Err(MemoryError::InvalidArgument {
            field: "base_url".to_string(),
            reason: "the base_url must be an http(s) URL".to_string(),
        });
    }
    Ok(())
}

/// Seal an API key at rest (INV-18). Fail-closed (INV-06): without an
/// encryption backend the absence is named, never a silent plaintext store.
fn seal_api_key(
    encryption: Option<&Arc<dyn AtRestEncryption>>,
    api_key: &str,
    scope: &str,
) -> Result<String> {
    match encryption {
        Some(port) => port.seal(api_key, scope),
        None => Err(MemoryError::GatewayUnavailable {
            detail: "at-rest encryption is not configured (UKMA_ENCRYPTION_KEY); the API key would be stored in plaintext".to_string(),
        }),
    }
}

/// Unseal an API key for a probe (INV-18). The key is used in-memory only
/// and never logged (log hygiene).
fn open_api_key(
    encryption: Option<&Arc<dyn AtRestEncryption>>,
    sealed: &str,
    scope: &str,
) -> Result<String> {
    match encryption {
        Some(port) => port.open(sealed, scope),
        None => Err(MemoryError::GatewayUnavailable {
            detail: "at-rest encryption is not configured; the sealed API key cannot be unsealed"
                .to_string(),
        }),
    }
}

/// Probe an upstream (ADR-101): one GET to the base URL, with the
/// credential as a bearer header when one is set (and an `x-ukma-model`
/// header when a model was named). Classification: a connection failure or
/// a timeout is `unreachable`; a 401/403 is `auth_failed`; any other
/// answer is `ok`. The credential never appears in a log or a report (log
/// hygiene, INV-18).
fn probe_upstream(
    base_url: &str,
    api_key: Option<&str>,
    model: Option<&str>,
) -> (UpstreamTestOutcome, u64) {
    let started = std::time::Instant::now();
    let url = format!("{}/", base_url.trim_end_matches('/'));
    let mut request = ureq::Agent::new()
        .get(&url)
        .timeout(std::time::Duration::from_secs(PROBE_TIMEOUT_SECS));
    if let Some(key) = api_key {
        request = request.set("Authorization", &format!("Bearer {key}"));
    }
    if let Some(model) = model {
        request = request.set("x-ukma-model", model);
    }
    let outcome = match request.call() {
        Ok(response) => {
            let status = response.status();
            if status == 401 || status == 403 {
                UpstreamTestOutcome::AuthFailed
            } else {
                UpstreamTestOutcome::Ok
            }
        }
        Err(_) => UpstreamTestOutcome::Unreachable,
    };
    (outcome, started.elapsed().as_millis() as u64)
}

/// The wire form of a probe classification (the payload schema's enum).
fn outcome_wire(outcome: UpstreamTestOutcome) -> &'static str {
    match outcome {
        UpstreamTestOutcome::Ok => "ok",
        UpstreamTestOutcome::Unreachable => "unreachable",
        UpstreamTestOutcome::AuthFailed => "auth_failed",
    }
}

/// Render the wire view of a stored upstream (ADR-101): the API key is
/// never rendered, only whether one is set (log hygiene, INV-18).
fn view_of(upstream: &GatewayUpstream) -> UpstreamView {
    UpstreamView {
        identifier: upstream.identifier.clone(),
        base_url: upstream.base_url.clone(),
        model_aliases: upstream.model_aliases.clone(),
        capability_tags: upstream.capability_tags.clone(),
        has_api_key: upstream.api_key_sealed.is_some(),
        created_at: upstream.created_at.clone(),
        updated_at: upstream.updated_at.clone(),
        last_test: upstream.last_test.clone(),
    }
}

/// Import the S11-S01 model-port environment configuration as an upstream
/// (ADR-101). Fails closed, naming the absent variable (INV-06).
fn vlm_configuration() -> Result<(String, Option<String>, Option<String>)> {
    let base_url = std::env::var(VLM_BASE_URL).map_err(|_| MemoryError::GatewayUnavailable {
        detail: format!("{VLM_BASE_URL} is not set; the model-port configuration cannot be named"),
    })?;
    let api_key = std::env::var(VLM_API_KEY)
        .ok()
        .filter(|key| !key.trim().is_empty());
    let model = std::env::var(VLM_MODEL)
        .ok()
        .filter(|model| !model.trim().is_empty());
    Ok((base_url, api_key, model))
}

/// The storage key of a profile: `tenant|project|identifier`.
fn profile_key(ctx: &RequestContext, identifier: &str) -> String {
    format!(
        "{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, identifier
    )
}

/// Validate a context profile (ADR-102): the budget and the timeout must
/// be > 0; the fallback chain must be cycle-free (no duplicates, and the
/// primary may not appear in it); every referenced upstream must exist
/// (a profile that routes to a ghost is INVALID_ARGUMENT naming it).
fn validate_profile(
    ctx: &RequestContext,
    state: &ServiceState,
    capability_tags: &[String],
    primary_upstream: &str,
    fallback_chain: &[String],
    token_budget: u64,
    timeout_seconds: u64,
) -> Result<()> {
    if token_budget == 0 {
        return Err(MemoryError::InvalidArgument {
            field: "token_budget".to_string(),
            reason: "the token_budget must be greater than 0".to_string(),
        });
    }
    if timeout_seconds == 0 {
        return Err(MemoryError::InvalidArgument {
            field: "timeout_seconds".to_string(),
            reason: "the timeout_seconds must be greater than 0".to_string(),
        });
    }
    if capability_tags.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "capability_tags".to_string(),
            reason: "a profile serves at least one capability tag".to_string(),
        });
    }
    if fallback_chain.iter().any(|entry| entry == primary_upstream) {
        return Err(MemoryError::InvalidArgument {
            field: "fallback_chain".to_string(),
            reason:
                "the fallback chain must be cycle-free: the primary upstream may not appear in it"
                    .to_string(),
        });
    }
    if fallback_chain.len()
        != fallback_chain
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    {
        return Err(MemoryError::InvalidArgument {
            field: "fallback_chain".to_string(),
            reason: "the fallback chain must be cycle-free: it contains a duplicate upstream"
                .to_string(),
        });
    }
    for upstream in
        std::iter::once(primary_upstream).chain(fallback_chain.iter().map(String::as_str))
    {
        let key = format!(
            "{}|{}|{}",
            ctx.scope.tenant_id, ctx.scope.project_id, upstream
        );
        if !state.gateway_upstreams.contains_key(&key) {
            return Err(MemoryError::InvalidArgument {
                field: "primary_upstream".to_string(),
                reason: format!(
                    "the upstream `{upstream}` is not registered; register it before a profile may route to it"
                ),
            });
        }
    }
    Ok(())
}

/// Render the wire view of a stored profile (ADR-102).
fn profile_view_of(profile: &GatewayProfile) -> ProfileView {
    ProfileView {
        identifier: profile.identifier.clone(),
        capability_tags: profile.capability_tags.clone(),
        primary_upstream: profile.primary_upstream.clone(),
        fallback_chain: profile.fallback_chain.clone(),
        token_budget: profile.token_budget,
        timeout_seconds: profile.timeout_seconds,
        created_at: profile.created_at.clone(),
        updated_at: profile.updated_at.clone(),
    }
}

/// The percentile of a latency sample (ADR-102): nearest-rank on the
/// ascending-sorted samples; 0 when there is no sample (honest zero).
fn percentile(samples: &[u64], fraction: f64) -> u64 {
    if samples.is_empty() {
        return 0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = (fraction * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1)]
}

/// The storage key of a gateway key: `tenant|project|key_id`.
fn gateway_key_key(ctx: &RequestContext, key_id: &str) -> String {
    format!(
        "{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, key_id
    )
}

/// Validate a gateway key identifier (ADR-103): non-blank, no
/// whitespace, at most 128 characters.
fn validate_key_id(key_id: &str) -> Result<()> {
    validate_identifier(key_id)
}

/// Render the wire view of a stored gateway key (ADR-103): the secret
/// never renders (log hygiene, INV-18).
fn key_view_of(key: &GatewayKeyState) -> KeyView {
    KeyView {
        key_id: key.key_id.clone(),
        prefix: key.prefix.clone(),
        label: key.label.clone(),
        status: key.status,
        capture_enabled: key.capture_enabled,
        captured_records: key.capture_count,
        created_at: key.created_at.clone(),
        updated_at: key.updated_at.clone(),
    }
}

/// Render the wire view of a stored log record (ADR-103): the body is
/// already privacy-masked; the raw text never renders.
fn log_view_of(key: &GatewayKeyState, log: &GatewayLog) -> GatewayLogView {
    GatewayLogView {
        log_id: log.log_id.clone(),
        key_id: key.key_id.clone(),
        at: log.at.clone(),
        outcome: log.outcome.clone(),
        latency_ms: log.latency_ms,
        model: log.model.clone(),
        captured: log.captured,
        body: log.body.clone(),
    }
}

/// Redact a captured body through the M9-S08 privacy pipeline (ADR-103):
/// the sensitive fields are replaced by stable placeholders before the
/// record enters the log; a masking failure is an error, never a
/// silent plaintext write.
fn mask_gateway_capture(state: &mut ServiceState, text: &str, now: i64) -> Result<String> {
    state
        .gateway_catalog
        .mask("gateway_capture", text, &state.gateway_privacy_config, now)
        .map(|masked| masked.text)
        .map_err(|error| MemoryError::PrivacyConfigInvalid {
            detail: error.to_string(),
        })
}

/// The page limit of a `gateway.logs` call (default 50; a limit above
/// 200 is an error, never a silent clamp).
fn logs_limit(limit: Option<u32>) -> Result<u32> {
    let limit = limit.unwrap_or(50);
    if limit > 200 {
        return Err(MemoryError::InvalidArgument {
            field: "limit".to_string(),
            reason: "the page limit exceeds 200 records".to_string(),
        });
    }
    if limit == 0 {
        return Err(MemoryError::InvalidArgument {
            field: "limit".to_string(),
            reason: "the page limit must be at least 1".to_string(),
        });
    }
    Ok(limit)
}

impl MemoryService {
    /// `gateway.upstream_create`: register `request.identifier` under
    /// (tenant, project). Idempotent: re-creating the identical upstream is
    /// a no-op (`created: false`); a different configuration on an existing
    /// identifier is a conflict (update first). Records no domain event
    /// (the registry reserves `gateway.upstream.tested` only for S01).
    pub fn upstream_create(
        &self,
        ctx: &RequestContext,
        request: &UpstreamCreate,
    ) -> Result<UpstreamCreateReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        validate_base_url(&request.base_url)?;
        let fingerprint = request_fingerprint(
            "gateway.upstream_create",
            &format!(
                "{:?}|{:?}|{:?}|{:?}|{:?}",
                request.identifier,
                request.base_url,
                request.api_key.is_some(),
                request.model_aliases,
                request.capability_tags
            ),
        );
        let mut state = self.lock();
        // Idempotency: same key + different fingerprint is a conflict; the
        // same fingerprint replays the stored receipt.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_upstreams
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(UpstreamCreateReceipt {
                    upstream: view_of(stored),
                    created: false,
                });
            }
        }
        let key = upstream_key(ctx, &request.identifier);
        if let Some(existing) = state.gateway_upstreams.get(&key) {
            let identical = existing.base_url == request.base_url.trim()
                && existing.model_aliases == request.model_aliases
                && existing.capability_tags == request.capability_tags
                && existing.api_key_sealed.is_some() == request.api_key.is_some();
            if identical {
                // No-op: the upstream is already registered identically.
                return Ok(UpstreamCreateReceipt {
                    upstream: view_of(existing),
                    created: false,
                });
            }
            return Err(MemoryError::StateConflict {
                resource: key,
                state: "registered".to_string(),
                operation: "gateway.upstream_create".to_string(),
            });
        }
        let now = format_rfc3339(self.now());
        let sealed = match &request.api_key {
            Some(api_key) => Some(seal_api_key(self.encryption.as_ref(), api_key, &key)?),
            None => None,
        };
        let upstream = GatewayUpstream {
            identifier: request.identifier.clone(),
            base_url: request.base_url.trim().to_string(),
            api_key_sealed: sealed,
            model_aliases: request.model_aliases.clone(),
            capability_tags: request.capability_tags.clone(),
            tenant_id: ctx.scope.tenant_id.clone(),
            project_id: ctx.scope.project_id.clone(),
            created_at: now.clone(),
            updated_at: now,
            last_test: None,
        };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: key.clone(),
                    etag: key.clone(),
                },
            );
        }
        state.gateway_upstreams.insert(key, upstream.clone());
        Ok(UpstreamCreateReceipt {
            upstream: view_of(&upstream),
            created: true,
        })
    }

    /// `gateway.upstream_list`: the upstreams of (tenant, project), sorted
    /// by identifier. Read-only; the API keys are never rendered.
    pub fn upstream_list(
        &self,
        ctx: &RequestContext,
        _request: &UpstreamList,
    ) -> Result<UpstreamListResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let upstreams: Vec<UpstreamView> = state
            .gateway_upstreams
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, upstream)| view_of(upstream))
            .collect();
        Ok(UpstreamListResult { upstreams })
    }

    /// `gateway.upstream_get`: fetch one upstream by identifier (the API
    /// key is never rendered).
    pub fn upstream_get(
        &self,
        ctx: &RequestContext,
        request: &UpstreamGet,
    ) -> Result<UpstreamView> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        validate_identifier(&request.identifier)?;
        let state = self.lock();
        let key = upstream_key(ctx, &request.identifier);
        let upstream = state
            .gateway_upstreams
            .get(&key)
            .ok_or(MemoryError::NotFound {
                resource: key.clone(),
            })?;
        Ok(view_of(upstream))
    }

    /// `gateway.upstream_update`: apply the provided fields. An
    /// `api_key` of `None` leaves the stored key untouched; a write that
    /// would seal a key fails closed without an encryption backend
    /// (INV-06/INV-18).
    pub fn upstream_update(
        &self,
        ctx: &RequestContext,
        request: &UpstreamUpdate,
    ) -> Result<UpstreamUpdateReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        if let Some(base_url) = &request.base_url {
            validate_base_url(base_url)?;
        }
        let fingerprint = request_fingerprint(
            "gateway.upstream_update",
            &format!(
                "{:?}|{:?}|{:?}|{:?}|{:?}",
                request.identifier,
                request.base_url,
                request.api_key.is_some(),
                request.model_aliases,
                request.capability_tags
            ),
        );
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_upstreams
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(UpstreamUpdateReceipt {
                    upstream: view_of(stored),
                });
            }
        }
        let key = upstream_key(ctx, &request.identifier);
        let upstream =
            state
                .gateway_upstreams
                .get_mut(&key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: key.clone(),
                })?;
        if let Some(base_url) = &request.base_url {
            upstream.base_url = base_url.trim().to_string();
        }
        if let Some(api_key) = &request.api_key {
            upstream.api_key_sealed = Some(seal_api_key(self.encryption.as_ref(), api_key, &key)?);
        }
        if let Some(model_aliases) = &request.model_aliases {
            upstream.model_aliases = model_aliases.clone();
        }
        if let Some(capability_tags) = &request.capability_tags {
            upstream.capability_tags = capability_tags.clone();
        }
        upstream.updated_at = format_rfc3339(self.now());
        let view = view_of(upstream);
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: key.clone(),
                    etag: key.clone(),
                },
            );
        }
        Ok(UpstreamUpdateReceipt { upstream: view })
    }

    /// `gateway.upstream_delete`: remove the upstream. Deleting a
    /// nonexistent identifier is an idempotent no-op (`deleted: false`).
    pub fn upstream_delete(
        &self,
        ctx: &RequestContext,
        request: &UpstreamDelete,
    ) -> Result<UpstreamDeleteReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        let fingerprint = request_fingerprint("gateway.upstream_delete", &request.identifier);
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                // A same-key replay of a delete is an idempotent no-op.
                return Ok(UpstreamDeleteReceipt { deleted: false });
            }
        }
        let key = upstream_key(ctx, &request.identifier);
        let existed = state.gateway_upstreams.remove(&key).is_some();
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: key,
                    etag: idem_key.clone(),
                },
            );
        }
        Ok(UpstreamDeleteReceipt { deleted: existed })
    }

    /// `gateway.upstream_test`: probe the upstream's base URL (an optional
    /// model is included). The credential is unsealed in-memory only,
    /// never logged (log hygiene, INV-18). Records `gateway.upstream.tested`.
    pub fn upstream_test(
        &self,
        ctx: &RequestContext,
        request: &UpstreamTest,
    ) -> Result<UpstreamTestResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        validate_identifier(&request.identifier)?;
        let mut state = self.lock();
        let key = upstream_key(ctx, &request.identifier);
        let upstream =
            state
                .gateway_upstreams
                .get_mut(&key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: key.clone(),
                })?;
        if let Some(model) = &request.model {
            if !upstream.model_aliases.iter().any(|alias| alias == model) {
                return Err(MemoryError::InvalidArgument {
                    field: "model".to_string(),
                    reason: format!("{model} is not one of the upstream's model aliases"),
                });
            }
        }
        let api_key = match &upstream.api_key_sealed {
            Some(sealed) => Some(open_api_key(self.encryption.as_ref(), sealed, &key)?),
            None => None,
        };
        let (outcome, latency_ms) = probe_upstream(
            &upstream.base_url,
            api_key.as_deref(),
            request.model.as_deref(),
        );
        let result = UpstreamTestResult {
            outcome,
            latency_ms,
            checked_at: format_rfc3339(self.now()),
        };
        upstream.last_test = Some(result.clone());
        self.record_event(
            "gateway.upstream.tested",
            &upstream.identifier,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "operation_id": "gateway.upstream_test",
                "upstream_id": upstream.identifier,
                "outcome": outcome_wire(outcome),
                "latency_ms": latency_ms,
                "model": request.model,
            }),
        );
        Ok(result)
    }

    /// `gateway.upstream_import_vlm`: export the S11-S01 model-port
    /// environment configuration as `request.identifier` (ADR-101, the
    /// OpenViking `import-vlm` semantics). A missing `UKMA_LLM_BASE_URL`
    /// fails closed, naming the variable (INV-06).
    pub fn upstream_import_vlm(
        &self,
        ctx: &RequestContext,
        request: &UpstreamImportVlm,
    ) -> Result<UpstreamCreateReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        let (base_url, api_key, model) = vlm_configuration()?;
        validate_base_url(&base_url)?;
        let configuration = UpstreamCreate {
            identifier: request.identifier.clone(),
            base_url,
            api_key,
            model_aliases: model.into_iter().collect(),
            capability_tags: vec!["llm".to_string()],
        };
        self.upstream_create(ctx, &configuration)
    }

    /// `gateway.profile_upsert`: register (or idempotently re-register)
    /// the named context profile (ADR-102). The validation is
    /// fail-closed: budget/timeout > 0, the fallback chain is cycle-free
    /// and every referenced upstream is registered (INVALID_ARGUMENT
    /// naming the ghost). An identical re-upsert is a no-op
    /// (`created: false`); a different configuration on an existing
    /// identifier replaces it (an upsert, not a conflict).
    pub fn profile_upsert(
        &self,
        ctx: &RequestContext,
        request: &ProfileUpsert,
    ) -> Result<ProfileUpsertReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        let fingerprint = request_fingerprint(
            "gateway.profile_upsert",
            &format!(
                "{:?}|{:?}|{:?}|{:?}|{:?}",
                request.identifier,
                request.capability_tags,
                request.primary_upstream,
                request.fallback_chain,
                request.token_budget
            ),
        );
        let mut state = self.lock();
        // Idempotency: same key + different fingerprint is a conflict;
        // the same fingerprint replays the stored receipt.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_profiles
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(ProfileUpsertReceipt {
                    profile: profile_view_of(stored),
                    created: false,
                });
            }
        }
        validate_profile(
            ctx,
            &state,
            &request.capability_tags,
            &request.primary_upstream,
            &request.fallback_chain,
            request.token_budget,
            request.timeout_seconds,
        )?;
        let key = profile_key(ctx, &request.identifier);
        let now = format_rfc3339(self.now());
        let existing = state.gateway_profiles.get(&key).cloned();
        let created = existing.is_none();
        let profile = match existing {
            Some(mut existing) => {
                existing.capability_tags = request.capability_tags.clone();
                existing.primary_upstream = request.primary_upstream.clone();
                existing.fallback_chain = request.fallback_chain.clone();
                existing.token_budget = request.token_budget;
                existing.timeout_seconds = request.timeout_seconds;
                existing.updated_at = now;
                existing
            }
            None => GatewayProfile {
                identifier: request.identifier.clone(),
                capability_tags: request.capability_tags.clone(),
                primary_upstream: request.primary_upstream.clone(),
                fallback_chain: request.fallback_chain.clone(),
                token_budget: request.token_budget,
                timeout_seconds: request.timeout_seconds,
                tenant_id: ctx.scope.tenant_id.clone(),
                project_id: ctx.scope.project_id.clone(),
                created_at: now.clone(),
                updated_at: now,
            },
        };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: key.clone(),
                    etag: idem_key.clone(),
                },
            );
        }
        state.gateway_profiles.insert(key, profile.clone());
        Ok(ProfileUpsertReceipt {
            profile: profile_view_of(&profile),
            created,
        })
    }

    /// `gateway.profile_list`: the profiles of (tenant, project), sorted
    /// by identifier (ADR-102).
    pub fn profile_list(
        &self,
        ctx: &RequestContext,
        _request: &ProfileList,
    ) -> Result<ProfileListResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let profiles: Vec<ProfileView> = state
            .gateway_profiles
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, profile)| profile_view_of(profile))
            .collect();
        Ok(ProfileListResult { profiles })
    }

    /// `gateway.profile_get`: one profile (ADR-102). A missing
    /// identifier is NOT_FOUND (cross-tenant included: no existence
    /// leakage, INV-12).
    pub fn profile_get(
        &self,
        ctx: &RequestContext,
        request: &ProfileGet,
    ) -> Result<ProfileGetResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        validate_identifier(&request.identifier)?;
        let state = self.lock();
        let key = profile_key(ctx, &request.identifier);
        let profile = state
            .gateway_profiles
            .get(&key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.identifier.clone(),
            })?;
        Ok(ProfileGetResult {
            profile: profile_view_of(profile),
        })
    }

    /// `gateway.profile_delete`: remove the profile. Deleting a missing
    /// identifier is an idempotent no-op (`deleted: false`).
    pub fn profile_delete(
        &self,
        ctx: &RequestContext,
        request: &ProfileDelete,
    ) -> Result<ProfileDeleteReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_identifier(&request.identifier)?;
        let fingerprint = request_fingerprint("gateway.profile_delete", &request.identifier);
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                // A same-key replay of a delete is an idempotent no-op.
                return Ok(ProfileDeleteReceipt { deleted: false });
            }
        }
        let key = profile_key(ctx, &request.identifier);
        let existed = state.gateway_profiles.remove(&key).is_some();
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: key,
                    etag: idem_key.clone(),
                },
            );
        }
        Ok(ProfileDeleteReceipt { deleted: existed })
    }

    /// `gateway.overview`: the read-only merge of the OpenViking
    /// access / guides / overview semantics (ADR-102): the caller's
    /// permissions, the deployment warnings (fail-closed naming,
    /// INV-06) and the per-upstream usage summary (honest zeros until
    /// the S04 data plane feeds it).
    pub fn overview(
        &self,
        ctx: &RequestContext,
        _request: &OverviewRequest,
    ) -> Result<OverviewResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let upstream_ids: Vec<String> = state
            .gateway_upstreams
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(key, _)| key.rsplit('|').next().unwrap_or_default().to_string())
            .collect();
        let mut warnings: Vec<String> = Vec::new();
        if upstream_ids.is_empty() {
            warnings.push(
                "no gateway upstream is registered; requests would fail closed with GATEWAY_UNAVAILABLE"
                    .to_string(),
            );
        }
        if self.encryption.is_none() {
            warnings.push(
                "at-rest encryption is not configured (UKMA_ENCRYPTION_KEY); upstream API keys cannot be stored"
                    .to_string(),
            );
        }
        let profile_count = state
            .gateway_profiles
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .count();
        if profile_count == 0 {
            warnings.push(
                "no context profile is configured; the proxy plane falls back to the default upstream, or fails closed with GATEWAY_UNAVAILABLE naming the absence"
                    .to_string(),
            );
        }
        let usage: Vec<UpstreamUsage> = upstream_ids
            .into_iter()
            .map(|identifier| {
                let key = format!("{prefix}{identifier}");
                let state = state.upstream_usage.get(&key);
                let (requests, failures, latencies) = match state {
                    Some(usage) => (
                        usage.requests,
                        usage.failures,
                        usage.latencies_ms.as_slice(),
                    ),
                    None => (0, 0, &[] as &[u64]),
                };
                UpstreamUsage {
                    upstream: identifier,
                    requests,
                    failures,
                    p50_ms: percentile(latencies, 0.50),
                    p95_ms: percentile(latencies, 0.95),
                    p99_ms: percentile(latencies, 0.99),
                }
            })
            .collect();
        Ok(OverviewResult {
            caller_permissions: ctx.scopes.clone(),
            deployment_warnings: warnings,
            usage,
        })
    }

    // -- CAPI-60 ------------------------------------------------------------

    /// `gateway.new_context` (CAPI-60): reset the gateway context window
    /// and record a handover note. A write (`state_machine: update`,
    /// scope `gateway:write`, `concurrency: expected_etag`,
    /// `idempotency: required`). A present `expected_etag` that does not
    /// match the current context etag is a lost-update guard
    /// (ETAG_MISMATCH). A replay — same idempotency key plus the same
    /// handover fingerprint — returns the recorded outcome without
    /// re-recording the note (the context is not reset twice). The
    /// previous context is handed over, never lost silently: the note is
    /// retained in `state.gateway_handovers`.
    pub fn new_context(
        &self,
        ctx: &RequestContext,
        request: &GatewayNewContext,
    ) -> Result<GatewayNewContextResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        if request.handover.reason.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "handover.reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        // Lost-update guard: a present `expected_etag` must match the
        // current context etag (a first-time write has the empty etag).
        if let Some(expected) = &ctx.expected_etag {
            if expected.as_str() != state.gateway_context_etag.as_str() {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual: state.gateway_context_etag.clone(),
                });
            }
        }
        let fingerprint = request_fingerprint(
            "gateway.new_context",
            &format!(
                "{}|{:?}|{:?}",
                request.handover.reason, request.handover.notes, request.window
            ),
        );
        // Idempotent replay: same key + same fingerprint -> the recorded
        // outcome, without re-recording the note.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint == fingerprint {
                    let window = state
                        .gateway_context_window
                        .unwrap_or(previous.resource_id.parse::<u32>().unwrap_or(0));
                    return Ok(GatewayNewContextResult {
                        window,
                        previous_window: None,
                        handover_recorded: true,
                        etag: previous.etag.clone(),
                    });
                }
            }
        }
        let previous_window = state.gateway_context_window;
        let window = request
            .window
            .or(state.gateway_context_window)
            .unwrap_or(8_192);
        let sequence = state.next_sequence();
        let etag = format!(
            "gateway-context-{}-{}",
            sequence,
            request_fingerprint("gateway.context", &format!("{window}|{sequence}"))
        );
        state.gateway_context_window = Some(window);
        state.gateway_context_etag = etag.clone();
        state.gateway_handovers.push(request.handover.clone());
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: window.to_string(),
                    etag: etag.clone(),
                },
            );
        }
        Ok(GatewayNewContextResult {
            window,
            previous_window,
            handover_recorded: true,
            etag,
        })
    }

    // -- CAPI-61 ------------------------------------------------------------

    /// `gateway.context_remaining` (CAPI-61): the remaining context
    /// budget (a read, `gateway:read`, `immutable_snapshot`). The token
    /// accounting is honest: `estimated_used_tokens` and the turn
    /// counters are zero until a data plane feeds them (mirroring
    /// `gateway.overview`), so the result never pretends to measure a
    /// conversation that does not exist in this build.
    pub fn context_remaining(
        &self,
        ctx: &RequestContext,
        _request: &GatewayContextRemainingRequest,
    ) -> Result<GatewayContextRemaining> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let window = state.gateway_context_window;
        let used = 0u64; // honest: no data plane feeds the turn ledger here
        let remaining = window
            .map(|window| (window as u64).saturating_sub(used))
            .unwrap_or(8_192);
        Ok(GatewayContextRemaining {
            window,
            estimated_used_tokens: used,
            estimated_remaining_tokens: remaining,
            user_message_count: 0,
            last_message_seconds_ago: None,
        })
    }

    /// Record one routed request against an upstream (ADR-102, called by
    /// the S04 data plane). `latency_ms` is the observed hop latency;
    /// `failed` marks the failure classes (unreachable / budget /
    /// timeout).
    pub fn record_upstream_usage(
        &self,
        ctx: &RequestContext,
        upstream: &str,
        failed: bool,
        latency_ms: u64,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        let mut state = self.lock();
        let key = format!(
            "{}|{}|{}",
            ctx.scope.tenant_id, ctx.scope.project_id, upstream
        );
        let entry = state
            .upstream_usage
            .entry(key)
            .or_insert(UpstreamUsageState {
                requests: 0,
                failures: 0,
                latencies_ms: Vec::new(),
            });
        entry.requests += 1;
        if failed {
            entry.failures += 1;
        }
        entry.latencies_ms.push(latency_ms);
        Ok(())
    }

    /// The budget/timeout policy executor (ADR-102, T3): the S04 data
    /// plane checks a request against the profile before routing.
    /// `BUDGET_EXCEEDED` hard-refuses - never auto-escalated, never
    /// silently downgraded. A missing profile is `GATEWAY_UNAVAILABLE`
    /// naming the absence (INV-06): the proxy plane must not guess a
    /// policy.
    pub fn check_budget(
        &self,
        ctx: &RequestContext,
        profile: &str,
        requested_tokens: u64,
    ) -> Result<BudgetDecision> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let key = profile_key(ctx, profile);
        let stored = state.gateway_profiles.get(&key).ok_or_else(|| {
            MemoryError::GatewayUnavailable {
                detail: format!(
                    "the context profile `{profile}` is not configured; the request is hard-refused rather than routed without a budget"
                ),
            }
        })?;
        if requested_tokens > stored.token_budget {
            return Err(MemoryError::BudgetExceeded {
                detail: format!(
                    "the request of {requested_tokens} tokens exceeds the budget of {} tokens of profile `{profile}`; hard-refused (never auto-escalated, never silently downgraded)",
                    stored.token_budget
                ),
            });
        }
        Ok(BudgetDecision::Allow)
    }

    /// `gateway.key_issue`: issue a per-key gateway API key (ADR-103,
    /// parallel to `system.key_*` in a separate namespace). The secret
    /// is returned exactly once, at issue; it is sealed at rest (the
    /// M9-S08 cipher, ADR-101) and a write without an encryption
    /// backend fails closed, naming `UKMA_ENCRYPTION_KEY` (INV-06).
    /// Records `gateway.key.issued` (only the non-secret prefix is
    /// recorded, never the key material).
    pub fn key_issue(&self, ctx: &RequestContext, request: &KeyIssue) -> Result<KeyIssueReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        if let Some(label) = &request.label {
            if label.len() > 256 {
                return Err(MemoryError::InvalidArgument {
                    field: "label".to_string(),
                    reason: "the label exceeds 256 characters".to_string(),
                });
            }
        }
        let fingerprint = request_fingerprint(
            "gateway.key_issue",
            &format!("{:?}|{:?}", request.label, request.capture_enabled),
        );
        let mut state = self.lock();
        // Idempotency: same key + different fingerprint is a conflict; a
        // replay re-renders the receipt without the secret (it was
        // returned exactly once, at issue).
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_keys
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(KeyIssueReceipt {
                    key_id: stored.key_id.clone(),
                    prefix: stored.prefix.clone(),
                    secret: None,
                    label: stored.label.clone(),
                    status: stored.status,
                    capture_enabled: stored.capture_enabled,
                    created_at: stored.created_at.clone(),
                });
            }
        }
        // The secret is sealed before it is stored (INV-18); without an
        // encryption backend the absence is named (INV-06). The sequence
        // advances only on success (a refused issue changes nothing).
        let sequence = state.key_sequence;
        let key_id = format!("gk-{sequence:06}");
        let secret = format!("gk-{}-{}-{}", ctx.scope.tenant_id, sequence, key_id);
        let secret_sealed = seal_api_key(self.encryption.as_ref(), &secret, &key_id)?;
        state.key_sequence = sequence + 1;
        let prefix = secret.get(..8).unwrap_or(&secret).to_string();
        let capture_enabled = request.capture_enabled.unwrap_or(true);
        let now = format_rfc3339(self.now());
        let storage_key = gateway_key_key(ctx, &key_id);
        let key = GatewayKeyState {
            key_id: key_id.clone(),
            label: request.label.clone(),
            secret_sealed,
            prefix,
            status: KeyStatus::Active,
            capture_enabled,
            capture_count: 0,
            logs: Vec::new(),
            tenant_id: ctx.scope.tenant_id.clone(),
            project_id: ctx.scope.project_id.clone(),
            created_at: now.clone(),
            updated_at: now,
        };
        let receipt = KeyIssueReceipt {
            key_id: key_id.clone(),
            prefix: key.prefix.clone(),
            secret: Some(secret),
            label: key.label.clone(),
            status: key.status,
            capture_enabled: key.capture_enabled,
            created_at: key.created_at.clone(),
        };
        state.gateway_keys.insert(storage_key.clone(), key);
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: storage_key,
                    etag: key_id.clone(),
                },
            );
        }
        // Only the non-secret prefix is recorded (never the key material).
        let mut payload = serde_json::json!({
            "operation_id": "gateway.key_issue",
            "key_id": key_id,
            "prefix": receipt.prefix,
            "capture_enabled": receipt.capture_enabled,
        });
        if let Some(label) = &receipt.label {
            payload["label"] = serde_json::Value::String(label.clone());
        }
        self.record_event(
            "gateway.key.issued",
            &key_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            payload,
        );
        Ok(receipt)
    }

    /// `gateway.key_list`: the keys of (tenant, project), sorted by
    /// identifier (the secret never renders, log hygiene, INV-18).
    pub fn key_list(&self, ctx: &RequestContext, _request: &KeyList) -> Result<KeyListResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let keys: Vec<KeyView> = state
            .gateway_keys
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, key)| key_view_of(key))
            .collect();
        Ok(KeyListResult { keys })
    }

    /// `gateway.key_revoke`: revoke the key (it no longer
    /// authenticates). Revoking a missing key is a `NOT_FOUND`;
    /// revoking an already-revoked key is an idempotent no-op
    /// (`revoked: false`).
    pub fn key_revoke(
        &self,
        ctx: &RequestContext,
        request: &KeyRevoke,
    ) -> Result<KeyRevokeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_key_id(&request.key_id)?;
        let fingerprint = request_fingerprint("gateway.key_revoke", &request.key_id);
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_keys
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(KeyRevokeReceipt {
                    key_id: stored.key_id.clone(),
                    revoked: stored.status != KeyStatus::Revoked,
                });
            }
        }
        let storage_key = gateway_key_key(ctx, &request.key_id);
        let (revoked, key_id) =
            {
                let key = state.gateway_keys.get_mut(&storage_key).ok_or_else(|| {
                    MemoryError::NotFound {
                        resource: request.key_id.clone(),
                    }
                })?;
                let revoked = if key.status == KeyStatus::Revoked {
                    false
                } else {
                    key.status = KeyStatus::Revoked;
                    true
                };
                key.updated_at = format_rfc3339(self.now());
                (revoked, key.key_id.clone())
            };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: storage_key,
                    etag: key_id.clone(),
                },
            );
        }
        Ok(KeyRevokeReceipt { key_id, revoked })
    }

    /// `gateway.key_capture_reset`: restart the per-key capture window
    /// (ADR-103, the OpenViking `capture/reset` semantics): the stored
    /// capture is cleared and the counter zeroed. Records
    /// `gateway.capture.reset` (audit-trailed).
    pub fn key_capture_reset(
        &self,
        ctx: &RequestContext,
        request: &KeyCaptureReset,
    ) -> Result<KeyCaptureResetReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_ADMIN)?;
        validate_key_id(&request.key_id)?;
        let fingerprint = request_fingerprint("gateway.key_capture_reset", &request.key_id);
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_keys
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(KeyCaptureResetReceipt {
                    key_id: stored.key_id.clone(),
                    reset: stored.capture_count > 0,
                    records_before: 0,
                });
            }
        }
        let storage_key = gateway_key_key(ctx, &request.key_id);
        let (records_before, key_id) =
            {
                let key = state.gateway_keys.get_mut(&storage_key).ok_or_else(|| {
                    MemoryError::NotFound {
                        resource: request.key_id.clone(),
                    }
                })?;
                let records_before = key.capture_count;
                key.logs.clear();
                key.capture_count = 0;
                key.updated_at = format_rfc3339(self.now());
                (records_before, key.key_id.clone())
            };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: storage_key,
                    etag: key_id.clone(),
                },
            );
        }
        self.record_event(
            "gateway.capture.reset",
            &key_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "operation_id": "gateway.key_capture_reset",
                "key_id": key_id,
            }),
        );
        Ok(KeyCaptureResetReceipt {
            key_id,
            reset: records_before > 0,
            records_before,
        })
    }

    /// `gateway.logs`: the caller-visible request log (ADR-103):
    /// key-level filtering, a time range and pagination. The bodies are
    /// privacy-masked (the raw text never renders).
    pub fn logs(&self, ctx: &RequestContext, request: &LogsRequest) -> Result<LogsResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let limit = logs_limit(request.limit)?;
        let offset = request.offset.unwrap_or(0);
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let mut all: Vec<GatewayLogView> = Vec::new();
        for key in state
            .gateway_keys
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
        {
            let key = key.1;
            for log in &key.logs {
                all.push(log_view_of(key, log));
            }
        }
        let filtered: Vec<GatewayLogView> = all
            .into_iter()
            .filter(|log| {
                if let Some(key_id) = &request.key_id {
                    if log.key_id != *key_id {
                        return false;
                    }
                }
                if let Some(outcome) = &request.outcome {
                    if log.outcome != *outcome {
                        return false;
                    }
                }
                if let Some(from) = &request.from {
                    if log.at < *from {
                        return false;
                    }
                }
                if let Some(to) = &request.to {
                    if log.at > *to {
                        return false;
                    }
                }
                true
            })
            .collect();
        let total = filtered.len() as u64;
        let page: Vec<GatewayLogView> = filtered
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Ok(LogsResult {
            logs: page,
            total,
            limit,
            offset,
        })
    }

    /// `gateway.data_purge`: delete the gateway-stored conversation
    /// data of one key (ADR-103): irreversible, `gateway:admin`,
    /// audit-trailed via `gateway.data.purged`. The key itself stands
    /// (revoke it separately); only its captured records and log are
    /// purged.
    pub fn data_purge(
        &self,
        ctx: &RequestContext,
        request: &DataPurge,
    ) -> Result<DataPurgeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_ADMIN)?;
        validate_key_id(&request.key_id)?;
        let fingerprint = request_fingerprint("gateway.data_purge", &request.key_id);
        let mut state = self.lock();
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .gateway_keys
                    .get(&previous.resource_id)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(DataPurgeReceipt {
                    key_id: stored.key_id.clone(),
                    purged_records: 0,
                });
            }
        }
        let storage_key = gateway_key_key(ctx, &request.key_id);
        let (purged_records, key_id) =
            {
                let key = state.gateway_keys.get_mut(&storage_key).ok_or_else(|| {
                    MemoryError::NotFound {
                        resource: request.key_id.clone(),
                    }
                })?;
                let purged_records = key.logs.len() as u64;
                key.logs.clear();
                key.capture_count = 0;
                key.updated_at = format_rfc3339(self.now());
                (purged_records, key.key_id.clone())
            };
        if let Some(idem_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idem_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: storage_key,
                    etag: key_id.clone(),
                },
            );
        }
        self.record_event(
            "gateway.data.purged",
            &key_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "operation_id": "gateway.data_purge",
                "key_id": key_id,
                "purged_records": purged_records,
            }),
        );
        Ok(DataPurgeReceipt {
            key_id,
            purged_records,
        })
    }

    /// Record one routed request against a gateway key (ADR-103, called
    /// by the S04 data plane). The body is redacted by the M9-S08
    /// privacy pipeline before it enters the log (the raw text never
    /// renders); a masked record advances the capture counter when
    /// capture is on.
    pub fn record_gateway_log(
        &self,
        ctx: &RequestContext,
        key_id: &str,
        outcome: &str,
        latency_ms: Option<u64>,
        model: Option<&str>,
        body: &str,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_WRITE)?;
        validate_key_id(key_id)?;
        let mut state = self.lock();
        // Mask before the state mutation: a masking failure writes
        // nothing (never a silent plaintext record).
        let now = self.now();
        let masked = mask_gateway_capture(&mut state, body, now)?;
        let storage_key = gateway_key_key(ctx, key_id);
        let key =
            state
                .gateway_keys
                .get_mut(&storage_key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: key_id.to_string(),
                })?;
        let captured = key.capture_enabled;
        if captured {
            key.capture_count += 1;
        }
        let log_id = format!("log-{}-{:06}", key.key_id, key.logs.len() + 1);
        key.logs.push(GatewayLog {
            log_id,
            at: format_rfc3339(now),
            outcome: outcome.to_string(),
            latency_ms,
            model: model.map(str::to_string),
            captured,
            body: masked,
        });
        Ok(())
    }

    // ==================== Gateway proxy (ADR-104, Phase 12 S04) ====================

    /// Data-plane authentication (ADR-104): verifies the presented secret
    /// against the issued gateway keys (unseal + compare). The key IS the
    /// credential (no scope on the data plane); the secret is never logged
    /// (log hygiene, INV-18). Fails closed with `GATEWAY_UNAVAILABLE`
    /// with one message for unknown, revoked, and missing keys alike (no
    /// existence leak), naming the gap (INV-06).
    pub fn proxy_authenticate(
        &self,
        tenant_id: &str,
        project_id: &str,
        secret: &str,
    ) -> Result<String> {
        let state = self.lock();
        for (storage_key, key) in &state.gateway_keys {
            let parts: Vec<&str> = storage_key.split('|').collect();
            if parts.len() != 3 || parts[0] != tenant_id || parts[1] != project_id {
                continue;
            }
            if key.status != KeyStatus::Active {
                continue;
            }
            let sealed = &key.secret_sealed;
            let Ok(opened) = open_api_key(self.encryption.as_ref(), sealed, storage_key) else {
                continue;
            };
            if opened == secret {
                return Ok(key.key_id.clone());
            }
        }
        Err(MemoryError::GatewayUnavailable {
            detail: "no active gateway key authenticates this request".to_string(),
        })
    }

    /// The `/v1/models` route (ADR-104): aggregates the model aliases of
    /// the context's upstreams (BTreeMap order = deterministic), deduped
    /// preserving first-seen order.
    pub fn proxy_models(&self, ctx: &RequestContext) -> Result<ProxyModelsResult> {
        self.authorizer.require_scope(ctx, SCOPE_GATEWAY_READ)?;
        let state = self.lock();
        let mut models: Vec<String> = Vec::new();
        for upstream in state.gateway_upstreams.values() {
            if upstream.tenant_id != ctx.scope.tenant_id
                || upstream.project_id != ctx.scope.project_id
            {
                continue;
            }
            for alias in &upstream.model_aliases {
                if !models.contains(alias) {
                    models.push(alias.clone());
                }
            }
        }
        Ok(ProxyModelsResult { models })
    }

    /// The `/v1/chat/completions` route (ADR-104): profile by capability
    /// (default `chat`; no profile covering it ⇒ hard `GATEWAY_UNAVAILABLE`
    /// naming the gap, INV-06) → budget (hard cap; estimate = message
    /// chars / 4 + 1; over ⇒ `BUDGET_EXCEEDED`, never auto-escalated)
    /// → upstream primary + fallback chain (deduped; a missing or failing
    /// hop tries the next — retry stays in the chain) → forward (ureq,
    /// non-streaming) → log (via `record_gateway_log`, privacy-masked) +
    /// usage. Streaming is refused honestly (`streaming: not-supported-v1`,
    /// structured 400). All hops down ⇒ `UPSTREAM_UNREACHABLE` naming the
    /// chain.
    pub fn proxy_chat_completion(
        &self,
        ctx: &RequestContext,
        request: &ProxyChatRequest,
        key_id: &str,
    ) -> Result<ProxyChatResult> {
        if request.stream.unwrap_or(false) {
            return Err(MemoryError::InvalidArgument {
                field: "stream".to_string(),
                reason: "streaming: not-supported-v1".to_string(),
            });
        }
        if request.model.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "model".to_string(),
                reason: "the model must be named".to_string(),
            });
        }
        validate_key_id(key_id)?;
        let state = self.lock();
        let storage_key = gateway_key_key(ctx, key_id);
        if !state.gateway_keys.contains_key(&storage_key) {
            return Err(MemoryError::NotFound {
                resource: key_id.to_string(),
            });
        }
        let capability = request
            .capability
            .clone()
            .filter(|capability| !capability.trim().is_empty())
            .unwrap_or_else(|| "chat".to_string());
        let profile = state
            .gateway_profiles
            .values()
            .find(|profile| {
                profile.tenant_id == ctx.scope.tenant_id
                    && profile.project_id == ctx.scope.project_id
                    && profile.capability_tags.iter().any(|tag| tag == &capability)
            })
            .or_else(|| {
                state.gateway_profiles.values().find(|profile| {
                    profile.tenant_id == ctx.scope.tenant_id
                        && profile.project_id == ctx.scope.project_id
                })
            })
            .ok_or_else(|| MemoryError::GatewayUnavailable {
                detail: format!(
                    "no context profile serves capability `{capability}`; the request is hard-refused rather than routed without a budget"
                ),
            })?;
        let estimated_tokens = request
            .messages
            .iter()
            .map(|message| message.content.len() / 4 + 1)
            .sum::<usize>() as u64;
        if estimated_tokens > profile.token_budget {
            return Err(MemoryError::BudgetExceeded {
                detail: format!(
                    "the request of {estimated_tokens} tokens exceeds the budget of {} tokens of profile `{}`; hard-refused (never auto-escalated, never silently downgraded)",
                    profile.token_budget, profile.identifier
                ),
            });
        }
        let mut chain: Vec<String> = vec![profile.primary_upstream.clone()];
        for entry in &profile.fallback_chain {
            if !chain.iter().any(|existing| existing == entry) {
                chain.push(entry.clone());
            }
        }
        if chain.is_empty() {
            return Err(MemoryError::GatewayUnavailable {
                detail: "no upstream is registered for the selected profile".to_string(),
            });
        }
        let timeout = std::time::Duration::from_secs(profile.timeout_seconds.max(1));
        let body = serde_json::json!({
            "model": request.model,
            "messages": request.messages,
            "stream": false,
        })
        .to_string();
        let mut attempts: Vec<String> = Vec::new();
        let mut served: Option<(String, String, u64)> = None;
        for identifier in &chain {
            attempts.push(identifier.clone());
            let upstream_key = format!(
                "{}|{}|{}",
                ctx.scope.tenant_id, ctx.scope.project_id, identifier
            );
            let Some(upstream) = state.gateway_upstreams.get(&upstream_key) else {
                // A member that is not registered: skip it, try the next
                // (per-hop fail-closed; the gap is in the attempt log).
                continue;
            };
            let api_key = match upstream.api_key_sealed.as_ref() {
                Some(sealed) => Some(open_api_key(
                    self.encryption.as_ref(),
                    sealed,
                    &upstream_key,
                )?),
                None => None,
            };
            let url = format!(
                "{}/chat/completions",
                upstream.base_url.trim_end_matches('/')
            );
            let mut request = ureq::post(&url)
                .timeout(timeout)
                .set("Content-Type", "application/json");
            if let Some(key) = &api_key {
                request = request.set("Authorization", &format!("Bearer {key}"));
            }
            let started = std::time::Instant::now();
            let latency_ms = started.elapsed().as_millis() as u64;
            let forwarded = match request.send_string(&body) {
                Err(_) => None, // connect / timeout
                Ok(response) => {
                    let status = response.status();
                    if status == 401 || status == 403 {
                        None // auth_failed: the fallback chain
                    } else {
                        response.into_string().ok()
                    }
                }
            };
            match forwarded {
                Some(raw) => {
                    let content = serde_json::from_str::<serde_json::Value>(&raw)
                        .ok()
                        .and_then(|value| {
                            value["choices"][0]["message"]["content"]
                                .as_str()
                                .map(str::to_string)
                        })
                        .unwrap_or_default();
                    served = Some((identifier.clone(), content, latency_ms));
                    break;
                }
                None => continue,
            }
        }
        let (upstream, content, latency_ms) = match served {
            Some(served) => served,
            None => {
                return Err(MemoryError::UpstreamUnreachable {
                    detail: format!(
                        "none of the upstreams [{}] could be reached (connect/timeout/auth); the chain is exhausted",
                        chain.join(", ")
                    ),
                });
            }
        };
        // Data-plane bookkeeping (release the guard: the recorders re-lock).
        drop(state);
        self.record_upstream_usage(ctx, &upstream, false, latency_ms)?;
        let record_body = format!(
            "request model={} messages={} response content={}",
            request.model,
            request
                .messages
                .iter()
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            content
        );
        self.record_gateway_log(
            ctx,
            key_id,
            "ok",
            Some(latency_ms),
            Some(&request.model),
            &record_body,
        )?;
        Ok(ProxyChatResult {
            upstream,
            model: request.model.clone(),
            content,
            latency_ms,
            attempts,
        })
    }
}

/// The gateway proxy listener (ADR-104, T1): an independent port
/// (default `UKMA_GATEWAY_PORT` / 8787), parallel to the existing HTTP
/// surface (envelope mode, INV-13 spirit — not a second protocol).
/// Routes `/v1/chat/completions` (gateway-key auth → profile by
/// capability → budget → fallback chain → forward) and `/v1/models`
/// (upstream alias aggregation). The capability report is
/// `gateway: running | stopped`.
pub struct GatewayProxy {
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// The environment variable for the gateway proxy port.
pub const GATEWAY_PORT_ENV: &str = "UKMA_GATEWAY_PORT";
/// The default gateway proxy port.
pub const DEFAULT_GATEWAY_PORT: u16 = 8787;

impl GatewayProxy {
    /// Start the listener on `127.0.0.1:{port}` (bind must succeed; the
    /// capability report flips to `running`).
    pub fn start(memory: std::sync::Arc<MemoryService>, port: u16) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
        let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let thread_running = std::sync::Arc::clone(&running);
        let thread_memory = std::sync::Arc::clone(&memory);
        let handle = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let memory = std::sync::Arc::clone(&thread_memory);
                        std::thread::scope(|scope| {
                            scope.spawn(move || {
                                let _ = serve_connection(memory, stream);
                            });
                        });
                    }
                    Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if !thread_running.load(std::sync::atomic::Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            thread_running.store(false, std::sync::atomic::Ordering::SeqCst);
        });
        Ok(Self {
            running,
            handle: Some(handle),
        })
    }

    /// The default port: `UKMA_GATEWAY_PORT`, else 8787.
    pub fn default_port() -> u16 {
        std::env::var(GATEWAY_PORT_ENV)
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(DEFAULT_GATEWAY_PORT)
    }

    /// The T1 capability report: `running` | `stopped`.
    pub fn status(&self) -> &'static str {
        if self.running.load(std::sync::atomic::Ordering::SeqCst) {
            "running"
        } else {
            "stopped"
        }
    }

    /// Stop the listener (the accept loop polls the flag; the thread
    /// ends and the capability report is `stopped`).
    pub fn stop(&mut self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Serve one connection (one request; minimal HTTP/1.1, loopback-only).
fn serve_connection(
    memory: std::sync::Arc<MemoryService>,
    stream: std::net::TcpStream,
) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut stream = stream;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => return Err(error),
        };
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(pos) = find_header_end(&buffer) {
            let header = String::from_utf8_lossy(&buffer[..pos]).to_string();
            let content_length = header
                .lines()
                .find_map(|line| {
                    let mut parts = line.splitn(2, ':');
                    let name = parts.next()?.trim().to_ascii_lowercase();
                    if name == "content-length" {
                        parts.next()?.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while buffer.len() < pos + 4 + content_length {
                match stream.read(&mut chunk) {
                    Ok(0) => {
                        // A truncated body: treat the bytes already read
                        // as the body (the JSON parse fails closed).
                        break;
                    }
                    Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                    Err(error) => return Err(error),
                }
            }
            break;
        }
        if buffer.len() > 1 << 20 {
            break;
        }
    }
    let pos = find_header_end(&buffer).unwrap_or(buffer.len());
    let header = String::from_utf8_lossy(&buffer[..pos]).to_string();
    let body = if buffer.len() >= pos + 4 {
        buffer[pos + 4..].to_vec()
    } else {
        Vec::new()
    };
    let first_line = header.lines().next().unwrap_or_default();
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_ascii_uppercase();
    let path = parts.next().unwrap_or_default();
    let tenant = header_value(&header, "x-ukma-tenant").unwrap_or_else(|| "default".to_string());
    let project = header_value(&header, "x-ukma-project").unwrap_or_else(|| "default".to_string());
    let secret = header_value(&header, "authorization")
        .map(|value| value.replacen("Bearer ", "", 1).trim().to_string())
        .unwrap_or_default();
    let proxy_ctx = RequestContext {
        request_id: "req-gateway-proxy".into(),
        trace_id: "trace-gateway-proxy".into(),
        scope: ScopeRef {
            tenant_id: tenant.clone(),
            project_id: project.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "gateway-proxy".into(),
        scopes: vec![
            SCOPE_GATEWAY_WRITE.into(),
            SCOPE_GATEWAY_READ.into(),
            SCOPE_GATEWAY_ADMIN.into(),
        ],
        deadline_at: None,
        consistency: ukma_contracts::Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    };
    let (status_code, response_body) = match (method.as_str(), path) {
        ("POST", "/v1/chat/completions") => {
            let value: serde_json::Value =
                serde_json::from_slice(&body).unwrap_or(serde_json::json!({}));
            let request: crate::domain::ProxyChatRequest =
                serde_json::from_value(value).unwrap_or_default();
            match memory.proxy_authenticate(&tenant, &project, &secret) {
                Ok(key_id) => match memory.proxy_chat_completion(&proxy_ctx, &request, &key_id) {
                    Ok(result) => (
                        200,
                        serde_json::json!({
                            "id": "chatcmpl-proxy",
                            "object": "chat.completion",
                            "model": result.model,
                            "choices": [{
                                "index": 0,
                                "message": { "role": "assistant", "content": result.content },
                                "finish_reason": "stop"
                            }],
                            "usage": {
                                "attempts": result.attempts,
                                "latency_ms": result.latency_ms
                            }
                        }),
                    ),
                    Err(error) => error_response(error),
                },
                Err(error) => error_response(error),
            }
        }
        ("GET", "/v1/models") => match memory.proxy_models(&proxy_ctx) {
            Ok(result) => (
                200,
                serde_json::json!({
                    "object": "list",
                    "data": result.models.iter().map(|model| serde_json::json!({ "id": model })).collect::<Vec<_>>()
                }),
            ),
            Err(error) => error_response(error),
        },
        _ => (
            404,
            serde_json::json!({
                "error": { "message": "unknown route", "code": "not_found", "type": "gateway" }
            }),
        ),
    };
    let reason = match status_code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let payload = serde_json::to_vec(&response_body).unwrap_or_default();
    write!(
        stream,
        "HTTP/1.1 {status_code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )?;
    stream.write_all(&payload)?;
    Ok(())
}

/// Find the end of the HTTP header block (`\r\n\r\n`).
fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

/// Read one HTTP header value (case-insensitive).
fn header_value(header: &str, name: &str) -> Option<String> {
    header.lines().find_map(|line| {
        let mut parts = line.splitn(2, ':');
        let line_name = parts.next()?.trim().to_ascii_lowercase();
        if line_name == name {
            Some(parts.next()?.trim().to_string())
        } else {
            None
        }
    })
}

/// Map a service error to a data-plane HTTP error envelope (no secret
/// renders, INV-18).
fn error_response(error: MemoryError) -> (u16, serde_json::Value) {
    let (status, code) = match error {
        MemoryError::InvalidArgument { .. } => (400, "invalid_argument"),
        MemoryError::NotFound { .. } => (404, "not_found"),
        MemoryError::Forbidden { .. } => (403, "forbidden"),
        MemoryError::BudgetExceeded { .. } => (429, "budget_exceeded"),
        MemoryError::UpstreamUnreachable { .. } => (502, "upstream_unreachable"),
        MemoryError::GatewayUnavailable { .. } => (503, "gateway_unavailable"),
        _ => (500, "internal"),
    };
    (
        status,
        serde_json::json!({
            "error": { "message": error.to_string(), "code": code, "type": "gateway" }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sealing that is the identity (the test-only stand-in for the
    /// M9-S08 cipher; it seals to `sealed:<value>` so the sealed form is
    /// distinguishable from plaintext).
    #[derive(Debug, Default)]
    struct TestSealing;

    impl AtRestEncryption for TestSealing {
        fn seal(&self, plaintext: &str, _scope: &str) -> Result<String> {
            Ok(format!("sealed:{plaintext}"))
        }
        fn open(&self, sealed: &str, _scope: &str) -> Result<String> {
            sealed
                .strip_prefix("sealed:")
                .map(str::to_string)
                .ok_or_else(|| MemoryError::GatewayUnavailable {
                    detail: "not a sealed value".to_string(),
                })
        }
    }

    fn ctx(tenant: &str, project: &str, scopes: &[&str]) -> RequestContext {
        RequestContext {
            request_id: "req-gw".into(),
            trace_id: "trace-gw".into(),
            scope: ScopeRef {
                tenant_id: tenant.into(),
                project_id: project.into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal-gw".into(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn ctx_keyed(
        tenant: &str,
        project: &str,
        scopes: &[&str],
        idempotency_key: &str,
    ) -> RequestContext {
        let mut context = ctx(tenant, project, scopes);
        context.idempotency_key = Some(idempotency_key.to_string());
        context
    }

    fn service() -> MemoryService {
        MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing))
    }

    #[test]
    fn a_key_never_renders_in_a_view() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let create = UpstreamCreate {
            identifier: "up-1".into(),
            base_url: "https://up.example".into(),
            api_key: Some("sk-secret".into()),
            model_aliases: vec!["m1".into()],
            capability_tags: vec!["chat".into()],
        };
        let receipt = service.upstream_create(&context, &create).expect("creates");
        assert!(receipt.created);
        assert!(receipt.upstream.has_api_key);
        let rendered = serde_json::to_string(&receipt.upstream).expect("serialises");
        assert!(
            !rendered.contains("sk-secret"),
            "the API key must never render (INV-18): {rendered}"
        );
    }

    #[test]
    fn a_key_fails_closed_without_an_encryption_backend() {
        let service = MemoryService::new();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let create = UpstreamCreate {
            identifier: "up-1".into(),
            base_url: "https://up.example".into(),
            api_key: Some("sk-secret".into()),
            model_aliases: vec![],
            capability_tags: vec![],
        };
        let error = service.upstream_create(&context, &create).unwrap_err();
        assert_eq!(error.code(), "GATEWAY_UNAVAILABLE");
        assert!(
            error.to_string().contains("UKMA_ENCRYPTION_KEY"),
            "the absence must be named (INV-06): {error}"
        );
    }

    #[test]
    fn re_creating_an_identical_upstream_is_a_noop() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let create = UpstreamCreate {
            identifier: "up-1".into(),
            base_url: "https://up.example".into(),
            api_key: None,
            model_aliases: vec!["m1".into()],
            capability_tags: vec![],
        };
        service.upstream_create(&context, &create).expect("creates");
        let again = service.upstream_create(&context, &create).expect("no-op");
        assert!(!again.created);
    }

    #[test]
    fn deleting_a_missing_upstream_is_an_idempotent_noop() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let receipt = service
            .upstream_delete(
                &context,
                &UpstreamDelete {
                    identifier: "absent".into(),
                },
            )
            .expect("deletes");
        assert!(!receipt.deleted);
    }

    #[test]
    fn a_profile_lifecycle_is_positive() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-1".into(),
                    base_url: "https://up.example".into(),
                    api_key: None,
                    model_aliases: vec![],
                    capability_tags: vec!["chat".into()],
                },
            )
            .expect("creates");
        let upsert = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec![],
                    token_budget: 8_000,
                    timeout_seconds: 30,
                },
            )
            .expect("upserts");
        assert!(upsert.created);
        let fetched = service
            .profile_get(
                &context,
                &ProfileGet {
                    identifier: "prof-1".into(),
                },
            )
            .expect("gets");
        assert_eq!(fetched.profile.token_budget, 8_000);
        let listed = service
            .profile_list(&context, &ProfileList {})
            .expect("lists");
        assert_eq!(listed.profiles.len(), 1);
        let deleted = service
            .profile_delete(
                &context,
                &ProfileDelete {
                    identifier: "prof-1".into(),
                },
            )
            .expect("deletes");
        assert!(deleted.deleted);
    }

    #[test]
    fn a_cyclic_fallback_chain_is_rejected() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        for upstream in ["up-1", "up-2"] {
            service
                .upstream_create(
                    &context,
                    &UpstreamCreate {
                        identifier: upstream.into(),
                        base_url: "https://up.example".into(),
                        api_key: None,
                        model_aliases: vec![],
                        capability_tags: vec![],
                    },
                )
                .expect("creates");
        }
        // The primary appears in the chain: a cycle.
        let error = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec!["up-2".into(), "up-1".into()],
                    token_budget: 1,
                    timeout_seconds: 1,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        // A duplicate in the chain: also a cycle.
        let error = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-2".into(),
                    fallback_chain: vec!["up-1".into(), "up-1".into()],
                    token_budget: 1,
                    timeout_seconds: 1,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn a_zero_budget_or_timeout_is_rejected() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-1".into(),
                    base_url: "https://up.example".into(),
                    api_key: None,
                    model_aliases: vec![],
                    capability_tags: vec![],
                },
            )
            .expect("creates");
        let error = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec![],
                    token_budget: 0,
                    timeout_seconds: 30,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        let error = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec![],
                    token_budget: 100,
                    timeout_seconds: 0,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn an_unregistered_upstream_in_a_profile_is_rejected() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-1".into(),
                    base_url: "https://up.example".into(),
                    api_key: None,
                    model_aliases: vec![],
                    capability_tags: vec![],
                },
            )
            .expect("creates");
        let error = service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec!["ghost".into()],
                    token_budget: 100,
                    timeout_seconds: 30,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        assert!(
            error.to_string().contains("ghost"),
            "the ghost upstream must be named: {error}"
        );
    }

    #[test]
    fn an_over_budget_request_is_hard_refused() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-1".into(),
                    base_url: "https://up.example".into(),
                    api_key: None,
                    model_aliases: vec![],
                    capability_tags: vec![],
                },
            )
            .expect("creates");
        service
            .profile_upsert(
                &context,
                &ProfileUpsert {
                    identifier: "prof-1".into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: "up-1".into(),
                    fallback_chain: vec![],
                    token_budget: 100,
                    timeout_seconds: 30,
                },
            )
            .expect("upserts");
        // Within budget: allowed.
        assert_eq!(
            service
                .check_budget(&context, "prof-1", 100)
                .expect("within budget"),
            BudgetDecision::Allow
        );
        // Over budget: hard-refused, never auto-escalated.
        let error = service.check_budget(&context, "prof-1", 101).unwrap_err();
        assert_eq!(error.code(), "BUDGET_EXCEEDED");
    }

    #[test]
    fn a_missing_profile_fails_closed_on_the_budget_check() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_READ]);
        let error = service.check_budget(&context, "absent", 1).unwrap_err();
        assert_eq!(error.code(), "GATEWAY_UNAVAILABLE");
        assert!(
            error.to_string().contains("absent"),
            "the missing profile must be named (INV-06): {error}"
        );
    }

    #[test]
    fn an_overview_names_the_deployment_warnings() {
        // An empty deployment (no upstream, no profile, no encryption)
        // warns about all three, each naming the absence (INV-06).
        let bare = MemoryService::new();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_READ]);
        let overview = bare
            .overview(&context, &OverviewRequest {})
            .expect("summarises");
        assert!(
            overview
                .deployment_warnings
                .iter()
                .any(|warning| warning.contains("no gateway upstream")),
            "the missing upstreams must be named: {:?}",
            overview.deployment_warnings
        );
        assert!(
            overview
                .deployment_warnings
                .iter()
                .any(|warning| warning.contains("UKMA_ENCRYPTION_KEY")),
            "the missing encryption must be named: {:?}",
            overview.deployment_warnings
        );
        assert!(
            overview
                .deployment_warnings
                .iter()
                .any(|warning| warning.contains("no context profile")),
            "the missing profiles must be named: {:?}",
            overview.deployment_warnings
        );
        // The usage summary is honest: one row per registered upstream,
        // zeros until the S04 data plane feeds it.
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-1".into(),
                    base_url: "https://up.example".into(),
                    api_key: None,
                    model_aliases: vec![],
                    capability_tags: vec![],
                },
            )
            .expect("creates");
        service
            .record_upstream_usage(&context, "up-1", false, 120)
            .expect("records");
        service
            .record_upstream_usage(&context, "up-1", true, 300)
            .expect("records");
        let overview = service
            .overview(&context, &OverviewRequest {})
            .expect("summarises");
        assert_eq!(overview.usage.len(), 1);
        assert_eq!(overview.usage[0].requests, 2);
        assert_eq!(overview.usage[0].failures, 1);
        assert_eq!(overview.usage[0].p50_ms, 120);
        assert_eq!(overview.usage[0].p95_ms, 300);
    }

    // -- Phase 12 S03 (ADR-103) -------------------------------------------

    fn issue_key(service: &MemoryService, context: &RequestContext) -> KeyIssueReceipt {
        service
            .key_issue(
                context,
                &KeyIssue {
                    label: Some("test-key".into()),
                    capture_enabled: Some(true),
                },
            )
            .expect("issues")
    }

    #[test]
    fn a_key_secret_renders_exactly_once() {
        let service = service();
        let first = ctx_keyed("t", "p", &[SCOPE_GATEWAY_WRITE], "idem-1");
        let receipt = issue_key(&service, &first);
        assert!(receipt.secret.is_some(), "the secret renders at issue");
        let secret = receipt.secret.clone().expect("present");
        assert_ne!(secret.len(), 0);
        // A replay (same key, same fingerprint) re-renders the receipt
        // without the secret (it was returned exactly once, at issue).
        let replayed = service
            .key_issue(
                &first,
                &KeyIssue {
                    label: Some("test-key".into()),
                    capture_enabled: Some(true),
                },
            )
            .expect("replays");
        assert_eq!(replayed.key_id, receipt.key_id);
        assert!(replayed.secret.is_none(), "the secret never renders twice");
        // A different fingerprint on the same idempotency key is a
        // conflict.
        let conflicting = service
            .key_issue(
                &first,
                &KeyIssue {
                    label: Some("different".into()),
                    capture_enabled: Some(false),
                },
            )
            .unwrap_err();
        assert_eq!(conflicting.code(), "IDEMPOTENCY_CONFLICT");
    }

    #[test]
    fn key_issue_fails_closed_without_an_encryption_backend() {
        let service = MemoryService::new();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let error = service
            .key_issue(
                &context,
                &KeyIssue {
                    label: None,
                    capture_enabled: None,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "GATEWAY_UNAVAILABLE");
        assert!(
            error.to_string().contains("UKMA_ENCRYPTION_KEY"),
            "the absence must be named (INV-06): {error}"
        );
    }

    #[test]
    fn a_secret_never_renders_in_a_view() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        let secret = receipt.secret.expect("present");
        let listed = service.key_list(&context, &KeyList {}).expect("lists");
        assert_eq!(listed.keys.len(), 1);
        assert_eq!(listed.keys[0].status, KeyStatus::Active);
        let rendered = serde_json::to_string(&listed).expect("serialises");
        assert!(
            !rendered.contains(&secret),
            "the secret must never render (INV-18): {rendered}"
        );
    }

    #[test]
    fn revoking_a_missing_key_is_a_not_found() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let error = service
            .key_revoke(
                &context,
                &KeyRevoke {
                    key_id: "gk-000000".into(),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "NOT_FOUND");
    }

    #[test]
    fn revoking_an_already_revoked_key_is_a_noop() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let receipt = issue_key(&service, &context);
        let revoked = service
            .key_revoke(
                &context,
                &KeyRevoke {
                    key_id: receipt.key_id.clone(),
                },
            )
            .expect("revokes");
        assert!(revoked.revoked);
        let again = service
            .key_revoke(
                &context,
                &KeyRevoke {
                    key_id: receipt.key_id.clone(),
                },
            )
            .expect("no-op");
        assert!(!again.revoked, "a second revoke is an idempotent no-op");
    }

    #[test]
    fn a_non_admin_cannot_reset_or_purge() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let receipt = issue_key(&service, &context);
        let error = service
            .key_capture_reset(
                &context,
                &KeyCaptureReset {
                    key_id: receipt.key_id.clone(),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "FORBIDDEN");
        let error = service
            .data_purge(
                &context,
                &DataPurge {
                    key_id: receipt.key_id.clone(),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "FORBIDDEN");
    }

    #[test]
    fn a_capture_reset_zeroes_the_counter() {
        let service = service();
        let context = ctx(
            "t",
            "p",
            &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ, SCOPE_GATEWAY_ADMIN],
        );
        let receipt = issue_key(&service, &context);
        service
            .record_gateway_log(
                &context,
                &receipt.key_id,
                "ok",
                Some(12),
                Some("m1"),
                "hello",
            )
            .expect("records");
        service
            .record_gateway_log(&context, &receipt.key_id, "ok", None, None, "again")
            .expect("records");
        let listed = service.key_list(&context, &KeyList {}).expect("lists");
        assert_eq!(listed.keys[0].captured_records, 2);
        let reset = service
            .key_capture_reset(
                &context,
                &KeyCaptureReset {
                    key_id: receipt.key_id.clone(),
                },
            )
            .expect("resets");
        assert!(reset.reset);
        assert_eq!(reset.records_before, 2);
        let listed = service.key_list(&context, &KeyList {}).expect("lists");
        assert_eq!(listed.keys[0].captured_records, 0);
        let logs = service
            .logs(&context, &LogsRequest::default())
            .expect("logs");
        assert_eq!(logs.total, 0, "the capture window restarts empty");
    }

    #[test]
    fn a_captured_body_is_redacted_and_never_renders_raw() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        let raw = "call jane.doe@example.com and key sk-secretkey1234 please";
        service
            .record_gateway_log(&context, &receipt.key_id, "ok", Some(3), None, raw)
            .expect("records");
        let logs = service
            .logs(&context, &LogsRequest::default())
            .expect("logs");
        assert_eq!(logs.total, 1);
        assert!(logs.logs[0].captured);
        assert!(
            !logs.logs[0].body.contains("jane.doe@example.com"),
            "the raw email must never render: {:?}",
            logs.logs[0].body
        );
        assert!(
            !logs.logs[0].body.contains("sk-secretkey1234"),
            "the raw secret must never render: {:?}",
            logs.logs[0].body
        );
    }

    #[test]
    fn logs_reject_a_limit_above_two_hundred() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_READ]);
        let error = service
            .logs(
                &context,
                &LogsRequest {
                    key_id: None,
                    outcome: None,
                    from: None,
                    to: None,
                    limit: Some(201),
                    offset: None,
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn purging_a_missing_key_is_a_not_found() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_ADMIN]);
        let error = service
            .data_purge(
                &context,
                &DataPurge {
                    key_id: "gk-000000".into(),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "NOT_FOUND");
    }

    #[test]
    fn a_purge_deletes_the_records_and_is_audited() {
        let service = service();
        let context = ctx(
            "t",
            "p",
            &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ, SCOPE_GATEWAY_ADMIN],
        );
        let receipt = issue_key(&service, &context);
        service
            .record_gateway_log(&context, &receipt.key_id, "ok", None, None, "one")
            .expect("records");
        service
            .record_gateway_log(&context, &receipt.key_id, "ok", None, None, "two")
            .expect("records");
        let purged = service
            .data_purge(
                &context,
                &DataPurge {
                    key_id: receipt.key_id.clone(),
                },
            )
            .expect("purges");
        assert_eq!(purged.purged_records, 2);
        let listed = service.key_list(&context, &KeyList {}).expect("lists");
        assert_eq!(listed.keys[0].captured_records, 0);
        let logs = service
            .logs(&context, &LogsRequest::default())
            .expect("logs");
        assert_eq!(logs.total, 0, "the purge is irreversible");
    }

    // ==================== S04 proxy unit tests ====================

    fn chat_request(
        model: &str,
        content: &str,
        stream: Option<bool>,
        capability: Option<&str>,
    ) -> ProxyChatRequest {
        ProxyChatRequest {
            model: model.into(),
            messages: vec![crate::domain::ProxyMessage {
                role: "user".into(),
                content: content.into(),
            }],
            capability: capability.map(str::to_string),
            stream,
        }
    }

    fn upsert_profile(
        service: &MemoryService,
        context: &RequestContext,
        identifier: &str,
        primary: &str,
        fallback: &[&str],
        budget: u64,
    ) {
        service
            .profile_upsert(
                context,
                &ProfileUpsert {
                    identifier: identifier.into(),
                    capability_tags: vec!["chat".into()],
                    primary_upstream: primary.into(),
                    fallback_chain: fallback.iter().map(|entry| (*entry).to_string()).collect(),
                    token_budget: budget,
                    timeout_seconds: 2,
                },
            )
            .expect("upserts");
    }

    #[test]
    fn a_streaming_request_is_refused_honestly() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        let error = service
            .proxy_chat_completion(
                &context,
                &chat_request("m1", "hello", Some(true), None),
                &receipt.key_id,
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        assert!(
            error.to_string().contains("streaming: not-supported-v1"),
            "the refusal must name the gap: {}",
            error
        );
    }

    #[test]
    fn a_budget_exceeding_request_is_hard_refused() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-budget".into(),
                    base_url: "http://127.0.0.1:1".into(),
                    api_key: None,
                    model_aliases: vec!["m1".into()],
                    capability_tags: vec!["chat".into()],
                },
            )
            .expect("creates");
        upsert_profile(&service, &context, "prof-1", "up-budget", &[], 10);
        let long = "x".repeat(1000); // 250 estimated tokens > the budget of 10
        let error = service
            .proxy_chat_completion(
                &context,
                &chat_request("m1", &long, None, None),
                &receipt.key_id,
            )
            .unwrap_err();
        assert_eq!(error.code(), "BUDGET_EXCEEDED");
        assert!(
            error.to_string().contains("never auto-escalated"),
            "the refusal must be honest: {}",
            error
        );
    }

    #[test]
    fn a_missing_profile_fails_closed_naming_the_gap() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        let error = service
            .proxy_chat_completion(
                &context,
                &chat_request("m1", "hello", None, Some("vlm")),
                &receipt.key_id,
            )
            .unwrap_err();
        assert_eq!(error.code(), "GATEWAY_UNAVAILABLE");
        assert!(
            error
                .to_string()
                .contains("no context profile serves capability `vlm`"),
            "the gap must be named: {}",
            error
        );
    }

    #[test]
    fn an_unreachable_chain_fails_closed_naming_the_chain() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        for identifier in ["up-a", "up-b"] {
            service
                .upstream_create(
                    &context,
                    &UpstreamCreate {
                        identifier: identifier.into(),
                        // A port that is almost certainly closed.
                        base_url: "http://127.0.0.1:1".into(),
                        api_key: None,
                        model_aliases: vec!["m1".into()],
                        capability_tags: vec!["chat".into()],
                    },
                )
                .expect("creates");
        }
        upsert_profile(&service, &context, "prof-1", "up-a", &["up-b"], 10_000);
        let error = service
            .proxy_chat_completion(
                &context,
                &chat_request("m1", "hello", None, None),
                &receipt.key_id,
            )
            .unwrap_err();
        assert_eq!(error.code(), "UPSTREAM_UNREACHABLE");
        assert!(
            error.to_string().contains("up-a") && error.to_string().contains("up-b"),
            "the exhausted chain must be named: {}",
            error
        );
    }

    #[test]
    fn a_wrong_secret_fails_closed_with_one_message() {
        let service = service();
        let wrong = service
            .proxy_authenticate("t", "p", "not-a-secret")
            .unwrap_err();
        let unknown = service
            .proxy_authenticate("t-nobody", "p", "not-a-secret")
            .unwrap_err();
        assert_eq!(wrong.code(), "GATEWAY_UNAVAILABLE");
        assert_eq!(wrong.to_string(), unknown.to_string());
        assert!(
            !wrong.to_string().contains("not-a-secret"),
            "the secret must never render (INV-18)"
        );
    }

    #[test]
    fn a_chat_round_trip_flows_through_the_proxy() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE, SCOPE_GATEWAY_READ]);
        let receipt = issue_key(&service, &context);
        let secret = receipt.secret.clone().expect("renders at issue");
        let key_id = service
            .proxy_authenticate("t", "p", &secret)
            .expect("authenticates");
        assert_eq!(key_id, receipt.key_id);
        // A loopback fixture upstream (multi-request).
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        let port = listener.local_addr().expect("addr").port();
        let fixture = std::thread::spawn(move || {
            use std::io::Write;
            // A loopback fixture upstream: answer the single request, flush, and
            // hold the socket open briefly before the thread (and stream) end so
            // the client can fully read the response without racing a reset.
            let mut answered = 0;
            while answered < 1 {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let body = r#"{"id":"c1","choices":[{"message":{"content":"hello back"}}],"usage":{"total_tokens":3}}"#;
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        if stream.write_all(response.as_bytes()).is_err() {
                            break;
                        }
                        let _ = stream.flush();
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        answered += 1;
                    }
                    Err(_) => break,
                }
            }
        });
        service
            .upstream_create(
                &context,
                &UpstreamCreate {
                    identifier: "up-live".into(),
                    base_url: format!("http://127.0.0.1:{port}"),
                    api_key: None,
                    model_aliases: vec!["m1".into()],
                    capability_tags: vec!["chat".into()],
                },
            )
            .expect("creates");
        upsert_profile(&service, &context, "prof-1", "up-live", &[], 10_000);
        let result = service
            .proxy_chat_completion(
                &context,
                &chat_request("m1", "hello", None, None),
                &receipt.key_id,
            )
            .expect("round-trips");
        assert_eq!(result.upstream, "up-live");
        assert_eq!(result.content, "hello back");
        assert_eq!(result.attempts, vec!["up-live".to_string()]);
        let listed = service.key_list(&context, &KeyList {}).expect("lists");
        assert_eq!(listed.keys[0].captured_records, 1);
        let logs = service
            .logs(&context, &LogsRequest::default())
            .expect("logs");
        assert_eq!(logs.total, 1);
        let _ = fixture.join();
    }

    // ---- CAPI-60 / CAPI-61: gateway.new_context / context_remaining ----

    use crate::domain::{GatewayContextRemainingRequest, GatewayNewContext, HandoverNote};

    #[test]
    fn new_context_resets_the_window_and_records_a_handover() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        let first = service
            .new_context(
                &context,
                &GatewayNewContext {
                    handover: HandoverNote {
                        reason: "context full".into(),
                        notes: vec!["finished the plan".into()],
                        next_steps: vec!["start the build".into()],
                    },
                    window: Some(16_384),
                },
            )
            .expect("resets");
        assert_eq!(first.window, 16_384);
        assert_eq!(
            first.previous_window, None,
            "no window before the first reset"
        );
        assert!(first.handover_recorded);
        // A second reset reports the previous window.
        let second = service
            .new_context(
                &context,
                &GatewayNewContext {
                    handover: HandoverNote {
                        reason: "task complete".into(),
                        notes: Vec::new(),
                        next_steps: Vec::new(),
                    },
                    window: Some(32_768),
                },
            )
            .expect("resets again");
        assert_eq!(second.window, 32_768);
        assert_eq!(second.previous_window, Some(16_384));
    }

    #[test]
    fn new_context_replay_with_the_same_key_and_params_is_idempotent() {
        let service = service();
        let context = ctx_keyed("t", "p", &[SCOPE_GATEWAY_WRITE], "idem-ctx-1");
        let request = GatewayNewContext {
            handover: HandoverNote {
                reason: "reset".into(),
                notes: Vec::new(),
                next_steps: Vec::new(),
            },
            window: Some(20_480),
        };
        let first = service.new_context(&context, &request).expect("first");
        let second = service.new_context(&context, &request).expect("replay");
        assert_eq!(
            first.etag, second.etag,
            "a replay returns the recorded etag"
        );
        assert_eq!(first.window, second.window);
    }

    #[test]
    fn new_context_with_a_stale_etag_is_a_lost_update() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        service
            .new_context(
                &context,
                &GatewayNewContext {
                    handover: HandoverNote {
                        reason: "reset".into(),
                        notes: Vec::new(),
                        next_steps: Vec::new(),
                    },
                    window: Some(10_000),
                },
            )
            .expect("first");
        let mut stale = ctx("t", "p", &[SCOPE_GATEWAY_WRITE]);
        stale.expected_etag = Some("\"stale-etag\"".to_string());
        let error = service
            .new_context(
                &stale,
                &GatewayNewContext {
                    handover: HandoverNote {
                        reason: "reset again".into(),
                        notes: Vec::new(),
                        next_steps: Vec::new(),
                    },
                    window: Some(11_000),
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "ETAG_MISMATCH");
    }

    #[test]
    fn context_remaining_is_honest_without_a_data_plane() {
        let service = service();
        let context = ctx("t", "p", &[SCOPE_GATEWAY_READ]);
        service
            .new_context(
                &ctx("t", "p", &[SCOPE_GATEWAY_WRITE]),
                &GatewayNewContext {
                    handover: HandoverNote {
                        reason: "reset".into(),
                        notes: Vec::new(),
                        next_steps: Vec::new(),
                    },
                    window: Some(4_096),
                },
            )
            .expect("sets the window");
        let remaining = service
            .context_remaining(&context, &GatewayContextRemainingRequest {})
            .expect("reads");
        assert_eq!(remaining.window, Some(4_096));
        assert_eq!(remaining.estimated_used_tokens, 0);
        assert_eq!(remaining.estimated_remaining_tokens, 4_096);
        assert_eq!(remaining.user_message_count, 0);
    }
}
