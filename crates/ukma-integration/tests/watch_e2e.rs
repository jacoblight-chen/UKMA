//! Phase 10 S11 / G-111: remote resource watches, end to end (ADR-084).
//!
//! Drives the public gateway for the three `document.watch*` operations
//! (register, unregister, list) and the `watch_refresh` scheduled job, over a
//! real `DocumentService` wired to an in-memory source and a durable outbox.
//! The e2e wires the worker's refresh runner to the document service (the
//! deployment seam ADR-084 names) and exercises: positive register/unregister,
//! the fail-closed `WATCH_INVALID_TARGET` gate, the authorization refusal
//! (a caller without `document:index` is refused, not registered), the
//! schedule trigger (re-ingest + a `document.watch.refreshed` event), the
//! failed-refresh path (a stale mark + a `document.watch.stale` event), and
//! cross-tenant isolation (a watch is invisible to another tenant).

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, DocumentSourcePort, InMemoryDocuments};
use memory_domain::{jobs::JobKind, MemoryError, MemoryService};
use serde_json::{json, Value};
use storage_ports::testing::{InMemoryMetadata, InMemoryOutbox};
use storage_ports::OutboxPort;
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};
use ukma_worker::{JobStore, Maintenance, MaintenanceOutcome, Worker};

const PRINCIPAL: &str = "principal-watch";
/// The scopes a caller needs: `document:read` (list) and `document:index`
/// (register / unregister / refresh).
const ALL_SCOPES: &[&str] = &["document:read", "document:index"];

/// A controllable clock so a watch's due time is a test fact.
#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn new(value: i64) -> Self {
        Self(Arc::new(AtomicI64::new(value)))
    }
    fn reader(&self) -> Box<dyn Fn() -> i64 + Send + Sync> {
        let inner = Arc::clone(&self.0);
        Box::new(move || inner.load(Ordering::SeqCst))
    }
}

fn scope_ref(tenant: &str, project: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: tenant.into(),
        project_id: project.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn context(tenant: &str, project: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-watch".into(),
        trace_id: "trace-watch".into(),
        scope: scope_ref(tenant, project),
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: Some("\"watch-etag\"".to_string()),
        delegation_token: None,
    }
}

static SEQ: AtomicI64 = AtomicI64::new(1);

/// Dispatch one operation (auto idempotency key so unrelated calls never
/// collide; a placeholder etag satisfies the concurrency precondition).
fn dispatch(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    tenant: &str,
    project: &str,
    scopes: &[&str],
    input: Value,
) -> Value {
    let mut ctx = context(tenant, project, scopes);
    if ctx.idempotency_key.is_none() {
        let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
        ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    tenant: &str,
    project: &str,
    scopes: &[&str],
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, tenant, project, scopes, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    tenant: &str,
    project: &str,
    scopes: &[&str],
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, tenant, project, scopes, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"].clone()
}

fn code(response: &Value) -> String {
    response["code"].as_str().unwrap_or("").to_string()
}

/// A gateway over a given document service (so a test can share one service
/// across tenants, or seed its source store).
fn build_with(
    _tenant: &str,
    _project: &str,
    scopes: &[&str],
    doc: Arc<DocumentService>,
) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: doc,
        memory: Arc::new(MemoryService::new()),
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

/// Build a document service over an in-memory source store and a durable
/// outbox, and a worker whose refresh runner is wired to that service.
fn rig(
    tenant: &str,
    project: &str,
    scopes: &[&str],
    seed: impl Fn(&mut InMemoryDocuments),
) -> (ukma_mcp::Gateway, Arc<InMemoryOutbox>, Arc<DocumentService>) {
    let sources: Arc<dyn DocumentSourcePort> = {
        let mut store = InMemoryDocuments::new();
        seed(&mut store);
        Arc::new(store)
    };
    let outbox = Arc::new(InMemoryOutbox::new());
    let outbox_port: Arc<dyn OutboxPort> = outbox.clone();
    // The service's wall clock starts at zero; a 600-second schedule is due
    // by the worker's `Clock::new(1_000)`, so the due time is a test fact.
    let clock = Clock::new(0);
    let doc = Arc::new(
        DocumentService::new(Arc::new(DocumentParsers::new()), sources)
            .with_outbox(outbox_port)
            .with_clock(clock.reader()),
    );
    let gateway = build_with(tenant, project, scopes, Arc::clone(&doc));
    (gateway, outbox, doc)
}

/// Wire the worker's refresh runner to the document service (the deployment
/// seam ADR-084 names: the worker has no document port, so the deployment
/// offers watch refresh by wiring a closure over its document service).
fn wire_worker(doc: Arc<DocumentService>, scope: ScopeRef, clock: Arc<Clock>) -> Worker {
    let maintenance = Maintenance::with_clock(Arc::new(MemoryService::new()), clock.reader())
        .with_refresh({
            let doc = Arc::clone(&doc);
            move |now| match doc.refresh_due_watches(now) {
                Ok(report) => Ok(MaintenanceOutcome {
                    summary: report.summary,
                    touched: report.touched,
                    checkpoint: report.checkpoint,
                }),
                Err(e) => Err(MemoryError::CapabilityUnavailable {
                    capability: e.to_string(),
                }),
            }
        });
    Worker::new(
        "e2e",
        JobStore::new(scope, Arc::new(InMemoryMetadata::new())),
        maintenance,
        clock.reader(),
    )
}

/// Register a watch through the gateway.
fn register(
    gateway: &ukma_mcp::Gateway,
    tenant: &str,
    project: &str,
    scopes: &[&str],
    url: &str,
    source_ref: &str,
    schedule_seconds: u64,
) -> Value {
    ok(
        gateway,
        "document.watch",
        tenant,
        project,
        scopes,
        json!({ "url": url, "source_ref": source_ref, "schedule_seconds": schedule_seconds }),
    )
}

/// `document.watch_list` for a tenant.
fn list(gateway: &ukma_mcp::Gateway, tenant: &str, project: &str, scopes: &[&str]) -> Vec<Value> {
    let data = ok(
        gateway,
        "document.watch_list",
        tenant,
        project,
        scopes,
        json!({}),
    );
    data["items"].as_array().cloned().unwrap_or_default()
}

const T: &str = "tenant-watch";
const P: &str = "project-watch";

#[test]
fn a_valid_registration_is_registered_and_visible() {
    let (gateway, _outbox, _doc) = rig(T, P, ALL_SCOPES, |_| {});
    let view = register(
        &gateway,
        T,
        P,
        ALL_SCOPES,
        "https://example.com/a.md",
        "src-a",
        600,
    );
    assert!(
        view["watch_id"].as_str().is_some(),
        "a registration returns a watch id: {view}"
    );
    assert_eq!(
        view["stale"], false,
        "a fresh registration is not stale: {view}"
    );
    assert_eq!(view["schedule_seconds"], 600);

    let items = list(&gateway, T, P, ALL_SCOPES);
    assert_eq!(
        items.len(),
        1,
        "the watch is visible to its own scope: {items:?}"
    );
}

#[test]
fn an_invalid_target_is_refused_fail_closed() {
    let (gateway, _, _) = rig(T, P, ALL_SCOPES, |_| {});
    // Too short a schedule is refused (the floor is 300 s).
    let too_short = error(
        &gateway,
        "document.watch",
        T,
        P,
        ALL_SCOPES,
        json!({ "url": "https://example.com/a.md", "source_ref": "src-a", "schedule_seconds": 60 }),
    );
    assert_eq!(
        code(&too_short),
        "WATCH_INVALID_TARGET",
        "short schedule refused: {too_short}"
    );
    // An empty url is refused.
    let no_url = error(
        &gateway,
        "document.watch",
        T,
        P,
        ALL_SCOPES,
        json!({ "url": "", "source_ref": "src-a", "schedule_seconds": 600 }),
    );
    assert_eq!(
        code(&no_url),
        "WATCH_INVALID_TARGET",
        "empty url refused: {no_url}"
    );
    // Nothing was registered: the list is empty.
    assert!(
        list(&gateway, T, P, ALL_SCOPES).is_empty(),
        "a refused target is not registered"
    );
}

#[test]
fn a_registration_without_the_index_scope_is_refused() {
    // The caller has only `document:read`: it may list, not register.
    let read_only = &["document:read"];
    let (gateway, _, _) = rig(T, P, read_only, |_| {});
    let refused = error(
        &gateway,
        "document.watch",
        T,
        P,
        read_only,
        json!({ "url": "https://example.com/a.md", "source_ref": "src-a", "schedule_seconds": 600 }),
    );
    assert_eq!(
        code(&refused),
        "FORBIDDEN",
        "register without document:index is refused: {refused}"
    );
    // Listing (a `document:read` capability) still succeeds and shows nothing.
    let items = list(&gateway, T, P, read_only);
    assert!(
        items.is_empty(),
        "a refused registration is not registered: {items:?}"
    );
}

#[test]
fn an_unwatch_removes_and_an_unknown_is_not_found() {
    let (gateway, _, _) = rig(T, P, ALL_SCOPES, |_| {});
    let view = register(
        &gateway,
        T,
        P,
        ALL_SCOPES,
        "https://example.com/a.md",
        "src-a",
        600,
    );
    let watch_id = view["watch_id"].as_str().unwrap().to_string();

    let receipt = ok(
        &gateway,
        "document.unwatch",
        T,
        P,
        ALL_SCOPES,
        json!({ "watch_id": watch_id }),
    );
    assert_eq!(
        receipt["deleted"], true,
        "an unwatch deletes the watch: {receipt}"
    );
    assert!(
        list(&gateway, T, P, ALL_SCOPES).is_empty(),
        "the watch is gone after unwatch"
    );

    // Unwatching again is a NOT_FOUND, not a silent success.
    let missing = error(
        &gateway,
        "document.unwatch",
        T,
        P,
        ALL_SCOPES,
        json!({ "watch_id": watch_id }),
    );
    assert_eq!(
        code(&missing),
        "NOT_FOUND",
        "a second unwatch is not found: {missing}"
    );
}

#[test]
fn a_schedule_trigger_reingests_and_publishes_a_refreshed_event() {
    // Seed the source so the re-ingest has something to read.
    let (gateway, outbox, doc) = rig(T, P, ALL_SCOPES, |store| {
        store.put_text("src-a", "# A document\n\nHello, watched world.");
    });
    let view = register(
        &gateway,
        T,
        P,
        ALL_SCOPES,
        "https://example.com/a.md",
        "src-a",
        600,
    );
    assert!(
        view["last_revision"].is_null(),
        "no revision before the first refresh: {view}"
    );

    let clock = Arc::new(Clock::new(1_000));
    let worker = wire_worker(Arc::clone(&doc), scope_ref(T, P), Arc::clone(&clock));
    worker
        .submit(T, JobKind::WatchRefresh, "watch:refresh")
        .expect("the job submits");
    let report = worker.run_once().expect("the pass runs");
    assert_eq!(report.completed, 1, "the refresh job completes: {report:?}");

    // The source was re-read and re-parsed: a revision was recorded and a
    // refreshed event was published.
    let events = outbox
        .pending(&scope_ref(T, P), "e2e-consumer", 100)
        .expect("the outbox lists events");
    assert_eq!(
        events.len(),
        1,
        "one refreshed event is published: {events:?}"
    );
    assert_eq!(
        events[0].event_type, "document.watch.refreshed",
        "the event is a refresh, not anything else"
    );
}

#[test]
fn a_failed_refresh_marks_stale_and_publishes_a_stale_event() {
    // The source ref points at nothing: the re-ingest cannot read it.
    let (gateway, outbox, doc) = rig(T, P, ALL_SCOPES, |_| {});
    register(
        &gateway,
        T,
        P,
        ALL_SCOPES,
        "https://example.com/missing.md",
        "missing-src",
        600,
    );

    let clock = Arc::new(Clock::new(1_000));
    let worker = wire_worker(Arc::clone(&doc), scope_ref(T, P), Arc::clone(&clock));
    worker
        .submit(T, JobKind::WatchRefresh, "watch:refresh")
        .expect("the job submits");
    // The refresh job still completes (the per-watch failure is contained), but
    // the watch is marked stale.
    let report = worker.run_once().expect("the pass runs");
    assert_eq!(report.completed, 1, "the refresh job completes: {report:?}");

    // A stale event is published (not a refreshed event).
    let events = outbox
        .pending(&scope_ref(T, P), "e2e-consumer", 100)
        .expect("the outbox lists events");
    assert_eq!(events.len(), 1, "one stale event is published: {events:?}");
    assert_eq!(
        events[0].event_type, "document.watch.stale",
        "the event is a stale mark, not a refresh"
    );
    // The watch is now stale and visible as such.
    let items = list(&gateway, T, P, ALL_SCOPES);
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["stale"], true,
        "the watch is stale after a failed refresh: {items:?}"
    );
}

#[test]
fn a_watch_is_invisible_across_tenants() {
    // One document service shared by two tenants (the deployment holds one
    // store; isolation is the scope's job).
    let shared_sources: Arc<dyn DocumentSourcePort> = Arc::new({
        let mut store = InMemoryDocuments::new();
        store.put_text("src-a", "# A document\n\nShared store.");
        store
    });
    let outbox = Arc::new(InMemoryOutbox::new());
    let outbox_port: Arc<dyn OutboxPort> = outbox.clone();
    let doc = Arc::new(
        DocumentService::new(Arc::new(DocumentParsers::new()), shared_sources)
            .with_outbox(outbox_port),
    );
    let tenant_a = "tenant-a";
    let tenant_b = "tenant-b";
    let gateway_a = build_with(tenant_a, P, ALL_SCOPES, Arc::clone(&doc));
    let gateway_b = build_with(tenant_b, P, ALL_SCOPES, Arc::clone(&doc));

    // Tenant A registers a watch.
    register(
        &gateway_a,
        tenant_a,
        P,
        ALL_SCOPES,
        "https://example.com/a.md",
        "src-a",
        600,
    );
    assert_eq!(
        list(&gateway_a, tenant_a, P, ALL_SCOPES).len(),
        1,
        "tenant A sees its own watch"
    );

    // Tenant B's list is empty: tenant A's watch is not visible across the
    // tenant boundary (fail-closed: a watch never leaks to another tenant).
    let b_items = list(&gateway_b, tenant_b, P, ALL_SCOPES);
    assert!(
        b_items.is_empty(),
        "tenant B sees no watch across the tenant boundary: {b_items:?}"
    );
}
