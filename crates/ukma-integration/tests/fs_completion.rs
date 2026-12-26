//! Phase 12 S12-S10 / G-210: FS completion (ADR-109) — `namespace.copy`,
//! `namespace.mkdir`, `namespace.set_attrs`, `namespace.get_attrs`.
//!
//! Drives the public gateway: a subtree is copied, an explicit directory is
//! created, and resource attributes are set and read, exercising the five
//! classes (positive, validation, authorization, version/CAS + idempotency,
//! cross-scope/not-found) plus the ADR-109 scenario (write → copy →
//! independent trees → mkdir → stat → attrs) and INV-12 (a copy's vector
//! sync failure fails the op and rolls the vector side back).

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

const TENANT: &str = "tenant-fs";
const PROJECT: &str = "project-fs";
const PRINCIPAL: &str = "principal-fs";
/// The profile id the domain embeds namespace vectors under.
const PROFILE: &str = "namespace";
/// The scopes a caller needs, plus a read scope for the negative cases.
const ALL_SCOPES: &[&str] = &["namespace:write", "memory:read", "memory:write"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str], key: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-fs".into(),
        trace_id: "trace-fs".into(),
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
/// attaching `vector` (when `Some`) to a fresh memory service.
fn gateway(scopes: &[&str], vector: Option<Arc<dyn VectorPort>>) -> ukma_mcp::Gateway {
    let mut memory = MemoryService::new();
    if let Some(vector) = vector {
        memory = memory.with_vector(vector);
    }
    gateway_on(scopes, Arc::new(memory))
}

/// Build a gateway over a given memory service (so two gateways with
/// different grants can share one state).
fn gateway_on(scopes: &[&str], memory: Arc<MemoryService>) -> ukma_mcp::Gateway {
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

/// Write the root and one child of a subtree (two nodes under the root path).
fn write_subtree(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, root: &str, root_entity: &str) {
    ok(
        gateway,
        "namespace.write",
        ctx,
        write_input(root, "memory", root_entity, "artifact:1"),
    );
    ok(
        gateway,
        "namespace.write",
        ctx,
        write_input(
            &format!("{root}/kid"),
            "memory",
            &format!("{root_entity}/kid"),
            "artifact:2",
        ),
    );
}

/// List the vector ids stored under `PROFILE` for `ctx` (a zero query returns
/// every vector; the scores are irrelevant).
fn search_ids(vector: &InMemoryVector, ctx: &RequestContext) -> Vec<String> {
    let hits = vector
        .search(&ctx.scope, PROFILE, &[0.0f32; 8], 10_000, None)
        .expect("the profile is declared by the domain");
    let mut ids: Vec<String> = hits.into_iter().map(|hit| hit.id).collect();
    ids.sort();
    ids
}

// A vector port that fails a chosen operation (toggleable, so the same port
// can serve a write and then fail a later sync — ADR-080 INV-12).
struct FlakyVector {
    fail_upsert: std::sync::atomic::AtomicBool,
    fail_delete: std::sync::atomic::AtomicBool,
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
        if self.fail_upsert.load(std::sync::atomic::Ordering::SeqCst) {
            Err(StorageError::Internal("vector upsert fails".into()))
        } else {
            Ok(())
        }
    }

    fn delete(&self, _scope: &ScopeRef, _profile_id: &str, _id: &str) -> PortResult<()> {
        if self.fail_delete.load(std::sync::atomic::Ordering::SeqCst) {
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
fn positive_copy_of_a_subtree_copies_every_node() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/tree";
    let target = "ukma://t/p/memory/tree-copy";
    write_subtree(&gateway, &ctx, root, "tree");

    let receipt = ok(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({ "source": ref_input(root, "memory", "tree"), "target": ref_input(target, "memory", "tree-copy") }),
    );
    assert_eq!(
        receipt["copied"], 2,
        "the subtree has two nodes, got {receipt}"
    );
    assert!(
        receipt["target_etag"].is_string(),
        "the target root exists, got {receipt}"
    );

    // The copied nodes are visible (the root and the child under it).
    let root_attrs = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(target, "memory", "tree-copy") }),
    );
    assert_eq!(
        root_attrs["etag"], receipt["target_etag"],
        "the target root's etag is the receipt's"
    );
    let child = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(&format!("{target}/kid"), "memory", "tree-copy/kid") }),
    );
    assert!(
        child["etag"].as_str().is_some(),
        "the copied child is visible, got {child}"
    );
}

#[test]
fn positive_a_copied_subtree_is_independent_of_the_source() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/tree2";
    let target = "ukma://t/p/memory/tree2-copy";
    write_subtree(&gateway, &ctx, root, "tree2");

    let written = ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(root, "memory", "tree2", "artifact:1"),
    );
    let source_etag = written["etag"].as_str().unwrap().to_string();
    let receipt = ok(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({ "source": ref_input(root, "memory", "tree2"), "target": ref_input(target, "memory", "tree2-copy") }),
    );
    let target_etag = receipt["target_etag"].as_str().unwrap().to_string();
    assert_ne!(
        source_etag, target_etag,
        "the trees carry independent revisions"
    );

    // Mutate the source root: the target root is untouched.
    let _ = ok(
        &gateway,
        "namespace.write",
        &ctx,
        json!({
            "resource": ref_input(root, "memory", "tree2"),
            "content_ref": "artifact:2",
            "expected_etag": source_etag,
        }),
    );
    let after = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(target, "memory", "tree2-copy") }),
    );
    assert_eq!(
        after["etag"], target_etag,
        "a source mutation must not move the copied tree, got {after}"
    );
}

#[test]
fn positive_a_recopy_is_an_idempotent_replay() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/tree3";
    let target = "ukma://t/p/memory/tree3-copy";
    write_subtree(&gateway, &ctx, root, "tree3");
    let request = json!({ "source": ref_input(root, "memory", "tree3"), "target": ref_input(target, "memory", "tree3-copy") });

    let ctx = full_ctx(Some("key-copy"));
    let first = ok(&gateway, "namespace.copy", &ctx, request.clone());
    // Replay: same key + same request → recomputed from the committed target.
    let replay = ok(&gateway, "namespace.copy", &ctx, request.clone());
    let _ = first;
    assert_eq!(
        replay["idempotent_replay"],
        Value::from(true),
        "a replay must be flagged, got {replay}"
    );
    assert_eq!(
        replay["copied"], 2,
        "the replay recomputes the committed subtree, got {replay}"
    );
}

#[test]
fn positive_mkdir_creates_a_stat_able_directory() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/dir-1";

    let receipt = ok(
        &gateway,
        "namespace.mkdir",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "dir-1") }),
    );
    assert!(
        receipt["etag"].as_str().is_some(),
        "a mkdir mints an etag, got {receipt}"
    );
    // An empty directory is stat-able: its metadata is readable.
    let attrs = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "dir-1") }),
    );
    assert_eq!(
        attrs["etag"], receipt["etag"],
        "a directory's etag is readable, got {attrs}"
    );
    assert_eq!(attrs["attr_count"], 0, "a fresh directory has no attrs");
}

#[test]
fn positive_a_recreate_of_a_collection_is_a_no_op() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/dir-2";
    let first = ok(
        &gateway,
        "namespace.mkdir",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "dir-2") }),
    );
    let etag = first["etag"].as_str().unwrap().to_string();
    // A re-MKCOL (a fresh key): the node is a collection → no-op, idempotent.
    let again = ok(
        &gateway,
        "namespace.mkdir",
        &full_ctx(None),
        json!({ "resource": ref_input(path, "memory", "dir-2") }),
    );
    assert_eq!(
        again["idempotent_replay"],
        Value::from(true),
        "a re-create of a collection is a no-op, got {again}"
    );
    assert_eq!(
        again["etag"], etag,
        "the no-op leaves the etag, got {again}"
    );
}

#[test]
fn positive_set_attrs_then_get_attrs_and_a_no_op() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/attr-1";
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "attr-1", "artifact:1"),
    );

    let set = ok(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(path, "memory", "attr-1"),
            "attrs": { "team": "search" },
        }),
    );
    assert_eq!(
        set["changed"],
        Value::from(true),
        "a new set changes, got {set}"
    );
    assert_eq!(set["attr_count"], 1, "one attribute is stored, got {set}");
    let etag = set["etag"].as_str().unwrap().to_string();

    // The read projection agrees.
    let got = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "attr-1") }),
    );
    assert_eq!(
        got["attrs"]["team"], "search",
        "the read returns the set, got {got}"
    );
    assert_eq!(got["attr_count"], 1, "the count matches, got {got}");
    assert_eq!(got["etag"], etag, "the read agrees on the etag, got {got}");

    // A write of the same set is a no-op (the etag is untouched).
    let noop = ok(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(path, "memory", "attr-1"),
            "attrs": { "team": "search" },
        }),
    );
    assert_eq!(
        noop["changed"],
        Value::from(false),
        "a write of the same set is a no-op, got {noop}"
    );
    assert_eq!(noop["etag"], etag, "the no-op leaves the etag, got {noop}");
}

// ---------------------------------------------------------------------------
// 2. validation
// ---------------------------------------------------------------------------

#[test]
fn negative_copy_refuses_a_target_under_the_source() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.copy",
        &full_ctx(None),
        json!({
            "source": ref_input("ukma://t/p/memory/tree", "memory", "tree"),
            "target": ref_input("ukma://t/p/memory/tree/sub", "memory", "tree/sub"),
        }),
    );
    assert_eq!(
        code(&response),
        "INVALID_ARGUMENT",
        "a target inside the source subtree is an invalid argument, got {response}"
    );
}

#[test]
fn negative_copy_refuses_the_same_path() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.copy",
        &full_ctx(None),
        json!({
            "source": ref_input("ukma://t/p/memory/tree", "memory", "tree"),
            "target": ref_input("ukma://t/p/memory/tree", "memory", "tree"),
        }),
    );
    assert_eq!(
        code(&response),
        "INVALID_ARGUMENT",
        "a target equal to the source is an invalid argument, got {response}"
    );
}

#[test]
fn negative_copy_of_the_code_domain_is_read_only() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.copy",
        &full_ctx(None),
        json!({
            "source": ref_input("ukma://t/p/code/tree", "code", "tree"),
            "target": ref_input("ukma://t/p/memory/tree", "memory", "tree"),
        }),
    );
    assert_eq!(
        code(&response),
        "NAMESPACE_PATH_RO",
        "a copy of the code domain is read-only, got {response}"
    );
}

#[test]
fn negative_mkdir_on_a_non_collection_is_a_state_conflict() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/file-1";
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "file-1", "artifact:1"),
    );
    let response = error(
        &gateway,
        "namespace.mkdir",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "file-1") }),
    );
    assert_eq!(
        code(&response),
        "LINK_STATE_CONFLICT",
        "a non-collection cannot become a directory, got {response}"
    );
}

#[test]
fn negative_set_attrs_refuses_the_reserved_prefix() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/attr-2";
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "attr-2", "artifact:1"),
    );
    let response = error(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(path, "memory", "attr-2"),
            "attrs": { "ukma.team": "deployment" },
        }),
    );
    assert_eq!(
        code(&response),
        "INVALID_SCHEMA",
        "the reserved prefix is a schema violation, got {response}"
    );
}

#[test]
fn negative_set_attrs_refuses_an_oversized_value() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/attr-3";
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "attr-3", "artifact:1"),
    );
    let response = error(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(path, "memory", "attr-3"),
            "attrs": { "blob": "x".repeat(4 * 1024 + 1) },
        }),
    );
    assert_eq!(
        code(&response),
        "RESOURCE_LIMIT",
        "a value above 4 KiB is a named limit, got {response}"
    );
}

// ---------------------------------------------------------------------------
// 3. authorization
// ---------------------------------------------------------------------------

#[test]
fn authorization_the_write_ops_are_refused_without_the_write_scope() {
    // The resolver grants only a read scope: the three write ops are refused.
    let gateway = gateway(&["memory:read"], None);
    let response = error(
        &gateway,
        "namespace.copy",
        &full_ctx(None),
        json!({
            "source": ref_input("ukma://t/p/memory/tree", "memory", "tree"),
            "target": ref_input("ukma://t/p/memory/tree-copy", "memory", "tree-copy"),
        }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
    let response = error(
        &gateway,
        "namespace.mkdir",
        &full_ctx(None),
        json!({ "resource": ref_input("ukma://t/p/memory/dir", "memory", "dir") }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
    let response = error(
        &gateway,
        "namespace.set_attrs",
        &full_ctx(None),
        json!({
            "resource": ref_input("ukma://t/p/memory/attr", "memory", "attr"),
            "attrs": {},
        }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn authorization_get_attrs_is_admitted_with_the_read_scope() {
    // One memory service, two gateways: the writer, and a read-only caller.
    let memory = Arc::new(MemoryService::new());
    let writer = gateway_on(ALL_SCOPES, memory.clone());
    let reader = gateway_on(&["memory:read"], memory);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/attr-4";
    ok(
        &writer,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "attr-4", "artifact:1"),
    );
    let got = ok(
        &reader,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(path, "memory", "attr-4") }),
    );
    assert!(
        got["etag"].as_str().is_some(),
        "a `memory:read` caller can read attrs, got {got}"
    );
}

#[test]
fn authorization_get_attrs_is_refused_without_the_read_scope() {
    let gateway = gateway(&["namespace:write"], None);
    let response = error(
        &gateway,
        "namespace.get_attrs",
        &full_ctx(None),
        json!({ "resource": ref_input("ukma://t/p/memory/attr", "memory", "attr") }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

// ---------------------------------------------------------------------------
// 4. CAS + idempotency
// ---------------------------------------------------------------------------

#[test]
fn version_a_stale_cas_precondition_on_a_copy_is_reported() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/tree-cas";
    write_subtree(&gateway, &ctx, root, "tree-cas");
    let response = error(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({
            "source": ref_input(root, "memory", "tree-cas"),
            "target": ref_input("ukma://t/p/memory/tree-cas-copy", "memory", "tree-cas-copy"),
            "expected_etag": "etag:stale",
        }),
    );
    assert_eq!(
        code(&response),
        "ETAG_MISMATCH",
        "a stale precondition against the source root is a CAS mismatch, got {response}"
    );
}

#[test]
fn version_an_idempotent_replay_of_a_mkdir_replays_and_a_conflict_is_reported() {
    let gateway = gateway(ALL_SCOPES, None);
    let path = "ukma://t/p/memory/dir-3";
    let request = json!({ "resource": ref_input(path, "memory", "dir-3") });
    let first = ok(
        &gateway,
        "namespace.mkdir",
        &full_ctx(Some("key-dir")),
        request.clone(),
    );
    let etag = first["etag"].as_str().unwrap().to_string();

    // Replay: same key + same request → the stored node, marked as a replay.
    let replay = ok(
        &gateway,
        "namespace.mkdir",
        &full_ctx(Some("key-dir")),
        request.clone(),
    );
    assert_eq!(
        replay["etag"], etag,
        "a replay must return the same etag, got {replay}"
    );
    assert_eq!(
        replay["idempotent_replay"],
        Value::from(true),
        "a replay must be flagged, got {replay}"
    );

    // Conflict: same key + a different request.
    let conflict = error(
        &gateway,
        "namespace.mkdir",
        &full_ctx(Some("key-dir")),
        json!({ "resource": ref_input("ukma://t/p/memory/dir-OTHER", "memory", "dir-OTHER") }),
    );
    assert_eq!(
        code(&conflict),
        "IDEMPOTENCY_CONFLICT",
        "a same-key different request is a conflict, got {conflict}"
    );
}

// ---------------------------------------------------------------------------
// 5. not-found / cross-scope
// ---------------------------------------------------------------------------

#[test]
fn not_found_copy_of_an_absent_subtree_is_named_absence() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.copy",
        &full_ctx(None),
        json!({
            "source": ref_input("ukma://t/p/memory/ghost", "memory", "ghost"),
            "target": ref_input("ukma://t/p/memory/ghost-copy", "memory", "ghost-copy"),
        }),
    );
    assert_eq!(
        code(&response),
        "NOT_FOUND",
        "an absent subtree is a named absence, got {response}"
    );
}

#[test]
fn not_found_set_attrs_of_an_unknown_resource_is_named_absence() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.set_attrs",
        &full_ctx(None),
        json!({
            "resource": ref_input("ukma://t/p/memory/ghost", "memory", "ghost"),
            "attrs": { "team": "search" },
        }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn not_found_get_attrs_of_an_unknown_resource_is_named_absence() {
    let gateway = gateway(ALL_SCOPES, None);
    let response = error(
        &gateway,
        "namespace.get_attrs",
        &full_ctx(None),
        json!({ "resource": ref_input("ukma://t/p/memory/ghost", "memory", "ghost") }),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn cross_scope_a_foreign_tenant_cannot_read_attrs() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let path = "ukma://t/p/memory/secret";
    ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(path, "memory", "secret", "artifact:1"),
    );
    // A foreign tenant's read: the resource is not in their namespace →
    // `NOT_FOUND` (existence is never leaked — never a `FORBIDDEN`).
    let response = error(
        &gateway,
        "namespace.get_attrs",
        &foreign_ctx(),
        json!({ "resource": ref_input(path, "memory", "secret") }),
    );
    assert_eq!(
        code(&response),
        "NOT_FOUND",
        "existence is never leaked past the envelope, got {response}"
    );
}

#[test]
fn cross_scope_a_foreign_tenant_cannot_copy_the_subtree() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/tree-x";
    write_subtree(&gateway, &ctx, root, "tree-x");
    // A foreign tenant's copy: the subtree is empty for them → `NOT_FOUND`
    // (the op never partially copies, and existence is never leaked).
    let response = error(
        &gateway,
        "namespace.copy",
        &foreign_ctx(),
        json!({
            "source": ref_input(root, "memory", "tree-x"),
            "target": ref_input("ukma://t/p/memory/tree-x-copy", "memory", "tree-x-copy"),
        }),
    );
    assert_eq!(
        code(&response),
        "NOT_FOUND",
        "a foreign tenant's copy is a named absence, got {response}"
    );
}

// ---------------------------------------------------------------------------
// e2e: write → copy → independent trees → mkdir → stat → attrs (ADR-109)
// ---------------------------------------------------------------------------

#[test]
fn e2e_fs_completion() {
    let gateway = gateway(ALL_SCOPES, None);
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/e2e";
    let target = "ukma://t/p/memory/e2e-copy";

    // Write a subtree (root + child).
    write_subtree(&gateway, &ctx, root, "e2e");
    // Copy it.
    let receipt = ok(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({ "source": ref_input(root, "memory", "e2e"), "target": ref_input(target, "memory", "e2e-copy") }),
    );
    assert_eq!(receipt["copied"], 2, "the subtree is copied, got {receipt}");
    let target_etag = receipt["target_etag"].as_str().unwrap().to_string();

    // The trees are independent: a source mutation leaves the target.
    let source = ok(
        &gateway,
        "namespace.write",
        &ctx,
        write_input(root, "memory", "e2e", "artifact:1"),
    );
    let source_etag = source["etag"].as_str().unwrap().to_string();
    let _ = ok(
        &gateway,
        "namespace.write",
        &ctx,
        json!({
            "resource": ref_input(root, "memory", "e2e"),
            "content_ref": "artifact:2",
            "expected_etag": source_etag,
        }),
    );
    let target_still = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(target, "memory", "e2e-copy") }),
    );
    assert_eq!(
        target_still["etag"], target_etag,
        "the copied tree is independent of the source, got {target_still}"
    );

    // Create a directory under the copied root.
    let dir = format!("{target}/dir");
    let dir_receipt = ok(
        &gateway,
        "namespace.mkdir",
        &ctx,
        json!({ "resource": ref_input(&dir, "memory", "e2e-copy/dir") }),
    );
    assert!(
        dir_receipt["etag"].as_str().is_some(),
        "the directory is created, got {dir_receipt}"
    );
    // The directory is stat-able (a read projection sees it).
    let stat = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(&dir, "memory", "e2e-copy/dir") }),
    );
    assert_eq!(
        stat["etag"], dir_receipt["etag"],
        "the directory's etag is readable, got {stat}"
    );

    // Attributes: set, read, no-op.
    let set = ok(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(&dir, "memory", "e2e-copy/dir"),
            "attrs": { "team": "search" },
        }),
    );
    assert_eq!(
        set["changed"],
        Value::from(true),
        "the set changes, got {set}"
    );
    let got = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(&dir, "memory", "e2e-copy/dir") }),
    );
    assert_eq!(
        got["attrs"]["team"], "search",
        "the read returns the set, got {got}"
    );
    let noop = ok(
        &gateway,
        "namespace.set_attrs",
        &ctx,
        json!({
            "resource": ref_input(&dir, "memory", "e2e-copy/dir"),
            "attrs": { "team": "search" },
        }),
    );
    assert_eq!(
        noop["changed"],
        Value::from(false),
        "a write of the same set is a no-op, got {noop}"
    );
}

// ---------------------------------------------------------------------------
// INV-12: vector state in lockstep with content state
// ---------------------------------------------------------------------------

#[test]
fn inv12_copy_synchronises_the_target_vectors() {
    let vector = Arc::new(InMemoryVector::new());
    let gateway = gateway(ALL_SCOPES, Some(vector.clone() as Arc<dyn VectorPort>));
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/v-tree";
    let target = "ukma://t/p/memory/v-tree-copy";
    write_subtree(&gateway, &ctx, root, "v-tree");
    assert_eq!(
        search_ids(&vector, &ctx),
        vec![root.to_string(), format!("{root}/kid")],
        "the write embeds the subtree"
    );

    // Copy: every target node is embedded (four vectors, two trees).
    ok(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({ "source": ref_input(root, "memory", "v-tree"), "target": ref_input(target, "memory", "v-tree-copy") }),
    );
    // Sorted order: `v-tree` < `v-tree-copy` < `v-tree-copy/kid` <
    // `v-tree/kid` (a `-` sorts before a `/`).
    assert_eq!(
        search_ids(&vector, &ctx),
        vec![
            root.to_string(),
            target.to_string(),
            format!("{target}/kid"),
            format!("{root}/kid"),
        ],
        "a copy embeds the target subtree"
    );
}

#[test]
fn inv12_a_failed_copy_rolls_back() {
    let vector = Arc::new(FlakyVector {
        fail_upsert: std::sync::atomic::AtomicBool::new(false),
        fail_delete: std::sync::atomic::AtomicBool::new(false),
    });
    let gateway = gateway(ALL_SCOPES, Some(vector.clone() as Arc<dyn VectorPort>));
    let ctx = full_ctx(None);
    let root = "ukma://t/p/memory/rollback";
    let target = "ukma://t/p/memory/rollback-copy";
    // The source subtree is written (upsert succeeds so far).
    write_subtree(&gateway, &ctx, root, "rollback");
    // The target sync fails: the copy fails and the state is untouched.
    vector
        .fail_upsert
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let response = error(
        &gateway,
        "namespace.copy",
        &ctx,
        json!({ "source": ref_input(root, "memory", "rollback"), "target": ref_input(target, "memory", "rollback-copy") }),
    );
    assert_eq!(
        code(&response),
        "SOURCE_UNAVAILABLE",
        "a failed vector sync fails the copy, got {response}"
    );
    // The target was not created.
    let gone = error(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(target, "memory", "rollback-copy") }),
    );
    assert_eq!(
        code(&gone),
        "NOT_FOUND",
        "a rolled-back copy must not leave a target, got {gone}"
    );
    // The source is intact.
    let source = ok(
        &gateway,
        "namespace.get_attrs",
        &ctx,
        json!({ "resource": ref_input(root, "memory", "rollback") }),
    );
    assert!(
        source["etag"].as_str().is_some(),
        "a rolled-back copy leaves the source, got {source}"
    );
}
