//! `namespace.bootstrap_inject` (W-2.15, ADR-INT-009): assemble the static
//! injection set for a new conversation and upsert it as a versioned
//! namespace artifact.
//!
//! The injection set = the bootstrap file set (AGENTS.md / SOUL.md /
//! TOOLS.md / IDENTITY.md) + profile + skill catalog + memory catalog. The
//! profile + skill catalog + memory catalog share a 4000-token budget
//! (truncated deterministically on overflow); **SOUL is appended in full and
//! is out-of-budget**. The SOUL is read from `soul.md` with a 5s timeout;
//! on timeout it falls back to the local `soul.md`; if that is empty there
//! is no SOUL block.

use std::sync::Arc;

use super::namespaces::{ns_key, resource_etag};
use super::{
    request_fingerprint, IdempotentOutcome, MemoryError, MemoryService, NamespaceResource, Result,
    SCOPE_NAMESPACE_WRITE,
};
use crate::domain::{BootstrapBlock, BootstrapInject, BootstrapInjectResult};
use ukma_contracts::RequestContext;

/// The outcome of reading `soul.md` for `namespace.bootstrap_inject`
/// (W-2.15). The remote read has a 5s timeout; on timeout it falls back to
/// the local `soul.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoulSource {
    /// The remote `soul.md` read succeeded within 5s.
    Remote(String),
    /// The remote read timed out; the local `soul.md` fallback has content.
    LocalFallback(String),
    /// The remote read timed out and the local `soul.md` is empty: no SOUL.
    Absent,
}

/// A source of the static injection content for `namespace.bootstrap_inject`
/// (W-2.15). In production this is backed by the namespace + artifact store;
/// in tests it is a controlled fake.
pub trait BootstrapSource: Send + Sync {
    /// The AGENTS.md content (absent = no agents block).
    fn agents(&self) -> Option<String>;
    /// The TOOLS.md content (absent = no tools block).
    fn tools(&self) -> Option<String>;
    /// The IDENTITY.md content (absent = no identity block).
    fn identity(&self) -> Option<String>;
    /// The profile content (in-budget).
    fn profile(&self) -> Option<String>;
    /// The skill catalog content (in-budget).
    fn skill_catalog(&self) -> Option<String>;
    /// The memory catalog content (in-budget).
    fn memory_catalog(&self) -> Option<String>;
    /// The SOUL source (out-of-budget; 5s timeout → local fallback).
    fn soul(&self) -> SoulSource;
}

/// Deterministic token estimate: `ceil(chars / 4)`.
fn token_count(text: &str) -> u32 {
    let chars = text.chars().count();
    // Realistic text never exceeds `u32::MAX` characters; clamp defensively.
    if chars > u32::MAX as usize {
        u32::MAX
    } else {
        (chars as u32).div_ceil(4)
    }
}

/// Truncate `text` to at most `tokens` tokens (the first `tokens * 4`
/// characters).
fn truncate_to_tokens(text: &str, tokens: u32) -> String {
    let max_chars = tokens as usize * 4;
    text.chars().take(max_chars).collect()
}

impl MemoryService {
    /// Attach the source of the static injection content for
    /// `namespace.bootstrap_inject` (W-2.15). Without one, the injection set
    /// is empty (no blocks; `injected: false`).
    pub fn with_bootstrap_source(mut self, source: Arc<dyn BootstrapSource>) -> Self {
        self.bootstrap_source = Some(source);
        self
    }

    /// `namespace.bootstrap_inject` — assemble the static injection set
    /// (AGENTS/SOUL/TOOLS/IDENTITY + profile + skill catalog + memory
    /// catalog) within a 4000-token budget and upsert it as a versioned
    /// namespace artifact. SOUL is appended in full and is out-of-budget;
    /// the SOUL read (5s timeout) falls back to the local `soul.md`.
    pub fn bootstrap_inject(
        &self,
        ctx: &RequestContext,
        request: &BootstrapInject,
    ) -> Result<BootstrapInjectResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        if request.namespace_ref.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "namespace_ref".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        // Assemble the injection set from the source (absent source = empty).
        let (agents, tools, identity, profile, skill_catalog, memory_catalog, soul) =
            match self.bootstrap_source.as_ref() {
                Some(source) => (
                    source.agents(),
                    source.tools(),
                    source.identity(),
                    source.profile(),
                    source.skill_catalog(),
                    source.memory_catalog(),
                    source.soul(),
                ),
                None => (None, None, None, None, None, None, SoulSource::Absent),
            };
        let soul_provenance = match &soul {
            SoulSource::Remote(_) => "remote".to_string(),
            SoulSource::LocalFallback(_) => "local_fallback".to_string(),
            SoulSource::Absent => "absent".to_string(),
        };
        let soul_content = match &soul {
            SoulSource::Remote(text) => Some(text.clone()),
            SoulSource::LocalFallback(text) => Some(text.clone()),
            SoulSource::Absent => None,
        };
        // The out-of-budget bootstrap file blocks (always full), in order.
        let mut blocks: Vec<BootstrapBlock> = Vec::new();
        for (name, content) in [("agents", agents), ("tools", tools), ("identity", identity)] {
            if let Some(text) = content {
                if !text.trim().is_empty() {
                    blocks.push(BootstrapBlock {
                        name: name.to_string(),
                        content: text,
                        in_budget: false,
                    });
                }
            }
        }
        // The in-budget blocks (profile + skill catalog + memory catalog),
        // in order, truncated deterministically to the remaining budget.
        let budget = request.budget;
        let mut budget_used: u32 = 0;
        for (name, content) in [
            ("profile", profile),
            ("skill_catalog", skill_catalog),
            ("memory_catalog", memory_catalog),
        ] {
            if let Some(text) = content {
                if text.trim().is_empty() {
                    continue;
                }
                let full = token_count(&text);
                let remaining = budget.saturating_sub(budget_used);
                let (content, used) = if full <= remaining {
                    (text, full)
                } else {
                    (truncate_to_tokens(&text, remaining), remaining)
                };
                budget_used += used;
                blocks.push(BootstrapBlock {
                    name: name.to_string(),
                    content,
                    in_budget: true,
                });
            }
        }
        // SOUL: appended in full, out-of-budget (it never counts toward
        // `budget_used`).
        if let Some(text) = soul_content {
            if !text.trim().is_empty() {
                blocks.push(BootstrapBlock {
                    name: "soul".to_string(),
                    content: text,
                    in_budget: false,
                });
            }
        }
        let injected = blocks.iter().any(|block| !block.content.trim().is_empty());
        // The upsert: the assembled set's content ref (a deterministic
        // fingerprint of the block set) is stored on a versioned namespace
        // resource (idempotency + the expected_etag CAS, mirroring
        // `namespace.write`).
        let joined = blocks
            .iter()
            .map(|block| format!("{}:{}", block.name, block.content))
            .collect::<Vec<_>>()
            .join("\n");
        let content_ref = request_fingerprint("namespace.bootstrap_content", &joined);
        let fingerprint = request_fingerprint(
            "namespace.bootstrap_inject",
            &format!("{}|{}", request.namespace_ref, content_ref),
        );
        let mut state = self.lock();
        let key = ns_key(ctx, &request.namespace_ref);
        // Idempotency: same key + same fingerprint is a replay of an earlier
        // injection (return the stored receipt); same key + a different
        // fingerprint is a conflict.
        if let Some(idempotency_key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(idempotency_key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict {
                        key: idempotency_key.clone(),
                    });
                }
                let stored = state
                    .namespaces
                    .get(&key)
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: request.namespace_ref.clone(),
                    })?;
                return Ok(BootstrapInjectResult {
                    namespace_ref: request.namespace_ref.clone(),
                    injected: true,
                    blocks: Vec::new(),
                    budget_used,
                    revision: stored.revision.clone(),
                    etag: stored.etag.clone(),
                    soul_provenance,
                });
            }
        }
        // CAS precondition: a present `expected_etag` must match the current
        // etag (an absent resource has no etag).
        if let Some(expected) = &request.expected_etag {
            let current = state
                .namespaces
                .get(&key)
                .map(|resource| resource.etag.as_str())
                .unwrap_or("");
            if expected != current {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual: current.to_string(),
                });
            }
        }
        let now = self.now();
        let revision = format!(
            "ns:{}",
            request_fingerprint(
                "namespace.revision",
                &format!("{}|{}|{}", request.namespace_ref, content_ref, now)
            )
        );
        let etag = resource_etag(&request.namespace_ref, &revision, 0);
        state.namespaces.insert(
            key.clone(),
            NamespaceResource {
                path: request.namespace_ref.clone(),
                domain: "namespace".to_string(),
                entity_id: "bootstrap_inject".to_string(),
                content_ref,
                etag: etag.clone(),
                revision: revision.clone(),
                tenant_id: ctx.scope.tenant_id.clone(),
                project_id: ctx.scope.project_id.clone(),
                owner_agent_id: ctx.scope.agent_id.clone(),
                attrs: std::collections::BTreeMap::new(),
                attrs_revision: 0,
                // ML-C2: no content detection for injected bootstrap nodes —
                // the honest absence (the vector routes to shard 0).
                language: None,
            },
        );
        if let Some(idempotency_key) = &ctx.idempotency_key {
            state.idempotency.insert(
                idempotency_key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.namespace_ref.clone(),
                    etag: etag.clone(),
                },
            );
        }
        Ok(BootstrapInjectResult {
            namespace_ref: request.namespace_ref.clone(),
            injected,
            blocks,
            budget_used,
            revision,
            etag,
            soul_provenance,
        })
    }
}
