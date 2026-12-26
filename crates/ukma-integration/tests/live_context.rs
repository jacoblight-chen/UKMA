//! Phase 10 S10-S05 / G-105: live context, end to end (ADR-081).
//!
//! Drives the public gateway: an external MCP server is registered as a live
//! context node, its tool catalog is discovered, synced, searched, mounted and
//! invoked through the ten `live.*` operations, exercising the five classes
//! (positive, invalid schema, authorization, version/CAS + idempotency,
//! cross-scope) plus the ADR-081 scenario (register → sync → find → mount →
//! transparent read → explicit write → unreachable → unregister) and INV-06
//! (fail-closed: an unreachable server is `LIVE_UNREACHABLE`, never silently
//! degraded).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-live";
const PROJECT: &str = "project-live";
const PRINCIPAL: &str = "principal-live";
/// The scopes a caller needs: `live:read` (list / status / find / mounts) and
/// `live:invoke` (register / unregister / sync / invoke / mount / unmount).
const ALL_SCOPES: &[&str] = &["live:read", "live:invoke"];

/// The fixture server's catalog: one read-only tool, one write tool.
const FIXTURE: &[(&str, &str, bool)] = &[
    ("search_docs", "Search documents", true),
    ("write_note", "Write a note", false),
];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str], key: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-live".into(),
        trace_id: "trace-live".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: key.map(|key| key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

/// A gateway over the live ops. When `seed` is given, the fixture MCP server
/// exists (a deployment hook); the `memory` handle is kept so a test can take
/// the server away mid-flight (fail-closed arms).
struct Rig {
    gateway: ukma_mcp::Gateway,
    memory: Option<Arc<MemoryService>>,
    tenant: &'static str,
}

impl Rig {
    fn ctx(&self, scopes: &[&str], key: Option<&str>) -> RequestContext {
        context(self.tenant, scopes, key)
    }

    fn full_ctx(&self, key: Option<&str>) -> RequestContext {
        context(self.tenant, ALL_SCOPES, key)
    }
}

fn build_rig(
    tenant: &'static str,
    scopes: &[&str],
    memory: Option<Arc<MemoryService>>,
    seed: bool,
) -> Rig {
    let memory = match memory {
        Some(memory) => memory,
        None => Arc::new(MemoryService::new()),
    };
    if seed {
        memory.seed_live_server(
            "fixture-mcp",
            FIXTURE
                .iter()
                .map(|(name, description, read_only)| {
                    ((*name).to_string(), (*description).to_string(), *read_only)
                })
                .collect(),
        );
    }
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: Arc::clone(&memory),
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)));
    Rig {
        gateway,
        memory: Some(memory),
        tenant,
    }
}

fn rig(scopes: &[&str], seed: bool) -> Rig {
    build_rig(TENANT, scopes, None, seed)
}

/// A rig over a shared memory service (the cross-tenant arms: two tenants,
/// one store).
fn shared_rig(tenant: &'static str, scopes: &[&str], memory: &Arc<MemoryService>) -> Rig {
    build_rig(tenant, scopes, Some(Arc::clone(memory)), false)
}

/// Dispatch one operation. A derived idempotency key is filled when the context
/// has none, so unrelated calls never collide; a placeholder `expected_etag`
/// satisfies the gateway's concurrency precondition (the live domain reads no
/// request-payload etag, so the placeholder is honest).
fn dispatch(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let mut ctx = ctx.clone();
    if ctx.idempotency_key.is_none() {
        let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    }
    if ctx.expected_etag.is_none() {
        ctx.expected_etag = Some("\"auto-etag\"".to_string());
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, ctx: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"].clone()
}

fn code(response: &Value) -> String {
    response["code"].as_str().unwrap_or("").to_string()
}

/// The length of a `Page`'s items array.
fn items(data: &Value) -> Vec<Value> {
    data["items"].as_array().cloned().unwrap_or_default()
}

fn register_input(node_id: &str, endpoint: &str) -> Value {
    json!({ "node_id": node_id, "transport": "stdio", "endpoint": endpoint, "args": [] })
}

fn unregister_input(node_id: &str) -> Value {
    json!({ "node_id": node_id })
}

fn status_input(node_id: &str) -> Value {
    json!({ "node_id": node_id })
}

fn sync_input(node_id: &str) -> Value {
    json!({ "node_id": node_id })
}

fn list_input(node_id: Option<&str>) -> Value {
    match node_id {
        Some(node_id) => json!({ "node_id": node_id }),
        None => json!({}),
    }
}

fn find_input(query: &str, limit: u32) -> Value {
    json!({ "query": query, "limit": limit })
}

fn invoke_input(node_id: &str, tool: &str, confirm: bool) -> Value {
    json!({ "node_id": node_id, "tool_name": tool, "confirm": confirm })
}

fn invoke_input_with_args(node_id: &str, tool: &str, confirm: bool, args_ref: &str) -> Value {
    json!({ "node_id": node_id, "tool_name": tool, "confirm": confirm, "args_ref": args_ref })
}

fn mount_input(node_id: &str, tool: &str, target: &str, read_only: bool) -> Value {
    json!({ "node_id": node_id, "tool_name": tool, "target": target, "read_only": read_only })
}

fn unmount_input(mount_id: &str) -> Value {
    json!({ "mount_id": mount_id })
}

fn mounts_input(node_id: Option<&str>) -> Value {
    match node_id {
        Some(node_id) => json!({ "node_id": node_id }),
        None => json!({}),
    }
}

// ---------------------------------------------------------------------------
// 1. positive
// ---------------------------------------------------------------------------

#[test]
fn positive_register_discovers_the_catalog_and_reports_reachable() {
    let rig = rig(ALL_SCOPES, true);
    let view = ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    assert_eq!(view["node_id"], "fixture");
    assert_eq!(view["transport"], "stdio");
    assert_eq!(view["endpoint"], "fixture-mcp");
    assert_eq!(
        view["tool_count"], 2,
        "the handshake must discover the whole catalog"
    );
    assert_eq!(view["status"], "reachable");

    let status = ok(
        &rig.gateway,
        "live.status",
        &rig.full_ctx(None),
        status_input("fixture"),
    );
    assert_eq!(status["reachable"], true);
    assert_eq!(status["tool_count"], 2);

    let listed = ok(
        &rig.gateway,
        "live.list",
        &rig.full_ctx(None),
        list_input(None),
    );
    let listed = items(&listed);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["node_id"], "fixture");
}

// ---------------------------------------------------------------------------
// 2. invalid schema / fail-closed
// ---------------------------------------------------------------------------

#[test]
fn negative_register_fails_closed_when_unreachable_or_malformed() {
    // No server is seeded: the endpoint is unreachable (INV-06).
    let rig = rig(ALL_SCOPES, false);
    let response = error(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("ghost", "ghost"),
    );
    assert_eq!(
        code(&response),
        "LIVE_UNREACHABLE",
        "an unreachable server must be LIVE_UNREACHABLE, got {response}"
    );

    // An empty endpoint is a domain validation error (INVALID_ARGUMENT,
    // reported as INVALID_SCHEMA — the registry's validation code).
    let response = error(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        json!({ "node_id": "x", "transport": "stdio", "endpoint": "" }),
    );
    assert_eq!(code(&response), "INVALID_SCHEMA");

    // A missing transport field is a schema violation.
    let response = error(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        json!({ "node_id": "x", "endpoint": "e" }),
    );
    assert_eq!(code(&response), "INVALID_SCHEMA");
}

#[test]
fn negative_status_and_sync_fail_closed_and_flip_the_node() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    // The server dies.
    rig.memory
        .as_ref()
        .expect("the rig keeps the memory handle")
        .unseed_live_server("fixture-mcp");
    let response = error(
        &rig.gateway,
        "live.status",
        &rig.full_ctx(None),
        status_input("fixture"),
    );
    assert_eq!(
        code(&response),
        "LIVE_UNREACHABLE",
        "a dead server must be LIVE_UNREACHABLE, got {response}"
    );
    let response = error(
        &rig.gateway,
        "live.sync",
        &rig.full_ctx(None),
        sync_input("fixture"),
    );
    assert_eq!(code(&response), "LIVE_UNREACHABLE");
    // The node's status flips (it is never silently kept healthy).
    let listed = items(&ok(
        &rig.gateway,
        "live.list",
        &rig.full_ctx(None),
        list_input(None),
    ));
    assert_eq!(listed[0]["status"], "unreachable");
}

// ---------------------------------------------------------------------------
// 3. sync
// ---------------------------------------------------------------------------

#[test]
fn positive_sync_resyncs_and_reports_affected_mounts() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    let mount = ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "live/search_docs", true),
    );
    let mount_id = mount["mount_id"]
        .as_str()
        .expect("a mount returns an id")
        .to_string();
    // The server's catalog changes: a description and a new tool.
    rig.memory
        .as_ref()
        .expect("the rig keeps the memory handle")
        .seed_live_server(
            "fixture-mcp",
            vec![
                (
                    "search_docs".to_string(),
                    "Search documents and attachments".to_string(),
                    true,
                ),
                ("list_docs".to_string(), "List documents".to_string(), true),
            ],
        );
    let sync = ok(
        &rig.gateway,
        "live.sync",
        &rig.full_ctx(None),
        sync_input("fixture"),
    );
    assert_eq!(
        sync["tool_count"], 2,
        "the re-sync must pick up the new catalog"
    );
    assert_eq!(
        sync["affected_mounts"][0].as_str(),
        Some(mount_id.as_str()),
        "a mount whose pinned tool changed is reported affected"
    );
    // A no-change re-sync affects nothing.
    let sync = ok(
        &rig.gateway,
        "live.sync",
        &rig.full_ctx(None),
        sync_input("fixture"),
    );
    assert!(
        sync["affected_mounts"]
            .as_array()
            .map(|list| list.is_empty())
            .unwrap_or(false),
        "a no-change re-sync affects nothing, got {sync}"
    );
}

// ---------------------------------------------------------------------------
// 4. find (the offline static fallback)
// ---------------------------------------------------------------------------

#[test]
fn positive_find_over_the_stored_catalog_offline() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    // The server dies: the stored catalog still serves the search.
    rig.memory
        .as_ref()
        .expect("the rig keeps the memory handle")
        .unseed_live_server("fixture-mcp");
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("search", 10),
    ));
    assert_eq!(page.len(), 1);
    assert_eq!(page[0]["tool_name"], "search_docs");
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("note", 10),
    ));
    assert_eq!(page.len(), 1);
    assert_eq!(page[0]["tool_name"], "write_note");
    // No match: an empty page, not an error. (The scorer tokenizes on
    // non-alphanumerics, so the probe carries no substring of a fixture tool.)
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("qqq", 10),
    ));
    assert!(page.is_empty());
    // The limit is validated (1..=200).
    let response = error(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("search", 0),
    );
    // The `1..=200` bound is a domain policy (the wire schema allows 0), so
    // the rejection is `INVALID_ARGUMENT`, not a schema violation.
    assert_eq!(code(&response), "INVALID_ARGUMENT");
    let response = error(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("search", 201),
    );
    assert_eq!(code(&response), "INVALID_ARGUMENT");
}

// ---------------------------------------------------------------------------
// 5. authorization (the confirmation guard + the scope split)
// ---------------------------------------------------------------------------

#[test]
fn authorization_invoke_refuses_a_write_tool_without_confirmation() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    // A non-read-only tool without the confirmation flag is refused (the guard
    // runs before any server contact).
    let response = error(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "write_note", false),
    );
    assert_eq!(
        code(&response),
        "LIVE_INVOKE_DENIED",
        "a write tool without confirmation must be refused, got {response}"
    );
    // With confirmation the invocation succeeds.
    let result = ok(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "write_note", true),
    );
    assert_eq!(result["ok"], true);
    assert_eq!(result["result_ref"], "live-result:fixture:write_note");
}

#[test]
fn positive_a_read_only_tool_invokes_transparently() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    // A read-only tool executes transparently (no confirmation flag needed).
    let result = ok(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "search_docs", false),
    );
    assert_eq!(result["ok"], true);
    assert_eq!(result["result_ref"], "live-result:fixture:search_docs");
    // An args ref is carried into the result ref.
    let result = ok(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input_with_args("fixture", "search_docs", false, "artifact:args-1"),
    );
    assert_eq!(
        result["result_ref"],
        "live-result:fixture:search_docs:artifact:args-1"
    );
}

#[test]
fn authorization_the_scope_split_is_enforced() {
    // A read-only caller can read but not mutate.
    let read_only = rig(&["live:read"], true);
    ok(
        &read_only.gateway,
        "live.list",
        &read_only.ctx(&["live:read"], None),
        list_input(None),
    );
    let response = error(
        &read_only.gateway,
        "live.register",
        &read_only.ctx(&["live:read"], None),
        register_input("fixture", "fixture-mcp"),
    );
    assert_eq!(code(&response), "FORBIDDEN");
    let response = error(
        &read_only.gateway,
        "live.mount",
        &read_only.ctx(&["live:read"], None),
        mount_input("fixture", "search_docs", "live/x", true),
    );
    assert_eq!(code(&response), "FORBIDDEN");
    // An invoke-only caller can mutate but not read.
    let invoke_only = rig(&["live:invoke"], true);
    ok(
        &invoke_only.gateway,
        "live.register",
        &invoke_only.ctx(&["live:invoke"], None),
        register_input("fixture", "fixture-mcp"),
    );
    let response = error(
        &invoke_only.gateway,
        "live.find",
        &invoke_only.ctx(&["live:invoke"], None),
        find_input("search", 10),
    );
    assert_eq!(code(&response), "FORBIDDEN");
    let response = error(
        &invoke_only.gateway,
        "live.list",
        &invoke_only.ctx(&["live:invoke"], None),
        list_input(None),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

// ---------------------------------------------------------------------------
// 6. not found / validation
// ---------------------------------------------------------------------------

#[test]
fn negative_invoke_on_unknown_node_or_tool_is_not_found() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    let response = error(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("ghost", "search_docs", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
    let response = error(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "ghost_tool", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn negative_mount_validates_target_node_and_tool() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    // A target outside the `live/` namespace is rejected (a domain policy;
    // the wire schema carries no pattern, so `INVALID_ARGUMENT`).
    let response = error(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "memory/x", true),
    );
    assert_eq!(code(&response), "INVALID_ARGUMENT");
    // An unknown tool / an unknown node are not found.
    let response = error(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "ghost_tool", "live/x", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
    let response = error(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("ghost", "search_docs", "live/x", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

// ---------------------------------------------------------------------------
// 7. mounts + unmount + unregister
// ---------------------------------------------------------------------------

#[test]
fn positive_mounts_and_unmount_lifecycle() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    let first = ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "live/search_docs", true),
    );
    let first_id = first["mount_id"]
        .as_str()
        .expect("a mount returns an id")
        .to_string();
    ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "write_note", "live/write_note", false),
    );
    let listed = items(&ok(
        &rig.gateway,
        "live.mounts",
        &rig.full_ctx(None),
        mounts_input(None),
    ));
    assert_eq!(listed.len(), 2);
    let listed = items(&ok(
        &rig.gateway,
        "live.mounts",
        &rig.full_ctx(None),
        mounts_input(Some("fixture")),
    ));
    assert_eq!(listed.len(), 2);
    // Unmount the first; the second remains.
    ok(
        &rig.gateway,
        "live.unmount",
        &rig.full_ctx(None),
        unmount_input(&first_id),
    );
    let listed = items(&ok(
        &rig.gateway,
        "live.mounts",
        &rig.full_ctx(None),
        mounts_input(None),
    ));
    assert_eq!(listed.len(), 1);
    // A second unmount of the same id is not found.
    let response = error(
        &rig.gateway,
        "live.unmount",
        &rig.full_ctx(None),
        unmount_input(&first_id),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn positive_unregister_removes_the_node_and_its_mounts() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "live/search_docs", true),
    );
    ok(
        &rig.gateway,
        "live.unregister",
        &rig.full_ctx(None),
        unregister_input("fixture"),
    );
    // The node and its mounts are gone.
    let listed = items(&ok(
        &rig.gateway,
        "live.list",
        &rig.full_ctx(None),
        list_input(None),
    ));
    assert!(listed.is_empty());
    let listed = items(&ok(
        &rig.gateway,
        "live.mounts",
        &rig.full_ctx(None),
        mounts_input(None),
    ));
    assert!(
        listed.is_empty(),
        "a node's mounts are invalidated with it, got {listed:?}"
    );
    // Further lookups are not found.
    let response = error(
        &rig.gateway,
        "live.status",
        &rig.full_ctx(None),
        status_input("fixture"),
    );
    assert_eq!(code(&response), "NOT_FOUND");
    let response = error(
        &rig.gateway,
        "live.unregister",
        &rig.full_ctx(None),
        unregister_input("fixture"),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

// ---------------------------------------------------------------------------
// 8. cross-scope (tenant isolation)
// ---------------------------------------------------------------------------

#[test]
fn cross_scope_a_foreign_tenant_never_sees_the_nodes() {
    let rig = rig(ALL_SCOPES, true);
    ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "live/search_docs", true),
    );
    // A foreign tenant's reads see nothing (existence is never leaked).
    let foreign = context("tenant-other", ALL_SCOPES, None);
    let listed = items(&ok(&rig.gateway, "live.list", &foreign, list_input(None)));
    assert!(
        listed.is_empty(),
        "a foreign tenant's list must be empty, got {listed:?}"
    );
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &foreign,
        find_input("search", 10),
    ));
    assert!(
        page.is_empty(),
        "a foreign tenant's search must find nothing, got {page:?}"
    );
    let listed = items(&ok(
        &rig.gateway,
        "live.mounts",
        &foreign,
        mounts_input(None),
    ));
    assert!(
        listed.is_empty(),
        "a foreign tenant's mounts must be empty, got {listed:?}"
    );
    // A foreign tenant's key lookups are not found (never a hint of existence).
    let response = error(
        &rig.gateway,
        "live.status",
        &foreign,
        status_input("fixture"),
    );
    assert_eq!(code(&response), "NOT_FOUND");
    let response = error(
        &rig.gateway,
        "live.invoke",
        &foreign,
        invoke_input("fixture", "search_docs", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
    let response = error(
        &rig.gateway,
        "live.mount",
        &foreign,
        mount_input("fixture", "search_docs", "live/x", true),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn cross_scope_a_foreign_tenants_sync_and_unregister_do_not_touch_this_tenants_state() {
    // One store, two tenants (same-named node, same-named tool).
    let memory = Arc::new(MemoryService::new());
    memory.seed_live_server(
        "fixture-mcp",
        vec![(
            "search_docs".to_string(),
            "Search documents".to_string(),
            true,
        )],
    );
    let tenant_a = shared_rig(TENANT, ALL_SCOPES, &memory);
    let tenant_b = shared_rig("tenant-other", ALL_SCOPES, &memory);
    // Both register the same-named node and mount the same tool.
    ok(
        &tenant_a.gateway,
        "live.register",
        &tenant_a.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    let mount_a = ok(
        &tenant_a.gateway,
        "live.mount",
        &tenant_a.full_ctx(None),
        mount_input("fixture", "search_docs", "live/a", true),
    );
    let mount_a_id = mount_a["mount_id"]
        .as_str()
        .expect("a mount returns an id")
        .to_string();
    ok(
        &tenant_b.gateway,
        "live.register",
        &tenant_b.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    let mount_b = ok(
        &tenant_b.gateway,
        "live.mount",
        &tenant_b.full_ctx(None),
        mount_input("fixture", "search_docs", "live/b", true),
    );
    let mount_b_id = mount_b["mount_id"]
        .as_str()
        .expect("a mount returns an id")
        .to_string();
    assert_ne!(mount_a_id, mount_b_id);
    // The catalog changes.
    memory.seed_live_server(
        "fixture-mcp",
        vec![(
            "search_docs".to_string(),
            "Search documents and attachments".to_string(),
            true,
        )],
    );
    // A's sync affects only A's mount (B's same-named node's mount is not
    // reported and not bumped).
    let sync = ok(
        &tenant_a.gateway,
        "live.sync",
        &tenant_a.full_ctx(None),
        sync_input("fixture"),
    );
    let affected = sync["affected_mounts"]
        .as_array()
        .expect("affected is an array")
        .clone();
    assert_eq!(
        affected.len(),
        1,
        "only the caller's tenant mount is affected, got {sync}"
    );
    assert_eq!(affected[0].as_str(), Some(mount_a_id.as_str()));
    // B's sync affects only B's mount.
    let sync = ok(
        &tenant_b.gateway,
        "live.sync",
        &tenant_b.full_ctx(None),
        sync_input("fixture"),
    );
    let affected = sync["affected_mounts"]
        .as_array()
        .expect("affected is an array")
        .clone();
    assert_eq!(
        affected.len(),
        1,
        "only the caller's tenant mount is affected, got {sync}"
    );
    assert_eq!(affected[0].as_str(), Some(mount_b_id.as_str()));
    // B's unregister must not sweep A's mount.
    ok(
        &tenant_b.gateway,
        "live.unregister",
        &tenant_b.full_ctx(None),
        unregister_input("fixture"),
    );
    let listed = items(&ok(
        &tenant_a.gateway,
        "live.mounts",
        &tenant_a.full_ctx(None),
        mounts_input(None),
    ));
    assert_eq!(
        listed.len(),
        1,
        "a foreign tenant's unregister must not touch this tenant's mounts, got {listed:?}"
    );
}

// ---------------------------------------------------------------------------
// 9. version: idempotency
// ---------------------------------------------------------------------------

#[test]
fn version_an_idempotent_replay_replays_and_a_conflict_is_reported() {
    let rig = rig(ALL_SCOPES, true);
    let register = register_input("fixture", "fixture-mcp");
    let first = ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(Some("k-reg-1")),
        register.clone(),
    );
    // Replay: same key + same request → the stored node.
    let replay = ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(Some("k-reg-1")),
        register.clone(),
    );
    assert_eq!(
        replay["tool_count"], first["tool_count"],
        "a replay must return the same node"
    );
    // Conflict: same key + a different request.
    let response = error(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(Some("k-reg-1")),
        register_input("fixture", "other-endpoint"),
    );
    assert_eq!(
        code(&response),
        "IDEMPOTENCY_CONFLICT",
        "a same-key different-request replay must be a named conflict, got {response}"
    );
    // The same for mounts.
    let mount = mount_input("fixture", "search_docs", "live/x", true);
    let first = ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(Some("k-mnt-1")),
        mount.clone(),
    );
    let mount_id = first["mount_id"]
        .as_str()
        .expect("a mount returns an id")
        .to_string();
    let replay = ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(Some("k-mnt-1")),
        mount.clone(),
    );
    assert_eq!(
        replay["mount_id"], mount_id,
        "a replay must return the same mount"
    );
    let response = error(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(Some("k-mnt-1")),
        mount_input("fixture", "search_docs", "live/y", true),
    );
    assert_eq!(
        code(&response),
        "IDEMPOTENCY_CONFLICT",
        "a same-key different-request replay must be a named conflict, got {response}"
    );
}

// ---------------------------------------------------------------------------
// 10. the ADR-081 scenario (the full chain)
// ---------------------------------------------------------------------------

#[test]
fn adr081_scenario_the_full_chain() {
    let rig = rig(ALL_SCOPES, true);
    // 1. register: the handshake discovers the catalog.
    let view = ok(
        &rig.gateway,
        "live.register",
        &rig.full_ctx(None),
        register_input("fixture", "fixture-mcp"),
    );
    assert_eq!(view["tool_count"], 2);
    assert_eq!(view["status"], "reachable");
    // 2. sync: a no-change re-sync.
    let sync = ok(
        &rig.gateway,
        "live.sync",
        &rig.full_ctx(None),
        sync_input("fixture"),
    );
    assert_eq!(sync["tool_count"], 2);
    assert!(sync["affected_mounts"]
        .as_array()
        .map(|list| list.is_empty())
        .unwrap_or(false));
    // 3. find: the lexical retrieval over the catalog.
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("search", 10),
    ));
    assert_eq!(page.len(), 1);
    assert_eq!(page[0]["tool_name"], "search_docs");
    // 4. mount: pin the tool under `live/`.
    ok(
        &rig.gateway,
        "live.mount",
        &rig.full_ctx(None),
        mount_input("fixture", "search_docs", "live/search_docs", true),
    );
    // 5. a transparent read + an explicit (confirmed) write.
    let read = ok(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "search_docs", false),
    );
    assert_eq!(read["ok"], true);
    let write = ok(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "write_note", true),
    );
    assert_eq!(write["ok"], true);
    // 6. the server dies: fail-closed on live contact.
    rig.memory
        .as_ref()
        .expect("the rig keeps the memory handle")
        .unseed_live_server("fixture-mcp");
    let response = error(
        &rig.gateway,
        "live.invoke",
        &rig.full_ctx(None),
        invoke_input("fixture", "search_docs", false),
    );
    assert_eq!(
        code(&response),
        "LIVE_UNREACHABLE",
        "a dead server must be LIVE_UNREACHABLE, got {response}"
    );
    // The stored catalog still serves the search (the offline fallback).
    let page = items(&ok(
        &rig.gateway,
        "live.find",
        &rig.full_ctx(None),
        find_input("search", 10),
    ));
    assert_eq!(
        page.len(),
        1,
        "the offline fallback must still serve the search, got {page:?}"
    );
    // The probe reports the flip.
    let response = error(
        &rig.gateway,
        "live.status",
        &rig.full_ctx(None),
        status_input("fixture"),
    );
    assert_eq!(code(&response), "LIVE_UNREACHABLE");
    // 7. unregister: the node and its mounts go away.
    ok(
        &rig.gateway,
        "live.unregister",
        &rig.full_ctx(None),
        unregister_input("fixture"),
    );
    let listed = items(&ok(
        &rig.gateway,
        "live.list",
        &rig.full_ctx(None),
        list_input(None),
    ));
    assert!(listed.is_empty());
    let response = error(
        &rig.gateway,
        "live.status",
        &rig.full_ctx(None),
        status_input("fixture"),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}
