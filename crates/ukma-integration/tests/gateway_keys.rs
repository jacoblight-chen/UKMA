//! Phase 12 S03 / G-203: gateway keys + capture + logs + data purge,
//! end to end (ADR-103).
//!
//! Drives the public gateway: an operator issues a per-key gateway API
//! key (the secret renders exactly once, at issue), lists and revokes
//! keys, resets the per-key capture window, reads the request log and
//! purges the gateway-stored conversation data. Exercises the five
//! classes (positive, invalid, authorization, idempotency, cross-tenant)
//! plus the ADR-103 invariants: an issue without an encryption backend
//! fails closed naming `UKMA_ENCRYPTION_KEY` (INV-06), a secret never
//! renders in any view (log hygiene, INV-18), a captured body is
//! privacy-masked before it enters the log, and the capture reset /
//! data purge are `gateway:admin` and audit-trailed.
//!
//! §36.1 sub-case coverage for G-203 (declared here so an absent case is
//! never silent; the not-applicable cases carry their reason):
//! - `valid_case` → `a_key_lifecycle_is_positive`,
//!   `a_capture_reset_zeroes_the_window`,
//!   `a_purge_deletes_the_records_and_is_irreversible`
//! - `invalid_schema` → `an_invalid_schema_is_rejected` (schema) +
//!   `a_malformed_key_id_is_rejected`, `an_invalid_limit_is_rejected`
//!   (INVALID_ARGUMENT)
//! - `unauthorized_cross_scope` → `a_missing_scope_is_forbidden`
//!   (the `gateway:admin` arms, FORBIDDEN) +
//!   `a_cross_tenant_key_is_not_found` (NOT_FOUND, no existence leak)
//! - `revision_conflict_if_mutation` → not applicable: the registry
//!   declares no ETAG / revision-conflict code for the key arms; the
//!   `key_revoke` state machine's sole conflict arm is
//!   `IDEMPOTENCY_CONFLICT`, and a second revoke of an already-revoked
//!   key is an idempotent no-op covered by `a_key_lifecycle_is_positive`
//! - `idempotent_retry_if_mutation` → `the_secret_renders_exactly_once`
//!   (replay re-renders the receipt without the secret; a different
//!   request on the same key is `IDEMPOTENCY_CONFLICT`)
//! - `backend_capability_missing` → `an_unsealed_backend_fails_closed_naming_the_env`
//!   (GATEWAY_UNAVAILABLE naming `UKMA_ENCRYPTION_KEY`, INV-06)
//! - `generation_staleness_if_indexed` → not applicable: the reads are
//!   `immutable_snapshot` and the registry declares no required generation
//! - `pagination_boundary_if_paged` → `an_invalid_limit_is_rejected`
//!   (the `logs` limit ceiling of 200)

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::{AtRestEncryption, MemoryService};
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-gw";
const PROJECT: &str = "project-gw";
const PRINCIPAL: &str = "principal-gw";
/// The scopes a gateway operator needs (the admin arms).
const ALL_SCOPES: &[&str] = &["gateway:write", "gateway:read", "gateway:admin"];
/// The scopes without the admin arms.
const WRITE_READ: &[&str] = &["gateway:write", "gateway:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for a call in `tenant`, requesting `scopes`.
fn ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-gw".into(),
        trace_id: "trace-gw".into(),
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

/// A test-only sealer: reversibly "seals" with a prefix so the domain can
/// round-trip a key without real key material.
struct TestSealing;

impl AtRestEncryption for TestSealing {
    fn seal(
        &self,
        plaintext: &str,
        _scope: &str,
    ) -> Result<String, memory_domain::domain::MemoryError> {
        Ok(format!("sealed:{plaintext}"))
    }
    fn open(
        &self,
        sealed: &str,
        _scope: &str,
    ) -> Result<String, memory_domain::domain::MemoryError> {
        sealed
            .strip_prefix("sealed:")
            .map(str::to_string)
            .ok_or_else(|| memory_domain::domain::MemoryError::GatewayUnavailable {
                detail: "not a sealed value".to_string(),
            })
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

/// Build a gateway with the test sealer attached (the key arms).
fn system(scopes: &[&str]) -> ukma_mcp::Gateway {
    let memory = Arc::new(MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing)));
    mount(scopes, memory)
}

/// Build a gateway without an encryption backend (the fail-closed arm).
fn system_unsealed(scopes: &[&str]) -> ukma_mcp::Gateway {
    mount(scopes, Arc::new(MemoryService::new()))
}

/// A sealer + gateway pair sharing one memory service (the capture arms,
/// where the data plane records into the same instance the gateway
/// reads).
fn system_shared(scopes: &[&str]) -> (Arc<MemoryService>, ukma_mcp::Gateway) {
    let memory = Arc::new(MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing)));
    (memory.clone(), mount(scopes, memory))
}

/// Dispatch one operation, filling a derived idempotency key and a placeholder
/// etag.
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

/// Dispatch with a specific idempotency key (the replay path).
fn dispatch_keyed(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
    key: &str,
) -> Value {
    let mut ctx = ctx.clone();
    ctx.idempotency_key = Some(key.to_string());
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

/// Issue one key through the gateway; returns the data payload.
fn issue_key(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, label: &str) -> Value {
    ok(
        gateway,
        "gateway.key_issue",
        ctx,
        json!({ "label": label, "capture_enabled": true }),
    )
}

#[test]
fn a_key_lifecycle_is_positive() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);

    // Issue: the secret renders, the prefix is the first characters.
    let issued = issue_key(&gateway, &ctx, "ops-key");
    let key_id = issued["key_id"].as_str().expect("key id").to_string();
    assert!(issued["secret"].is_string(), "the secret renders at issue");
    assert_eq!(issued["status"], "active");
    assert_eq!(issued["label"], "ops-key");
    assert_eq!(issued["prefix"].as_str().unwrap().len(), 8);

    // List: the key is visible, the secret never renders.
    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"].as_array().unwrap().len(), 1);
    assert_eq!(listed["keys"][0]["key_id"], key_id);
    let rendered = listed.to_string();
    assert!(
        !rendered.contains(issued["secret"].as_str().unwrap()),
        "the secret must never render (INV-18): {rendered}"
    );

    // Revoke: the key no longer authenticates; a second revoke is a
    // no-op.
    let revoked = ok(
        &gateway,
        "gateway.key_revoke",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(revoked["revoked"], true);
    let again = ok(
        &gateway,
        "gateway.key_revoke",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(again["revoked"], false);
    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"][0]["status"], "revoked");
}

#[test]
fn the_secret_renders_exactly_once() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);

    let first = dispatch_keyed(
        &gateway,
        "gateway.key_issue",
        &ctx,
        json!({ "label": "once" }),
        "gw-key-once",
    );
    assert_eq!(first["status"], "ok");
    let secret = first["data"]["secret"].clone();
    assert!(secret.is_string(), "the secret renders at issue");
    let key_id = first["data"]["key_id"].clone();

    // A replay (same key, same request) re-renders the receipt without
    // the secret (it was returned exactly once, at issue).
    let replayed = dispatch_keyed(
        &gateway,
        "gateway.key_issue",
        &ctx,
        json!({ "label": "once" }),
        "gw-key-once",
    );
    assert_eq!(replayed["status"], "ok");
    assert_eq!(replayed["data"]["key_id"], key_id);
    assert!(
        replayed["data"]["secret"].is_null(),
        "the secret never renders twice: {replayed}"
    );

    // A different request on the same idempotency key is a conflict.
    let conflicting = dispatch_keyed(
        &gateway,
        "gateway.key_issue",
        &ctx,
        json!({ "label": "different" }),
        "gw-key-once",
    );
    assert_eq!(conflicting["status"], "error");
    assert_eq!(code(&conflicting["error"]), "IDEMPOTENCY_CONFLICT");
}

#[test]
fn an_unsealed_backend_fails_closed_naming_the_env() {
    let gateway = system_unsealed(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let error = error(
        &gateway,
        "gateway.key_issue",
        &ctx,
        json!({ "label": "no-backend" }),
    );
    assert_eq!(code(&error), "GATEWAY_UNAVAILABLE");
    assert!(
        error["safe_message"]
            .as_str()
            .unwrap()
            .contains("UKMA_ENCRYPTION_KEY"),
        "the absence must be named (INV-06): {error}"
    );
}

#[test]
fn an_invalid_schema_is_rejected() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    // `key_id` is required.
    let error = error(&gateway, "gateway.key_revoke", &ctx, json!({}));
    assert_eq!(code(&error), "INVALID_SCHEMA");
}

#[test]
fn a_malformed_key_id_is_rejected() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let error = error(
        &gateway,
        "gateway.key_revoke",
        &ctx,
        json!({ "key_id": "not allowed" }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn a_missing_scope_is_forbidden() {
    let gateway = system(WRITE_READ);
    let ctx = ctx(TENANT, WRITE_READ);
    let issued = issue_key(&gateway, &ctx, "scoped");
    let key_id = issued["key_id"].as_str().unwrap().to_string();
    // The admin arms need `gateway:admin`.
    let reset_error = error(
        &gateway,
        "gateway.key_capture_reset",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(code(&reset_error), "FORBIDDEN");
    let purge_error = error(
        &gateway,
        "gateway.data_purge",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(code(&purge_error), "FORBIDDEN");
    // A read the caller is allowed for still works.
    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"].as_array().unwrap().len(), 1);
}

#[test]
fn a_cross_tenant_key_is_not_found() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "tenant-scoped");
    let key_id = issued["key_id"].as_str().unwrap().to_string();
    // A different tenant's caller cannot see (nor revoke) the key.
    let other = {
        let mut c = ctx.clone();
        c.scope.tenant_id = "tenant-other".to_string();
        c
    };
    let error = error(
        &gateway,
        "gateway.key_revoke",
        &other,
        json!({ "key_id": key_id }),
    );
    assert_eq!(code(&error), "NOT_FOUND");
    let listed = ok(&gateway, "gateway.key_list", &other, json!({}));
    assert_eq!(listed["keys"].as_array().unwrap().len(), 0);
}

#[test]
fn an_invalid_limit_is_rejected() {
    let gateway = system(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let error = error(&gateway, "gateway.logs", &ctx, json!({ "limit": 201 }));
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn the_captured_body_is_redacted_in_the_logs() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "captured");
    let key_id = issued["key_id"].as_str().unwrap().to_string();

    // The S04 data plane records a request; the body is privacy-masked
    // before it enters the log (the raw text never renders).
    let data_ctx = {
        let mut c = ctx.clone();
        c.scopes = WRITE_READ.iter().map(|s| s.to_string()).collect();
        c
    };
    memory
        .record_gateway_log(
            &data_ctx,
            &key_id,
            "ok",
            Some(9),
            Some("m1"),
            "call jane.doe@example.com with key sk-secretkey1234",
        )
        .expect("records");

    let logs = ok(&gateway, "gateway.logs", &ctx, json!({}));
    assert_eq!(logs["total"], 1);
    let body = logs["logs"][0]["body"].as_str().unwrap();
    assert!(
        !body.contains("jane.doe@example.com"),
        "the raw email must never render: {body}"
    );
    assert!(
        !body.contains("sk-secretkey1234"),
        "the raw secret must never render: {body}"
    );
    assert_eq!(logs["logs"][0]["captured"], true);
}

#[test]
fn a_capture_reset_zeroes_the_window() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "window");
    let key_id = issued["key_id"].as_str().unwrap().to_string();

    let data_ctx = {
        let mut c = ctx.clone();
        c.scopes = WRITE_READ.iter().map(|s| s.to_string()).collect();
        c
    };
    memory
        .record_gateway_log(&data_ctx, &key_id, "ok", None, None, "one")
        .expect("records");
    memory
        .record_gateway_log(&data_ctx, &key_id, "ok", None, None, "two")
        .expect("records");
    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"][0]["captured_records"], 2);

    let reset = ok(
        &gateway,
        "gateway.key_capture_reset",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(reset["reset"], true);
    assert_eq!(reset["records_before"], 2);

    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"][0]["captured_records"], 0);
    let logs = ok(&gateway, "gateway.logs", &ctx, json!({}));
    assert_eq!(logs["total"], 0, "the capture window restarts empty");
}

#[test]
fn a_purge_deletes_the_records_and_is_irreversible() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "purged");
    let key_id = issued["key_id"].as_str().unwrap().to_string();

    let data_ctx = {
        let mut c = ctx.clone();
        c.scopes = WRITE_READ.iter().map(|s| s.to_string()).collect();
        c
    };
    memory
        .record_gateway_log(&data_ctx, &key_id, "ok", None, None, "one")
        .expect("records");
    memory
        .record_gateway_log(&data_ctx, &key_id, "ok", None, None, "two")
        .expect("records");

    let purged = ok(
        &gateway,
        "gateway.data_purge",
        &ctx,
        json!({ "key_id": key_id }),
    );
    assert_eq!(purged["purged_records"], 2);
    let listed = ok(&gateway, "gateway.key_list", &ctx, json!({}));
    assert_eq!(listed["keys"][0]["captured_records"], 0);
    let logs = ok(&gateway, "gateway.logs", &ctx, json!({}));
    assert_eq!(logs["total"], 0, "the purge is irreversible");

    // Purging a missing key is a NOT_FOUND (the key itself stands:
    // revoke it separately).
    let error = error(
        &gateway,
        "gateway.data_purge",
        &ctx,
        json!({ "key_id": "gk-999999" }),
    );
    assert_eq!(code(&error), "NOT_FOUND");
}
