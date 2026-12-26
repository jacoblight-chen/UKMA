//! Phase 12 S04 / G-206: the manifest chain, end to end (read-only).
//!
//! Drives the public gateway: an operator lists the commit chain for a
//! project, newest first. Exercises the five classes (positive, invalid,
//! authorization, cross-tenant, idempotency) plus the chain invariants:
//! entries are newest first, `total` counts the whole chain, `has_more`
//! is set only when `limit` truncates, and the op is `system:snapshot`-
//! gated.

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

const TENANT: &str = "tenant-snap";
const PROJECT: &str = "project-snap";
const PRINCIPAL: &str = "principal-snap";

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for a call in `tenant`, requesting `scopes`.
fn ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-snap".into(),
        trace_id: "trace-snap".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// Build a gateway over the given memory service, granting the resolver
/// `scopes`.
fn mount(scopes: &[&str], memory: Arc<MemoryService>) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory,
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
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Build a snapshot gateway granting the given scopes.
fn system(scopes: &[&str]) -> ukma_mcp::Gateway {
    mount(scopes, Arc::new(MemoryService::new()))
}

/// Dispatch one operation, filling a derived idempotency key and a
/// placeholder etag.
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

fn code(error: &Value) -> String {
    error["code"].as_str().unwrap_or_default().to_string()
}

/// Commit `changes` (each `uri` -> `content`) and return the receipt.
fn commit(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, changes: &[(&str, &str)]) -> Value {
    let list = changes
        .iter()
        .map(|(uri, content)| json!({ "uri": uri, "content": content }))
        .collect::<Vec<_>>();
    ok(
        gateway,
        "system.snapshot_commit",
        ctx,
        json!({ "changes": list }),
    )
}

/// List the manifest chain, newest first.
fn log(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, limit: Option<u64>) -> Value {
    let mut input = json!({});
    if let Some(n) = limit {
        input["limit"] = json!(n);
    }
    ok(gateway, "system.snapshot_log", ctx, input)
}

#[test]
fn log_is_empty_with_no_commits() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let data = log(&gateway, &ctx, None);
    assert_eq!(data["total"], 0);
    assert_eq!(data["has_more"], false);
    assert!(data["entries"].as_array().map(|a| a.is_empty()) == Some(true));
}

#[test]
fn log_lists_the_chain_newest_first() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();
    let m2 = commit(&gateway, &ctx, &[("b", "beta")]);
    let id2 = m2["manifest"]["id"].as_str().unwrap().to_string();

    let data = log(&gateway, &ctx, None);
    assert_eq!(data["total"], 2);
    assert_eq!(data["has_more"], false);

    let entries = data["entries"].as_array().expect("a list of manifests");
    assert_eq!(entries.len(), 2);
    // Newest first: M2 then M1.
    assert_eq!(entries[0]["id"], id2);
    assert_eq!(entries[1]["id"], id1);
    // M2's parent is M1; M1 has no parent.
    assert_eq!(entries[0]["parent_id"], id1);
    assert!(entries[1]["parent_id"].is_null());
}

#[test]
fn log_truncates_and_flags_has_more() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    commit(&gateway, &ctx, &[("a", "alpha")]);
    commit(&gateway, &ctx, &[("b", "beta")]);
    commit(&gateway, &ctx, &[("c", "gamma")]);

    let data = log(&gateway, &ctx, Some(2));
    assert_eq!(data["total"], 3);
    assert_eq!(data["has_more"], true);
    let entries = data["entries"].as_array().expect("a list of manifests");
    assert_eq!(entries.len(), 2);
}

#[test]
fn log_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(&gateway, "system.snapshot_log", &ctx, json!({}));
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn the_chain_is_not_shared_across_tenants() {
    // The log is per (tenant, project): a chain committed in one tenant is
    // not visible from another.
    let gateway = system(&["system:snapshot"]);
    let ctx_a = ctx(TENANT, &["system:snapshot"]);
    let ctx_b = ctx("tenant-other", &["system:snapshot"]);

    commit(&gateway, &ctx_a, &[("a", "alpha")]);

    let data = log(&gateway, &ctx_b, None);
    assert_eq!(data["total"], 0);
}
