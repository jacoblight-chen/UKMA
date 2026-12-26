//! Phase 12 S05 / G-205: snapshot commit, end to end (ADR-105).
//!
//! Drives the public gateway: an operator commits entity changes to the
//! content-addressed, append-only snapshot catalog. Exercises the five
//! classes (positive, invalid, authorization, idempotency, cross-tenant)
//! plus the ADR-105 invariants: a manifest is an immutable, content
//! addressed record pointing at revisions (not payload copies); the parent
//! is the HEAD before the commit; a re-commit of the same revision graph
//! is a no-op that returns the existing manifest id; and commit is
//! `system:snapshot`-gated (deny by default).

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

#[test]
fn a_commit_captures_an_immutable_manifest() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let receipt = commit(&gateway, &ctx, &[("doc:a", "alpha"), ("doc:b", "beta")]);

    // The commit is created, and both changes are applied.
    assert_eq!(receipt["created"], true, "the first commit is created");
    assert_eq!(receipt["applied"], 2, "both changes are applied");

    // The manifest is a content-addressed, immutable record.
    let manifest = &receipt["manifest"];
    let id = manifest["id"].as_str().expect("manifest id").to_string();
    assert_eq!(id.len(), 64, "the id is a sha256 hex digest");
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "the id is hex");
    assert!(manifest["created_at"].is_string(), "created_at is stamped");
    assert_eq!(
        manifest["parent_id"],
        Value::Null,
        "the first commit has no parent"
    );
    assert_eq!(manifest["ignore_rules_version"], 0);
    assert_eq!(manifest["restored_from"], Value::Null);

    // The base points at revisions, not payload copies.
    let base = &manifest["base"];
    assert_eq!(base["doc:a"]["present"], true);
    assert_eq!(base["doc:b"]["present"], true);
    assert_eq!(
        base["doc:a"]["revision_id"].as_str().unwrap().len(),
        64,
        "revision ids are content-addressed"
    );
    // The payload is not copied into the manifest (only the revision id).
    assert!(
        base["doc:a"].get("content").is_none(),
        "no payload copy in the base"
    );
}

#[test]
fn a_second_commit_advances_the_parent() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("doc:a", "alpha"), ("doc:b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();

    // A second commit mutates `a` (a new revision) and leaves `b`.
    let m2 = commit(&gateway, &ctx, &[("doc:a", "alpha-v2")]);
    assert_eq!(m2["created"], true);

    // Append-only: the parent is the HEAD before this commit.
    let id2 = m2["manifest"]["id"].as_str().unwrap().to_string();
    assert_ne!(id1, id2, "each commit is a distinct record");
    assert_eq!(
        m2["manifest"]["parent_id"].as_str().unwrap(),
        id1,
        "the parent is the previous HEAD"
    );

    // `a` moved to a new revision; `b` is unchanged.
    let base2 = &m2["manifest"]["base"];
    assert_ne!(
        base2["doc:a"]["revision_id"], m1["manifest"]["base"]["doc:a"]["revision_id"],
        "a's revision changed"
    );
    assert_eq!(
        base2["doc:b"]["revision_id"], m1["manifest"]["base"]["doc:b"]["revision_id"],
        "b's revision is unchanged"
    );
}

#[test]
fn a_recommit_of_the_same_graph_is_a_noop() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // Commit the graph once, then re-commit the exact same graph.
    let m1 = commit(&gateway, &ctx, &[("doc:a", "alpha"), ("doc:b", "beta")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();

    // Re-committing the same revision graph is a no-op (ADR-105): it
    // returns the existing HEAD manifest and creates nothing.
    let again = commit(&gateway, &ctx, &[("doc:a", "alpha"), ("doc:b", "beta")]);
    assert_eq!(again["created"], false, "the re-commit is a no-op");
    assert_eq!(
        again["manifest"]["id"].as_str().unwrap(),
        id1,
        "the re-commit returns the existing manifest id"
    );
    // The HEAD is unchanged: the base still points at the original revisions.
    assert_eq!(
        again["manifest"]["base"]["doc:a"]["revision_id"],
        m1["manifest"]["base"]["doc:a"]["revision_id"]
    );
}

#[test]
fn an_empty_commit_after_a_change_is_a_noop() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    let m1 = commit(&gateway, &ctx, &[("doc:a", "alpha")]);
    let id1 = m1["manifest"]["id"].as_str().unwrap().to_string();

    // A commit with no changes leaves the graph intact: a no-op.
    let no_op = ok(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({ "changes": [] }),
    );
    assert_eq!(no_op["created"], false, "an empty commit is a no-op");
    assert_eq!(
        no_op["manifest"]["id"].as_str().unwrap(),
        id1,
        "the empty commit returns the existing manifest id"
    );
}

#[test]
fn commit_without_the_scope_is_forbidden() {
    // The resolver does not grant `system:snapshot`: deny by default.
    let gateway = system(&["memory:read"]);
    let ctx = ctx(TENANT, &["memory:read"]);

    let response = error(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({ "changes": [{ "uri": "doc:a", "content": "alpha" }] }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn commit_with_a_missing_uri_is_invalid_schema() {
    let gateway = system(&["system:snapshot"]);
    let ctx = ctx(TENANT, &["system:snapshot"]);

    // A change without the required `uri` fails to decode.
    let response = error(
        &gateway,
        "system.snapshot_commit",
        &ctx,
        json!({ "changes": [{ "content": "alpha" }] }),
    );
    assert_eq!(code(&response), "INVALID_SCHEMA");
}

#[test]
fn a_commit_is_scoped_to_its_tenant() {
    // Two tenants: the snapshot state is keyed by tenant + project, so a
    // commit in one tenant does not seed the other.
    let gateway = system(&["system:snapshot"]);
    let ctx_a = ctx(TENANT, &["system:snapshot"]);
    let ctx_b = ctx("tenant-other", &["system:snapshot"]);

    // Tenant A commits; tenant B has not committed yet.
    let _ = commit(&gateway, &ctx_a, &[("doc:a", "alpha")]);

    // From the other tenant, the first commit is a fresh commit: its
    // parent is null (no prior HEAD in that tenant) and it is created.
    let m2 = commit(&gateway, &ctx_b, &[("doc:a", "alpha")]);
    assert_eq!(m2["created"], true, "the other tenant starts fresh");
    assert_eq!(m2["manifest"]["parent_id"], Value::Null);

    // A second commit from tenant B now has a parent (its own HEAD),
    // proving the chain is independent of tenant A.
    let m3 = commit(&gateway, &ctx_b, &[("doc:a", "alpha-v2")]);
    assert_eq!(
        m3["manifest"]["parent_id"].as_str().unwrap(),
        m2["manifest"]["id"].as_str().unwrap(),
        "tenant B's chain is self-contained"
    );
}
