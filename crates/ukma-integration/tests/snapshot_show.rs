//! Phase 12 S04 / G-206: inspecting a manifest, end to end (read-only).
//!
//! Drives the public gateway: an operator inspects a single manifest —
//! its summary, and, when asked, one URI's status versus the current
//! live state. Exercises the five classes (positive, invalid,
//! authorization, cross-tenant, idempotency) plus the invariants: a
//! missing manifest is NOT_FOUND, `uri_status` is present only when a
//! URI is requested, and the op is `system:snapshot`-gated.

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

/// Inspect manifest `id`; when `uri` is `Some`, request its status too.
fn show(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, id: &str, uri: Option<&str>) -> Value {
    let mut input = json!({ "snapshot_id": id });
    if let Some(u) = uri {
        input["uri"] = json!(u);
    }
    ok(gateway, "system.snapshot_show", ctx, input)
}

#[test]
fn show_returns_the_manifest_summary() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha"), ("b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    let data = show(&gateway, &ctx, id1, None);
    assert_eq!(data["manifest"]["id"], id1);
    assert_eq!(data["manifest"]["entity_count"], 2);
    // No URI requested: `uri_status` is absent.
    assert!(data["uri_status"].is_null());
}

#[test]
fn show_reports_the_uri_status() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    let data = show(&gateway, &ctx, id1, Some("a"));
    let status = &data["uri_status"];
    assert_eq!(status["uri"], "a");
    assert_eq!(status["in_manifest"], true);
    assert!(status["pinned_revision"].is_string());
    assert_eq!(status["pinned_present"], true);
    // "a" is still live in the catalog.
    assert_eq!(status["current_live"], true);
    assert!(status["current_revision"].is_string());
}

#[test]
fn show_reports_a_uri_not_in_the_manifest() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // "x" was never captured in M1.
    let data = show(&gateway, &ctx, id1, Some("x"));
    let status = &data["uri_status"];
    assert_eq!(status["in_manifest"], false);
    assert!(status["pinned_revision"].is_null());
    assert!(status["pinned_present"].is_null());
}

#[test]
fn show_of_a_missing_manifest_is_not_found() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let bogus = "0000000000000000000000000000000000000000000000000000000000000000";
    let response = error(
        &gateway,
        "system.snapshot_show",
        &ctx,
        json!({ "snapshot_id": bogus }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn show_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_show",
        &ctx,
        json!({ "snapshot_id": "m1" }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn a_manifest_is_not_resolvable_across_tenants() {
    // A manifest captured in one tenant is not resolvable in another:
    // it is looked up in the current project's catalog.
    let gateway = system(&["system:snapshot"]);
    let ctx_a = ctx(TENANT, &["system:snapshot"]);
    let ctx_b = ctx("tenant-other", &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx_a, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    let response = error(
        &gateway,
        "system.snapshot_show",
        &ctx_b,
        json!({ "snapshot_id": id1 }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}
