//! Phase 12 / S08 (ADR-107): `system.reindex` (DAPI-REINDEX-02), end-to-end
//! through the MCP gateway.
//!
//! The classes are exercised:
//! 1. Positive — the response is a **receipt** (`state: "running"`); the
//!    background walk processes every in-scope document and the job reaches
//!    `Ready` with the counts in its diagnostics.
//! 2. Invalid schema — an unknown mode is refused.
//! 3. Authorization — `document:index` is required.
//! 4. Idempotency — the op is `Idempotency::Required`; a dispatch without an
//!    idempotency key is refused.
//! 5. Cancel — the cancel gate set mid-walk stops the walk; the job stays
//!    `Cancelled` (never `Ready`), and the checkpoint points at the last
//!    processed document.
//! 6. Cancel via `system.cancel_job` — a concurrent cancel request stops the
//!    running background walk before its next document.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
/// `system.cancel_job` is a management operation on top of the reindex scopes.
const MANAGE_SCOPES: &[&str] = &[
    "document:index",
    "document:read",
    "system:read",
    "system:manage",
];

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
/// the Nth read, to cancel a walk mid-flight) and an optional per-read
/// throttle (to keep a walk observably mid-flight for a concurrent cancel).
#[derive(Default)]
struct TestSource {
    inner: Arc<Mutex<InMemoryDocuments>>,
    reads: Arc<AtomicU64>,
    arm: Arc<Mutex<Option<CancelGate>>>,
    throttle_ms: Arc<AtomicU64>,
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
    /// Slow every read by `ms` (0 disables the throttle).
    fn throttle(&self, ms: u64) {
        self.throttle_ms.store(ms, Ordering::SeqCst);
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
        let throttle = self.throttle_ms.load(Ordering::SeqCst);
        if throttle > 0 {
            std::thread::sleep(Duration::from_millis(throttle));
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

/// Poll `system.get_job` until the job reaches a terminal stage (`ready`,
/// `cancelled`, `failed`) and return the final view. The walk runs in the
/// background, so the receipt alone never carries the counts.
fn wait_for_job(gateway: &ukma_mcp::Gateway, job_id: &str) -> Value {
    for _ in 0..1_000 {
        let view = ok(
            gateway,
            "system.get_job",
            &ctx(),
            json!({ "job_id": job_id }),
        );
        let stage = view["stage"].as_str().unwrap_or("");
        if matches!(stage, "ready" | "cancelled" | "failed") {
            return view;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the job {job_id} never reached a terminal stage")
}

/// Poll until the background walk has written its **final** record (the
/// diagnostics carry the walk's counts). `system.cancel_job` marks the index
/// record `cancelled` immediately, so the stage alone can observe the cancel
/// before the walk finishes; the final record is the one with counts.
fn wait_for_walk(gateway: &ukma_mcp::Gateway, job_id: &str) -> Value {
    for _ in 0..1_000 {
        let view = ok(
            gateway,
            "system.get_job",
            &ctx(),
            json!({ "job_id": job_id }),
        );
        if diagnostics_of(&view).contains("processed ") {
            return view;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the walk for job {job_id} never wrote its final record")
}

/// The diagnostics as one string (the final walk counts live there).
fn diagnostics_of(view: &Value) -> String {
    view["diagnostics"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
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
        data["state"].as_str(),
        Some("running"),
        "the response is the receipt of a background walk: {data}"
    );
    assert_eq!(
        data["total"].as_u64().unwrap_or(0),
        3,
        "three in-scope documents: {data}"
    );
    // The walk finishes in the background; the job carries the final counts.
    let final_view = wait_for_job(&gateway, &job_id);
    assert_eq!(
        final_view["stage"], "ready",
        "the job reaches Ready: {final_view}"
    );
    let diagnostics = diagnostics_of(&final_view);
    assert!(
        diagnostics.contains("processed 3 of 3"),
        "every document was walked: {diagnostics}"
    );
    assert!(
        diagnostics.contains("failed 0"),
        "no document failed: {diagnostics}"
    );
    let checkpoint = diagnostics
        .split(" | ")
        .find_map(|entry| entry.strip_prefix("checkpoint "))
        .expect("the checkpoint names the last processed document");
    assert!(
        ingested.iter().any(|id| id == checkpoint),
        "the checkpoint is a processed document: {checkpoint}"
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
    assert_eq!(
        data["state"].as_str(),
        Some("running"),
        "the response is the receipt: {data}"
    );
    // The job stayed Cancelled (never advanced to Ready), and the walk's
    // partial counts are in the job's diagnostics.
    let final_view = wait_for_job(&gateway, &job_id);
    assert_eq!(
        final_view["stage"], "cancelled",
        "the job stays Cancelled: {final_view}"
    );
    let diagnostics = diagnostics_of(&final_view);
    assert!(
        diagnostics.contains("processed 2 of 3"),
        "the walk stopped before the last document: {diagnostics}"
    );
    assert!(
        diagnostics.contains("checkpoint "),
        "the checkpoint names the last processed document: {diagnostics}"
    );
}

// ---------------------------------------------------------------------------
// 6. Cancel via system.cancel_job (the concurrent-request path)
// ---------------------------------------------------------------------------

#[test]
fn a_cancel_job_during_the_walk_stops_the_background_walk() {
    let source = Arc::new(TestSource::new());
    let gate = Arc::new(AtomicBool::new(false));
    let gateway = gateway(MANAGE_SCOPES, Arc::clone(&source), Some(Arc::clone(&gate)));
    let manager = ctx();
    // Ingest three documents.
    ingest(&gateway, &source, &manager, "a", "# A\n\nFirst.\n");
    ingest(&gateway, &source, &manager, "b", "# B\n\nSecond.\n");
    ingest(&gateway, &source, &manager, "c", "# C\n\nThird.\n");

    // A throttled walk (3 x 200 ms) is observably mid-flight when the cancel
    // lands: the walk checks the gate before each document, so a cancel set
    // during the first read stops it before a later document.
    source.throttle(200);
    let receipt = ok(
        &gateway,
        "system.reindex",
        &manager,
        json!({ "mode": "full" }),
    );
    let job_id = receipt["job_id"].as_str().expect("a job id").to_string();
    std::thread::sleep(Duration::from_millis(100));
    // `system.cancel_job` declares `Concurrency::ExpectedEtag`: the envelope
    // must carry one (the handler itself only reads `job_id`).
    let mut cancel_ctx = context(TENANT, MANAGE_SCOPES);
    cancel_ctx.expected_etag = Some("\"etag-1\"".into());
    let cancelled = ok(
        &gateway,
        "system.cancel_job",
        &cancel_ctx,
        json!({ "job_id": job_id }),
    );
    assert_eq!(
        cancelled["stage"], "cancelled",
        "the cancel is accepted on a running reindex: {cancelled}"
    );
    let final_view = wait_for_walk(&gateway, &job_id);
    assert_eq!(
        final_view["stage"], "cancelled",
        "the job stays Cancelled: {final_view}"
    );
    let diagnostics = diagnostics_of(&final_view);
    let processed: u64 = diagnostics
        .split(" | ")
        .find_map(|entry| entry.strip_prefix("processed "))
        .and_then(|entry| entry.split(" of ").next())
        .and_then(|value| value.parse().ok())
        .expect("the diagnostics carry the processed count");
    assert!(
        processed < 3,
        "the walk stopped before the last document: {diagnostics}"
    );
}
