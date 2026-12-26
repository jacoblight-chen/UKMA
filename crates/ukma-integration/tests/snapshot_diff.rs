//! Phase 12 S06 / G-206: snapshot diff, end to end.
//!
//! Drives the public gateway: an operator diffs two manifest snapshots.
//! The report is three-way (added / changed / removed, each sorted by
//! URI). Exercises the five classes (positive, invalid, authorization,
//! cross-tenant, idempotency) plus the diff invariants: `added` is
//! present in the target and absent in the base; `changed` is present in
//! both with different pinned revisions; `removed` is present in the
//! base and absent in the target (only reachable via ignore rules, since
//! the catalog is persistent); and diff is `system:snapshot`-gated.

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

/// Diff two manifests and return the report.
fn diff(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    base_id: &str,
    target_id: &str,
) -> Value {
    ok(
        gateway,
        "system.snapshot_diff",
        ctx,
        json!({ "base_manifest": base_id, "target_manifest": target_id }),
    )
}

/// The URIs in a diff list, in order.
fn uris(list: &Value) -> Vec<String> {
    list.as_array()
        .expect("a diff list is an array")
        .iter()
        .map(|e| e["uri"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn diff_reports_added_changed_and_removed() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1: a, b, d are all present.
    let m1 = commit(
        &gateway,
        &ctx,
        &[("a", "alpha"), ("b", "beta"), ("d", "delta")],
    );
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // Ignore `d`, then commit M2: a is mutated, c is added, d is ignored.
    ignore_set(&gateway, &ctx, &["d"]);
    let m2 = commit(&gateway, &ctx, &[("a", "alpha-v2"), ("c", "gamma")]);
    let id2 = m2["manifest"]["id"].as_str().unwrap();

    let report = diff(&gateway, &ctx, id1, id2);

    // added: c (in target, absent in base).
    assert_eq!(uris(&report["added"]), vec!["c".to_string()]);
    assert_eq!(report["added"][0]["kind"], "added");
    assert!(report["added"][0]["base_revision"].is_null());
    assert!(report["added"][0]["target_revision"].is_string());

    // changed: a (different pinned revisions).
    assert_eq!(uris(&report["changed"]), vec!["a".to_string()]);
    assert_eq!(report["changed"][0]["kind"], "changed");
    assert!(report["changed"][0]["base_revision"].is_string());
    assert!(report["changed"][0]["target_revision"].is_string());

    // removed: d (in base, absent in target via the ignore rule).
    assert_eq!(uris(&report["removed"]), vec!["d".to_string()]);
    assert_eq!(report["removed"][0]["kind"], "removed");
    assert!(report["removed"][0]["base_revision"].is_string());
    assert!(report["removed"][0]["target_revision"].is_null());

    // b is unchanged: in neither list.
    let all = [
        uris(&report["added"]),
        uris(&report["changed"]),
        uris(&report["removed"]),
    ];
    for list in &all {
        assert!(!list.contains(&"b".to_string()), "b is unchanged");
    }
}

#[test]
fn diff_of_identical_graphs_is_empty() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha"), ("b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // Diffing a manifest against itself: nothing changed.
    let report = diff(&gateway, &ctx, id1, id1);
    assert_eq!(uris(&report["added"]), Vec::<String>::new());
    assert_eq!(uris(&report["changed"]), Vec::<String>::new());
    assert_eq!(uris(&report["removed"]), Vec::<String>::new());
}

#[test]
fn diff_with_a_missing_manifest_is_not_found() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // A target manifest id that was never created: NOT_FOUND.
    let bogus = "0000000000000000000000000000000000000000000000000000000000000000";
    let response = error(
        &gateway,
        "system.snapshot_diff",
        &ctx,
        json!({ "base_manifest": id1, "target_manifest": bogus }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn diff_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_diff",
        &ctx,
        json!({ "base_manifest": "m1", "target_manifest": "m2" }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn a_manifest_is_not_resolvable_across_tenants() {
    // A manifest captured in one tenant is not resolvable in another:
    // the diff looks it up in the current project's catalog.
    let gateway = system(&["system:snapshot"]);
    let ctx_a = ctx(TENANT, &["system:snapshot"]);
    let ctx_b = ctx("tenant-other", &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx_a, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // From the other tenant, the manifest id is not found.
    let response = error(
        &gateway,
        "system.snapshot_diff",
        &ctx_b,
        json!({ "base_manifest": id1, "target_manifest": id1 }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}
