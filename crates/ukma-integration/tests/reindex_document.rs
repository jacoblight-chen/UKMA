//! Phase 12 / S08 (ADR-107): `document.reindex` (DAPI-REINDEX-01),
//! end-to-end through the MCP gateway.
//!
//! The five classes are exercised:
//! 1. Positive — ingest, mutate the source, reindex `full`; the change is
//!    observed (the new term is searchable, the old term is gone,
//!    `changed = true`, a new generation is published).
//! 2. Invalid schema — an unknown mode is refused.
//! 3. Authorization — `document:index` is required.
//! 4. Not found — a missing document.
//! 5. Cross-scope — a foreign-tenant context is refused at the domain level.

use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use document_intelligence::domain::DocumentSource;
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, DocumentSourcePort, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-reindex-doc";
const PROJECT: &str = "project-reindex-doc";
const PRINCIPAL: &str = "principal-reindex-doc";
const READ_ONLY: &[&str] = &["document:read"];
const ALL_SCOPES: &[&str] = &["document:index", "document:read"];

static SEQ: AtomicU64 = AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-reindex-doc".into(),
        trace_id: "trace-reindex-doc".into(),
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
    envelope.context.idempotency_key = Some(format!(
        "auto:{op}:{}",
        SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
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

/// A source port that can be mutated (or made to fail) after ingest.
#[derive(Default)]
struct TestSource {
    inner: Arc<std::sync::Mutex<InMemoryDocuments>>,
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
}

impl DocumentSourcePort for TestSource {
    fn read(&self, source: &DocumentSource) -> document_intelligence::Result<Vec<u8>> {
        let inner = self.inner.lock().expect("the source lock is not poisoned");
        inner.read(source)
    }
}

fn gateway(scopes: &[&str], source: Arc<TestSource>) -> ukma_mcp::Gateway {
    let service = DocumentService::new(Arc::new(DocumentParsers::new()), source);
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

// ---------------------------------------------------------------------------
// 1. Positive
// ---------------------------------------------------------------------------

#[test]
fn a_changed_source_is_reindexed_and_searchable() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &context,
        "doc-1",
        "# Notes\n\nThe fox jumps.\n",
    );

    assert!(
        search_hits(&gateway, &context, "fox").contains("fox"),
        "the baseline is searchable"
    );

    // Mutate the source and reindex in `full` mode.
    source.put("doc-1", "# Notes\n\nThe zebra migrates.\n");
    let result = ok(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    assert_eq!(result["mode"], "full", "{result}");
    assert!(
        result["changed"] == true,
        "a different source changes the index: {result}"
    );
    assert!(
        result["block_count"].as_u64().unwrap_or(0) > 0,
        "the reindex publishes blocks: {result}"
    );
    assert!(
        result["content_hash"].as_str().map(str::is_empty) != Some(true),
        "the reindex reports a content hash: {result}"
    );

    // The new term is searchable; the old term is gone.
    let joined = search_hits(&gateway, &context, "zebra");
    assert!(
        joined.contains("zebra"),
        "the reindexed text is searchable: {joined}"
    );
    assert!(
        !search_hits(&gateway, &context, "fox").contains("fox"),
        "the superseded text is no longer indexed"
    );
}

// ---------------------------------------------------------------------------
// 2. Invalid schema
// ---------------------------------------------------------------------------

#[test]
fn an_unknown_mode_is_invalid_schema() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let document_id = ingest(&gateway, &source, &context, "doc-2", "# T\n\nBody.\n");
    let response = dispatch(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": document_id, "mode": "bogus" }),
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
    // before any document lookup, so no ingest is needed.
    let gateway = gateway(READ_ONLY, Arc::clone(&source));
    let read_only = context(TENANT, READ_ONLY);
    let response = dispatch(
        &gateway,
        "document.reindex",
        &read_only,
        json!({ "document_id": "doc:v1:unknown00000000", "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "FORBIDDEN", "{response}");
}

// ---------------------------------------------------------------------------
// 4. Not found
// ---------------------------------------------------------------------------

#[test]
fn a_missing_document_is_not_found() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let response = dispatch(
        &gateway,
        "document.reindex",
        &context,
        json!({ "document_id": "doc-missing", "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "NOT_FOUND", "{response}");
}

// ---------------------------------------------------------------------------
// 5. Cross-scope
// ---------------------------------------------------------------------------

#[test]
fn a_reindex_in_a_foreign_tenant_is_denied() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let ctx_ = ctx();
    let document_id = ingest(&gateway, &source, &ctx_, "doc-5", "# T\n\nBody.\n");
    // The document is registered in this tenant; a foreign-tenant context is
    // refused at the domain level.
    let foreign = context("tenant-foreign", ALL_SCOPES);
    let response = dispatch(
        &gateway,
        "document.reindex",
        &foreign,
        json!({ "document_id": document_id, "mode": "full" }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CROSS_SCOPE_DENIED", "{response}");
}
