//! Writable `ukma://` namespace (Phase 10, ADR-080).
//!
//! `namespace.write` / `namespace.move` / `namespace.remove` implement the three
//! namespace operations. All are own-tenant only, etag-CAS protected,
//! idempotent, and — when a [`VectorPort`](storage_ports::VectorPort) is
//! attached — synchronise vector state with content state: re-embed on write,
//! update-uri on move, delete on remove. A vector sync failure fails the
//! operation and rolls back the state mutation (ADR-080 §1-§3, INV-12).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's private
//! names, so nothing here is more public than it was before.

use super::*;
use crate::domain::{
    NamespaceMove, NamespaceMoveReceipt, NamespaceRef, NamespaceRemove, NamespaceWrite,
    NamespaceWriteReceipt,
};

/// Writable domain segments (ADR-080 §1). `code` is read-only and never appears
/// here — it is refused with `NAMESPACE_PATH_RO`.
const WRITABLE_DOMAINS: &[&str] = &["memory", "session", "skill", "rule", "document", "live"];

/// A composite map key: owning scope + canonical path. A foreign tenant builds a
/// different key and therefore never sees another tenant's resources
/// (cross-tenant ⇒ not found, matching the item ops).
fn ns_key(ctx: &RequestContext, path: &str) -> String {
    format!("{}|{}|{}", ctx.scope.tenant_id, ctx.scope.project_id, path)
}

/// The S11-S09 (ADR-097) ACL check: whether `ctx`'s agent may access the
/// resource (owned by `owner`) at `path`, for a `write`. A resource with no
/// owner is shared at the tenant level (any agent in the tenant may access
/// it). A resource with an owner is restricted to the owner plus active peer
/// grants — a read is satisfied by a `read` or `read_write` grant, a write
/// only by a `read_write` grant. A non-owner without a grant is refused
/// (cross-tenant is impossible here: the key is tenant-scoped, so a foreign
/// tenant simply never resolves the resource — INV-12).
fn peer_access_allowed(
    state: &super::ServiceState,
    ctx: &RequestContext,
    path: &str,
    owner: &Option<String>,
    write: bool,
) -> bool {
    let requesting = ctx.scope.agent_id.as_deref();
    // A resource with no owner is tenant-level shared.
    let Some(owner) = owner else {
        return true;
    };
    // The owner may always access their own resource.
    if Some(owner.as_str()) == requesting {
        return true;
    }
    // A non-owner needs an active (non-revoked) peer grant for this path in
    // the calling tenant; a write additionally requires `read_write`.
    let tenant = ctx.scope.tenant_id.as_str();
    state.peer_grants.values().any(|grant| {
        grant.tenant_id == tenant
            && grant.path == path
            && grant.grantee_agent_id == requesting.unwrap_or("")
            && grant.revoked_at.is_none()
            && (!write || grant.permission == crate::domain::PeerPermission::ReadWrite)
    })
}

/// Validate a namespace reference (ADR-080 §1): the `code` domain is read-only;
/// any other non-writable domain is a malformed argument.
fn validate_ref(resource: &NamespaceRef) -> Result<()> {
    let domain = resource.domain.as_str();
    if domain == "code" {
        return Err(MemoryError::NamespacePathReadOnly {
            path: resource.path.clone(),
        });
    }
    if !WRITABLE_DOMAINS.contains(&domain) {
        return Err(MemoryError::InvalidArgument {
            field: "domain".to_string(),
            reason: format!(
                "'{domain}' is not a writable domain; writable domains are memory, session, skill, rule, document, live (ADR-080)"
            ),
        });
    }
    Ok(())
}

/// The metadata carried by a namespace vector: the content `uri` (updated on a
/// move — ADR-080 "update-uri on move") plus the revision and domain.
fn ns_metadata(
    resource: &NamespaceRef,
    revision: &str,
) -> std::collections::BTreeMap<String, String> {
    let mut metadata = std::collections::BTreeMap::new();
    metadata.insert("uri".to_string(), resource.path.clone());
    metadata.insert("domain".to_string(), resource.domain.clone());
    metadata.insert("entity_id".to_string(), resource.entity_id.clone());
    metadata.insert("revision".to_string(), revision.to_string());
    metadata
}

/// Ensure the namespace embedding profile is declared in the attached port
/// (idempotent) and return its dimension. Vectors are only comparable inside
/// one profile (PROP-07), so every namespace vector lives under this profile.
fn ensure_profile(
    port: &dyn storage_ports::VectorPort,
    scope: &ScopeRef,
    profile_id: &str,
) -> Result<usize> {
    if let Some(profile) = port.profile(scope, profile_id).ok().flatten() {
        return Ok(profile.dimension);
    }
    let profile = storage_ports::EmbeddingProfile {
        profile_id: profile_id.to_string(),
        model_id: "namespace-embed".to_string(),
        model_revision: "v1".to_string(),
        dimension: 8,
        metric: storage_ports::Metric::Cosine,
        normalization: "l2".to_string(),
    };
    port.declare_profile(scope, &profile)
        .map_err(|error| MemoryError::SourceUnavailable {
            reference: format!("vector profile `{profile_id}` could not be declared: {error}"),
        })?;
    Ok(8)
}

/// A deterministic content-derived vector (a stand-in for "re-embed"): identical
/// content yields an identical vector, so write/move/remove keep vector state in
/// lockstep with content state (INV-12). Different content yields a different
/// vector, so a re-write moves the vector with the content.
fn derived_vector(content_ref: &str, dim: usize) -> Vec<f32> {
    use sha2::{Digest, Sha256};
    let mut out: Vec<f32> = Vec::with_capacity(dim);
    let mut counter: u64 = 0;
    while out.len() < dim {
        let mut hasher = Sha256::new();
        hasher.update(content_ref.as_bytes());
        hasher.update([0u8]);
        hasher.update(counter.to_le_bytes());
        counter += 1;
        let digest = hasher.finalize();
        for chunk in digest.chunks(4) {
            let mut word = 0u32;
            for byte in chunk {
                word = (word << 8) | u32::from(*byte);
            }
            out.push((word % 1_000_000) as f32 / 1_000_000.0);
        }
    }
    out.truncate(dim);
    out
}

impl MemoryService {
    /// `namespace.write` — write (or update) a writable `ukma://` resource.
    pub fn namespace_write(
        &self,
        ctx: &RequestContext,
        request: &NamespaceWrite,
    ) -> Result<NamespaceWriteReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.resource)?;
        if request.content_ref.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "content_ref".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let scope_ref = &ctx.scope;
        let fingerprint = request_fingerprint(
            "namespace.write",
            &format!("{:?}|{}", request.resource, request.content_ref),
        );
        let mut state = self.lock();
        let key = ns_key(ctx, &request.resource.path);
        // S11-S09 (ADR-097) ACL filter: a non-owner write needs an active
        // `read_write` grant (a `read` grant, or no grant, is refused). A
        // create (no existing resource) makes the writing agent the owner.
        if let Some(existing) = state.namespaces.get(&key) {
            if !peer_access_allowed(
                &state,
                ctx,
                &request.resource.path,
                &existing.owner_agent_id,
                true,
            ) {
                return Err(MemoryError::Forbidden {
                    required_scope: format!(
                        "peers:write on {} (owned by {})",
                        request.resource.path,
                        existing.owner_agent_id.as_deref().unwrap_or("the tenant")
                    ),
                });
            }
        }
        // Idempotency: same key + same fingerprint is a replay of an earlier
        // write (return the stored receipt, `idempotent_replay`); same key +
        // different fingerprint is a conflict.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .namespaces
                    .get(&ns_key(ctx, &request.resource.path))
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: request.resource.path.clone(),
                    })?;
                return Ok(NamespaceWriteReceipt {
                    resource: request.resource.clone(),
                    etag: stored.etag.clone(),
                    revision: stored.revision.clone(),
                    idempotent_replay: true,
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
                &format!("{}|{}|{}", request.resource.path, request.content_ref, now)
            )
        );
        let etag = format!(
            "etag:{}",
            request_fingerprint(
                "namespace.etag",
                &format!("{}|{}", request.resource.path, revision)
            )
        );
        // Vector synchronisation (re-embed): a failure fails the operation and
        // rolls back — no state commit, no event (ADR-080 INV-12).
        if let Some(port) = &self.vector {
            let dim = ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            let item = storage_ports::VectorItem {
                id: request.resource.path.clone(),
                revision: revision.clone(),
                vector: derived_vector(&request.content_ref, dim),
                metadata: ns_metadata(&request.resource, &revision),
            };
            if let Err(error) = port.upsert(scope_ref, &self.namespace_profile, &[item]) {
                return Err(MemoryError::SourceUnavailable {
                    reference: format!(
                        "vector upsert failed for {}: {error}",
                        request.resource.path
                    ),
                });
            }
        }
        let scope = ItemScope::from_context(ctx);
        // S11-S09 (ADR-097) ownership: on create, the writing agent becomes
        // the owner (a `None` agent — tenant-level write — leaves the
        // resource tenant-shared). On update the existing owner is preserved
        // (including `None`, so a tenant-shared resource stays shared).
        let owner_agent_id = match state.namespaces.get(&key) {
            None => ctx.scope.agent_id.clone(),
            Some(resource) => resource.owner_agent_id.clone(),
        };
        state.namespaces.insert(
            key,
            NamespaceResource {
                path: request.resource.path.clone(),
                domain: request.resource.domain.clone(),
                entity_id: request.resource.entity_id.clone(),
                content_ref: request.content_ref.clone(),
                etag: etag.clone(),
                revision: revision.clone(),
                tenant_id: scope.tenant_id,
                project_id: scope.project_id,
                owner_agent_id,
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.resource.path.clone(),
                    etag: etag.clone(),
                },
            );
        }
        self.record_event(
            "namespace.written",
            &request.resource.path,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "domain": request.resource.domain,
                "entity_id": request.resource.entity_id,
                "content_ref": request.content_ref,
                "etag": etag,
            }),
        );
        Ok(NamespaceWriteReceipt {
            resource: request.resource.clone(),
            etag,
            revision,
            idempotent_replay: false,
        })
    }

    /// `namespace.move` — move a resource from `source` to `target`.
    pub fn namespace_move(
        &self,
        ctx: &RequestContext,
        request: &NamespaceMove,
    ) -> Result<NamespaceMoveReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.source)?;
        validate_ref(&request.target)?;
        if request.source.path == request.target.path {
            return Err(MemoryError::InvalidArgument {
                field: "target".to_string(),
                reason: "target must differ from source".to_string(),
            });
        }
        let scope_ref = &ctx.scope;
        let fingerprint = request_fingerprint(
            "namespace.move",
            &format!("{:?}|{:?}", request.source, request.target),
        );
        let mut state = self.lock();
        // Idempotent replay: the source is gone and the target holds the moved
        // resource.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .namespaces
                    .get(&ns_key(ctx, &request.target.path))
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: request.target.path.clone(),
                    })?;
                return Ok(NamespaceMoveReceipt {
                    source: request.source.clone(),
                    target: request.target.clone(),
                    etag: stored.etag.clone(),
                    revision: stored.revision.clone(),
                });
            }
        }
        let source_key = ns_key(ctx, &request.source.path);
        let source = state
            .namespaces
            .get(&source_key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.source.path.clone(),
            })?;
        // Own-tenant (maps to NOT_FOUND at the wire layer).
        let scope = ItemScope::from_context(ctx);
        if source.tenant_id != scope.tenant_id || source.project_id != scope.project_id {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", scope.tenant_id, scope.project_id),
                actual: format!("{}/{}", source.tenant_id, source.project_id),
            });
        }
        if let Some(expected) = &request.expected_etag {
            if expected != &source.etag {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual: source.etag.clone(),
                });
            }
        }
        // Clone before the mutable commit so the `source` borrow ends first.
        let source_content = source.content_ref.clone();
        // S11-S09 (ADR-097): a move preserves the resource's owner.
        let source_owner = source.owner_agent_id.clone();
        let now = self.now();
        let revision = format!(
            "ns:{}",
            request_fingerprint(
                "namespace.move.revision",
                &format!("{}|{}|{}", request.source.path, request.target.path, now)
            )
        );
        let etag = format!(
            "etag:{}",
            request_fingerprint(
                "namespace.move.etag",
                &format!("{}|{}", request.target.path, revision)
            )
        );
        // Vector synchronisation (update-uri): delete the source vector, upsert
        // the target vector (same content, new uri). A partial failure rolls
        // back the vector side (ADR-080 INV-12).
        if let Some(port) = &self.vector {
            let dim = ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            let target_item = storage_ports::VectorItem {
                id: request.target.path.clone(),
                revision: revision.clone(),
                vector: derived_vector(&source_content, dim),
                metadata: ns_metadata(&request.target, &revision),
            };
            let delete_result =
                port.delete(scope_ref, &self.namespace_profile, &request.source.path);
            let upsert_result = port.upsert(scope_ref, &self.namespace_profile, &[target_item]);
            if delete_result.is_err() || upsert_result.is_err() {
                // Roll the vector side back: re-store the source vector and
                // remove the (possibly partially written) target vector.
                let source_item = storage_ports::VectorItem {
                    id: request.source.path.clone(),
                    revision: "ns:rollback".to_string(),
                    vector: derived_vector(&source_content, dim),
                    metadata: ns_metadata(&request.source, "rollback"),
                };
                let _ = port.upsert(scope_ref, &self.namespace_profile, &[source_item]);
                let _ = port.delete(scope_ref, &self.namespace_profile, &request.target.path);
                let error = upsert_result.err().or_else(|| delete_result.err()).unwrap();
                return Err(MemoryError::SourceUnavailable {
                    reference: format!(
                        "vector move sync failed for {}: {error}",
                        request.source.path
                    ),
                });
            }
        }
        // Commit state: remove the source, insert the target.
        state.namespaces.remove(&source_key);
        state.namespaces.insert(
            ns_key(ctx, &request.target.path),
            NamespaceResource {
                path: request.target.path.clone(),
                domain: request.target.domain.clone(),
                entity_id: request.target.entity_id.clone(),
                content_ref: source_content,
                etag: etag.clone(),
                revision: revision.clone(),
                tenant_id: scope.tenant_id,
                project_id: scope.project_id,
                owner_agent_id: source_owner,
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.target.path.clone(),
                    etag: etag.clone(),
                },
            );
        }
        self.record_event(
            "namespace.moved",
            &request.target.path,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "source": request.source.path,
                "target": request.target.path,
                "etag": etag,
            }),
        );
        Ok(NamespaceMoveReceipt {
            source: request.source.clone(),
            target: request.target.clone(),
            etag,
            revision,
        })
    }

    /// `namespace.remove` — remove a resource (vector delete + tombstone
    /// receipt).
    pub fn namespace_remove(
        &self,
        ctx: &RequestContext,
        request: &NamespaceRemove,
    ) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.resource)?;
        let scope_ref = &ctx.scope;
        let fingerprint =
            request_fingerprint("namespace.remove", &format!("{:?}", request.resource));
        let mut state = self.lock();
        // Idempotent replay of an earlier remove: the resource is already gone.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                return Err(MemoryError::AlreadyDeleted {
                    resource: request.resource.path.clone(),
                });
            }
        }
        let key = ns_key(ctx, &request.resource.path);
        let resource = state
            .namespaces
            .get(&key)
            .ok_or_else(|| MemoryError::AlreadyDeleted {
                resource: request.resource.path.clone(),
            })?;
        let scope = ItemScope::from_context(ctx);
        if resource.tenant_id != scope.tenant_id || resource.project_id != scope.project_id {
            return Err(MemoryError::CrossScopeDenied {
                requested: format!("{}/{}", scope.tenant_id, scope.project_id),
                actual: format!("{}/{}", resource.tenant_id, resource.project_id),
            });
        }
        if let Some(expected) = &request.expected_etag {
            if expected != &resource.etag {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual: resource.etag.clone(),
                });
            }
        }
        let revision = resource.revision.clone();
        // Vector synchronisation (delete): a failure rolls back (the resource
        // stays, since the state has not been committed yet) — ADR-080 INV-12.
        if let Some(port) = &self.vector {
            ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            if let Err(error) =
                port.delete(scope_ref, &self.namespace_profile, &request.resource.path)
            {
                return Err(MemoryError::SourceUnavailable {
                    reference: format!(
                        "vector delete failed for {}: {error}",
                        request.resource.path
                    ),
                });
            }
        }
        // Commit state.
        state.namespaces.remove(&key);
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.resource.path.clone(),
                    etag: revision.clone(),
                },
            );
        }
        let now = self.now();
        let guards = DeletionGuards::default();
        let outcome = deletion::build_receipt(
            Ref::new(
                request.resource.path.clone(),
                MemoryKind::Semantic,
                revision,
            ),
            deletion::tombstone_revision(&request.resource.path, now as u64),
            &guards,
            Some(now + 30 * 86_400),
        )?;
        self.record_event(
            "namespace.removed",
            &request.resource.path,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "domain": request.resource.domain,
                "entity_id": request.resource.entity_id,
            }),
        );
        Ok(outcome.receipt)
    }

    /// Read the namespace resource at `path` for `ctx` (a read projection, for
    /// the WebDAV surface — ADR-083). Returns `None` when the resource is not
    /// in this tenant's namespace: the map is keyed by tenant, so a foreign
    /// tenant's read is `None` and existence is never leaked (ADR-083 INV).
    pub fn namespace_lookup(
        &self,
        ctx: &RequestContext,
        path: &str,
    ) -> Option<super::NamespaceEntry> {
        let state = self.lock();
        let key = ns_key(ctx, path);
        let resource = state.namespaces.get(&key)?;
        // S11-S09 (ADR-097) ACL filter: a non-owner needs an active read
        // grant; a refusal returns `None` so existence is never leaked
        // (matching the cross-tenant behaviour).
        if !peer_access_allowed(&state, ctx, path, &resource.owner_agent_id, false) {
            return None;
        }
        Some(super::NamespaceEntry {
            path: resource.path.clone(),
            domain: resource.domain.clone(),
            entity_id: resource.entity_id.clone(),
            content_ref: resource.content_ref.clone(),
            etag: resource.etag.clone(),
            revision: resource.revision.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::NamespaceRef;

    fn ref_for(domain: &str) -> NamespaceRef {
        NamespaceRef {
            path: format!("ukma://t1/p1/{domain}/entity-1"),
            domain: domain.to_string(),
            entity_id: "entity-1".to_string(),
        }
    }

    #[test]
    fn path_validation_refuses_the_code_domain() {
        let error = validate_ref(&ref_for("code")).unwrap_err();
        assert!(
            matches!(error, MemoryError::NamespacePathReadOnly { .. }),
            "code domain must be NAMESPACE_PATH_RO, got {error:?}"
        );
    }

    #[test]
    fn path_validation_refuses_a_non_writable_domain() {
        let error = validate_ref(&ref_for("kernel")).unwrap_err();
        assert!(
            matches!(error, MemoryError::InvalidArgument { .. }),
            "a non-writable domain must be InvalidArgument, got {error:?}"
        );
    }

    #[test]
    fn path_validation_accepts_a_writable_domain() {
        for domain in ["memory", "session", "skill", "rule", "document", "live"] {
            assert!(
                validate_ref(&ref_for(domain)).is_ok(),
                "writable domain '{domain}' was refused"
            );
        }
    }

    #[test]
    fn derived_vector_is_deterministic_dimensioned_and_content_sensitive() {
        let a1 = derived_vector("content-a", 8);
        let a2 = derived_vector("content-a", 8);
        let b = derived_vector("content-b", 8);
        assert_eq!(a1.len(), 8, "vector length must equal the dimension");
        assert_eq!(a1, a2, "identical content must yield an identical vector");
        assert_ne!(a1, b, "different content must yield a different vector");
        let wide = derived_vector("content-a", 16);
        assert_eq!(wide.len(), 16, "wider dimension must be honoured");
    }
}
