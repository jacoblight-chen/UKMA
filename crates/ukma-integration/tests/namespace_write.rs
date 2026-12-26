//! Phase 10 S10-S03 / G-103: writable `ukma://` namespace, end to end (ADR-080).
//!
//! Drives the public gateway: a `ukma://` resource is written, moved and
//! removed through `namespace.write` / `namespace.move` / `namespace.remove`,
//! exercising the five classes (positive, invalid schema, authorization,
//! version/CAS + idempotency, cross-scope) plus the ADR-080 scenario
//! (write → move → remove → not-found) and INV-12 (vector state kept in
//! lockstep with content state, a sync failure failing the op and rolling
//! back).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use storage_ports::{
    testing::InMemoryVector, EmbeddingProfile, Metric, PortResult, StorageError, VectorHit,
    VectorItem, VectorPort,
};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-ns";
const PROJECT: &str = "project-ns";
const PRINCIPAL: &str = "principal-ns";
/// The profile id the domain embeds namespace vectors under.
const PROFILE: &str = "namespace";
/// The scopes a caller needs, plus a read scope for the negative cases.
const ALL_SCOPES: &[&str] = &["namespace:write", "memory:read", "memory:write"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str], key: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-ns".into(),
        trace_id: "trace-ns".into(),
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

fn full_ctx(key: Option<&str>) -> RequestContext {
    context(TENANT, ALL_SCOPES, key)
}

fn foreign_ctx() -> RequestContext {
    context("tenant-other", ALL_SCOPES, None)
}

/// Build a gateway over the namespace ops, granting the resolver `scopes` and
/// attaching `vector` (when `Some`) to the memory service.
fn gateway(scopes: &[&str], vector: Option<Arc<dyn VectorPort>>) -> ukma_mcp::Gateway {
    let mut memory = MemoryService::new();
    if let Some(vector) = vector {
        memory = memory.with_vector(vector);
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
        memory: Arc::new(memory),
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
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Dispatch one operation. A derived idempotency key is filled when the context
/// has none, so unrelated calls never collide. The domain reads the request
/// payload's `expected_etag` (not the context), so the context's is left `None`.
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
    // The gateway requires `expected_etag` to be present on these operations;
    // the domain's per-resource CAS reads the request payload's `expected_etag`
    // (a distinct field), so a placeholder here is honest.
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

fn ref_input(path: &str, domain: &str, entity_id: &str) -> Value {
    json!({ "path": path, "domain": domain, "entity_id": entity_id })
}

fn write_input(path: &str, domain: &str, entity_id: &str, content_ref: &str) -> Value {
    json!({ "resource": ref_input(path, domain, entity_id), "content_ref": content_ref })
}

/// List the vector ids stored under `PROFILE` for `ctx` (a zero query returns
/// every vector; the scores are irrelevant).
fn search_ids(vector: &InMemoryVector, ctx: &RequestContext) -> Vec<String> {
    let hits = vector
        .search(&ctx.scope, PROFILE, &[0.0f32; 8], 10_000, None)
        .expect("the profile is declared by the domain");
    hits.into_iter().map(|hit| hit.id).collect()
}

// A vector port that fails a chosen operation, to prove a sync failure fails
// the namespace op and rolls back (ADR-080 INV-12).
struct FlakyVector {
    fail_upsert: bool,
    fail_delete: bool,
}

impl VectorPort for FlakyVector {
    fn declare_profile(&self, _scope: &ScopeRef, _profile: &EmbeddingProfile) -> PortResult<()> {
        Ok(())
    }

    fn profile(&self, _scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        Ok(Some(EmbeddingProfile {
            profile_id: profile_id.to_string(),
            model_id: "namespace-embed".to_string(),
            model_revision: "v1".to_string(),
            dimension: 8,
            metric: Metric::Cosine,
            normalization: "l2".to_string(),
        }))
    }

    fn upsert(
        &self,
        _scope: &ScopeRef,
        _profile_id: &str,
        _items: &[VectorItem],
    ) -> PortResult<()> {
        if self.fail_upsert {
            Err(StorageError::Internal("vector upsert fails".into()))
        } else {
            Ok(())
        }
    }

    fn delete(&self, _scope: &ScopeRef, _profile_id: &str, _id: &str) -> PortResult<()> {
        if self.fail_delete {
            Err(StorageError::Internal("vector delete fails".into()))
        } else {
            Ok(())
        }
    }

    fn search(
        &self,
        _scope: &ScopeRef,
        _profile_id: &str,
        _query: &[f32],
        _k: usize,
        _filter: Option<&std::collections::BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------------------
// 1. positive
// ---------------------------------------------------------------------------

#[test]
fn positive_write_then_cas_update() {
    let gateway = gateway(ALL_SCOPES, None);
    let path = "ukma://t/p/memory/ent-1";
    let first = ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(path, "memory", "ent-1", "artifact:1"),
    );
    let etag1 = first["etag"]
        .as_str()
        .expect("a write returns an etag")
        .to_string();
    assert!(!etag1.is_empty());

    // Update with the CAS precondition: the etag advances.
    let update = ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        json!({
            "resource": ref_input(path, "memory", "ent-1"),
            "content_ref": "artifact:2",
            "expected_etag": etag1,
        }),
    );
    let etag2 = update["etag"].as_str().unwrap().to_string();
    assert_ne!(etag1, etag2, "an update must produce a new etag");
}

// ---------------------------------------------------------------------------
// 2. invalid schema / the read-only code domain
// ---------------------------------------------------------------------------

#[test]
fn negative_the_code_domain_is_read_only() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input("ukma://t/p/code/ent", "code", "ent", "artifact:1"),
    );
    assert_eq!(
        code(&response),
        "NAMESPACE_PATH_RO",
        "a write to the code domain must be NAMESPACE_PATH_RO, got {response}"
    );
}

#[test]
fn negative_a_non_writable_domain_is_rejected() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input("ukma://t/p/kernel/ent", "kernel", "ent", "artifact:1"),
    );
    // The writable-domain set (ADR-080) is domain policy, not a wire
    // constraint, so the rejection is `INVALID_ARGUMENT`.
    assert_eq!(
        code(&response),
        "INVALID_ARGUMENT",
        "a non-writable domain must be rejected, got {response}"
    );
}

#[test]
fn negative_an_empty_content_ref_is_rejected() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input("ukma://t/p/memory/ent", "memory", "ent", "  "),
    );
    // Blank-string validation is domain policy (no wire constraint on
    // `content_ref`), so the rejection is `INVALID_ARGUMENT`.
    assert_eq!(code(&response), "INVALID_ARGUMENT");
}

// ---------------------------------------------------------------------------
// 3. authorization
// ---------------------------------------------------------------------------

#[test]
fn authorization_without_the_scope_is_forbidden() {
    // The resolver grants only a read scope, so the namespace write is refused.
    let gateway = gateway(&["memory:read"], None);
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input("ukma://t/p/memory/ent", "memory", "ent", "artifact:1"),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

// ---------------------------------------------------------------------------
// 4. version: CAS + idempotency
// ---------------------------------------------------------------------------

#[test]
fn version_a_cas_mismatch_is_reported() {
    let gateway = gateway(ALL_SCOPES, None);
    let path = "ukma://t/p/memory/ent-cas";
    let first = ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(path, "memory", "ent-cas", "artifact:1"),
    );
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        json!({
            "resource": ref_input(path, "memory", "ent-cas"),
            "content_ref": "artifact:2",
            "expected_etag": "etag:stale",
        }),
    );
    assert_eq!(code(&response), "ETAG_MISMATCH");
    let _ = first;
}

#[test]
fn version_an_idempotent_replay_replays_and_a_conflict_is_reported() {
    let gateway = gateway(ALL_SCOPES, None);
    let path = "ukma://t/p/memory/ent-idem";
    let request = write_input(path, "memory", "ent-idem", "artifact:1");
    let first = ok(
        &gateway,
        "namespace.write",
        &full_ctx(Some("key-1")),
        request.clone(),
    );
    let etag1 = first["etag"].as_str().unwrap().to_string();

    // Replay: same key + same request → the stored receipt, marked as a replay.
    let replay = ok(
        &gateway,
        "namespace.write",
        &full_ctx(Some("key-1")),
        request.clone(),
    );
    assert_eq!(
        replay["etag"], first["etag"],
        "a replay must return the same etag"
    );
    assert_eq!(
        replay["idempotent_replay"],
        Value::from(true),
        "a replay must be flagged"
    );

    // Conflict: same key + a different request.
    let conflict = error(
        &gateway,
        "namespace.write",
        &full_ctx(Some("key-1")),
        json!({
            "resource": ref_input(path, "memory", "ent-idem"),
            "content_ref": "artifact-OTHER",
        }),
    );
    assert_eq!(code(&conflict), "IDEMPOTENCY_CONFLICT");
    let _ = etag1;
}

// ---------------------------------------------------------------------------
// 5. cross-scope / not found
// ---------------------------------------------------------------------------

#[test]
fn cross_scope_a_foreign_tenant_cannot_touch_the_resource() {
    let gateway = gateway(ALL_SCOPES, None);
    let path = "ukma://t/p/memory/ent-x";
    ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(path, "memory", "ent-x", "artifact:1"),
    );
    // A foreign tenant's move of the path: the resource is keyed by tenant and
    // not visible across tenants → the move's source does not exist for the
    // foreign tenant (`NOT_FOUND`, declared for the move op).
    let response = error(
        &gateway,
        "namespace.move",
        &foreign_ctx(),
        json!({
            "source": ref_input(path, "memory", "ent-x"),
            "target": ref_input("ukma://t/p/memory/ent-x2", "memory", "ent-x"),
        }),
    );
    assert_eq!(code(&response), "NOT_FOUND", "got {response}");
}

#[test]
fn remove_of_an_unknown_path_reports_already_deleted() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input("ukma://t/p/memory/ghost", "memory", "ghost") }),
    );
    // A remove of a path that was never written reports the declared
    // `ALREADY_DELETED` surface (the remove op declares `ALREADY_DELETED`,
    // not `NOT_FOUND`): for delete purposes the resource is already gone.
    assert_eq!(code(&response), "ALREADY_DELETED", "got {response}");
}

// ---------------------------------------------------------------------------
// e2e: write → move → remove → not-found (ADR-080 §3)
// ---------------------------------------------------------------------------

#[test]
fn e2e_write_move_remove_not_found() {
    let gateway = gateway(ALL_SCOPES, None);
    let a = "ukma://t/p/memory/chain";
    let b = "ukma://t/p/document/chain";

    // Write.
    ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(a, "memory", "chain", "artifact:1"),
    );
    // Move (requires the source to exist).
    ok(
        &gateway,
        "namespace.move",
        &full_ctx(None),
        json!({
            "source": ref_input(a, "memory", "chain"),
            "target": ref_input(b, "document", "chain"),
        }),
    );
    // The source is gone.
    let source_gone = error(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input(a, "memory", "chain") }),
    );
    assert_eq!(
        code(&source_gone),
        "ALREADY_DELETED",
        "the source must be gone after a move; got {source_gone}"
    );
    // The target exists: remove it.
    ok(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input(b, "document", "chain") }),
    );
    // And it is gone.
    let gone = error(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input(b, "document", "chain") }),
    );
    assert_eq!(
        code(&gone),
        "ALREADY_DELETED",
        "the resource must be gone after a remove; got {gone}"
    );
}

// ---------------------------------------------------------------------------
// INV-12: vector state in lockstep with content state
// ---------------------------------------------------------------------------

#[test]
fn inv12_vector_state_tracks_write_move_remove() {
    let vector = Arc::new(InMemoryVector::new());
    let gateway = gateway(ALL_SCOPES, Some(vector.clone() as Arc<dyn VectorPort>));
    let ctx = full_ctx(None);
    let a = "ukma://t/p/memory/v1";
    let b = "ukma://t/p/document/v1";

    // Write: one vector under the path.
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(a, "memory", "v1", "artifact:1"),
    );
    let ids = search_ids(&vector, &ctx);
    assert_eq!(
        ids,
        vec![a.to_string()],
        "a write must embed one vector under the path"
    );

    // Move: the source vector is replaced by the target vector (uri updated).
    ok(
        &gateway,
        "namespace.move",
        &ctx,
        json!({
            "source": ref_input(a, "memory", "v1"),
            "target": ref_input(b, "document", "v1"),
        }),
    );
    let ids = search_ids(&vector, &ctx);
    assert_eq!(
        ids,
        vec![b.to_string()],
        "a move must move the vector to the target path"
    );

    // Remove: the vector is deleted.
    ok(
        &gateway,
        "namespace.remove",
        &ctx,
        json!({ "resource": ref_input(b, "document", "v1") }),
    );
    let ids = search_ids(&vector, &ctx);
    assert_eq!(ids, Vec::<String>::new(), "a remove must delete the vector");
}

#[test]
fn inv12_a_failed_embed_fails_the_write_and_rolls_back() {
    let vector = Arc::new(FlakyVector {
        fail_upsert: true,
        fail_delete: false,
    });
    let gateway = gateway(ALL_SCOPES, Some(vector as Arc<dyn VectorPort>));
    let path = "ukma://t/p/memory/rollback";
    // The embed fails, so the write fails and the resource is not created.
    let response = error(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(path, "memory", "rollback", "artifact:1"),
    );
    assert!(
        !code(&response).is_empty(),
        "a failed embed must fail the write, got {response}"
    );
    // The resource was not created.
    let gone = error(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input(path, "memory", "rollback") }),
    );
    assert_eq!(
        code(&gone),
        "ALREADY_DELETED",
        "a rolled-back write must not leave a resource"
    );
}

#[test]
fn inv12_a_failed_delete_fails_the_remove_and_rolls_back() {
    let vector = Arc::new(FlakyVector {
        fail_upsert: false,
        fail_delete: true,
    });
    let gateway = gateway(ALL_SCOPES, Some(vector as Arc<dyn VectorPort>));
    let path = "ukma://t/p/memory/rollback-rm";
    // Write succeeds (upsert is fine).
    let written = ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        write_input(path, "memory", "rollback-rm", "artifact:1"),
    );
    let etag = written["etag"].as_str().unwrap().to_string();
    // The remove fails (delete fails) and rolls back: the resource stays.
    let failed = error(
        &gateway,
        "namespace.remove",
        &full_ctx(None),
        json!({ "resource": ref_input(path, "memory", "rollback-rm") }),
    );
    assert!(
        !code(&failed).is_empty(),
        "a failed delete must fail the remove, got {failed}"
    );
    // The resource is still there: a CAS write with its etag succeeds.
    let still_there = ok(
        &gateway,
        "namespace.write",
        &full_ctx(None),
        json!({
            "resource": ref_input(path, "memory", "rollback-rm"),
            "content_ref": "artifact:2",
            "expected_etag": etag,
        }),
    );
    assert!(
        still_there["etag"].as_str().is_some(),
        "a rolled-back remove must leave the resource in place"
    );
}
