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
    UpstreamCreate, UpstreamCreateReceipt, UpstreamDelete, UpstreamDeleteReceipt, UpstreamGet,
    UpstreamImportVlm, UpstreamList, UpstreamListResult, UpstreamTest, UpstreamTestOutcome,
    UpstreamTestResult, UpstreamUpdate, UpstreamUpdateReceipt, UpstreamView,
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
}
