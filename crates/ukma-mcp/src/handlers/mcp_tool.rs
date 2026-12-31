//! MCP tool registry bindings (`register_mcp_tool`).
//!
//! The `mcp_tool` domain (ADR-INT-008 track C) is the registry of the
//! tools this server serves. All four operations land here: `find`
//! (MCP-02) searches; `register` (MCP-01) and `unregister` (MCP-04)
//! maintain the registry (etag + idempotency); `invoke` (MCP-03)
//! dispatches a registered tool through the gateway authorization chain
//! (the target operation's scope check is applied before its handler
//! runs).
//!
//! The development profile holds the registry in-process, seeded from the
//! tool manifest: every tool this gateway serves is findable by
//! construction. The state does not survive a restart — that is stated
//! plainly, not hidden.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{decode, encode, spec_of, Gateway, GatewayOutcome, Handler};
use memory_domain::domain::{
    McpToolAck, McpToolFind, McpToolFindResult, McpToolInvoke, McpToolInvokeResult,
    McpToolRegister, McpToolUnregister,
};
use serde_json::Value;

/// One registered tool: its reference, description, declared capabilities,
/// its bound operation (the `mcp_tool.invoke` executor), its tombstone
/// state, and its optimistic concurrency tag (the ADR-INT-008
/// `McpToolRegister` shape, extended for the write operations).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolEntry {
    /// The tool reference (the MCP tool name for manifest-seeded tools).
    pub tool_ref: String,
    /// The tool description.
    pub description: Option<String>,
    /// The declared capabilities.
    pub capabilities: Vec<String>,
    /// The bound operation (the executor for `mcp_tool.invoke`); `None` for
    /// custom-registered tools, which have no executable body.
    pub operation_id: Option<String>,
    /// Whether the tool has been unregistered (tombstoned).
    pub deleted: bool,
    /// The optimistic concurrency tag; bumped on each successful upsert.
    pub etag: String,
}

/// The in-process MCP tool registry (development profile: the state does
/// not survive a restart — stated plainly, not hidden).
#[derive(Debug, Default)]
pub struct McpToolRegistry {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// The tools, keyed by reference.
    tools: BTreeMap<String, McpToolEntry>,
    /// Idempotent replay: key -> (request identity, stored result).
    idempotency: HashMap<String, (String, Value)>,
    /// The next etag counter.
    etag_counter: u64,
}

impl McpToolRegistry {
    /// Seed from the tool manifest (the server's own operations, in
    /// registry order): every tool this gateway serves is findable by
    /// construction, and each is bound to the operation it fronts.
    pub fn from_manifest() -> Self {
        let mut tools = BTreeMap::new();
        for tool in crate::manifest::tools() {
            tools.insert(
                tool.name.to_string(),
                McpToolEntry {
                    tool_ref: tool.name.to_string(),
                    description: Some(tool.operation_id.to_string()),
                    capabilities: vec![tool.domain.to_string()],
                    operation_id: Some(tool.operation_id.to_string()),
                    deleted: false,
                    etag: "v0".to_string(),
                },
            );
        }
        Self {
            inner: Mutex::new(Inner {
                tools,
                ..Default::default()
            }),
        }
    }

    /// Register a custom tool (the `mcp_tool.register` seam): it has no
    /// bound operation, so `mcp_tool.invoke` reports it as
    /// `CAPABILITY_UNAVAILABLE`.
    pub fn register(&self, name: &str, description: Option<String>, capabilities: Vec<String>) {
        self.inner
            .lock()
            .expect("mcp tool registry poisoned")
            .tools
            .insert(
                name.to_string(),
                McpToolEntry {
                    tool_ref: name.to_string(),
                    description,
                    capabilities,
                    operation_id: None,
                    deleted: false,
                    etag: "v0".to_string(),
                },
            );
    }

    /// The registered (non-deleted) tool references, in registry order
    /// (deterministic).
    pub fn tool_refs(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("mcp tool registry poisoned")
            .tools
            .values()
            .filter(|entry| !entry.deleted)
            .map(|entry| entry.tool_ref.clone())
            .collect()
    }

    /// `mcp_tool.find` (MCP-02): `query` matches the tool ref,
    /// description, and capabilities (case-insensitive substring);
    /// `filter` narrows to a tool-ref match; the two are AND-combined.
    /// An absent (or empty) term matches everything. Deleted tools are
    /// never returned.
    pub fn find(&self, query: Option<&str>, filter: Option<&str>) -> Vec<String> {
        let inner = self.inner.lock().expect("mcp tool registry poisoned");
        let query = query
            .map(str::to_ascii_lowercase)
            .filter(|text| !text.is_empty());
        let filter = filter
            .map(str::to_ascii_lowercase)
            .filter(|text| !text.is_empty());
        inner
            .tools
            .values()
            .filter(|entry| !entry.deleted)
            .filter(|entry| {
                if let Some(query) = &query {
                    let haystack = format!(
                        "{} {} {}",
                        entry.tool_ref,
                        entry.description.clone().unwrap_or_default(),
                        entry.capabilities.join(" ")
                    )
                    .to_ascii_lowercase();
                    if !haystack.contains(query) {
                        return false;
                    }
                }
                match &filter {
                    Some(filter) => entry.tool_ref.to_ascii_lowercase().contains(filter),
                    None => true,
                }
            })
            .map(|entry| entry.tool_ref.clone())
            .collect()
    }

    /// The entry for `tool_ref`, live or tombstoned.
    pub fn entry(&self, tool_ref: &str) -> Option<McpToolEntry> {
        self.inner
            .lock()
            .expect("mcp tool registry poisoned")
            .tools
            .get(tool_ref)
            .cloned()
    }

    /// Apply a `mcp_tool.register` upsert and return the new etag. The
    /// caller has already resolved idempotency and the etag match; this
    /// applies the write and bumps the tag. A re-registered manifest tool
    /// keeps its bound operation; a new tool has none.
    pub fn upsert(
        &self,
        name: &str,
        description: Option<String>,
        capabilities: Vec<String>,
    ) -> String {
        let mut inner = self.inner.lock().expect("mcp tool registry poisoned");
        inner.etag_counter += 1;
        let etag = format!("v{}", inner.etag_counter);
        let operation_id = inner
            .tools
            .get(name)
            .and_then(|existing| existing.operation_id.clone());
        inner.tools.insert(
            name.to_string(),
            McpToolEntry {
                tool_ref: name.to_string(),
                description,
                capabilities,
                operation_id,
                deleted: false,
                etag: etag.clone(),
            },
        );
        etag
    }

    /// Tombstone a tool (the `mcp_tool.unregister` write).
    pub fn tombstone(&self, tool_ref: &str) {
        let mut inner = self.inner.lock().expect("mcp tool registry poisoned");
        if let Some(entry) = inner.tools.get_mut(tool_ref) {
            entry.deleted = true;
        }
    }

    /// Idempotency gate: `Ok(Some(result))` replays the stored result
    /// (the same key and the same request), `Ok(None)` proceeds for a
    /// first-time key (the caller stores the result afterwards), and
    /// `Err(IDEMPOTENCY_CONFLICT)` is the same key with a different
    /// request.
    pub fn idempotency_check(
        &self,
        key: &str,
        request: &str,
    ) -> Result<Option<Value>, GatewayError> {
        let inner = self.inner.lock().expect("mcp tool registry poisoned");
        match inner.idempotency.get(key) {
            Some((stored, stored_result)) => {
                if stored == request {
                    Ok(Some(stored_result.clone()))
                } else {
                    Err(GatewayError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "the idempotency key was already used with a different request",
                        false,
                    ))
                }
            }
            None => Ok(None),
        }
    }

    /// Record a first-time idempotency key's result.
    pub fn idempotency_store(&self, key: &str, request: &str, result: Value) {
        let mut inner = self.inner.lock().expect("mcp tool registry poisoned");
        inner
            .idempotency
            .insert(key.to_string(), (request.to_string(), result));
    }
}

/// Bind the `mcp_tool` surface (MCP-01/02/03/04). All four operations
/// land: `find` searches; `register` / `unregister` maintain the registry
/// (etag + idempotency); `invoke` dispatches a registered tool through
/// the gateway authorization chain (the target op's scope check is applied
/// before its handler runs).
pub(crate) fn register_mcp_tool(
    gateway: &mut Gateway,
    registry: &Arc<McpToolRegistry>,
) -> Result<(), String> {
    // `mcp_tool.find` (MCP-02).
    let find_registry = Arc::clone(registry);
    gateway.register(
        "mcp_tool.find",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["mcp_tool:read"])?;
            let request: McpToolFind = decode(input)?;
            let tools = find_registry.find(request.query.as_deref(), request.filter.as_deref());
            let data = encode(&McpToolFindResult {
                count: tools.len() as u64,
                tools,
            })?;
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // `mcp_tool.register` (MCP-01): an upsert with etag + idempotency.
    let register_registry = Arc::clone(registry);
    gateway.register(
        "mcp_tool.register",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["mcp_tool:write"])?;
            let request: McpToolRegister = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = register_registry.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            // The etag gate: an existing tool's etag must match; a new
            // tool has nothing to match (the gateway verified presence).
            if let Some(existing) = register_registry.entry(&request.name) {
                let etag = effective_etag(ctx, input)
                    .ok_or_else(|| GatewayError::invalid_schema("expected_etag is required"))?;
                if etag != existing.etag {
                    return Err(GatewayError::new(
                        "ETAG_MISMATCH",
                        "the expected etag does not match the registered tool",
                        false,
                    ));
                }
            }
            register_registry.upsert(&request.name, request.description, request.capabilities);
            let ack = McpToolAck {
                tool_ref: request.name.clone(),
                registered: true,
            };
            let data = encode(&ack)?;
            register_registry.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // `mcp_tool.unregister` (MCP-04): a tombstone with etag + idempotency.
    let unregister_registry = Arc::clone(registry);
    gateway.register(
        "mcp_tool.unregister",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["mcp_tool:write"])?;
            let request: McpToolUnregister = decode(input)?;
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            if let Some(replay) = unregister_registry.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            let existing = unregister_registry
                .entry(&request.tool_ref)
                .ok_or_else(|| GatewayError::not_found("the tool is not registered"))?;
            if existing.deleted {
                return Err(GatewayError::new(
                    "ALREADY_DELETED",
                    "the tool is already unregistered",
                    false,
                ));
            }
            let etag = effective_etag(ctx, input)
                .ok_or_else(|| GatewayError::invalid_schema("expected_etag is required"))?;
            if etag != existing.etag {
                return Err(GatewayError::new(
                    "ETAG_MISMATCH",
                    "the expected etag does not match the registered tool",
                    false,
                ));
            }
            unregister_registry.tombstone(&request.tool_ref);
            let ack = McpToolAck {
                tool_ref: request.tool_ref.clone(),
                registered: false,
            };
            let data = encode(&ack)?;
            unregister_registry.idempotency_store(&key, &request_identity, data.clone());
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    // Snapshot the handlers for the `mcp_tool.invoke` dispatch. The target
    // handlers must already be registered: `handlers::register_all` calls this
    // surface last, after every domain (including kanban/hooks/skill), so the
    // snapshot is complete for the gateway's lifetime.
    let dispatch: BTreeMap<String, Handler> = gateway
        .registered()
        .iter()
        .filter_map(|id| gateway.handler(id).map(|handler| (id.to_string(), handler)))
        .collect();
    // The target operation must go through the *same* request-level gate as a
    // direct call: frozen-user refusal, idempotency/etag preconditions, input
    // size, deadline and snapshot generation.
    let gate = gateway.request_gate();

    // `mcp_tool.invoke` (MCP-03): dispatch a registered tool through the
    // gateway authorization chain.
    let invoke_registry = Arc::clone(registry);
    gateway.register(
        "mcp_tool.invoke",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            ctx.require(&["mcp_tool:invoke"])?;
            let request: McpToolInvoke = decode(input)?;
            let tool_ref = request.tool_ref;
            let args = request.args;
            // Precondition: tool_registered (and not tombstoned).
            let entry = invoke_registry
                .entry(&tool_ref)
                .filter(|entry| !entry.deleted)
                .ok_or_else(|| GatewayError::not_found("the tool is not registered"))?;
            // The executor: a custom tool has no bound operation.
            let Some(operation_id) = &entry.operation_id else {
                return Err(GatewayError::new(
                    "CAPABILITY_UNAVAILABLE",
                    format!("tool {tool_ref} has no executable body"),
                    false,
                ));
            };
            // The gateway authorization chain: the target op's scopes, its
            // idempotency/etag preconditions and the request-level limits.
            let spec = spec_of(operation_id).ok_or_else(|| {
                GatewayError::invalid_schema(format!("unknown operation `{operation_id}`"))
            })?;
            gate.verify(operation_id, spec, ctx, &args)?;
            let handler = dispatch.get(operation_id).cloned().ok_or_else(|| {
                GatewayError::internal(format!("no handler for `{operation_id}`"))
            })?;
            // Run the target handler with the caller's context; a service
            // failure is reported as `ok = false`, not as the invoke's error.
            let (ok, result) = match handler(ctx, &args) {
                Ok(target) => (true, target.data),
                Err(error) => (false, serde_json::json!({ "error": error.safe_message })),
            };
            if ok {
                // The durability boundary follows the operation that actually
                // ran: `mcp_tool.invoke` is read-only, its target may be not.
                gate.run_post_commit(operation_id);
            }
            let data = encode(&McpToolInvokeResult {
                tool_ref,
                result,
                ok,
            })?;
            Ok(GatewayOutcome::data(data))
        }),
    )?;

    Ok(())
}

/// The etag the caller sent: the envelope context etag, else the inline
/// `expected_etag` in the input (the gateway's concurrency gate accepts
/// both).
fn effective_etag(ctx: &OpContext, input: &Value) -> Option<String> {
    ctx.expected_etag.clone().or_else(|| {
        input
            .get("expected_etag")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::OpContext;
    use crate::gateway::{Gateway, StaticScopes};
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    fn ctx(scopes: Vec<String>) -> RequestContext {
        RequestContext {
            request_id: "req-m02".into(),
            trace_id: "trace-m02".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes,
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn build_gateway(scopes: &[&str]) -> Gateway {
        let registry = Arc::new(McpToolRegistry::from_manifest());
        let mut gateway = Gateway::new();
        register_mcp_tool(&mut gateway, &registry).expect("the mcp_tool surface registers");
        let grants = StaticScopes::new().grant("principal", scopes);
        gateway.with_scope_resolver(Arc::new(grants))
    }

    /// An authenticated context carrying `granted` scopes (the gateway
    /// injects the grant; the client's ask is informational only).
    fn op_ctx(granted: Vec<String>) -> OpContext {
        let request = ctx(granted.clone());
        OpContext::from_request(&request, granted)
    }

    /// An empty request returns every tool (the manifest seed is
    /// deterministic and complete).
    #[test]
    fn find_without_terms_returns_every_tool() {
        let registry = McpToolRegistry::from_manifest();
        let tools = registry.find(None, None);
        assert_eq!(tools.len(), crate::manifest::tools().len());
        assert!(
            tools
                .iter()
                .any(|name| name == "ukma_code_get_read_context_v1"),
            "the manifest seed carries the code tools"
        );
        assert!(
            tools.iter().all(|name| name.starts_with("ukma_")),
            "manifest tools carry the ukma_ prefix"
        );
    }

    /// `query` matches the tool ref, description, and capabilities
    /// (case-insensitive).
    #[test]
    fn find_query_matches_ref_description_and_capabilities() {
        let registry = McpToolRegistry::from_manifest();
        let by_ref = registry.find(Some("get_read_context"), None);
        assert_eq!(by_ref, vec!["ukma_code_get_read_context_v1"]);
        let by_description = registry.find(Some("code.get_symbol"), None);
        assert_eq!(by_description, vec!["ukma_code_get_symbol_v1"]);
        // Capability term, on a registry where the capability is the only
        // match surface.
        let custom = McpToolRegistry::default();
        custom.register(
            "tool_a",
            Some("does searching".to_string()),
            vec!["search".into()],
        );
        custom.register(
            "tool_b",
            Some("does listing".to_string()),
            vec!["list".into()],
        );
        assert_eq!(custom.find(Some("search"), None), vec!["tool_a"]);
        assert_eq!(
            custom.find(Some("LIST"), None),
            vec!["tool_b"],
            "case-insensitive"
        );
    }

    /// `filter` narrows to a tool-ref match; the two terms are
    /// AND-combined.
    #[test]
    fn find_filter_and_query_are_and_combined() {
        let registry = McpToolRegistry::from_manifest();
        let filtered = registry.find(None, Some("ukma_memory_"));
        assert!(filtered.iter().all(|name| name.starts_with("ukma_memory_")));
        assert!(!filtered.is_empty());
        let combined = registry.find(Some("get_symbol"), Some("ukma_code_"));
        assert_eq!(combined, vec!["ukma_code_get_symbol_v1"]);
        let combined_empty = registry.find(Some("no_such_tool"), Some("ukma_"));
        assert!(combined_empty.is_empty());
    }

    /// The handler enforces `mcp_tool:read` (FORBIDDEN without it) and
    /// answers the registry on a scoped call.
    #[test]
    fn handler_enforces_scope_and_serves_the_registry() {
        let gateway = build_gateway(&["mcp_tool:read"]);
        let outcome = gateway
            .call(
                "mcp_tool.find",
                &op_ctx(vec!["mcp_tool:read".into()]),
                &serde_json::json!({"query": "mcp_tool"}),
            )
            .expect("a scoped find");
        let data = serde_json::to_string(&outcome.data).expect("json");
        for name in [
            "ukma_mcp_tool_find_v1",
            "ukma_mcp_tool_register_v1",
            "ukma_mcp_tool_invoke_v1",
            "ukma_mcp_tool_unregister_v1",
        ] {
            assert!(data.contains(name), "the registry serves {name}: {data}");
        }
        assert!(
            !data.contains("ukma_code_"),
            "only matching tools are returned: {data}"
        );
        let unscoped = build_gateway(&[]);
        let denied = unscoped.call("mcp_tool.find", &op_ctx(Vec::new()), &serde_json::json!({}));
        assert!(denied.is_err(), "an unscoped find is refused");
        assert_eq!(denied.unwrap_err().code, "FORBIDDEN");
    }

    /// `register` (the seam method) adds a tool that `find` then sees.
    #[test]
    fn register_adds_a_findable_tool() {
        let registry = McpToolRegistry::from_manifest();
        registry.register(
            "custom_tool",
            Some("a custom tool".to_string()),
            vec!["demo".into()],
        );
        assert_eq!(
            registry.find(Some("custom_tool"), None),
            vec!["custom_tool"]
        );
        assert_eq!(
            registry.find(Some("demo"), None),
            vec!["custom_tool"],
            "capability terms match"
        );
    }

    /// An authenticated context with explicit idempotency/etag (for the
    /// write-operation tests; the etag is carried inline in the input).
    fn op_ctx_with(
        granted: Vec<String>,
        idempotency_key: Option<&str>,
        expected_etag: Option<&str>,
    ) -> OpContext {
        let mut request = ctx(granted.clone());
        request.idempotency_key = idempotency_key.map(str::to_string);
        request.expected_etag = expected_etag.map(str::to_string);
        OpContext::from_request(&request, granted)
    }

    /// `mcp_tool.register` (MCP-01) requires `mcp_tool:write`.
    #[test]
    fn register_requires_write_scope() {
        let unscoped = build_gateway(&[]);
        let denied = unscoped.call(
            "mcp_tool.register",
            &op_ctx_with(Vec::new(), Some("idem-1"), None),
            &serde_json::json!({ "name": "new_tool", "expected_etag": "v0" }),
        );
        assert_eq!(denied.unwrap_err().code, "FORBIDDEN");
    }

    /// `mcp_tool.register` upserts a tool and bumps its etag: a stale
    /// etag is `ETAG_MISMATCH` and the current etag is accepted.
    #[test]
    fn register_upserts_and_enforces_the_etag() {
        let gateway = build_gateway(&["mcp_tool:write"]);
        let granted = vec!["mcp_tool:write".into()];
        // A new tool: the etag is accepted (nothing to match yet).
        let first = gateway
            .call(
                "mcp_tool.register",
                &op_ctx_with(granted.clone(), Some("idem-a"), None),
                &serde_json::json!({ "name": "new_tool", "expected_etag": "v0" }),
            )
            .expect("a new tool registers");
        assert!(first.data["registered"].as_bool().unwrap());
        // A stale etag (the tool is now `v1`): refused.
        let stale = gateway.call(
            "mcp_tool.register",
            &op_ctx_with(granted.clone(), Some("idem-b"), None),
            &serde_json::json!({ "name": "new_tool", "expected_etag": "v0" }),
        );
        assert_eq!(stale.unwrap_err().code, "ETAG_MISMATCH");
        // The current etag (`v1`) is accepted.
        let second = gateway.call(
            "mcp_tool.register",
            &op_ctx_with(granted.clone(), Some("idem-c"), None),
            &serde_json::json!({ "name": "new_tool", "expected_etag": "v1" }),
        );
        assert!(second.unwrap().data["registered"].as_bool().unwrap());
    }

    /// `mcp_tool.register` is idempotent: the same key + request replays
    /// the stored result; the same key with a different request is a
    /// conflict.
    #[test]
    fn register_idempotency_replays_and_conflicts() {
        let gateway = build_gateway(&["mcp_tool:write"]);
        let granted = vec!["mcp_tool:write".into()];
        let first = gateway
            .call(
                "mcp_tool.register",
                &op_ctx_with(granted.clone(), Some("idem-x"), None),
                &serde_json::json!({ "name": "tool_a", "expected_etag": "v0" }),
            )
            .expect("the first register");
        let first_ack = serde_json::to_string(&first.data).unwrap();
        // The same key + the same request replays the stored result.
        let replay = gateway
            .call(
                "mcp_tool.register",
                &op_ctx_with(granted.clone(), Some("idem-x"), None),
                &serde_json::json!({ "name": "tool_a", "expected_etag": "v0" }),
            )
            .expect("a replay of the same request");
        let replay_ack = serde_json::to_string(&replay.data).unwrap();
        assert_eq!(
            first_ack, replay_ack,
            "the replay returns the stored result"
        );
        // The same key with a different request is a conflict.
        let conflict = gateway.call(
            "mcp_tool.register",
            &op_ctx_with(granted.clone(), Some("idem-x"), None),
            &serde_json::json!({ "name": "tool_b", "expected_etag": "v0" }),
        );
        assert_eq!(conflict.unwrap_err().code, "IDEMPOTENCY_CONFLICT");
    }

    /// `mcp_tool.unregister` (MCP-04) requires `mcp_tool:write` and
    /// tombstones a live tool (`registered = false`); an unknown tool is
    /// `NOT_FOUND` and a tombstoned one is `ALREADY_DELETED`.
    #[test]
    fn unregister_tombstones_and_reports_absence() {
        let gateway = build_gateway(&["mcp_tool:write"]);
        let granted = vec!["mcp_tool:write".into()];
        // An unknown tool is absent.
        let missing = gateway.call(
            "mcp_tool.unregister",
            &op_ctx_with(granted.clone(), Some("idem-u1"), None),
            &serde_json::json!({ "tool_ref": "no_such_tool", "expected_etag": "v0" }),
        );
        assert_eq!(missing.unwrap_err().code, "NOT_FOUND");
        // A manifest tool tombstones cleanly.
        let first = gateway
            .call(
                "mcp_tool.unregister",
                &op_ctx_with(granted.clone(), Some("idem-u2"), None),
                &serde_json::json!({ "tool_ref": "ukma_mcp_tool_find_v1", "expected_etag": "v0" }),
            )
            .expect("a live tool tombstones");
        assert!(!first.data["registered"].as_bool().unwrap());
        // A second tombstone is `ALREADY_DELETED`.
        let again = gateway.call(
            "mcp_tool.unregister",
            &op_ctx_with(granted.clone(), Some("idem-u3"), None),
            &serde_json::json!({ "tool_ref": "ukma_mcp_tool_find_v1", "expected_etag": "v0" }),
        );
        assert_eq!(again.unwrap_err().code, "ALREADY_DELETED");
    }

    /// `tombstone` removes a tool from `find`.
    #[test]
    fn tombstone_hides_the_tool_from_find() {
        let registry = McpToolRegistry::from_manifest();
        assert_eq!(
            registry.find(Some("ukma_mcp_tool_find_v1"), None),
            vec!["ukma_mcp_tool_find_v1"]
        );
        registry.tombstone("ukma_mcp_tool_find_v1");
        assert!(
            registry
                .find(Some("ukma_mcp_tool_find_v1"), None)
                .is_empty(),
            "a tombstoned tool is not findable"
        );
    }

    /// `mcp_tool.invoke` (MCP-03) requires `mcp_tool:invoke`.
    #[test]
    fn invoke_requires_invoke_scope() {
        let unscoped = build_gateway(&[]);
        let denied = unscoped.call(
            "mcp_tool.invoke",
            &op_ctx_with(Vec::new(), None, None),
            &serde_json::json!({ "tool_ref": "ukma_mcp_tool_find_v1", "args": { "query": "mcp_tool" } }),
        );
        assert_eq!(denied.unwrap_err().code, "FORBIDDEN");
    }

    /// `mcp_tool.invoke` dispatches a registered tool through the gateway
    /// authorization chain: with the target scope held, the target runs.
    #[test]
    fn invoke_dispatches_through_the_authorization_chain() {
        let gateway = build_gateway(&["mcp_tool:invoke", "mcp_tool:read"]);
        let granted = vec!["mcp_tool:invoke".into(), "mcp_tool:read".into()];
        let outcome = gateway
            .call(
                "mcp_tool.invoke",
                &op_ctx_with(granted, None, None),
                &serde_json::json!({ "tool_ref": "ukma_mcp_tool_find_v1", "args": { "query": "mcp_tool" } }),
            )
            .expect("a scoped invoke");
        assert!(outcome.data["ok"].as_bool().unwrap());
        let data = serde_json::to_string(&outcome.data).unwrap();
        assert!(
            data.contains("ukma_mcp_tool_find_v1"),
            "the target ran: {data}"
        );
    }

    /// `mcp_tool.invoke` refuses a target whose scope the caller lacks
    /// (the authorization chain) and reports an unknown tool as
    /// `NOT_FOUND`.
    #[test]
    fn invoke_refuses_a_missing_target_scope_and_reports_absence() {
        // Missing target scope: the caller has `mcp_tool:invoke` but not
        // `mcp_tool:read` (the target's scope).
        let no_target_scope = build_gateway(&["mcp_tool:invoke"]);
        let denied = no_target_scope.call(
            "mcp_tool.invoke",
            &op_ctx_with(vec!["mcp_tool:invoke".into()], None, None),
            &serde_json::json!({ "tool_ref": "ukma_mcp_tool_find_v1", "args": { "query": "mcp_tool" } }),
        );
        assert_eq!(denied.unwrap_err().code, "FORBIDDEN");
        // An unknown tool is absent.
        let gateway = build_gateway(&["mcp_tool:invoke", "mcp_tool:read"]);
        let missing = gateway.call(
            "mcp_tool.invoke",
            &op_ctx_with(
                vec!["mcp_tool:invoke".into(), "mcp_tool:read".into()],
                None,
                None,
            ),
            &serde_json::json!({ "tool_ref": "no_such_tool", "args": {} }),
        );
        assert_eq!(missing.unwrap_err().code, "NOT_FOUND");
    }

    /// `mcp_tool.invoke` on a custom-registered tool (no bound operation)
    /// is `CAPABILITY_UNAVAILABLE`.
    #[test]
    fn invoke_on_a_custom_tool_is_capability_unavailable() {
        let registry = Arc::new(McpToolRegistry::from_manifest());
        registry.register(
            "custom_tool",
            Some("a custom tool".to_string()),
            vec!["demo".into()],
        );
        let mut gateway = Gateway::new();
        register_mcp_tool(&mut gateway, &registry).expect("the mcp_tool surface registers");
        let grants = StaticScopes::new().grant("principal", &["mcp_tool:invoke"]);
        let gateway = gateway.with_scope_resolver(Arc::new(grants));
        let denied = gateway.call(
            "mcp_tool.invoke",
            &op_ctx_with(vec!["mcp_tool:invoke".into()], None, None),
            &serde_json::json!({ "tool_ref": "custom_tool", "args": {} }),
        );
        assert_eq!(denied.unwrap_err().code, "CAPABILITY_UNAVAILABLE");
    }
}
