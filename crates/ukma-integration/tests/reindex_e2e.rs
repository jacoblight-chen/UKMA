//! Phase 12 / S08 (ADR-107): reindex end-to-end composition — `document.ingest`
//! → `document.reindex` / `system.reindex` → `document.search` /
//! `system.get_job`, through the MCP gateway.
//!
//! The composition arms are exercised:
//! 1. The full loop: ingest, mutate the source, reindex, and the change is
//!    observable through search.
//! 2. Determinism: reindexing an unchanged source is a no-op
//!    (`changed = false`, the content hash is stable).
//! 3. Fail-closed: an unavailable source fails the reindex and leaves the
//!    previous index intact (the old text stays searchable).
//! 4. Job cancel: `system.reindex` answers with a receipt (`state:
//!    "running"`); a walk stopped by the cancel gate leaves its job
//!    `Cancelled` (never `Ready`), with the partial counts and the checkpoint
//!    of the last processed document in the job's diagnostics.
//! 5. Per-URI containment: one failing document never silences the walk —
//!    it is reported as `failed` with an error, and the other documents are
//!    still processed.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use document_intelligence::domain::{DocumentError, DocumentSource};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, DocumentSourcePort, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-reindex-e2e";
const PROJECT: &str = "project-reindex-e2e";
const PRINCIPAL: &str = "principal-reindex-e2e";
const ALL_SCOPES: &[&str] = &["document:index", "document:read", "system:read"];

static SEQ: AtomicU64 = AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-reindex-e2e".into(),
        trace_id: "trace-reindex-e2e".into(),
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

fn ok(gateway: &ukma_mcp::Gateway, op: &str, context: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, op, context, input);
    assert_eq!(response["status"], "ok", "{response}");
    response["data"].clone()
}

fn code(response: &Value) -> &str {
    response["error"]["code"].as_str().unwrap_or("<none>")
}

/// A source port with a per-ref failure set (fail-closed / per-URI arms) and
/// An armed cancel gate: the flag plus the read count at which it fires.
type CancelGate = (Arc<AtomicBool>, u64);

/// an optional read-armed cancel gate.
#[derive(Default)]
struct TestSource {
    inner: Arc<Mutex<InMemoryDocuments>>,
    fail_refs: Arc<Mutex<BTreeSet<String>>>,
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
    /// Make `ref` unavailable on the next reads.
    fn fail(&self, artifact_ref: &str) {
        self.fail_refs
            .lock()
            .expect("the fail lock is not poisoned")
            .insert(artifact_ref.to_string());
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
        if self
            .fail_refs
            .lock()
            .expect("the fail lock is not poisoned")
            .contains(&source.artifact_ref)
        {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            });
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

fn search_hits(gateway: &ukma_mcp::Gateway, context: &RequestContext, query: &str) -> String {
    let page = ok(
        gateway,
        "document.search",
        context,
        json!({
            "tenant_id": TENANT,
            "project_id": PROJECT,
            "query": query,
            "document_refs": [],
            "languages": [],
            "block_kinds": [],
            "page": { "cursor": null, "limit": 50 }
        }),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    hits.iter()
        .map(|hit| hit["snippet"].as_str().unwrap_or("").to_string())
        .collect()
}

/// Poll `system.get_job` until the job reaches a terminal stage (`ready`,
/// `cancelled`, `failed`) and return the final view: `system.reindex` answers
/// with a receipt while the walk runs in the background.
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
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the job {job_id} never reached a terminal stage")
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
// 1. The full loop: ingest → mutate → reindex → search
// ---------------------------------------------------------------------------

#[test]
fn the_full_loop_is_observable_through_search() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &context,
        "doc-1",
        "# Notes\n\nThe fox jumps.\n",
    );

    assert!(search_hits(&gateway, &context, "fox").contains("fox"));

    source.put("doc-1", "# Notes\n\nThe zebra migrates.\n");
    let result = ok(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    assert_eq!(result["changed"], true, "{result}");

    let joined = search_hits(&gateway, &context, "zebra");
    assert!(
        joined.contains("zebra"),
        "the reindexed text is searchable: {joined}"
    );
    assert!(!search_hits(&gateway, &context, "fox").contains("fox"));
}

// ---------------------------------------------------------------------------
// 2. Determinism
// ---------------------------------------------------------------------------

#[test]
fn reindexing_an_unchanged_source_is_a_no_op() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &context,
        "doc-2",
        "# T\n\nStable body.\n",
    );

    let first = ok(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    let second = ok(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    let hash1 = first["content_hash"].as_str().expect("a content hash");
    let hash2 = second["content_hash"].as_str().expect("a content hash");
    assert_eq!(
        hash1, hash2,
        "the content hash is stable: {hash1} / {hash2}"
    );
    assert_eq!(
        second["changed"], false,
        "an unchanged source does not change the index: {second}"
    );
}

// ---------------------------------------------------------------------------
// 3. Fail-closed
// ---------------------------------------------------------------------------

#[test]
fn an_unavailable_source_fails_and_leaves_the_index_intact() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &context,
        "doc-3",
        "# T\n\nThe fox jumps.\n",
    );
    assert!(search_hits(&gateway, &context, "fox").contains("fox"));

    source.fail("doc-3");
    let response = dispatch(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE", "{response}");

    // The previous index is intact: the old text is still searchable.
    assert!(
        search_hits(&gateway, &context, "fox").contains("fox"),
        "the previous index is preserved"
    );
}

// ---------------------------------------------------------------------------
// 4. Job cancel
// ---------------------------------------------------------------------------

#[test]
fn a_cancelled_system_reindex_never_reaches_ready() {
    let source = Arc::new(TestSource::new());
    let gate = Arc::new(AtomicBool::new(false));
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), Some(Arc::clone(&gate)));
    let context = ctx();
    ingest(&gateway, &source, &context, "a", "# A\n\nFirst.\n");
    ingest(&gateway, &source, &context, "b", "# B\n\nSecond.\n");
    ingest(&gateway, &source, &context, "c", "# C\n\nThird.\n");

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
        "the response is the receipt of a background walk: {data}"
    );
    // The job never reaches Ready: the walk stopped at the cancel gate and
    // the partial counts are in the job's diagnostics.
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
// 5. Per-URI containment
// ---------------------------------------------------------------------------

#[test]
fn one_failing_document_does_not_silence_the_walk() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source), None);
    let context = ctx();
    ingest(&gateway, &source, &context, "a", "# A\n\nFirst.\n");
    ingest(&gateway, &source, &context, "b", "# B\n\nSecond.\n");
    ingest(&gateway, &source, &context, "c", "# C\n\nThird.\n");

    // One document becomes unavailable; the walk must continue past it.
    source.fail("b");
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
    // The job still reaches Ready: per-URI failures are contained, and the
    // walk's counts are in the job's diagnostics.
    let final_view = wait_for_job(&gateway, &job_id);
    assert_eq!(
        final_view["stage"], "ready",
        "the job reaches Ready: {final_view}"
    );
    let diagnostics = diagnostics_of(&final_view);
    assert!(
        diagnostics.contains("processed 2 of 3"),
        "the walk continued past the failure: {diagnostics}"
    );
    assert!(
        diagnostics.contains("failed 1"),
        "the failure is counted, never silent: {diagnostics}"
    );
}
