//! Phase 12 S01 / G-201: gateway upstream CRUD, end to end (ADR-101).
//!
//! Drives the public gateway: an agent registers an upstream model provider,
//! listing / fetching / updating / probing / deleting it, exercising the five
//! classes (positive, invalid schema, authorization, idempotency, cross-
//! tenant) plus the ADR-101 invariants: an API key is sealed at rest
//! (INV-18) and never renders, a write that would store a plaintext key
//! fails closed naming `UKMA_ENCRYPTION_KEY` (INV-06), and a probe classifies
//! the outcome without leaking the credential.
//!
//! §36.1 sub-case coverage for G-201 (declared here so an absent case is
//! never silent; the not-applicable cases carry their reason):
//! - `valid_case` → `the_upstream_lifecycle_is_positive`,
//!   `an_unreachable_upstream_is_classified_not_error`,
//!   `probing_a_model_not_served_is_an_invalid_argument`,
//!   `an_import_vlm_fails_closed_and_imports_the_model_port`
//! - `invalid_schema` → `an_invalid_schema_is_rejected`
//! - `unauthorized_cross_scope` → `a_missing_scope_is_forbidden`
//!   (FORBIDDEN) + `a_cross_tenant_get_is_not_found` (NOT_FOUND, no
//!   existence leak)
//! - `revision_conflict_if_mutation` → not applicable: the registry
//!   declares `concurrency: not_applicable` on these mutations and the
//!   gateway domain emits no ETAG / `LINK_STATE_CONFLICT` path for them
//!   (that code is traceability-specific); the sole declared conflict arm
//!   is `IDEMPOTENCY_CONFLICT`, covered under `idempotent_retry_if_mutation`
//! - `idempotent_retry_if_mutation` → `an_idempotency_key_replay_and_conflict`
//! - `backend_capability_missing` → `a_key_fails_closed_without_an_encryption_backend`
//!   (GATEWAY_UNAVAILABLE naming `UKMA_ENCRYPTION_KEY`, INV-06)
//! - `generation_staleness_if_indexed` → not applicable: the reads are
//!   `immutable_snapshot` and the registry declares no required generation
//!   for these operations
//! - `pagination_boundary_if_paged` → not applicable: the `UpstreamList`
//!   request schema declares no page / cursor field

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
/// The scopes a gateway caller needs.
const GW_SCOPES: &[&str] = &["gateway:write", "gateway:read"];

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

/// Build a gateway over the domain + namespace + peer + gateway ops, granting
/// the resolver `scopes`, without an at-rest encryption backend.
fn system(scopes: &[&str]) -> ukma_mcp::Gateway {
    let memory = Arc::new(MemoryService::new());
    mount(scopes, memory)
}

/// Build a gateway with the test sealer attached (the key arms).
fn system_sealed(scopes: &[&str]) -> ukma_mcp::Gateway {
    let memory = Arc::new(MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing)));
    mount(scopes, memory)
}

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

/// A single-thread loopback upstream: answers one `GET /` with `200 OK`.
fn start_loopback() -> (std::net::SocketAddr, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let addr = listener.local_addr().expect("has an address");
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            use std::io::Read;
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response =
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\nok";
            use std::io::Write;
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (addr, handle)
}

#[test]
fn the_upstream_lifecycle_is_positive() {
    let (addr, handle) = start_loopback();
    let base = format!("http://{addr}");
    let gateway = system_sealed(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);

    // Create with a key (sealed at rest).
    let created = ok(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": base,
            "api_key": "sk-loopback",
            "model_aliases": ["m1"],
            "capability_tags": ["chat"],
        }),
    );
    assert_eq!(created["created"], true);
    assert_eq!(created["upstream"]["has_api_key"], true);

    // List shows it.
    let list = ok(&gateway, "gateway.upstream_list", &ctx, json!({}));
    assert_eq!(
        list["upstreams"].as_array().map(|a| a.len()).unwrap_or(0),
        1
    );

    // Get fetches it.
    let got = ok(
        &gateway,
        "gateway.upstream_get",
        &ctx,
        json!({ "identifier": "up-1" }),
    );
    assert_eq!(got["identifier"], "up-1");

    // Update the model aliases.
    let updated = ok(
        &gateway,
        "gateway.upstream_update",
        &ctx,
        json!({ "identifier": "up-1", "model_aliases": ["m2"] }),
    );
    assert_eq!(updated["upstream"]["model_aliases"][0], "m2");

    // Probe the loopback upstream: it answers, so the outcome is `ok`.
    let tested = ok(
        &gateway,
        "gateway.upstream_test",
        &ctx,
        json!({ "identifier": "up-1", "model": "m2" }),
    );
    assert_eq!(tested["outcome"], "ok", "probe: {tested}");

    // Delete it.
    let deleted = ok(
        &gateway,
        "gateway.upstream_delete",
        &ctx,
        json!({ "identifier": "up-1" }),
    );
    assert_eq!(deleted["deleted"], true);

    // Delete again: an idempotent no-op.
    let again = ok(
        &gateway,
        "gateway.upstream_delete",
        &ctx,
        json!({ "identifier": "up-1" }),
    );
    assert_eq!(again["deleted"], false);

    handle.join().expect("the loopback thread finishes");
}

#[test]
fn an_unreachable_upstream_is_classified_not_error() {
    let gateway = system_sealed(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    // A port that nothing listens on.
    let created = ok(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-dead",
            "base_url": "http://127.0.0.1:1",
            "model_aliases": ["m1"],
            "capability_tags": [],
        }),
    );
    assert_eq!(created["created"], true);
    let tested = ok(
        &gateway,
        "gateway.upstream_test",
        &ctx,
        json!({ "identifier": "up-dead" }),
    );
    assert_eq!(tested["outcome"], "unreachable", "probe: {tested}");
}

#[test]
fn an_invalid_schema_is_rejected() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    // Omitting the required `base_url` is the runtime schema violation
    // (serde missing-field -> INVALID_SCHEMA).
    let error = error(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "model_aliases": [],
            "capability_tags": [],
        }),
    );
    assert_eq!(code(&error), "INVALID_SCHEMA");
}

#[test]
fn a_missing_scope_is_forbidden() {
    let gateway = system(&["gateway:read"]);
    let ctx = ctx(TENANT, &["gateway:read"]);
    let error = error(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "model_aliases": [],
            "capability_tags": [],
        }),
    );
    assert_eq!(code(&error), "FORBIDDEN");
}

#[test]
fn a_cross_tenant_get_is_not_found() {
    let gateway = system_sealed(GW_SCOPES);
    let owner = ctx(TENANT, GW_SCOPES);
    ok(
        &gateway,
        "gateway.upstream_create",
        &owner,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "model_aliases": [],
            "capability_tags": [],
        }),
    );
    // A different tenant cannot see the upstream (storage is tenant-scoped).
    let intruder = ctx("tenant-other", GW_SCOPES);
    let error = error(
        &gateway,
        "gateway.upstream_get",
        &intruder,
        json!({ "identifier": "up-1" }),
    );
    assert_eq!(code(&error), "NOT_FOUND");
}

#[test]
fn an_idempotency_key_replay_and_conflict() {
    let gateway = system_sealed(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);

    // First call registers the key.
    let first = dispatch_keyed(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "model_aliases": [],
            "capability_tags": [],
        }),
        "key-1",
    );
    assert_eq!(first["status"], "ok");
    assert_eq!(first["data"]["created"], true);

    // Same key + same payload replays (no second create).
    let replay = dispatch_keyed(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "model_aliases": [],
            "capability_tags": [],
        }),
        "key-1",
    );
    assert_eq!(replay["status"], "ok");
    assert_eq!(replay["data"]["created"], false, "replay: {replay}");

    // Same key + a different payload conflicts.
    let conflict = dispatch_keyed(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://other.example",
            "model_aliases": [],
            "capability_tags": [],
        }),
        "key-1",
    );
    assert_eq!(conflict["status"], "error");
    assert_eq!(code(&conflict["error"]), "IDEMPOTENCY_CONFLICT");
}

#[test]
fn a_key_fails_closed_without_an_encryption_backend() {
    // No sealer attached: a write that would store a plaintext key must fail.
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    let error = error(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "api_key": "sk-secret",
            "model_aliases": [],
            "capability_tags": [],
        }),
    );
    assert_eq!(code(&error), "GATEWAY_UNAVAILABLE");
    let message = error["safe_message"].as_str().unwrap_or_default();
    assert!(
        message.contains("UKMA_ENCRYPTION_KEY"),
        "the absence must be named (INV-06): {message}"
    );
}

#[test]
fn an_api_key_never_renders() {
    let gateway = system_sealed(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    let created = ok(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "api_key": "sk-loopback",
            "model_aliases": ["m1"],
            "capability_tags": [],
        }),
    );
    let rendered = serde_json::to_string(&created).expect("serialises");
    assert!(
        !rendered.contains("sk-loopback"),
        "the API key must never render (INV-18): {rendered}"
    );
    assert_eq!(created["upstream"]["has_api_key"], true);
}

#[test]
fn probing_a_model_not_served_is_an_invalid_argument() {
    let gateway = system_sealed(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    ok(
        &gateway,
        "gateway.upstream_create",
        &ctx,
        json!({
            "identifier": "up-1",
            "base_url": "https://up.example",
            "model_aliases": ["m1"],
            "capability_tags": [],
        }),
    );
    let error = error(
        &gateway,
        "gateway.upstream_test",
        &ctx,
        json!({ "identifier": "up-1", "model": "not-served" }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn an_import_vlm_fails_closed_and_imports_the_model_port() {
    // Fail closed (INV-06): with `UKMA_LLM_BASE_URL` absent the import
    // must refuse, naming the missing variable.
    std::env::remove_var("UKMA_LLM_BASE_URL");
    let gateway = system_sealed(GW_SCOPES);
    let op_ctx = ctx(TENANT, GW_SCOPES);
    let read_only = system_sealed(&["gateway:read"]);
    let read_ctx = ctx(TENANT, &["gateway:read"]);
    let refused = error(
        &gateway,
        "gateway.upstream_import_vlm",
        &op_ctx,
        json!({ "identifier": "vlm-1" }),
    );
    assert_eq!(code(&refused), "GATEWAY_UNAVAILABLE");
    let message = refused["safe_message"].as_str().unwrap_or_default();
    assert!(
        message.contains("UKMA_LLM_BASE_URL"),
        "the absence must be named (INV-06): {message}"
    );

    // Authorization: the import is a `gateway:write` arm.
    let forbidden = error(
        &read_only,
        "gateway.upstream_import_vlm",
        &read_ctx,
        json!({ "identifier": "vlm-1" }),
    );
    assert_eq!(code(&forbidden), "FORBIDDEN");

    // Positive: the model-port environment configuration is exported
    // under the identifier, tagged `llm`.
    std::env::set_var("UKMA_LLM_BASE_URL", "https://vlm.example/v1");
    let imported = ok(
        &gateway,
        "gateway.upstream_import_vlm",
        &op_ctx,
        json!({ "identifier": "vlm-1" }),
    );
    assert_eq!(imported["created"], true);
    let got = ok(
        &gateway,
        "gateway.upstream_get",
        &op_ctx,
        json!({ "identifier": "vlm-1" }),
    );
    assert_eq!(got["base_url"], "https://vlm.example/v1");
    assert_eq!(got["capability_tags"][0], "llm");
    std::env::remove_var("UKMA_LLM_BASE_URL");
}
