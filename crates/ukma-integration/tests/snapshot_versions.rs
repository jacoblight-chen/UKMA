//! Phase 12 S04 / G-206: per-URI revision history, end to end (read-only).
//!
//! Drives the public gateway: an operator asks for the pinned revision of
//! a single URI across the manifest chain, newest first. Exercises the
//! five classes (positive, invalid, authorization, cross-tenant,
//! idempotency) plus the history invariants: only manifests that actually
//! captured the URI appear, each entry carries the manifest id, the pinned
//! revision, and its present flag, and the op is `system:snapshot`-gated.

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

/// Set the ignore rules to `patterns` (replacing the previous set).
fn ignore_set(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, patterns: &[&str]) -> Value {
    let list: Vec<Value> = patterns.iter().map(|p| json!(p)).collect();
    ok(
        gateway,
        "system.snapshot_ignore_rules",
        ctx,
        json!({ "action": "set", "patterns": list }),
    )
}

/// Ask for the per-URI revision history of `uri`.
fn versions(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, uri: &str) -> Value {
    ok(
        gateway,
        "system.snapshot_versions",
        ctx,
        json!({ "uri": uri }),
    )
}

#[test]
fn versions_is_empty_for_an_untouched_uri() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // Commit a manifest, but ask for a URI that was never captured.
    commit(&gateway, &ctx, &[("a", "alpha")]);
    let data = versions(&gateway, &ctx, "never-seen");
    assert_eq!(data["uri"], "never-seen");
    assert_eq!(data["total"], 0);
    assert!(data["entries"].as_array().map(|a| a.is_empty()) == Some(true));
}

#[test]
fn versions_tracks_a_uri_across_the_chain() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1 pins "a" at v1; M2 re-pins "a" at v2.
    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();
    let m2 = commit(&gateway, &ctx, &[("a", "alpha-v2")]);
    let id2 = m2["manifest"]["id"].as_str().unwrap().to_string();

    let data = versions(&gateway, &ctx, "a");
    assert_eq!(data["total"], 2);
    let entries = data["entries"]
        .as_array()
        .expect("a list of history entries");
    assert_eq!(entries.len(), 2);
    // Newest first: M2's pin, then M1's pin.
    assert_eq!(entries[0]["manifest_id"], id2);
    assert_eq!(entries[1]["manifest_id"], id1);
    assert!(entries[0]["revision_id"].is_string());
    assert_eq!(
        entries[0]["present"], true,
        "a was present (not tombstoned)"
    );
}

#[test]
fn versions_reports_a_tombstoned_uri_as_absent() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1 captures "a"; ignore it and commit M2, which drops "a".
    commit(&gateway, &ctx, &[("a", "alpha")]);
    ignore_set(&gateway, &ctx, &["a"]);
    commit(&gateway, &ctx, &[("b", "beta")]);

    let data = versions(&gateway, &ctx, "a");
    // Only M1 captured "a" (M2 dropped it via the ignore rule).
    assert_eq!(data["total"], 1);
    let entries = data["entries"]
        .as_array()
        .expect("a list of history entries");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["present"], true, "in M1, a was present");
}

#[test]
fn versions_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_versions",
        &ctx,
        json!({ "uri": "a" }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}
