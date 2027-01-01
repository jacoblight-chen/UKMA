//! Writable `ukma://` namespace (Phase 10, ADR-080; FS completion, Phase 12
//! ADR-109).
//!
//! `namespace.write` / `namespace.move` / `namespace.remove` implement the three
//! namespace operations; `namespace.copy` / `namespace.mkdir` /
//! `namespace.set_attrs` / `namespace.get_attrs` complete the file-system
//! surface (ADR-109). All write ops are own-tenant only, etag-CAS protected,
//! idempotent, and — when a [`VectorPort`](storage_ports::VectorPort) is
//! attached — synchronise vector state with content state: re-embed on write,
//! update-uri on move, delete on remove, two-phase copy (vector first, rolled
//! back on failure). A directory node is structural (no vector state). A
//! vector sync failure fails the operation and rolls back the state mutation
//! (ADR-080 §1-§3, ADR-109, INV-12).
//!
//! Split out of `service/mod.rs`. A child module may read its parent's private
//! names, so nothing here is more public than it was before.

use super::*;
use crate::domain::{
    NamespaceClassify, NamespaceClassifyResult, NamespaceCopy, NamespaceCopyReceipt, NamespaceEdit,
    NamespaceEditReceipt, NamespaceGetAttrs, NamespaceGetAttrsResult, NamespaceGlob,
    NamespaceGlobResult, NamespaceMkdir, NamespaceMkdirReceipt, NamespaceMove,
    NamespaceMoveReceipt, NamespaceReadItem, NamespaceReadQuery, NamespaceReadResult, NamespaceRef,
    NamespaceRelative, NamespaceRelativeResult, NamespaceRemove, NamespaceResolve,
    NamespaceResolveResult, NamespaceSetAttrs, NamespaceSetAttrsResult, NamespaceWrite,
    NamespaceWriteReceipt,
};

/// Writable domain segments (ADR-080 §1). `code` is read-only and never appears
/// here — it is refused with `NAMESPACE_PATH_RO`.
const WRITABLE_DOMAINS: &[&str] = &["memory", "session", "skill", "rule", "document", "live"];

/// The closed domain set (the whole address space; tripstream C2, ADR-089).
/// `code` is read-only.
const ALL_DOMAINS: &[&str] = &[
    "memory", "session", "skill", "rule", "document", "live", "code",
];

/// The `ukma://` scheme (D4: UKMA keeps its own names).
const SCHEME: &str = "ukma://";

/// The `~` home alias (accepted only at the request boundary; ADR-089).
const HOME_ALIAS: &str = "~";

/// The per-domain content-collection map (a clean-room design port of the
/// upstream per-scope content map; UKMA names per D4 — the domain is the
/// scope, the first sub-segment is the content collection). The kind of a
/// collection: `memory` / `resource` / `skill`.
fn content_map(domain: &str) -> &'static [(&'static str, &'static str)] {
    match domain {
        "memory" => &[
            ("blocks", "memory"),
            ("episodes", "memory"),
            ("facts", "memory"),
        ],
        "document" => &[("documents", "resource")],
        "skill" => &[("skills", "skill")],
        "session" => &[("messages", "resource")],
        "rule" => &[("rules", "resource")],
        "live" => &[("nodes", "resource")],
        // `code` is read-only: no content collections of its own.
        _ => &[],
    }
}

/// The default content kind of a domain (when no collection segment names a
/// kind): `memory`→memory, `skill`→skill, the rest→resource.
fn default_kind(domain: &str) -> &'static str {
    match domain {
        "memory" => "memory",
        "skill" => "skill",
        _ => "resource",
    }
}

/// Canonicalise a `ukma://` URI (tripstream C2, ADR-089): strip the query,
/// drop the trailing slash and empty segments, and **fail closed** on a
/// non-domain first segment (a reserved-segment first segment is refused with
/// a corrective hint; `~` is handled by the caller at the boundary — the
/// canonical parser never materialises it).
fn canonicalize(uri: &str) -> Result<Vec<String>> {
    let no_query = uri.split('?').next().unwrap_or(uri);
    let body = no_query
        .strip_prefix(SCHEME)
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "uri".to_string(),
            reason: format!("must start with the `{SCHEME}` scheme"),
        })?;
    let segments: Vec<String> = body
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect();
    if let Some(first) = segments.first() {
        if !ALL_DOMAINS.contains(&first.as_str()) {
            return Err(MemoryError::InvalidArgument {
                field: "uri".to_string(),
                reason: format!(
                    "`{first}` is not a domain; the closed domain set is {}",
                    ALL_DOMAINS.join(", ")
                ),
            });
        }
    }
    Ok(segments)
}

/// `namespace.resolve` semantics (tripstream C2, ADR-089): the `~` home
/// alias is resolved **only at the request boundary** against the calling
/// principal (a `~` without a principal fails closed — never a literal `~`
/// namespace); the canonical form never advertises the alias.
fn resolve_segments(uri: &str, principal: Option<&str>) -> Result<Vec<String>> {
    let no_query = uri.split('?').next().unwrap_or(uri);
    let body = no_query
        .strip_prefix(SCHEME)
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "uri".to_string(),
            reason: format!("must start with the `{SCHEME}` scheme"),
        })?;
    let segments: Vec<String> = body
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect();
    let mut out = Vec::with_capacity(segments.len());
    if let Some(first) = segments.first() {
        if first == HOME_ALIAS {
            // Fail closed: a `~` needs a non-blank principal (ADR-089 INV).
            // The expansion is the principal's own namespace root — the alias
            // segment is dropped (ownership is the ACL's concern, ADR-089).
            if !principal.is_some_and(|owner| !owner.trim().is_empty()) {
                return Err(MemoryError::InvalidArgument {
                    field: "uri".to_string(),
                    reason: "the home alias requires a principal (fail closed)".to_string(),
                });
            }
            out.extend(segments.iter().skip(1).cloned());
        } else {
            if !ALL_DOMAINS.contains(&first.as_str()) {
                return Err(MemoryError::InvalidArgument {
                    field: "uri".to_string(),
                    reason: format!(
                        "`{first}` is not a domain; the closed domain set is {}",
                        ALL_DOMAINS.join(", ")
                    ),
                });
            }
            out.extend(segments);
        }
    }
    Ok(out)
}

/// `namespace.classify` semantics (tripstream C2, ADR-089): the structural
/// classification of a canonical URI (pure; no I/O).
fn classify_segments(segments: &[String]) -> Result<NamespaceClassifyResult> {
    let domain = segments
        .first()
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "uri".to_string(),
            reason: "a classification needs at least a domain segment".to_string(),
        })?;
    if !ALL_DOMAINS.contains(&domain.as_str()) {
        return Err(MemoryError::InvalidArgument {
            field: "uri".to_string(),
            reason: format!(
                "`{domain}` is not a domain; the closed domain set is {}",
                ALL_DOMAINS.join(", ")
            ),
        });
    }
    let (content_index, context_kind) = match segments.get(1) {
        Some(collection) => {
            let entry = content_map(domain)
                .iter()
                .find(|(name, _)| *name == collection.as_str());
            match entry {
                Some((_, kind)) => (Some(1), *kind),
                None => (None, default_kind(domain)),
            }
        }
        None => (None, default_kind(domain)),
    };
    let is_domain_root = segments.len() == 1;
    let is_content_root = content_index == Some(1) && segments.len() == 2;
    Ok(NamespaceClassifyResult {
        parts: segments.to_vec(),
        domain: domain.clone(),
        content_index,
        context_kind: context_kind.to_string(),
        is_domain_root,
        is_content_root,
    })
}

/// `namespace.relative` semantics (tripstream C2, ADR-089): the slash-joined
/// suffix of `uri` under `root_uri` (empty when not nested).
fn relative_segments(root: &[String], uri: &[String]) -> String {
    if uri.len() > root.len() && uri[..root.len()] == root[..] {
        uri[root.len()..].join("/")
    } else {
        String::new()
    }
}

/// A copy-plan node (source path, copied ref, content, owner, attrs, language
/// — ML-C2 carries the source's detected language forward).
type CopyNode = (
    String,
    NamespaceRef,
    String,
    Option<String>,
    std::collections::BTreeMap<String, String>,
    Option<String>,
);

/// The pre-existing target state snapshotted before a copy's vector writes
/// (ADR-080 INV-12 rollback): content, revision, domain, entity and — since
/// ML-C2 — the language, so a rollback restores the target's vector metadata
/// faithfully instead of dropping the tag.
type PreExisting = Option<(String, String, String, String, Option<String>)>;

/// A composite map key: owning scope + canonical path. A foreign tenant builds a
/// different key and therefore never sees another tenant's resources
/// (cross-tenant ⇒ not found, matching the item ops).
pub(super) fn ns_key(ctx: &RequestContext, path: &str) -> String {
    format!("{}|{}|{}", ctx.scope.tenant_id, ctx.scope.project_id, path)
}

/// Glob match (W-2.13, ADR-INT-002): `*` (including a `**` run) matches
/// any run of characters (including `/`), `?` matches exactly one
/// character; the pattern is matched against the full canonical path.
fn glob_match(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let v: Vec<char> = value.chars().collect();
    glob_match_rec(&p, &v)
}

fn glob_match_rec(p: &[char], v: &[char]) -> bool {
    if p.is_empty() {
        return v.is_empty();
    }
    if p[0] == '*' {
        // Collapse the run of `*` into a single `*`, then let it match
        // any prefix of `v`.
        let mut i = 0;
        while i < p.len() && p[i] == '*' {
            i += 1;
        }
        let rest = &p[i..];
        for k in 0..=v.len() {
            if glob_match_rec(rest, &v[k..]) {
                return true;
            }
        }
        return false;
    }
    if v.is_empty() {
        return false;
    }
    if p[0] != '?' && p[0] != v[0] {
        return false;
    }
    glob_match_rec(&p[1..], &v[1..])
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
/// move — ADR-080 "update-uri on move") plus the revision and domain, and —
/// when the resource has a **decided** language (ML-C2) — the `ukma.language`
/// tag that `ShardedVectorStore` routes the vector by. An absent language is
/// the honest absence (no decided detection): the vector routes to shard 0,
/// never to a guessed shard.
fn ns_metadata(
    resource: &NamespaceRef,
    revision: &str,
    language: Option<&str>,
) -> std::collections::BTreeMap<String, String> {
    let mut metadata = std::collections::BTreeMap::new();
    metadata.insert("uri".to_string(), resource.path.clone());
    metadata.insert("domain".to_string(), resource.domain.clone());
    metadata.insert("entity_id".to_string(), resource.entity_id.clone());
    metadata.insert("revision".to_string(), revision.to_string());
    if let Some(language) = language {
        metadata.insert(
            storage_ports::sharding::LANGUAGE_METADATA_KEY.to_string(),
            language.to_string(),
        );
    }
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

/// The reserved `content_ref` marker for a directory node (`namespace.mkdir`,
/// ADR-109; the WebDAV surface's MKCOL marker, ADR-083).
pub const COLLECTION_MARKER: &str = "collection";

/// The reserved metadata prefix (ADR-109, mirroring ADR-108): owned by the
/// deployment.
pub const RESERVED_PREFIX: &str = "ukma.";

/// The maximum attribute value size in bytes (ADR-109, mirroring ADR-108):
/// 4 KiB.
pub const MAX_ATTR_VALUE_BYTES: usize = 4 * 1024;

/// A resource's etag (Phase 12, ADR-109): it covers the content revision
/// **and** the attributes revision — a metadata change (and only a metadata
/// change) moves the revision identity, mirroring ADR-108.
pub(super) fn resource_etag(path: &str, revision: &str, attrs_revision: u64) -> String {
    format!(
        "etag:{}",
        request_fingerprint(
            "namespace.etag",
            &format!("{path}|{revision}|{attrs_revision}")
        )
    )
}

/// The resources of the subtree rooted at `path` (the resource at `path`,
/// when present, plus every resource below it), in path order (the map is
/// keyed by path — Phase 12, ADR-109).
fn subtree_resources<'a>(
    state: &'a super::ServiceState,
    path: &'a str,
) -> Vec<&'a super::NamespaceResource> {
    let prefix = format!("{path}/");
    state
        .namespaces
        .values()
        .filter(|resource| resource.path == path || resource.path.starts_with(&prefix))
        .collect()
}

/// The `NamespaceRef` of the copy of the source resource at `resource_path`
/// under the target root (ADR-109): the source root maps to the target
/// root; a child keeps the target's domain segment and appends its suffix to
/// the target's entity.
fn copied_ref(
    source: &crate::domain::NamespaceRef,
    resource_path: &str,
    target: &crate::domain::NamespaceRef,
) -> crate::domain::NamespaceRef {
    if resource_path == source.path {
        return target.clone();
    }
    let suffix = &resource_path[source.path.len()..];
    crate::domain::NamespaceRef {
        path: format!("{}{suffix}", target.path),
        domain: target.domain.clone(),
        entity_id: format!("{}{suffix}", target.entity_id),
    }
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
        // A content write keeps the resource's attributes (and their revision;
        // ADR-109), and the etag covers both revisions.
        let (attrs, attrs_revision) = match state.namespaces.get(&key) {
            Some(resource) => (resource.attrs.clone(), resource.attrs_revision),
            None => (std::collections::BTreeMap::new(), 0),
        };
        let etag = resource_etag(&request.resource.path, &revision, attrs_revision);
        // Vector synchronisation (re-embed): a failure fails the operation and
        // rolls back — no state commit, no event (ADR-080 INV-12).
        // ML-C2: the resource's language is detected here (best-effort, only
        // when a vector port is attached — the tag's only consumer is the
        // vector metadata) and recorded on the resource so a later move/copy
        // carries it forward without re-reading the content.
        let mut language: Option<String> = None;
        if let Some(port) = &self.vector {
            let dim = ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            language = self.detect_content_language(scope_ref, &request.content_ref);
            let item = storage_ports::VectorItem {
                id: request.resource.path.clone(),
                revision: revision.clone(),
                vector: derived_vector(&request.content_ref, dim),
                metadata: ns_metadata(&request.resource, &revision, language.as_deref()),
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
                attrs,
                attrs_revision,
                language,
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

    /// Best-effort language detection for a namespace resource's content
    /// (ML-C2). Only a **decided** detection produces a tag
    /// ([`crate::language::decided_query_language`]: vocabulary evidence or a
    /// script-unique answer); an `und-*` candidate, an undetermined answer, an
    /// unreadable artifact, non-UTF-8 content or no artifact store at all all
    /// return `None` — the honest absence, which routes the vector to shard 0
    /// and is never stored as a language claim (the ML-A1 hard rule).
    fn detect_content_language(
        &self,
        scope: &ukma_contracts::ScopeRef,
        content_ref: &str,
    ) -> Option<String> {
        let artifacts = self.artifacts.as_ref()?;
        let bytes = artifacts.get(scope, content_ref).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        crate::language::decided_query_language(&text)
    }

    /// `namespace.edit` — a targeted search-and-replace edit of a resource's
    /// text content (the OpenViking `edit` parity). `old_string` must match
    /// the current content exactly once, or more than once with
    /// `replace_all`; a zero-match or an ambiguous match fails the operation
    /// and the resource is left unchanged. The patched content is stored as a
    /// new immutable artifact and written through [`Self::namespace_write`],
    /// so ACL, CAS (`expected_etag`), idempotency, events and vector sync all
    /// apply, and the resource's attributes are preserved. `changed` is false
    /// (and nothing is written) when the content already matched the result.
    pub fn namespace_edit(
        &self,
        ctx: &RequestContext,
        request: &NamespaceEdit,
    ) -> Result<NamespaceEditReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.resource)?;
        if request.old_string.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "old_string".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        // Read the resource's current identity under the lock; every port call
        // below happens without it held.
        let (content_ref, etag, revision) = {
            let state = self.lock();
            let key = ns_key(ctx, &request.resource.path);
            let resource = state
                .namespaces
                .get(&key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: request.resource.path.clone(),
                })?;
            if resource.content_ref == COLLECTION_MARKER {
                return Err(MemoryError::InvalidArgument {
                    field: "resource".to_string(),
                    reason: "a directory node has no content to edit".to_string(),
                });
            }
            (
                resource.content_ref.clone(),
                resource.etag.clone(),
                resource.revision.clone(),
            )
        };
        // The edit only edits text resources, so the bytes must come from the
        // artifact store; without one the operation fails closed.
        let artifacts = self
            .artifacts
            .as_ref()
            .ok_or_else(|| MemoryError::SourceUnavailable {
                reference: "artifact_store (namespace.edit needs content bytes)".to_string(),
            })?;
        let bytes = artifacts.get(&ctx.scope, &content_ref).map_err(|error| {
            MemoryError::SourceUnavailable {
                reference: format!(
                    "cannot read the content of {}: {error}",
                    request.resource.path
                ),
            }
        })?;
        let current = String::from_utf8(bytes).map_err(|_| MemoryError::InvalidArgument {
            field: "resource".to_string(),
            reason: "the resource content is not valid UTF-8; edit only edits text resources"
                .to_string(),
        })?;
        let occurrences = current.matches(&request.old_string).count();
        if occurrences == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "old_string".to_string(),
                reason: "not found in the resource content; re-read the resource and retry"
                    .to_string(),
            });
        }
        if occurrences > 1 && !request.replace_all {
            return Err(MemoryError::InvalidArgument {
                field: "old_string".to_string(),
                reason: format!(
                    "matches {occurrences} locations; include more surrounding context or set replace_all"
                ),
            });
        }
        let updated = current.replace(&request.old_string, &request.new_string);
        if updated == current {
            // The content already matches the requested result: nothing is
            // written, the current identity is echoed.
            return Ok(NamespaceEditReceipt {
                resource: request.resource.clone(),
                etag,
                revision,
                changed: false,
                idempotent_replay: false,
            });
        }
        let record = artifacts
            .put_immutable(
                &ctx.scope,
                updated.as_bytes(),
                "text/plain; charset=utf-8",
                Retention::KeepForever,
            )
            .map_err(|error| MemoryError::InvalidArgument {
                field: "new_string".to_string(),
                reason: format!("cannot persist the edited content: {error}"),
            })?;
        // The patched content becomes the new revision through the regular
        // write path (attributes preserved, CAS/idempotency/events applied).
        let receipt = self.namespace_write(
            ctx,
            &NamespaceWrite {
                resource: request.resource.clone(),
                content_ref: record.hash,
                expected_etag: request.expected_etag.clone(),
            },
        )?;
        Ok(NamespaceEditReceipt {
            resource: receipt.resource,
            etag: receipt.etag,
            revision: receipt.revision,
            changed: true,
            idempotent_replay: receipt.idempotent_replay,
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
        // A move preserves the resource's attributes (ADR-109).
        let (source_attrs, source_attrs_revision) = (source.attrs.clone(), source.attrs_revision);
        // ML-C2: a move preserves the resource's language (same content, same
        // language) — carried forward without re-reading the content.
        let source_language = source.language.clone();
        let now = self.now();
        let revision = format!(
            "ns:{}",
            request_fingerprint(
                "namespace.move.revision",
                &format!("{}|{}|{}", request.source.path, request.target.path, now)
            )
        );
        let etag = resource_etag(&request.target.path, &revision, source_attrs_revision);
        // Vector synchronisation (update-uri): delete the source vector, upsert
        // the target vector (same content, new uri). A partial failure rolls
        // back the vector side (ADR-080 INV-12).
        if let Some(port) = &self.vector {
            let dim = ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            let target_item = storage_ports::VectorItem {
                id: request.target.path.clone(),
                revision: revision.clone(),
                vector: derived_vector(&source_content, dim),
                metadata: ns_metadata(&request.target, &revision, source_language.as_deref()),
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
                    metadata: ns_metadata(&request.source, "rollback", source_language.as_deref()),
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
                attrs: source_attrs,
                attrs_revision: source_attrs_revision,
                language: source_language,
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

    /// `namespace.copy` (Phase 12, ADR-109): deep-copy the subtree under
    /// `source` to `target` — content + index + revision. The target gains a
    /// fresh revision root (every node's revision is re-minted, so the two
    /// trees are independent); a re-copy overwrites the target. Vector state
    /// is synchronised through the `VectorPort` (INV-12, the two-phase
    /// pattern of ADR-080): the vector side is written **first** and a sync
    /// failure rolls the vector side back — the state is untouched (no
    /// drift, no partial copy).
    pub fn namespace_copy(
        &self,
        ctx: &RequestContext,
        request: &NamespaceCopy,
    ) -> Result<NamespaceCopyReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.source)?;
        validate_ref(&request.target)?;
        if request.source.path == request.target.path {
            return Err(MemoryError::InvalidArgument {
                field: "target".to_string(),
                reason: "target must differ from source".to_string(),
            });
        }
        let source_prefix = format!("{}/", request.source.path);
        if request.target.path.starts_with(&source_prefix) {
            return Err(MemoryError::InvalidArgument {
                field: "target".to_string(),
                reason: "target must not be inside the source subtree".to_string(),
            });
        }
        let target_prefix = format!("{}/", request.target.path);
        if request.source.path.starts_with(&target_prefix) {
            return Err(MemoryError::InvalidArgument {
                field: "source".to_string(),
                reason: "source must not be inside the target subtree".to_string(),
            });
        }
        let scope_ref = &ctx.scope;
        let fingerprint = request_fingerprint(
            "namespace.copy",
            &format!("{:?}|{:?}", request.source, request.target),
        );
        let mut state = self.lock();
        // Idempotent replay: the subtree is already in place; recompute the
        // receipt from the committed target (the copy is a fixed point).
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let target_root = state.namespaces.get(&ns_key(ctx, &request.target.path));
                let copied = subtree_resources(&state, &request.target.path).len() as u32;
                return Ok(NamespaceCopyReceipt {
                    source: request.source.clone(),
                    target: request.target.clone(),
                    target_etag: target_root.as_ref().map(|resource| resource.etag.clone()),
                    target_revision: target_root
                        .as_ref()
                        .map(|resource| resource.revision.clone()),
                    copied,
                    idempotent_replay: true,
                });
            }
        }
        let scope = ItemScope::from_context(ctx);
        // The read phase (the subtree's references die at the block's end,
        // so the state is free to commit): the subtree, the tenant check,
        // the root's ACL, the CAS and the plan (owned data).
        let (plan, root_etag): (Vec<CopyNode>, String) = {
            // An empty subtree is a named absence.
            let source_items = subtree_resources(&state, &request.source.path);
            if source_items.is_empty() {
                return Err(MemoryError::NotFound {
                    resource: request.source.path.clone(),
                });
            }
            // Every node must be in this tenant (a foreign node is named;
            // the op never partially copies).
            for resource in &source_items {
                if resource.tenant_id != scope.tenant_id || resource.project_id != scope.project_id
                {
                    return Err(MemoryError::CrossScopeDenied {
                        requested: format!("{}/{}", scope.tenant_id, scope.project_id),
                        actual: format!("{}/{}", resource.tenant_id, resource.project_id),
                    });
                }
            }
            // S11-S09 (ADR-097): a copy reads the source tree and writes
            // the target — a non-owner needs a `read_write` grant on the
            // root.
            let root = source_items
                .iter()
                .find(|resource| resource.path == request.source.path);
            if let Some(root) = root {
                if !peer_access_allowed(
                    &state,
                    ctx,
                    &request.source.path,
                    &root.owner_agent_id,
                    true,
                ) {
                    return Err(MemoryError::Forbidden {
                        required_scope: format!(
                            "peers:write on {} (owned by {})",
                            request.source.path,
                            root.owner_agent_id.as_deref().unwrap_or("the tenant")
                        ),
                    });
                }
            }
            // CAS against the source root's etag (an absent root has none).
            let root_etag = root
                .map(|resource| resource.etag.clone())
                .unwrap_or_default();
            if let Some(expected) = &request.expected_etag {
                if *expected != root_etag {
                    return Err(MemoryError::EtagMismatch {
                        expected: expected.clone(),
                        actual: root_etag.clone(),
                    });
                }
            }
            // Plan the copy (owned data, so the state is free to commit):
            // (source path, the copied ref, content, owner, attrs, language).
            let plan = source_items
                .iter()
                .map(|resource| {
                    (
                        resource.path.clone(),
                        copied_ref(&request.source, &resource.path, &request.target),
                        resource.content_ref.clone(),
                        resource.owner_agent_id.clone(),
                        resource.attrs.clone(),
                        // ML-C2: a copy carries the source's language forward
                        // (same content, same language) — no re-detection.
                        resource.language.clone(),
                    )
                })
                .collect();
            (plan, root_etag)
        };
        let now = self.now();
        // Snapshot the pre-existing target state (for the vector rollback).
        let pre_existing: Vec<(String, PreExisting)> = plan
            .iter()
            .map(|(_, ref_, _, _, _, _)| {
                let existing = state.namespaces.get(&ns_key(ctx, &ref_.path));
                (
                    ref_.path.clone(),
                    existing.map(|resource| {
                        (
                            resource.content_ref.clone(),
                            resource.revision.clone(),
                            resource.domain.clone(),
                            resource.entity_id.clone(),
                            resource.language.clone(),
                        )
                    }),
                )
            })
            .collect();
        // Vector synchronisation (the two-phase pattern, ADR-080 INV-12):
        // write every target vector (a fresh revision root) **before** the
        // state commit; a failure rolls the vector side back.
        if let Some(port) = &self.vector {
            let dim = ensure_profile(port.as_ref(), scope_ref, &self.namespace_profile)?;
            let mut items: Vec<storage_ports::VectorItem> = Vec::with_capacity(plan.len());
            for (source_path, ref_, content, _, _, language) in &plan {
                let revision = format!(
                    "ns:{}",
                    request_fingerprint(
                        "namespace.copy.revision",
                        &format!("{source_path}|{}|{now}", ref_.path)
                    )
                );
                items.push(storage_ports::VectorItem {
                    id: ref_.path.clone(),
                    revision: revision.clone(),
                    vector: derived_vector(content, dim),
                    metadata: ns_metadata(ref_, &revision, language.as_deref()),
                });
            }
            if let Err(error) = port.upsert(scope_ref, &self.namespace_profile, &items) {
                // Roll the vector side back: re-store the pre-existing
                // targets, remove the newly written ones (ADR-080 INV-12).
                for (target_path, existing) in &pre_existing {
                    match existing {
                        Some((content, revision, domain, entity_id, language)) => {
                            let item = storage_ports::VectorItem {
                                id: target_path.clone(),
                                revision: revision.clone(),
                                vector: derived_vector(content, dim),
                                metadata: ns_metadata(
                                    &crate::domain::NamespaceRef {
                                        path: target_path.clone(),
                                        domain: domain.clone(),
                                        entity_id: entity_id.clone(),
                                    },
                                    revision,
                                    language.as_deref(),
                                ),
                            };
                            let _ = port.upsert(scope_ref, &self.namespace_profile, &[item]);
                        }
                        None => {
                            let _ = port.delete(scope_ref, &self.namespace_profile, target_path);
                        }
                    }
                }
                return Err(MemoryError::SourceUnavailable {
                    reference: format!(
                        "vector copy sync failed for {} → {}: {error}",
                        request.source.path, request.target.path
                    ),
                });
            }
        }
        // Commit state: mint the target nodes (fresh revision roots; a
        // re-copy overwrites the target). The two trees are independent
        // from here on (a fresh revision on every copied node).
        let mut copied = 0u32;
        for (source_path, ref_, content, owner, attrs, language) in &plan {
            let revision = format!(
                "ns:{}",
                request_fingerprint(
                    "namespace.copy.revision",
                    &format!("{source_path}|{}|{now}", ref_.path)
                )
            );
            state.namespaces.insert(
                ns_key(ctx, &ref_.path),
                super::NamespaceResource {
                    path: ref_.path.clone(),
                    domain: ref_.domain.clone(),
                    entity_id: ref_.entity_id.clone(),
                    content_ref: content.clone(),
                    etag: resource_etag(&ref_.path, &revision, 0),
                    revision,
                    tenant_id: scope.tenant_id.clone(),
                    project_id: scope.project_id.clone(),
                    owner_agent_id: owner.clone(),
                    attrs: attrs.clone(),
                    attrs_revision: 0,
                    language: language.clone(),
                },
            );
            copied += 1;
        }
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.target.path.clone(),
                    etag: root_etag.clone(),
                },
            );
        }
        self.record_event(
            "namespace.copied",
            &request.target.path,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "operation_id": request_fingerprint(
                    "namespace.copied",
                    &format!("{}|{}", request.target.path, now)
                ),
                "source_path": request.source.path,
                "target_path": request.target.path,
                "copied_node_count": copied,
            }),
        );
        let target_root = state.namespaces.get(&ns_key(ctx, &request.target.path));
        Ok(NamespaceCopyReceipt {
            source: request.source.clone(),
            target: request.target.clone(),
            target_etag: target_root.as_ref().map(|resource| resource.etag.clone()),
            target_revision: target_root
                .as_ref()
                .map(|resource| resource.revision.clone()),
            copied,
            idempotent_replay: false,
        })
    }

    /// `namespace.mkdir` (Phase 12, ADR-109): create an explicit directory
    /// node (an empty directory is stat-able). A directory is structural
    /// (not content): it carries the reserved `collection` marker and has
    /// **no** vector state (a refinement of ADR-080's MKCOL-via-write —
    /// the WebDAV surface's MKCOL now dispatches this op). A re-create of
    /// an existing collection is a no-op (idempotent, no event); an existing
    /// non-collection node is a named state conflict.
    pub fn namespace_mkdir(
        &self,
        ctx: &RequestContext,
        request: &NamespaceMkdir,
    ) -> Result<NamespaceMkdirReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.resource)?;
        let fingerprint =
            request_fingerprint("namespace.mkdir", &format!("{:?}", request.resource));
        let mut state = self.lock();
        // Idempotent replay of an earlier mkdir (the node is in place).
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
                return Ok(NamespaceMkdirReceipt {
                    resource: request.resource.clone(),
                    etag: stored.etag.clone(),
                    revision: stored.revision.clone(),
                    idempotent_replay: true,
                });
            }
        }
        let scope = ItemScope::from_context(ctx);
        let key = ns_key(ctx, &request.resource.path);
        if let Some(existing) = state.namespaces.get(&key) {
            // A foreign node is a named refusal (existence is never leaked
            // past the envelope's own mapping).
            if existing.tenant_id != scope.tenant_id || existing.project_id != scope.project_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: format!("{}/{}", scope.tenant_id, scope.project_id),
                    actual: format!("{}/{}", existing.tenant_id, existing.project_id),
                });
            }
            // CAS against the existing node (a stale precondition is a
            // conflict even on the no-op path).
            if let Some(expected) = &request.expected_etag {
                if expected != &existing.etag {
                    return Err(MemoryError::EtagMismatch {
                        expected: expected.clone(),
                        actual: existing.etag.clone(),
                    });
                }
            }
            if existing.content_ref == COLLECTION_MARKER {
                // A re-create of a collection is a no-op (idempotent; no
                // event — the node is unchanged).
                return Ok(NamespaceMkdirReceipt {
                    resource: request.resource.clone(),
                    etag: existing.etag.clone(),
                    revision: existing.revision.clone(),
                    idempotent_replay: true,
                });
            }
            // A non-collection node cannot become a directory (a named
            // refusal naming the state, ADR-109).
            return Err(MemoryError::StateConflict {
                resource: request.resource.path.clone(),
                state: "a file resource".to_string(),
                operation: "mkdir".to_string(),
            });
        }
        // An absent node has no etag (a present precondition is a conflict).
        if let Some(expected) = &request.expected_etag {
            if !expected.is_empty() {
                return Err(MemoryError::EtagMismatch {
                    expected: expected.clone(),
                    actual: String::new(),
                });
            }
        }
        // No vector sync: a directory is structural, not content (ADR-109).
        let now = self.now();
        let revision = format!(
            "ns:{}",
            request_fingerprint(
                "namespace.mkdir.revision",
                &format!("{}|{}", request.resource.path, now)
            )
        );
        let etag = resource_etag(&request.resource.path, &revision, 0);
        state.namespaces.insert(
            key,
            super::NamespaceResource {
                path: request.resource.path.clone(),
                domain: request.resource.domain.clone(),
                entity_id: request.resource.entity_id.clone(),
                content_ref: COLLECTION_MARKER.to_string(),
                etag: etag.clone(),
                revision: revision.clone(),
                tenant_id: scope.tenant_id,
                project_id: scope.project_id,
                owner_agent_id: ctx.scope.agent_id.clone(),
                attrs: std::collections::BTreeMap::new(),
                attrs_revision: 0,
                // ML-C2: a directory is structural, not content — no language.
                language: None,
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
            "namespace.dir.created",
            &request.resource.path,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({
                "operation_id": request_fingerprint(
                    "namespace.dir.created",
                    &format!("{}|{}", request.resource.path, now)
                ),
                "path": request.resource.path,
            }),
        );
        Ok(NamespaceMkdirReceipt {
            resource: request.resource.clone(),
            etag,
            revision,
            idempotent_replay: false,
        })
    }

    /// `namespace.set_attrs` (Phase 12, ADR-109; the ADR-108 design):
    /// replace a resource's string→string attributes (an empty map clears
    /// them; a write of the same set is a no-op). A changed set advances
    /// the resource's attributes revision and re-mints its etag (the minted
    /// etag is the resource's etag from then on — a later no-op and
    /// `namespace.get_attrs` agree on the revision identity). The `ukma.*`
    /// prefix is reserved for the deployment (a schema violation); a value
    /// above 4 KiB is a named `RESOURCE_LIMIT`.
    pub fn namespace_set_attrs(
        &self,
        ctx: &RequestContext,
        request: &NamespaceSetAttrs,
    ) -> Result<NamespaceSetAttrsResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        validate_ref(&request.resource)?;
        Self::validate_namespace_attrs(&request.attrs)?;
        let fingerprint = request_fingerprint(
            "namespace.set_attrs",
            &format!("{:?}|{:?}", request.resource, request.attrs),
        );
        let mut state = self.lock();
        // Idempotent replay: the stored attribute set is the outcome.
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
                return Ok(NamespaceSetAttrsResult {
                    resource: request.resource.clone(),
                    attr_count: stored.attrs.len() as u32,
                    etag: stored.etag.clone(),
                    changed: false,
                });
            }
        }
        let scope = ItemScope::from_context(ctx);
        let key = ns_key(ctx, &request.resource.path);
        // The read checks (scope, ACL, CAS) run before the mutable borrow.
        {
            let resource = state
                .namespaces
                .get(&key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: request.resource.path.clone(),
                })?;
            if resource.tenant_id != scope.tenant_id || resource.project_id != scope.project_id {
                return Err(MemoryError::CrossScopeDenied {
                    requested: format!("{}/{}", scope.tenant_id, scope.project_id),
                    actual: format!("{}/{}", resource.tenant_id, resource.project_id),
                });
            }
            // S11-S09 (ADR-097): a non-owner needs a `read_write` peer grant.
            if !peer_access_allowed(
                &state,
                ctx,
                &request.resource.path,
                &resource.owner_agent_id,
                true,
            ) {
                return Err(MemoryError::Forbidden {
                    required_scope: format!(
                        "peers:write on {} (owned by {})",
                        request.resource.path,
                        resource.owner_agent_id.as_deref().unwrap_or("the tenant")
                    ),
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
        }
        let resource = state
            .namespaces
            .get_mut(&key)
            .expect("checked present above");
        let changed = resource.attrs != request.attrs;
        let etag = if changed {
            resource.attrs_revision += 1;
            resource.attrs = request.attrs.clone();
            let now = self.now();
            let etag = resource_etag(
                &request.resource.path,
                &resource.revision,
                resource.attrs_revision,
            );
            resource.etag = etag.clone();
            self.record_event(
                "namespace.attrs.updated",
                &request.resource.path,
                now as u64,
                ctx.idempotency_key.clone(),
                serde_json::json!({
                    "operation_id": request_fingerprint(
                        "namespace.attrs.updated",
                        &format!("{}|{}", request.resource.path, now)
                    ),
                    "path": request.resource.path,
                    "attr_count": request.attrs.len(),
                }),
            );
            etag
        } else {
            resource.etag.clone()
        };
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
        Ok(NamespaceSetAttrsResult {
            resource: request.resource.clone(),
            attr_count: request.attrs.len() as u32,
            etag,
            changed,
        })
    }

    /// The non-empty key rule, the reserved `ukma.*` prefix and the 4 KiB
    /// value cap (ADR-109, mirroring ADR-108).
    fn validate_namespace_attrs(attrs: &std::collections::BTreeMap<String, String>) -> Result<()> {
        for (key, value) in attrs {
            if key.is_empty() {
                return Err(MemoryError::InvalidArgument {
                    field: "attrs".to_string(),
                    reason: "an empty key".to_string(),
                });
            }
            if key.starts_with(RESERVED_PREFIX) {
                return Err(MemoryError::ReservedPrefix { key: key.clone() });
            }
            if value.len() > MAX_ATTR_VALUE_BYTES {
                return Err(MemoryError::ResourceLimit {
                    detail: format!(
                        "attribute `{key}` is {} bytes, the limit is {MAX_ATTR_VALUE_BYTES}",
                        value.len()
                    ),
                });
            }
        }
        Ok(())
    }

    /// `namespace.get_attrs` (Phase 12, ADR-109): read a resource's
    /// attributes (a read projection, `memory:read`-gated). A missing
    /// resource, a foreign tenant's resource and an ACL refusal are all
    /// `NOT_FOUND` — existence is never leaked (matching the WebDAV read
    /// projection, ADR-083).
    pub fn namespace_get_attrs(
        &self,
        ctx: &RequestContext,
        request: &NamespaceGetAttrs,
    ) -> Result<NamespaceGetAttrsResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let scope = ItemScope::from_context(ctx);
        let state = self.lock();
        let resource = state
            .namespaces
            .get(&ns_key(ctx, &request.resource.path))
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.resource.path.clone(),
            })?;
        // A foreign tenant's resource: named absence (never leaked).
        if resource.tenant_id != scope.tenant_id || resource.project_id != scope.project_id {
            return Err(MemoryError::NotFound {
                resource: request.resource.path.clone(),
            });
        }
        // S11-S09 (ADR-097) ACL: a non-owner needs an active read grant; a
        // refusal is a named absence (existence is never leaked).
        if !peer_access_allowed(
            &state,
            ctx,
            &request.resource.path,
            &resource.owner_agent_id,
            false,
        ) {
            return Err(MemoryError::NotFound {
                resource: request.resource.path.clone(),
            });
        }
        Ok(NamespaceGetAttrsResult {
            resource: request.resource.clone(),
            attrs: resource.attrs.clone(),
            attr_count: resource.attrs.len() as u32,
            etag: resource.etag.clone(),
        })
    }

    /// `namespace.glob` (W-2.13, ADR-INT-002): glob-match over the
    /// namespace path tree. A read (`state_machine: read_only`, scope
    /// `namespace:read`, storage `MetadataStore`). The candidate set is
    /// every namespace node in the caller's own scope (tenant/project);
    /// `root` (when present) restricts it to nodes under that root. The
    /// result is the matching canonical paths, sorted. An empty `pattern`
    /// is `INVALID_ARGUMENT`; a pattern that matches nothing is an empty
    /// result (a read, not an error — `NOT_FOUND` is valid but untriggered
    /// by this design, matching the sibling namespace reads).
    pub fn namespace_glob(
        &self,
        ctx: &RequestContext,
        request: &NamespaceGlob,
    ) -> Result<NamespaceGlobResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        if request.pattern.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "pattern".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        // Canonicalise `root` to a path prefix (strip the scheme, no
        // trailing slash); it is a path-prefix filter, not a glob.
        let root_prefix: Option<String> = request.root.as_ref().map(|root| {
            root.strip_prefix(SCHEME)
                .unwrap_or(root)
                .trim_end_matches('/')
                .to_string()
        });
        let state = self.lock();
        let scope_prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let mut matches: Vec<String> = Vec::new();
        for (key, resource) in &state.namespaces {
            // Own scope only (the composite key is tenant-scoped).
            if !key.starts_with(&scope_prefix) {
                continue;
            }
            // Restrict to nodes under `root` (path prefix).
            if let Some(root) = &root_prefix {
                let rel = resource.path.strip_prefix(SCHEME).unwrap_or(&resource.path);
                if !rel.starts_with(root.as_str()) {
                    continue;
                }
            }
            if glob_match(&request.pattern, &resource.path) {
                matches.push(resource.path.clone());
            }
        }
        matches.sort();
        let count = matches.len() as u32;
        Ok(NamespaceGlobResult { matches, count })
    }

    /// `namespace.resolve` (tripstream C2, ADR-089): canonicalise a
    /// `ukma://` URI and resolve the `~` home alias at the request boundary
    /// (a read projection, `namespace:read`-gated; pure — no state access,
    /// the scope check is the only I/O). A `~` without a principal fails
    /// closed; a non-domain first segment is refused with a corrective hint;
    /// the canonical form never contains `~` (aliases are never advertised).
    pub fn namespace_resolve(
        &self,
        ctx: &RequestContext,
        request: &NamespaceResolve,
    ) -> Result<NamespaceResolveResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        let segments = resolve_segments(&request.uri, request.principal.as_deref())?;
        let canonical_uri = format!("{SCHEME}{}", segments.join("/"));
        Ok(NamespaceResolveResult {
            canonical_uri,
            domain: segments.first().cloned().unwrap_or_default(),
            // A container is the bare root or a domain root (ADR-089).
            is_container: segments.len() <= 1,
        })
    }

    /// `namespace.classify` (tripstream C2, ADR-089): classify a canonical
    /// `ukma://` URI structurally (a read projection, `namespace:read`-gated;
    /// pure — no I/O: classification is path structure). `~` fails closed in
    /// the canonical parser (classify takes canonical input only).
    pub fn namespace_classify(
        &self,
        ctx: &RequestContext,
        request: &NamespaceClassify,
    ) -> Result<NamespaceClassifyResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        let no_query = request.uri.split('?').next().unwrap_or(&request.uri);
        let body = no_query
            .strip_prefix(SCHEME)
            .ok_or_else(|| MemoryError::InvalidArgument {
                field: "uri".to_string(),
                reason: format!("must start with the `{SCHEME}` scheme"),
            })?;
        let segments: Vec<String> = body
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_string)
            .collect();
        if let Some(first) = segments.first() {
            if first == HOME_ALIAS {
                return Err(MemoryError::InvalidArgument {
                    field: "uri".to_string(),
                    reason:
                        "the home alias is a boundary form; pass the canonical URI (fail closed)"
                            .to_string(),
                });
            }
        }
        classify_segments(&segments)
    }

    /// `namespace.relative` (tripstream C2, ADR-089): the path of `uri` under
    /// `root_uri` (a read projection, `namespace:read`-gated; pure — no I/O).
    /// Empty when `uri` is not nested under `root_uri`.
    pub fn namespace_relative(
        &self,
        ctx: &RequestContext,
        request: &NamespaceRelative,
    ) -> Result<NamespaceRelativeResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        let root = canonicalize(&request.root_uri)?;
        let uri = canonicalize(&request.uri)?;
        Ok(NamespaceRelativeResult {
            relative_path: relative_segments(&root, &uri),
        })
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
            attrs: resource.attrs.clone(),
            is_collection: resource.content_ref == COLLECTION_MARKER,
        })
    }

    /// `namespace.read` (CAPI-59): read one or more namespace nodes by
    /// canonical `ukma://` URI (a read projection, `namespace:read`-gated;
    /// 1..=64 URIs per call). An absent node, or a node outside the
    /// caller's tenant/project, is a named `NOT_FOUND` (existence is never
    /// leaked, matching the sibling namespace reads). The content body
    /// lives behind the `content_ref` (ADR-080); the read returns the
    /// node's identity, revision, and attributes.
    pub fn namespace_read(
        &self,
        ctx: &RequestContext,
        request: &NamespaceReadQuery,
    ) -> Result<NamespaceReadResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        if request.uris.is_empty() || request.uris.len() > 64 {
            return Err(MemoryError::InvalidArgument {
                field: "uris".to_string(),
                reason: "must hold 1..=64 URIs".to_string(),
            });
        }
        for uri in &request.uris {
            if uri.trim().is_empty() || !uri.starts_with(SCHEME) {
                return Err(MemoryError::InvalidArgument {
                    field: "uris".to_string(),
                    reason: format!("'{uri}' must be a canonical `{SCHEME}` URI"),
                });
            }
        }
        let state = self.lock();
        let mut items: Vec<NamespaceReadItem> = Vec::new();
        for uri in &request.uris {
            let key = ns_key(ctx, uri);
            let resource = state
                .namespaces
                .get(&key)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: uri.clone(),
                })?;
            // A foreign tenant's resource: named absence (never leaked).
            if resource.tenant_id != ctx.scope.tenant_id
                || resource.project_id != ctx.scope.project_id
            {
                return Err(MemoryError::NotFound {
                    resource: uri.clone(),
                });
            }
            // S11-S09 (ADR-097) ACL: a non-owner needs an active read grant;
            // a refusal is a named absence (existence is never leaked).
            if !peer_access_allowed(&state, ctx, uri, &resource.owner_agent_id, false) {
                return Err(MemoryError::NotFound {
                    resource: uri.clone(),
                });
            }
            items.push(NamespaceReadItem {
                uri: uri.clone(),
                domain: resource.domain.clone(),
                entity_id: resource.entity_id.clone(),
                content_ref: resource.content_ref.clone(),
                is_collection: resource.content_ref == COLLECTION_MARKER,
                revision: resource.revision.clone(),
                etag: resource.etag.clone(),
                attrs: resource.attrs.clone(),
            });
        }
        Ok(NamespaceReadResult { items })
    }

    /// `namespace.abstract_generate` (MAPI-38): submits a namespace semantic
    /// abstract-generation job. The job runs the deterministic `semantic`
    /// processor (context budgets, deterministic sampling, freshness
    /// decision) and completes synchronously. Job identity is a
    /// deterministic function of (tenant, namespace_ref), so a repeat
    /// submission replays the same job.
    pub fn abstract_generate(
        &self,
        ctx: &RequestContext,
        request: &AbstractGenerate,
    ) -> Result<AbstractGenerateResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_WRITE)?;
        if request.namespace_ref.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "namespace_ref".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let fingerprint =
            request_fingerprint("namespace.abstract_generate", &request.namespace_ref);
        let mut state = self.lock();
        // Idempotency guard: a reused key with a different request is a
        // conflict.
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
            }
        }
        // The job identity is a deterministic function of
        // (tenant, namespace_ref), so a repeat submission (with or without an
        // idempotency key) is a replay of the same job.
        let job_id = request_fingerprint(
            "abstract.generate.id",
            &format!("{}|{}", ctx.scope.tenant_id, fingerprint),
        );
        // Replay: the job already exists (cloned out so the immutable borrow
        // is dropped before any mutation).
        let replay_id = state
            .abstract_jobs
            .get(&job_id)
            .map(|job| job.job_id.clone());
        if let Some(replay_id) = replay_id {
            if let Some(key) = &ctx.idempotency_key {
                state.idempotency.insert(
                    key.clone(),
                    IdempotentOutcome {
                        fingerprint,
                        resource_id: replay_id.clone(),
                        etag: String::new(),
                    },
                );
            }
            return Ok(AbstractGenerateResult { job_id: replay_id });
        }
        let now = self.now();
        // Deterministic core: run the semantic processor over the namespace's
        // content items. `total` is the number of namespace resources in this
        // tenant/project; a fresh namespace samples zero items and the job
        // completes synchronously.
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let total = state
            .namespaces
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .count();
        let _action = crate::semantic::decide_freshness(total, 0, false);
        let _sample =
            crate::semantic::deterministic_sample(total, crate::semantic::consts::SAMPLE_LIMIT);
        state.abstract_jobs.insert(
            job_id.clone(),
            AbstractJob {
                job_id: job_id.clone(),
                namespace_ref: request.namespace_ref.clone(),
                status: AbstractJobStatus::Completed,
                created_at: now,
            },
        );
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: job_id.clone(),
                    etag: String::new(),
                },
            );
        }
        Ok(AbstractGenerateResult { job_id })
    }

    /// `namespace.abstract_status` (MAPI-38): the state of an
    /// abstract-generation job.
    pub fn abstract_status(
        &self,
        ctx: &RequestContext,
        request: &AbstractStatus,
    ) -> Result<AbstractStatusResult> {
        self.authorizer.require_scope(ctx, SCOPE_NAMESPACE_READ)?;
        let state = self.lock();
        let job =
            state
                .abstract_jobs
                .get(&request.job_id)
                .ok_or_else(|| MemoryError::NotFound {
                    resource: format!("abstract job {}", request.job_id),
                })?;
        Ok(AbstractStatusResult {
            job_id: job.job_id.clone(),
            status: job.status,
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

    // ---- tripstream C2 (ADR-089): read-only virtual-FS semantics ----

    #[test]
    fn resolve_normalizes_query_trailing_slash_and_empty_segments() {
        let segments = resolve_segments("ukma://memory/blocks//x/?tab=2", Some("agent-1"))
            .expect("a canonical uri must resolve");
        assert_eq!(segments, vec!["memory", "blocks", "x"]);
    }

    #[test]
    fn resolve_expands_the_home_alias_and_never_advertises_it() {
        let segments = resolve_segments("ukma://~/memory/blocks", Some("agent-1"))
            .expect("a home-alias uri with a principal must resolve");
        assert_eq!(segments, vec!["memory", "blocks"]);
        let canonical = format!("{SCHEME}{}", segments.join("/"));
        assert!(
            !canonical.contains(HOME_ALIAS),
            "the canonical form must not advertise the alias"
        );
    }

    #[test]
    fn resolve_fails_closed_on_a_home_alias_without_principal() {
        let error = resolve_segments("ukma://~/memory", None).unwrap_err();
        assert!(
            matches!(error, MemoryError::InvalidArgument { .. }),
            "a `~` without a principal must fail closed, got {error:?}"
        );
        let error = resolve_segments("ukma://~/memory", Some("  ")).unwrap_err();
        assert!(
            matches!(error, MemoryError::InvalidArgument { .. }),
            "a blank principal must fail closed, got {error:?}"
        );
    }

    #[test]
    fn resolve_fails_closed_on_a_non_domain_first_segment_with_a_hint() {
        let error = resolve_segments("ukma://memories/x", Some("agent-1")).unwrap_err();
        let MemoryError::InvalidArgument { reason, .. } = error else {
            panic!("expected InvalidArgument, got {error:?}")
        };
        assert!(
            reason.contains("memory"),
            "the hint must name the closed domain set, got `{reason}`"
        );
    }

    #[test]
    fn resolve_rejects_a_foreign_scheme() {
        let error = resolve_segments("viking://memory/x", Some("agent-1")).unwrap_err();
        assert!(
            matches!(error, MemoryError::InvalidArgument { .. }),
            "a foreign scheme must be refused (D4), got {error:?}"
        );
    }

    #[test]
    fn resolve_the_bare_root_is_a_container() {
        let segments =
            resolve_segments("ukma://", Some("agent-1")).expect("the bare root must resolve");
        assert!(segments.is_empty());
    }

    #[test]
    fn classify_the_domain_root() {
        let segments = canonicalize("ukma://memory").expect("canonical");
        let result = classify_segments(&segments).expect("classify");
        assert!(
            result.is_domain_root,
            "a domain-only address is the domain root"
        );
        assert!(
            !result.is_content_root,
            "a domain-only address is not a content root"
        );
        assert_eq!(result.domain, "memory");
        assert_eq!(
            result.context_kind, "memory",
            "the memory domain defaults to the memory kind"
        );
        assert_eq!(result.content_index, None);
    }

    #[test]
    fn classify_a_memory_content_root() {
        let segments = canonicalize("ukma://memory/blocks").expect("canonical");
        let result = classify_segments(&segments).expect("classify");
        assert_eq!(
            result.content_index,
            Some(1),
            "the collection segment is the content index"
        );
        assert_eq!(result.context_kind, "memory");
        assert!(
            result.is_content_root,
            "domain + collection is the content root"
        );
        assert!(!result.is_domain_root);
    }

    #[test]
    fn classify_a_skill_and_a_document_collection() {
        let skill = classify_segments(&canonicalize("ukma://skill/skills").expect("canonical"))
            .expect("classify");
        assert_eq!(skill.context_kind, "skill");
        assert_eq!(skill.content_index, Some(1));

        let document =
            classify_segments(&canonicalize("ukma://document/documents").expect("canonical"))
                .expect("classify");
        assert_eq!(document.context_kind, "resource", "documents are resources");
    }

    #[test]
    fn classify_an_unknown_collection_falls_back_to_the_domain_kind() {
        let result =
            classify_segments(&canonicalize("ukma://session/deep/paths").expect("canonical"))
                .expect("classify");
        assert_eq!(
            result.content_index, None,
            "an unknown collection is not a content root"
        );
        assert_eq!(
            result.context_kind, "resource",
            "the session domain defaults to resource"
        );
        assert!(!result.is_content_root);
    }

    #[test]
    fn classify_the_read_only_code_domain() {
        let result =
            classify_segments(&canonicalize("ukma://code").expect("canonical")).expect("classify");
        assert_eq!(
            result.context_kind, "resource",
            "code is read-only: the resource kind"
        );
        assert!(result.is_domain_root);
    }

    #[test]
    fn classify_fails_closed_on_the_home_alias() {
        let no_query = "ukma://~/memory";
        let body = no_query.strip_prefix(SCHEME).expect("scheme");
        let segments: Vec<String> = body
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        assert_eq!(segments.first().map(String::as_str), Some(HOME_ALIAS));
        // The classifier's contract: a `~` first segment is non-canonical input.
        let error = classify_segments(&segments).unwrap_err();
        assert!(
            matches!(error, MemoryError::InvalidArgument { .. }),
            "a `~` must fail closed in the classifier, got {error:?}"
        );
    }

    #[test]
    fn relative_a_nested_uri() {
        let root = canonicalize("ukma://memory/blocks").expect("canonical");
        let uri = canonicalize("ukma://memory/blocks/agent-1/x").expect("canonical");
        assert_eq!(relative_segments(&root, &uri), "agent-1/x");
    }

    #[test]
    fn relative_not_nested_is_empty() {
        let root = canonicalize("ukma://memory/blocks").expect("canonical");
        let uri = canonicalize("ukma://document/documents/x").expect("canonical");
        assert_eq!(relative_segments(&root, &uri), "", "not nested ⇒ empty");
        let sibling = canonicalize("ukma://memory/blocks2/x").expect("canonical");
        assert_eq!(
            relative_segments(&root, &sibling),
            "",
            "a sibling prefix is not nested"
        );
    }

    #[test]
    fn relative_the_root_is_not_nested_under_itself() {
        let root = canonicalize("ukma://memory").expect("canonical");
        assert_eq!(
            relative_segments(&root, &root),
            "",
            "equality is not nesting"
        );
    }

    // ---- CAPI-59: namespace.read ----

    use crate::domain::{NamespaceReadQuery, NamespaceWrite};

    fn ns_ctx(tenant: &str, project: &str, scopes: &[&str]) -> RequestContext {
        RequestContext {
            request_id: "req-nsr".into(),
            trace_id: "trace-nsr".into(),
            scope: ScopeRef {
                tenant_id: tenant.into(),
                project_id: project.into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal-nsr".into(),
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

    #[test]
    fn namespace_read_returns_the_written_node() {
        let service = MemoryService::new();
        let path = "ukma://t1/p1/memory/entity-1".to_string();
        service
            .namespace_write(
                &ns_ctx("t1", "p1", &[SCOPE_NAMESPACE_WRITE]),
                &NamespaceWrite {
                    resource: ref_for("memory"),
                    content_ref: "ref-1".to_string(),
                    expected_etag: None,
                },
            )
            .expect("writes");
        let result = service
            .namespace_read(
                &ns_ctx("t1", "p1", &[SCOPE_NAMESPACE_READ]),
                &NamespaceReadQuery {
                    uris: vec![path.clone()],
                },
            )
            .expect("reads");
        assert_eq!(result.items.len(), 1);
        let item = &result.items[0];
        assert_eq!(item.uri, path);
        assert_eq!(item.domain, "memory");
        assert_eq!(item.entity_id, "entity-1");
        assert_eq!(item.content_ref, "ref-1");
    }

    #[test]
    fn namespace_read_of_an_absent_node_is_not_found() {
        let service = MemoryService::new();
        let error = service
            .namespace_read(
                &ns_ctx("t1", "p1", &[SCOPE_NAMESPACE_READ]),
                &NamespaceReadQuery {
                    uris: vec!["ukma://t1/p1/memory/absent".to_string()],
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "NOT_FOUND");
    }

    #[test]
    fn namespace_read_of_an_empty_uri_set_is_refused() {
        let service = MemoryService::new();
        let error = service
            .namespace_read(
                &ns_ctx("t1", "p1", &[SCOPE_NAMESPACE_READ]),
                &NamespaceReadQuery { uris: Vec::new() },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }

    #[test]
    fn namespace_read_of_a_non_canonical_uri_is_refused() {
        let service = MemoryService::new();
        let error = service
            .namespace_read(
                &ns_ctx("t1", "p1", &[SCOPE_NAMESPACE_READ]),
                &NamespaceReadQuery {
                    uris: vec!["file:///etc/passwd".to_string()],
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
    }
}
