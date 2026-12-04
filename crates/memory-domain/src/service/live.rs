//! Live context domain (Phase 10, ADR-081).
//!
//! External MCP servers are registered as live context nodes and their tool
//! catalogs are exposed. Ten operations: `live.register` / `live.unregister` /
//! `live.list` / `live.status` / `live.sync` / `live.find` / `live.invoke` /
//! `live.mount` / `live.unmount` / `live.mounts`.
//!
//! **Fail-closed (INV-06).** `live.register` / `live.status` / `live.sync` on
//! an unreachable server is `LIVE_UNREACHABLE`; the node is never marked
//! healthy and the caller is told, never silently degraded.
//!
//! **Mount semantics.** A mounted tool is stored as a memory artifact under the
//! `live/` namespace with provenance + version. A **read-only** tool executes
//! transparently; a **non-read-only** tool requires an explicit `live.invoke`
//! with the confirmation flag (refusal is `LIVE_INVOKE_DENIED`).
//!
//! **Scope split.** `live:read` covers `list` / `status` / `find` / `mounts`;
//! `live:invoke` covers `register` / `unregister` / `sync` / `invoke` /
//! `mount` / `unmount`.
//!
//! **The external world.** A deployment seeds the live MCP servers that exist
//! (via [`MemoryService::seed_live_server`]); an endpoint that is not seeded is
//! unreachable. The "offline static fallback" of `live.find` is inherent: the
//! search runs over the *locally stored* catalog (populated at register/sync),
//! so it never requires a live round-trip.

use super::*;
use crate::domain::{
    CacheInvalidation, DeletionReceipt, LiveFind, LiveInvoke, LiveInvokeResult, LiveList,
    LiveMount, LiveMountView, LiveMounts, LiveNodeStatus, LiveNodeView, LiveRegister, LiveStatus,
    LiveSync, LiveSyncResult, LiveToolMatch, LiveTransport, LiveUnmount, LiveUnregister,
    MemoryKind, Page, Ref,
};

/// Composite key for a live node: owning scope + node id. A foreign tenant
/// builds a different key and therefore never sees another tenant's nodes
/// (cross-tenant ⇒ not found; existence is never leaked).
fn node_key(ctx: &RequestContext, node_id: &str) -> String {
    format!(
        "{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, node_id
    )
}

/// Composite key for a live mount.
fn mount_key(ctx: &RequestContext, mount_id: &str) -> String {
    format!(
        "{}|{}|{}",
        ctx.scope.tenant_id, ctx.scope.project_id, mount_id
    )
}

/// The "external world" lookup: the tools an endpoint exposes. `None` means the
/// server is unreachable (fail-closed).
fn resolve_tools<'a>(state: &'a ServiceState, endpoint: &str) -> Option<&'a Vec<LiveToolSpec>> {
    state.live_servers.get(endpoint)
}

/// A `DeletionReceipt` for a live node/mount removal (the wire contract types
/// `live.unregister` / `live.unmount` responses as a deletion receipt).
fn live_deletion_receipt(id: &str, revision: &str) -> DeletionReceipt {
    DeletionReceipt {
        memory: Ref::new(id, MemoryKind::Episodic, revision),
        tombstone_revision: revision.to_string(),
        projections: vec![],
        cache_invalidation: CacheInvalidation::Complete,
        backup_expiry_at: None,
        legal_hold: false,
    }
}

/// The lexical retrieval scorer (the "offline static fallback" of `live.find`):
/// the count of distinct query tokens that are substrings of a tool's
/// name+description. A real deployment can swap in an embedding-based engine
/// behind the same interface; the deterministic scorer keeps the gate
/// reproducible.
fn tool_score(query: &str, name: &str, description: &str) -> usize {
    let haystack = format!("{name} {description}").to_lowercase();
    // A set gives free de-duplication (order is irrelevant for a token count).
    let tokens: std::collections::BTreeSet<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect();
    tokens
        .iter()
        .filter(|t| haystack.contains(t.as_str()))
        .count()
}

impl MemoryService {
    /// Test/deployment hook (ADR-081): declare an external live MCP server and
    /// the tools it exposes. An endpoint that is never seeded is unreachable.
    pub fn seed_live_server(
        &self,
        endpoint: impl Into<String>,
        tools: Vec<(String, String, bool)>,
    ) {
        let specs: Vec<LiveToolSpec> = tools
            .into_iter()
            .map(|(name, description, read_only)| LiveToolSpec {
                name,
                description,
                read_only,
            })
            .collect();
        let mut state = self.lock();
        state.live_servers.insert(endpoint.into(), specs);
    }

    /// Test/deployment hook (ADR-081): take an external live MCP server away,
    /// making it unreachable (fail-closed `LIVE_UNREACHABLE`).
    pub fn unseed_live_server(&self, endpoint: &str) {
        let mut state = self.lock();
        state.live_servers.remove(endpoint);
    }

    /// Project a stored node into its wire view.
    fn node_view(node: &LiveNode) -> LiveNodeView {
        LiveNodeView {
            node_id: node.node_id.clone(),
            transport: match node.transport.as_str() {
                "http" => LiveTransport::Http,
                _ => LiveTransport::Stdio,
            },
            endpoint: node.endpoint.clone(),
            tool_count: node.catalog.len() as u32,
            status: node.status.clone(),
        }
    }

    /// `live.register` — register a live context node (ADR-081). Handshake +
    /// tool-catalog discovery; an unreachable server is `LIVE_UNREACHABLE`.
    pub fn live_register(
        &self,
        ctx: &RequestContext,
        request: &LiveRegister,
    ) -> Result<LiveNodeView> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        if request.endpoint.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "endpoint".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let fingerprint = request_fingerprint("live.register", &format!("{:?}", request));
        let mut state = self.lock();
        let key = node_key(ctx, &request.node_id);
        // Idempotency: same key + same fingerprint is a replay of an earlier
        // registration (return the stored node).
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .live_nodes
                    .get(&node_key(ctx, &request.node_id))
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: request.node_id.clone(),
                    })?;
                return Ok(Self::node_view(stored));
            }
        }
        // Handshake: the server must be reachable (fail-closed).
        let catalog = resolve_tools(&state, &request.endpoint)
            .cloned()
            .ok_or_else(|| MemoryError::LiveUnreachable {
                node_id: request.node_id.clone(),
            })?;
        let scope = ItemScope::from_context(ctx);
        let node = LiveNode {
            node_id: request.node_id.clone(),
            transport: match request.transport {
                LiveTransport::Stdio => "stdio".to_string(),
                LiveTransport::Http => "http".to_string(),
            },
            endpoint: request.endpoint.clone(),
            status: "reachable".to_string(),
            catalog: catalog.clone(),
            tenant_id: scope.tenant_id,
            project_id: scope.project_id,
        };
        state.live_nodes.insert(key, node.clone());
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: request.node_id.clone(),
                    etag: String::new(),
                },
            );
        }
        let now = self.now();
        self.record_event(
            "live.node.registered",
            &request.node_id,
            now as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({ "tool_count": node.catalog.len() }),
        );
        Ok(Self::node_view(&node))
    }

    /// `live.unregister` — remove a live node (and its mounts).
    pub fn live_unregister(
        &self,
        ctx: &RequestContext,
        request: &LiveUnregister,
    ) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        let mut state = self.lock();
        let key = node_key(ctx, &request.node_id);
        let node = state
            .live_nodes
            .remove(&key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.node_id.clone(),
            })?;
        // A node's mounts are invalidated with it — own-tenant only. The map
        // is keyed by `tenant|project|mount_id`, so the prefix scopes the
        // sweep: a foreign tenant's same-named node keeps its mounts.
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        state
            .live_mounts
            .retain(|key, mount| !key.starts_with(&prefix) || mount.node_id != node.node_id);
        self.record_event(
            "live.node.unregistered",
            &request.node_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({ "tool_count": node.catalog.len() }),
        );
        Ok(live_deletion_receipt(&request.node_id, "live-tombstone"))
    }

    /// `live.list` — list registered nodes (optionally filtered by node id).
    pub fn live_list(
        &self,
        ctx: &RequestContext,
        request: &LiveList,
    ) -> Result<Page<LiveNodeView>> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let views: Vec<LiveNodeView> = state
            .live_nodes
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .filter(|(_, node)| {
                request
                    .node_id
                    .as_deref()
                    .map(|filter| node.node_id == filter)
                    .unwrap_or(true)
            })
            .map(|(_, node)| Self::node_view(node))
            .collect();
        Ok(Page {
            items: views,
            next_cursor: None,
        })
    }

    /// `live.status` — reachability probe (ADR-081). Unreachable is
    /// `LIVE_UNREACHABLE` (fail-closed); a healthy node is probed and reported.
    pub fn live_status(
        &self,
        ctx: &RequestContext,
        request: &LiveStatus,
    ) -> Result<LiveNodeStatus> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_READ)?;
        let mut state = self.lock();
        let key = node_key(ctx, &request.node_id);
        // Clone the endpoint + catalog size first (a mutable node borrow and an
        // immutable `resolve_tools(&state, ..)` probe cannot overlap).
        let (endpoint, tool_count) = state
            .live_nodes
            .get(&key)
            .map(|node| (node.endpoint.clone(), node.catalog.len() as u32))
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.node_id.clone(),
            })?;
        // Probe the external server (fail-closed).
        if resolve_tools(&state, &endpoint).is_none() {
            if let Some(node) = state.live_nodes.get_mut(&key) {
                node.status = "unreachable".to_string();
            }
            return Err(MemoryError::LiveUnreachable {
                node_id: request.node_id.clone(),
            });
        }
        if let Some(node) = state.live_nodes.get_mut(&key) {
            node.status = "reachable".to_string();
        }
        Ok(LiveNodeStatus {
            node_id: request.node_id.clone(),
            reachable: true,
            tool_count,
        })
    }

    /// `live.sync` — re-sync the catalog from the server and report affected
    /// mounts. Unreachable is `LIVE_UNREACHABLE` (fail-closed).
    pub fn live_sync(&self, ctx: &RequestContext, request: &LiveSync) -> Result<LiveSyncResult> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        let mut state = self.lock();
        let key = node_key(ctx, &request.node_id);
        // Clone the endpoint, node id and old catalog first (a mutable node
        // borrow and an immutable `resolve_tools(&state, ..)` probe cannot
        // overlap).
        let (endpoint, node_id, old_catalog) = state
            .live_nodes
            .get(&key)
            .map(|node| {
                (
                    node.endpoint.clone(),
                    node.node_id.clone(),
                    node.catalog.clone(),
                )
            })
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.node_id.clone(),
            })?;
        // Re-discover the catalog (fail-closed).
        let fresh = resolve_tools(&state, &endpoint).cloned().ok_or_else(|| {
            MemoryError::LiveUnreachable {
                node_id: request.node_id.clone(),
            }
        })?;
        let tool_count = fresh.len();
        // A mount is "affected" when the tool it pins changed (description or
        // read-only flag), so its stored version is bumped. Own-tenant only:
        // the key prefix scopes the sweep (a foreign tenant's same-named node
        // is neither reported nor bumped).
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let affected: Vec<String> = state
            .live_mounts
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .filter(|(_, mount)| mount.node_id == node_id)
            .filter(|(_, mount)| {
                let old = old_catalog.iter().find(|t| t.name == mount.tool_name);
                let new = fresh.iter().find(|t| t.name == mount.tool_name);
                matches!(
                    (old, new),
                    (Some(o), Some(n)) if o.description != n.description || o.read_only != n.read_only
                )
            })
            .map(|(_, mount)| mount.mount_id.clone())
            .collect();
        // Commit: mark the node healthy and store the fresh catalog.
        if let Some(node) = state.live_nodes.get_mut(&key) {
            node.status = "reachable".to_string();
            node.catalog = fresh;
        }
        for (key, mount) in state.live_mounts.iter_mut() {
            if key.starts_with(&prefix)
                && mount.node_id == node_id
                && affected.contains(&mount.mount_id)
            {
                mount.version = format!("v{}", mount.version.len() + 1);
            }
        }
        self.record_event(
            "live.catalog.synced",
            &request.node_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({ "tool_count": tool_count }),
        );
        Ok(LiveSyncResult {
            node_id: request.node_id.clone(),
            tool_count: tool_count as u32,
            affected_mounts: affected,
        })
    }

    /// `live.find` — semantic search over the tool catalog through the
    /// retrieval engine, with an offline static fallback (ADR-081). The search
    /// runs over the *stored* catalog, so it never requires a live round-trip.
    pub fn live_find(
        &self,
        ctx: &RequestContext,
        request: &LiveFind,
    ) -> Result<Page<LiveToolMatch>> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_READ)?;
        if request.limit == 0 || request.limit > 200 {
            return Err(MemoryError::InvalidArgument {
                field: "limit".to_string(),
                reason: "must be 1..=200".to_string(),
            });
        }
        let state = self.lock();
        // Own-tenant: a foreign tenant's nodes never enter the candidate set.
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let mut matches: Vec<LiveToolMatch> = Vec::new();
        for (_key, node) in state
            .live_nodes
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
        {
            for tool in &node.catalog {
                let score = tool_score(&request.query, &tool.name, &tool.description);
                if score > 0 {
                    matches.push(LiveToolMatch {
                        node_id: node.node_id.clone(),
                        tool_name: tool.name.clone(),
                        description: tool.description.clone(),
                        read_only: tool.read_only,
                        score: score as f64,
                    });
                }
            }
        }
        // Rank by score (desc), then by node/tool (asc) for determinism.
        matches.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.node_id.cmp(&b.node_id))
                .then_with(|| a.tool_name.cmp(&b.tool_name))
        });
        matches.truncate(request.limit as usize);
        Ok(Page {
            items: matches,
            next_cursor: None,
        })
    }

    /// `live.invoke` — invoke a tool on a node. A non-read-only tool requires
    /// the confirmation flag (refusal is `LIVE_INVOKE_DENIED`); an unreachable
    /// server is `LIVE_UNREACHABLE` (fail-closed).
    pub fn live_invoke(
        &self,
        ctx: &RequestContext,
        request: &LiveInvoke,
    ) -> Result<LiveInvokeResult> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        let state = self.lock();
        let key = node_key(ctx, &request.node_id);
        let node = state
            .live_nodes
            .get(&key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.node_id.clone(),
            })?;
        let tool = node
            .catalog
            .iter()
            .find(|t| t.name == request.tool_name)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("{}:{}", request.node_id, request.tool_name),
            })?;
        // The confirmation guard runs before any server contact: a
        // non-read-only tool without confirmation is refused.
        if !tool.read_only && !request.confirm {
            return Err(MemoryError::LiveInvokeDenied {
                node_id: request.node_id.clone(),
                tool_name: request.tool_name.clone(),
            });
        }
        // Fail-closed: the server must be reachable to serve the invocation.
        if resolve_tools(&state, &node.endpoint).is_none() {
            return Err(MemoryError::LiveUnreachable {
                node_id: request.node_id.clone(),
            });
        }
        let node_id = request.node_id.as_str();
        let tool_name = request.tool_name.as_str();
        let result_ref = request
            .args_ref
            .clone()
            .map(|args| format!("live-result:{node_id}:{tool_name}:{args}"))
            .or_else(|| Some(format!("live-result:{node_id}:{tool_name}")));
        self.record_event(
            "live.tool.invoked",
            &request.node_id,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({ "tool_name": request.tool_name }),
        );
        Ok(LiveInvokeResult {
            node_id: request.node_id.clone(),
            tool_name: request.tool_name.clone(),
            ok: true,
            result_ref,
        })
    }

    /// `live.mount` — mount a tool under a `live/...` target (stored as a
    /// memory artifact with provenance + version).
    pub fn live_mount(&self, ctx: &RequestContext, request: &LiveMount) -> Result<LiveMountView> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        if !request.target.starts_with("live/") {
            return Err(MemoryError::InvalidArgument {
                field: "target".to_string(),
                reason: "must be a live/... namespace path".to_string(),
            });
        }
        let fingerprint = request_fingerprint("live.mount", &format!("{:?}", request));
        let mut state = self.lock();
        let node_key = node_key(ctx, &request.node_id);
        let node = state
            .live_nodes
            .get(&node_key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.node_id.clone(),
            })?;
        let has_tool = node.catalog.iter().any(|t| t.name == request.tool_name);
        if !has_tool {
            return Err(MemoryError::NotFound {
                resource: format!("{}:{}", request.node_id, request.tool_name),
            });
        }
        // Idempotency: same key + same fingerprint is a replay of an earlier
        // mount (return the stored mount).
        if let Some(key) = &ctx.idempotency_key {
            if let Some(previous) = state.idempotency.get(key) {
                if previous.fingerprint != fingerprint {
                    return Err(MemoryError::IdempotencyConflict { key: key.clone() });
                }
                let stored = state
                    .live_mounts
                    .get(&mount_key(ctx, &previous.resource_id))
                    .ok_or_else(|| MemoryError::NotFound {
                        resource: previous.resource_id.clone(),
                    })?;
                return Ok(Self::mount_view(stored));
            }
        }
        let mount_id = format!("m-{}", state.next_sequence());
        let record = LiveMountRecord {
            mount_id: mount_id.clone(),
            node_id: request.node_id.clone(),
            tool_name: request.tool_name.clone(),
            target: request.target.clone(),
            read_only: request.read_only,
            provenance: format!("live.{}.{}", request.node_id, request.tool_name),
            version: "v1".to_string(),
        };
        state
            .live_mounts
            .insert(mount_key(ctx, &mount_id), record.clone());
        if let Some(key) = &ctx.idempotency_key {
            state.idempotency.insert(
                key.clone(),
                IdempotentOutcome {
                    fingerprint,
                    resource_id: mount_id,
                    etag: String::new(),
                },
            );
        }
        Ok(Self::mount_view(&record))
    }

    /// `live.unmount` — remove a mount.
    pub fn live_unmount(
        &self,
        ctx: &RequestContext,
        request: &LiveUnmount,
    ) -> Result<DeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_INVOKE)?;
        let mut state = self.lock();
        let key = mount_key(ctx, &request.mount_id);
        let mount = state
            .live_mounts
            .remove(&key)
            .ok_or_else(|| MemoryError::NotFound {
                resource: request.mount_id.clone(),
            })?;
        self.record_event(
            "live.mount.removed",
            &mount.target,
            self.now() as u64,
            ctx.idempotency_key.clone(),
            serde_json::json!({ "tool_name": mount.tool_name }),
        );
        Ok(live_deletion_receipt(&mount.target, "live-mount-tombstone"))
    }

    /// `live.mounts` — list mounted tools (optionally filtered by node id).
    pub fn live_mounts(
        &self,
        ctx: &RequestContext,
        request: &LiveMounts,
    ) -> Result<Page<LiveMountView>> {
        self.authorizer.require_scope(ctx, SCOPE_LIVE_READ)?;
        let state = self.lock();
        let prefix = format!("{}|{}|", ctx.scope.tenant_id, ctx.scope.project_id);
        let views: Vec<LiveMountView> = state
            .live_mounts
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .filter(|(_, mount)| {
                request
                    .node_id
                    .as_deref()
                    .map(|filter| mount.node_id == filter)
                    .unwrap_or(true)
            })
            .map(|(_, mount)| Self::mount_view(mount))
            .collect();
        Ok(Page {
            items: views,
            next_cursor: None,
        })
    }

    /// Project a stored mount into its wire view.
    fn mount_view(mount: &LiveMountRecord) -> LiveMountView {
        LiveMountView {
            mount_id: mount.mount_id.clone(),
            node_id: mount.node_id.clone(),
            tool_name: mount.tool_name.clone(),
            target: mount.target.clone(),
            read_only: mount.read_only,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ukma_contracts::{Consistency, ScopeRef};

    fn ctx(scope: &[&str], tenant: &str) -> RequestContext {
        RequestContext {
            request_id: "req-live".into(),
            trace_id: "trace-live".into(),
            scope: ScopeRef {
                tenant_id: tenant.into(),
                project_id: "project-live".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal-live".into(),
            scopes: scope.iter().map(|scope| scope.to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            // No idempotency key: these tests exercise the live ops directly and
            // do not model replay; a shared key would make the second call in a
            // test look like a conflicting replay (IdempotencyConflict).
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn service() -> MemoryService {
        // The default authorizer (ScopeAuthorizer) grants a scope when it is
        // present in `ctx.scopes`, so the tests grant scopes via the context.
        MemoryService::new()
    }

    fn with_fixture(memory: &MemoryService) {
        memory.seed_live_server(
            "fixture-mcp",
            vec![
                (
                    "search_docs".to_string(),
                    "Search documents".to_string(),
                    true,
                ),
                ("write_note".to_string(), "Write a note".to_string(), false),
            ],
        );
    }

    #[test]
    fn register_discovers_the_catalog_and_fails_closed_when_unreachable() {
        let memory = service();
        with_fixture(&memory);
        let register = LiveRegister {
            node_id: "fixture".into(),
            transport: LiveTransport::Stdio,
            endpoint: "fixture-mcp".into(),
            args: vec![],
        };
        let view = memory
            .live_register(&ctx(&["live:invoke"], "t1"), &register)
            .unwrap();
        assert_eq!(view.tool_count, 2);
        assert_eq!(view.status, "reachable");
        // Fail-closed: an endpoint that is not seeded is LIVE_UNREACHABLE.
        let ghost = LiveRegister {
            node_id: "ghost".into(),
            transport: LiveTransport::Http,
            endpoint: "ghost".into(),
            args: vec![],
        };
        let err = memory
            .live_register(&ctx(&["live:invoke"], "t1"), &ghost)
            .unwrap_err();
        assert_eq!(err.code(), "LIVE_UNREACHABLE");
    }

    #[test]
    fn invoke_is_refused_without_confirmation_for_write_tools() {
        let memory = service();
        with_fixture(&memory);
        memory
            .live_register(
                &ctx(&["live:invoke"], "t1"),
                &LiveRegister {
                    node_id: "fixture".into(),
                    transport: LiveTransport::Stdio,
                    endpoint: "fixture-mcp".into(),
                    args: vec![],
                },
            )
            .unwrap();
        // A non-read-only tool without confirmation is LIVE_INVOKE_DENIED.
        let denied = memory
            .live_invoke(
                &ctx(&["live:invoke"], "t1"),
                &LiveInvoke {
                    node_id: "fixture".into(),
                    tool_name: "write_note".into(),
                    args_ref: None,
                    confirm: false,
                },
            )
            .unwrap_err();
        assert_eq!(denied.code(), "LIVE_INVOKE_DENIED");
        // With confirmation the invocation succeeds.
        let ok = memory
            .live_invoke(
                &ctx(&["live:invoke"], "t1"),
                &LiveInvoke {
                    node_id: "fixture".into(),
                    tool_name: "write_note".into(),
                    args_ref: None,
                    confirm: true,
                },
            )
            .unwrap();
        assert!(ok.ok);
    }

    #[test]
    fn a_read_only_tool_invokes_transparently() {
        let memory = service();
        with_fixture(&memory);
        memory
            .live_register(
                &ctx(&["live:invoke"], "t1"),
                &LiveRegister {
                    node_id: "fixture".into(),
                    transport: LiveTransport::Stdio,
                    endpoint: "fixture-mcp".into(),
                    args: vec![],
                },
            )
            .unwrap();
        let ok = memory
            .live_invoke(
                &ctx(&["live:invoke"], "t1"),
                &LiveInvoke {
                    node_id: "fixture".into(),
                    tool_name: "search_docs".into(),
                    args_ref: None,
                    confirm: false,
                },
            )
            .unwrap();
        assert!(ok.ok);
    }

    #[test]
    fn find_searches_the_stored_catalog_offline() {
        let memory = service();
        with_fixture(&memory);
        memory
            .live_register(
                &ctx(&["live:invoke"], "t1"),
                &LiveRegister {
                    node_id: "fixture".into(),
                    transport: LiveTransport::Stdio,
                    endpoint: "fixture-mcp".into(),
                    args: vec![],
                },
            )
            .unwrap();
        // The offline static fallback: the server is taken away, but the stored
        // catalog still serves the search.
        memory.unseed_live_server("fixture-mcp");
        let page = memory
            .live_find(
                &ctx(&["live:read"], "t1"),
                &LiveFind {
                    query: "search".into(),
                    limit: 10,
                },
            )
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].tool_name, "search_docs");
    }

    #[test]
    fn a_foreign_tenant_never_sees_another_tenants_node() {
        let memory = service();
        with_fixture(&memory);
        memory
            .live_register(
                &ctx(&["live:invoke"], "t1"),
                &LiveRegister {
                    node_id: "fixture".into(),
                    transport: LiveTransport::Stdio,
                    endpoint: "fixture-mcp".into(),
                    args: vec![],
                },
            )
            .unwrap();
        // A foreign tenant's status probe is not found (existence is not leaked).
        let err = memory
            .live_status(
                &ctx(&["live:read"], "other-tenant"),
                &LiveStatus {
                    node_id: "fixture".into(),
                },
            )
            .unwrap_err();
        assert_eq!(err.code(), "NOT_FOUND");
    }

    #[test]
    fn a_foreign_tenant_never_sees_listed_found_or_mounted_nodes() {
        let memory = service();
        with_fixture(&memory);
        // Both tenants register a same-named node and mount the same tool.
        for tenant in ["t1", "t2"] {
            memory
                .live_register(
                    &ctx(&["live:invoke"], tenant),
                    &LiveRegister {
                        node_id: "fixture".into(),
                        transport: LiveTransport::Stdio,
                        endpoint: "fixture-mcp".into(),
                        args: vec![],
                    },
                )
                .unwrap();
            memory
                .live_mount(
                    &ctx(&["live:invoke"], tenant),
                    &LiveMount {
                        node_id: "fixture".into(),
                        tool_name: "search_docs".into(),
                        target: format!("live/{tenant}"),
                        read_only: true,
                    },
                )
                .unwrap();
        }
        // The foreign tenant's reads see only its own records (existence is
        // never leaked — neither the node, its tools, nor the other tenant's
        // mounts).
        let listed = memory
            .live_list(&ctx(&["live:read"], "t2"), &LiveList { node_id: None })
            .unwrap();
        assert_eq!(
            listed.items.len(),
            1,
            "only the caller's tenant node is listed"
        );
        let found = memory
            .live_find(
                &ctx(&["live:read"], "t2"),
                &LiveFind {
                    query: "search".into(),
                    limit: 10,
                },
            )
            .unwrap();
        assert_eq!(
            found.items.len(),
            1,
            "a foreign tenant's tools never enter the candidate set"
        );
        let mounted = memory
            .live_mounts(&ctx(&["live:read"], "t2"), &LiveMounts { node_id: None })
            .unwrap();
        assert_eq!(
            mounted.items.len(),
            1,
            "only the caller's tenant mount is listed"
        );
        // t2's unregister of the same-named node must not sweep t1's mount.
        memory
            .live_unregister(
                &ctx(&["live:invoke"], "t2"),
                &LiveUnregister {
                    node_id: "fixture".into(),
                },
            )
            .unwrap();
        let t1_mounts = memory
            .live_mounts(&ctx(&["live:read"], "t1"), &LiveMounts { node_id: None })
            .unwrap();
        assert_eq!(
            t1_mounts.items.len(),
            1,
            "a foreign tenant's unregister must not touch this tenant's mounts"
        );
    }

    #[test]
    fn a_missing_scope_is_forbidden() {
        let memory = service();
        with_fixture(&memory);
        memory
            .live_register(
                &ctx(&["live:invoke"], "t1"),
                &LiveRegister {
                    node_id: "fixture".into(),
                    transport: LiveTransport::Stdio,
                    endpoint: "fixture-mcp".into(),
                    args: vec![],
                },
            )
            .unwrap();
        // `live.list` needs `live:read`; a caller with only `live:invoke` is
        // refused.
        let err = memory
            .live_list(&ctx(&["live:invoke"], "t1"), &LiveList { node_id: None })
            .unwrap_err();
        assert_eq!(err.code(), "FORBIDDEN");
    }
}
