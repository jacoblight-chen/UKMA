//! Phase 12 S05 / G-207: snapshot restore, end to end (ADR-106).
//!
//! Drives the public gateway: an operator re-applies a manifest as a
//! three-way delta. The restore is two-phase and fail-closed: the whole
//! delta is validated before anything is applied; if any pinned revision's
//! content is unavailable (dropped by a compact), the restore aborts with
//! `SNAPSHOT_RESTORE_INCOMPLETE` naming the URIs and applies nothing
//! (INV-06 / INV-19). A successful restore produces a new commit with
//! `restored_from` set; a restore whose target state already matches is an
//! idempotent no-op. Exercises the five classes (positive, invalid,
//! authorization, cross-tenant, idempotency).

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

/// Restore a manifest by id and return the receipt.
fn restore(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, snapshot_id: &str) -> Value {
    ok(
        gateway,
        "system.snapshot_restore",
        ctx,
        json!({ "snapshot_id": snapshot_id }),
    )
}

/// The URIs in an outcome list, in order.
fn uris(list: &Value) -> Vec<String> {
    list.as_array()
        .expect("an outcome list is an array")
        .iter()
        .map(|e| e.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn restoring_the_current_head_is_a_noop() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1 is the current HEAD; the state already matches it.
    let m1 = commit(&gateway, &ctx, &[("a", "alpha"), ("b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // Restoring M1 to the same state is an idempotent no-op.
    let receipt = restore(&gateway, &ctx, id1);
    assert_eq!(receipt["outcome"]["no_op"], true);
    assert_eq!(receipt["outcome"]["manifest"], Value::Null);
    assert_eq!(
        uris(&receipt["outcome"]["rolled_back"]),
        Vec::<String>::new()
    );
    assert_eq!(uris(&receipt["outcome"]["reapplied"]), Vec::<String>::new());
    assert_eq!(
        uris(&receipt["outcome"]["tombstoned"]),
        Vec::<String>::new()
    );
}

#[test]
fn a_restore_applies_the_three_way_delta() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1: a and b are present.
    let m1 = commit(&gateway, &ctx, &[("a", "alpha"), ("b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // M2: a is mutated, b is tombstoned, c is added.
    let _m2 = ok(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({ "changes": [
            { "uri": "a", "content": "alpha-v2" },
            { "uri": "b", "content": null },
            { "uri": "c", "content": "gamma" },
        ] }),
    );

    // Restore M1: a rolls back, b is re-applied (revived), c is tombstoned.
    let receipt = restore(&gateway, &ctx, id1);
    let outcome = &receipt["outcome"];
    assert_eq!(outcome["no_op"], false);
    assert_eq!(uris(&outcome["rolled_back"]), vec!["a".to_string()]);
    assert_eq!(uris(&outcome["reapplied"]), vec!["b".to_string()]);
    assert_eq!(uris(&outcome["tombstoned"]), vec!["c".to_string()]);

    // A new commit is produced, pointing at the restored manifest.
    assert!(outcome["manifest"].is_object());
    assert_eq!(outcome["manifest"]["restored_from"].as_str().unwrap(), id1);
}

#[test]
fn a_restore_is_fail_closed_when_content_is_unavailable() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // M1 pins `a` at the content-addressed revision for "alpha".
    let m1 = commit(&gateway, &ctx, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();
    let rev_alpha = m1["manifest"]["base"]["a"]["revision_id"]
        .as_str()
        .unwrap()
        .to_string();

    // M2 moves `a` to a new revision and compacts (drops) `rev_alpha`'s
    // content.
    let _ = ok(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({
            "changes": [{ "uri": "a", "content": "alpha-v2" }],
            "compact": [rev_alpha],
        }),
    );

    // Restoring M1 needs `rev_alpha`'s content, which is unavailable:
    // the restore aborts before applying anything.
    let response = error(
        &gateway,
        "system.snapshot_restore",
        &ctx,
        json!({ "snapshot_id": id1 }),
    );
    assert_eq!(code(&response), "SNAPSHOT_RESTORE_INCOMPLETE");
    assert!(
        response["safe_message"].as_str().unwrap().contains("a"),
        "the message names the unavailable URI"
    );

    // Fail-closed: nothing was applied, so the state is still M2's;
    // restoring M2 is a no-op.
    let m2_id = ok(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({ "changes": [] }),
    );
    // An empty commit is a no-op returning the HEAD (M2).
    let head = m2_id["manifest"]["id"].as_str().unwrap();
    let noop = restore(&gateway, &ctx, head);
    assert_eq!(noop["outcome"]["no_op"], true, "the state is unchanged");
}

#[test]
fn restore_with_a_missing_manifest_is_not_found() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // A snapshot id that was never created: NOT_FOUND.
    let response = error(
        &gateway,
        "system.snapshot_restore",
        &ctx,
        json!({
            "snapshot_id": "0000000000000000000000000000000000000000000000000000000000000000"
        }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn restore_without_the_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_restore",
        &ctx,
        json!({ "snapshot_id": "m1" }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn a_manifest_is_not_resolvable_across_tenants() {
    // A manifest captured in one tenant is not resolvable in another.
    let gateway = system(&["system:snapshot"]);
    let ctx_a = ctx(TENANT, &["system:snapshot"]);
    let ctx_b = ctx("tenant-other", &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx_a, &[("a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap();

    // From the other tenant, the manifest id is not found.
    let response = error(
        &gateway,
        "system.snapshot_restore",
        &ctx_b,
        json!({ "snapshot_id": id1 }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}
