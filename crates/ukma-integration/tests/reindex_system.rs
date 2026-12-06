//! Phase 12 / S08 (ADR-107): `system.reindex` (DAPI-REINDEX-02), end-to-end
//! through the MCP gateway.
//!
//! The five classes are exercised:
//! 1. Positive — a scope-scoped walk processes every in-scope document
//!    (checkpoint, per-document results) and the job reaches `Ready`.
//! 2. Invalid schema — an unknown mode is refused.
//! 3. Authorization — `document:index` is required.
//! 4. Idempotency — the op is `Idempotency::Required`; a dispatch without an
//!    idempotency key is refused.
//! 5. Cancel — the cancel gate set mid-walk stops the walk; the job stays
//!    `Cancelled` (never `Ready`), and the checkpoint points at the last
//!    processed document.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use document_intelligence::domain::DocumentSource;
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, DocumentSourcePort, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-reindex-sys";
const PROJECT: &str = "project-reindex-sys";
const PRINCIPAL: &str = "principal-reindex-sys";
const READ_ONLY: &[&str] = &["document:read"];
const ALL_SCOPES: &[&str] = &["document:index", "document:read", "system:read"];

static SEQ: AtomicU64 = AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-reindex-sys".into(),
        trace_id: "trace-reindex-sys".into(),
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
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn ctx() -> RequestContext {
    context(TENANT, ALL_SCOPES)
}

fn dispatch(
    gateway: &ukma_mcp::Gateway,
    op: &str,
    context: &RequestContext,
    input: Value,
) -> Value {
    let mut envelope = RequestEnvelope {
        api_version: "1".into(),
        operation: op.to_string(),
        context: context.clone(),
        input,
    };
    envelope.context.idempotency_key =
        Some(format!("auto:{op}:{}", SEQ.fetch_add(1, Ordering::SeqCst)));
    let response = gateway.dispatch(envelope);
    serde_json::to_value(response).expect("the response serializes")
}

/// A dispatch without an idempotency key (for the `Idempotency::Required` arm).
fn dispatch_without_key(
    gateway: &ukma_mcp::Gateway,
    op: &str,
    context: &RequestContext,
    input: Value,
) -> Value {
    let envelope = RequestEnvelope {
        api_version: "1".into(),
        operation: op.to_string(),
        context: context.clone(),
        input,
    };
    let response = gateway.dispatch(envelope);
    serde_json::to_value(response).expect("the response serializes")
}

fn ok(gateway: &ukma_mcp::Gateway, op: &str, context: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, op, context, input);
    assert_eq!(response["status"], "ok", "{response}");
    response["data"].clone()
}

fn code(response: &Value) -> &str {
    response["error"]["code"].as_str().unwrap_or("<none>")
}

/// An armed cancel gate: the flag plus the read count at which it fires.
type CancelGate = (Arc<AtomicBool>, u64);

/// A source port with an optional read-armed cancel gate (the gate is set on
/// the Nth read, to cancel a walk mid-flight).
#[derive(Default)]
struct TestSource {
    inner: Arc<Mutex<InMemoryDocuments>>,
    reads: Arc<AtomicU64>,
    arm: Arc<Mutex<Option<CancelGate>>>,
}

impl TestSource {
    fn new() -> Self {
        Self::default()
    }
    /// Seed (or replace) the artifact at `ref`.
    fn put(&self, artifact_ref: &str, text: &str) {
        let mut inner = self.inner.lock().expect("the source lock is not poisoned");
        let _ = inner.put(artifact_ref, text.as_bytes());
    }
    /// Arm the cancel gate: set `gate` when the `at`-th read happens.
    fn arm_gate(&self, gate: Arc<AtomicBool>, at: u64) {
        *self.arm.lock().expect("the arm lock is not poisoned") = Some((gate, at));
    }
    /// Reset the read counter (ingest reads must not count toward the arm).
    fn reset_reads(&self) {
        self.reads.store(0, Ordering::SeqCst);
    }
}

impl DocumentSourcePort for TestSource {
    fn read(&self, source: &DocumentSource) -> document_intelligence::Result<Vec<u8>> {
        let count = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let guard = self.arm.lock().expect("the arm lock is not poisoned");
            if let Some((gate, at)) = guard.as_ref() {
                if count == *at {
                    gate.store(true, Ordering::SeqCst);
                }
            }
        }
        let inner = self.inner.lock().expect("the source lock is not poisoned");
        inner.read(source)
    }
}

fn gateway(
    scopes: &[&str],
    source: Arc<TestSource>,
    cancel: Option<Arc<AtomicBool>>,
) -> ukma_mcp::Gateway {
    let mut service = DocumentService::new(Arc::new(DocumentParsers::new()), source);
    if let Some(gate) = cancel {
        service = service.with_cancel_signal(gate);
    }
    let services = Services::in_memory().with_document(Arc::new(service));
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Seed `ref` with `text`, ingest it, and return the resulting document id.
fn ingest(
    gateway: &ukma_mcp::Gateway,
    source: &TestSource,
    context: &RequestContext,
    artifact_ref: &str,
    text: &str,
) -> String {
    source.put(artifact_ref, text);
    let handle = ok(
        gateway,
        "document.ingest",
        context,
        json!({
            "source": {
                "source_uri": format!("ukma://{TENANT}/{PROJECT}/docs/{artifact_ref}"),
                "media_type": "text/markdown",
                "content_hash": "sha256:placeholder",
                "revision": "r1",
                "language_hint": "en",
                "artifact_ref": artifact_ref
            },
            "parser_profile": "markdown/1",
            "include_images": false,
            "asynchronous": true
        }),
    );
    let job_id = handle["job_id"]
        .as_str()
        .expect("the ingest returns a job")
        .to_string();
    let job = ok(
        gateway,
        "document.get_ingest_job",
        context,
        json!({ "job_id": job_id }),
    );
    assert_eq!(job["stage"], "ready", "the ingest runs to Ready: {job}");
    job["result_ref"]
        .as_str()
        .expect("a committed ingest exposes its document")
        .to_string()
}

fn job_stage(gateway: &ukma_mcp::Gateway, job_id: &str) -> String {
    let view = ok(
        gateway,
        "system.get_job",
        &ctx(),
        json!({ "job_id": job_id }),
    );
    view["stage"]
        .as_str()
        .expect("the job view carries a stage")
        .to_string()
}

// ---------------------------------------------------------------------------
// 1. Positive
// ---------------------------------------------------------------------------

#[test]
fn a_walk_processes_every_in_scope_document_and_reaches_ready() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    // Ingest three documents.
    let ingested = [
        ingest(&gateway, &source, &context, "a", "# A\n\nFirst.\n"),
        ingest(&gateway, &source, &context, "b", "# B\n\nSecond.\n"),
        ingest(&gateway, &source, &context, "c", "# C\n\nThird.\n"),
    ];

    let result = ok(
        &gateway,
        "system.reindex",
        &context,
        json!({ "mode": "full" }),
    );
    let data = &result;
    let job_id = data["job_id"].as_str().expect("a job id").to_string();
    assert_eq!(
        data["total"].as_u64().unwrap_or(0),
        3,
        "three in-scope documents: {data}"
    );
    assert_eq!(data["processed"].as_u64().unwrap_or(0), 3, "{data}");
    assert_eq!(data["failed"].as_u64().unwrap_or(1), 0, "{data}");
    assert_eq!(data["cancelled"], false, "{data}");
    let checkpoint = data["checkpoint"].as_str().expect("a checkpoint");
    assert!(
        ingested.iter().any(|id| id == checkpoint),
        "the checkpoint is a processed document: {checkpoint}"
    );
    let results = data["results"].as_array().expect("per-document results");
    assert_eq!(results.len(), 3, "{data}");
    for entry in results.iter() {
        assert_eq!(entry["status"].as_str(), Some("ok"), "{data}");
    }
    // The job advances to Ready (it was not cancelled).
    assert_eq!(
        job_stage(&gateway, &job_id),
        "ready",
        "the job reaches Ready"
    );
}

// ---------------------------------------------------------------------------
// 2. Invalid schema
// ---------------------------------------------------------------------------

#[test]
fn an_unknown_mode_is_invalid_schema() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    let response = dispatch(
        &gateway,
        "system.reindex",
        &context,
        json!({ "mode": "bogus" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "INVALID_SCHEMA", "{response}");
}

// ---------------------------------------------------------------------------
// 3. Authorization
// ---------------------------------------------------------------------------

#[test]
fn reindex_requires_the_index_scope() {
    let source = Arc::new(TestSource::new());
    // The principal is granted only `document:read`; authorization is checked
    // before the walk starts, so no ingest is needed.
    let gateway = gateway(READ_ONLY, Arc::clone(&source), None);
    let read_only = context(TENANT, READ_ONLY);
    let response = dispatch(
        &gateway,
        "system.reindex",
        &read_only,
        json!({ "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "FORBIDDEN", "{response}");
}

// ---------------------------------------------------------------------------
// 4. Idempotency
// ---------------------------------------------------------------------------

#[test]
fn a_missing_idempotency_key_is_refused() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    let response = dispatch_without_key(
        &gateway,
        "system.reindex",
        &context,
        json!({ "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "INVALID_SCHEMA", "{response}");
}

// ---------------------------------------------------------------------------
// 5. Cancel
// ---------------------------------------------------------------------------

#[test]
fn a_cancelled_walk_stops_and_the_job_stays_cancelled() {
    let source = Arc::new(TestSource::new());
    let gate = Arc::new(AtomicBool::new(false));
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), Some(Arc::clone(&gate)));
    let context = ctx();
    // Ingest three documents.
    ingest(&gateway, &source, &context, "a", "# A\n\nFirst.\n");
    ingest(&gateway, &source, &context, "b", "# B\n\nSecond.\n");
    ingest(&gateway, &source, &context, "c", "# C\n\nThird.\n");

    // Arm the gate on the second read: the walk reads the source once per
    // document (full mode), so the gate is set while the second document is
    // being reindexed — the walk must stop before the third document.
    source.reset_reads();
    source.arm_gate(Arc::clone(&gate), 2);
    let result = ok(
        &gateway,
        "system.reindex",
        &context,
        json!({ "mode": "full" }),
    );
    let data = &result;
    let job_id = data["job_id"].as_str().expect("a job id").to_string();
    assert_eq!(data["cancelled"], true, "{data}");
    assert_eq!(
        data["processed"].as_u64().unwrap_or(0),
        2,
        "the walk stopped before the last document: {data}"
    );
    assert!(
        data["checkpoint"].is_string(),
        "the checkpoint is the last processed document: {data}"
    );
    let results = data["results"].as_array().expect("per-document results");
    assert_eq!(results.len(), 2, "{data}");
    for entry in results.iter() {
        assert_eq!(entry["status"].as_str(), Some("ok"), "{data}");
    }
    // The job stayed Cancelled (never advanced to Ready).
    assert_eq!(
        job_stage(&gateway, &job_id),
        "cancelled",
        "the job stays Cancelled"
    );
}
