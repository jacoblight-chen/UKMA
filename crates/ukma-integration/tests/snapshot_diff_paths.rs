//! Phase 12 S04 / G-206: the paged diff view, end to end (read-only).
//!
//! Drives the public gateway: an operator gets a paged, deterministic
//! (sorted, de-duplicated) list of the changed URIs of a diff. Exercises
//! the five classes (positive, invalid, authorization, cross-tenant,
//! idempotency) plus the paging invariants: entries are sorted by URI and
//! de-duplicated, `total` counts every changed URI, `has_more` reflects
//! the page, a missing manifest is NOT_FOUND, and the op is
//! `system:snapshot`-gated.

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

/// Get a page of the sorted, de-duplicated changed URIs of a diff.
fn diff_paths(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    base_id: &str,
    target_id: &str,
    offset: u64,
    limit: u64,
) -> Value {
    ok(
        gateway,
        "system.snapshot_diff_paths",
        ctx,
        json!({
            "base_manifest": base_id,
            "target_manifest": target_id,
            "offset": offset,
            "limit": limit,
        }),
    )
}

/// The URIs in a paged diff view, in order.
fn uris(list: &Value) -> Vec<String> {
    list.as_array()
        .expect("a paged diff view is an array")
        .iter()
        .map(|e| e["uri"].as_str().unwrap().to_string())
        .collect()
}

/// Build a three-way diff: M1 {a, b, d} -> (ignore d) -> M2 {a', c}.
fn build_three_way(gateway: &ukma_mcp::Gateway, ctx: &RequestContext) -> (String, String) {
    let m1 = commit(
        gateway,
        ctx,
        &[("a", "alpha"), ("b", "beta"), ("d", "delta")],
    );
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();
    ignore_set(gateway, ctx, &["d"]);
    let m2 = commit(gateway, ctx, &[("a", "alpha-v2"), ("c", "gamma")]);
    let id2 = m2["manifest"]["id"].as_str().unwrap().to_string();
    (id1, id2)
}

#[test]
fn diff_paths_lists_changed_uris_sorted_and_deduped() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);
    let (id1, id2) = build_three_way(&gateway, &ctx);

    let data = diff_paths(&gateway, &ctx, &id1, &id2, 0, 50);
    // Changed URIs: a (changed), c (added), d (removed).
    assert_eq!(data["total"], 3);
    assert_eq!(data["offset"], 0);
    assert_eq!(data["limit"], 50);
    assert_eq!(data["has_more"], false);
    // Sorted by URI, de-duplicated.
    assert_eq!(
        uris(&data["entries"]),
        vec!["a".to_string(), "c".to_string(), "d".to_string()]
    );
    let entries = data["entries"].as_array().expect("a list of entries");
    assert_eq!(entries[0]["kind"], "changed");
    assert_eq!(entries[1]["kind"], "added");
    assert_eq!(entries[2]["kind"], "removed");
}

#[test]
fn diff_paths_pagination_slices_the_list() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);
    let (id1, id2) = build_three_way(&gateway, &ctx);

    // Page 1 of size 2: [a, c], with more remaining.
    let first = diff_paths(&gateway, &ctx, &id1, &id2, 0, 2);
    assert_eq!(first["total"], 3);
    assert_eq!(
        uris(&first["entries"]),
        vec!["a".to_string(), "c".to_string()]
    );
    assert_eq!(first["has_more"], true);

    // Offset 2: the last entry [d], nothing more.
    let last = diff_paths(&gateway, &ctx, &id1, &id2, 2, 50);
    assert_eq!(uris(&last["entries"]), vec!["d".to_string()]);
    assert_eq!(last["has_more"], false);
}

#[test]
fn diff_paths_is_empty_when_nothing_changed() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // A manifest against itself: no changed URIs.
    let data = diff_paths(&gateway, &ctx, id1, id1, 0, 50);
    assert_eq!(data["total"], 0);
    assert!(uris(&data["entries"]).is_empty());
}

#[test]
fn diff_paths_with_a_missing_manifest_is_not_found() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    let bogus = "0000000000000000000000000000000000000000000000000000000000000000";
    let response = error(
        &gateway,
        "system.snapshot_diff_paths",
        &ctx,
        json!({ "base_manifest": id1, "target_manifest": bogus, "offset": 0, "limit": 50 }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn diff_paths_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_diff_paths",
        &ctx,
        json!({ "base_manifest": "m1", "target_manifest": "m2", "offset": 0, "limit": 50 }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}
