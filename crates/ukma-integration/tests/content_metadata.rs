//! Phase 12 / S09 (ADR-108): content metadata, end to end through the
//! MCP gateway.
//!
//! The five classes are exercised on `document.set_tags` (and the same
//! gates apply to `set_attrs`):
//! 1. Positive — ingest, set tags, set attributes; both are searchable
//!    through the additive filter, and a re-set of the same value is an
//!    honest no-op (`changed = false`, the etag is unchanged).
//! 2. Invalid schema — the reserved `ukma.*` prefix (tag or attribute
//!    key) is `INVALID_SCHEMA`.
//! 3. Authorization — `document:index` is required.
//! 4. Not found — a missing document.
//! 5. Cross-scope — a foreign-tenant context is refused at the domain
//!    level.
//!
//! Plus the ADR-108 e2e arms: a batch partial failure is contained and
//! renamed per URI (never silent); the caps (32 tags, 4 KiB attribute
//! value, 50 URIs) are `RESOURCE_LIMIT`; and a snapshot committed after
//! a metadata change pins a revision **distinct** from the untagged
//! state (the S05 cross-check: content metadata lives in the revision).

use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use document_intelligence::domain::DocumentSource;
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, DocumentSourcePort, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-content-meta";
const PROJECT: &str = "project-content-meta";
const PRINCIPAL: &str = "principal-content-meta";
const READ_ONLY: &[&str] = &["document:read"];
const ALL_SCOPES: &[&str] = &["document:index", "document:read"];
const SNAP_SCOPES: &[&str] = &["document:index", "document:read", "system:snapshot"];

static SEQ: AtomicU64 = AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-content-meta".into(),
        trace_id: "trace-content-meta".into(),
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

/// `document.get_document` (the request carries `include_blocks` + `page`).
fn get_document(gateway: &ukma_mcp::Gateway, context: &RequestContext, document_id: &str) -> Value {
    ok(
        gateway,
        "document.get_document",
        context,
        json!({
            "document_id": document_id,
            "include_blocks": false,
            "page": { "cursor": null, "limit": 50 }
        }),
    )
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

/// Search with the additive content-metadata filter (ADR-108).
fn search(
    gateway: &ukma_mcp::Gateway,
    context: &RequestContext,
    query: &str,
    tags: Vec<&str>,
    attrs: Vec<(&str, &str)>,
) -> Vec<String> {
    let mut attr_map = serde_json::Map::new();
    for (key, value) in attrs {
        attr_map.insert(key.to_string(), Value::String(value.to_string()));
    }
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
            "page": { "cursor": null, "limit": 50 },
            "tags": tags,
            "attrs": Value::Object(attr_map),
        }),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    hits.iter()
        .map(|hit| hit["snippet"].as_str().unwrap_or("").to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// 1. Positive — set is searchable, and a re-set is an honest no-op
// ---------------------------------------------------------------------------

#[test]
fn a_tag_set_is_searchable_and_a_re_set_is_a_no_op() {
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

    // Baseline: no tags yet; the document is searchable without a filter.
    assert!(
        search(&gateway, &context, "fox", Vec::new(), Vec::new())
            .join(" ")
            .contains("fox"),
        "the baseline is searchable"
    );
    // A filter for a tag the document does not carry matches nothing.
    assert!(
        search(&gateway, &context, "fox", vec!["release"], Vec::new()).is_empty(),
        "an untagged document does not match a tag filter"
    );

    // Set the tags; the etag moves (the revision identity changes).
    let before = get_document(&gateway, &context, &document_id);
    let etag_before = before["etag"].as_str().unwrap().to_string();
    let result = ok(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": ["release", "infra"] }),
    );
    assert_eq!(result["changed"], true, "{result}");
    let etag_after = result["etag"].as_str().unwrap().to_string();
    assert_ne!(etag_before, etag_after, "a metadata change moves the etag");
    // The stored tag list is canonical (sorted).
    assert_eq!(result["tags"], json!(["infra", "release"]), "{result}");

    // The tag filter now hits; a tag the document does not carry does not.
    assert!(
        search(&gateway, &context, "fox", vec!["release"], Vec::new())
            .join(" ")
            .contains("fox"),
        "the tagged document matches its tag filter"
    );
    assert!(
        search(&gateway, &context, "fox", vec!["queue"], Vec::new()).is_empty(),
        "a tag the document does not carry matches nothing"
    );

    // A re-set of the same set is an honest no-op: `changed = false` and
    // the etag is unchanged.
    let again = ok(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": ["infra", "release"] }),
    );
    assert_eq!(again["changed"], false, "{again}");
    assert_eq!(
        again["etag"].as_str().unwrap(),
        etag_after,
        "a no-op write does not move the etag"
    );
}

#[test]
fn an_attr_set_is_searchable() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &context,
        "doc-2",
        "# Notes\n\nThe zebra migrates.\n",
    );

    assert!(
        search(
            &gateway,
            &context,
            "zebra",
            Vec::new(),
            vec![("env", "staging")]
        )
        .is_empty(),
        "an unattributed document does not match an attribute filter"
    );

    let result = ok(
        &gateway,
        "document.set_attrs",
        &context,
        json!({
            "document_id": document_id,
            "attrs": { "env": "staging", "team": "search" }
        }),
    );
    assert_eq!(result["changed"], true, "{result}");
    assert_eq!(result["attr_count"], 2, "{result}");

    // A matching `key = value` pair hits; a wrong value does not.
    assert!(
        search(
            &gateway,
            &context,
            "zebra",
            Vec::new(),
            vec![("env", "staging")]
        )
        .join(" ")
        .contains("zebra"),
        "the attributed document matches its attribute filter"
    );
    assert!(
        search(
            &gateway,
            &context,
            "zebra",
            Vec::new(),
            vec![("env", "prod")]
        )
        .is_empty(),
        "a wrong value does not match"
    );
    // The attribute is visible on the document view.
    let view = get_document(&gateway, &context, &document_id);
    assert_eq!(view["attrs"]["env"], "staging", "{view}");
}

// ---------------------------------------------------------------------------
// 2. Invalid schema — the reserved `ukma.*` prefix
// ---------------------------------------------------------------------------

#[test]
fn the_reserved_prefix_is_invalid_schema() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let document_id = ingest(&gateway, &source, &context, "doc-3", "# T\n\nBody.\n");

    let tag = dispatch(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": ["ukma.internal"] }),
    );
    assert_eq!(tag["status"], "error", "{tag}");
    assert_eq!(code(&tag), "INVALID_SCHEMA", "{tag}");

    let attr = dispatch(
        &gateway,
        "document.set_attrs",
        &context,
        json!({ "document_id": document_id, "attrs": { "ukma.internal": "x" } }),
    );
    assert_eq!(attr["status"], "error", "{attr}");
    assert_eq!(code(&attr), "INVALID_SCHEMA", "{attr}");

    // An empty tag list is an argument violation, not a schema one.
    let empty = dispatch(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": [] }),
    );
    assert_eq!(empty["status"], "error", "{empty}");
    assert_eq!(code(&empty), "INVALID_ARGUMENT", "{empty}");
}

// ---------------------------------------------------------------------------
// 3. Authorization
// ---------------------------------------------------------------------------

#[test]
fn metadata_writes_require_the_index_scope() {
    let source = Arc::new(TestSource::new());
    // The principal is granted only `document:read`; authorization is
    // checked before any document lookup, so no ingest is needed.
    let gateway = gateway(READ_ONLY, Arc::clone(&source));
    let read_only = context(TENANT, READ_ONLY);
    for (op, input) in [
        (
            "document.set_tags",
            json!({ "document_id": "doc-missing", "tags": ["x"] }),
        ),
        (
            "document.batch_set_tags",
            json!({ "entries": [{ "document_id": "doc-missing", "tags": ["x"] }] }),
        ),
        (
            "document.set_attrs",
            json!({ "document_id": "doc-missing", "attrs": { "k": "v" } }),
        ),
    ] {
        let response = dispatch(&gateway, op, &read_only, input.clone());
        assert_eq!(response["status"], "error", "{response}");
        assert_eq!(code(&response), "FORBIDDEN", "{response}");
    }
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
        "document.set_tags",
        &context,
        json!({ "document_id": "doc-missing", "tags": ["x"] }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "NOT_FOUND", "{response}");
}

// ---------------------------------------------------------------------------
// 5. Cross-scope
// ---------------------------------------------------------------------------

#[test]
fn a_metadata_write_in_a_foreign_tenant_is_denied() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let doc_context = ctx();
    let document_id = ingest(&gateway, &source, &doc_context, "doc-5", "# T\n\nBody.\n");
    // The document is registered in this tenant; a foreign-tenant context
    // is refused at the domain level (before the write).
    let foreign = context("tenant-foreign", ALL_SCOPES);
    let response = dispatch(
        &gateway,
        "document.set_tags",
        &foreign,
        json!({ "document_id": document_id, "tags": ["x"] }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CROSS_SCOPE_DENIED", "{response}");
}

// ---------------------------------------------------------------------------
// E2E arm: a batch partial failure is contained and renamed per URI
// ---------------------------------------------------------------------------

#[test]
fn a_batch_partial_failure_is_contained_and_renamed() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let first = ingest(&gateway, &source, &context, "doc-6", "# T\n\nAlpha.\n");

    let result = ok(
        &gateway,
        "document.batch_set_tags",
        &context,
        json!({
            "entries": [
                { "document_id": first, "tags": ["release"] },
                { "document_id": "doc-missing", "tags": ["queue"] }
            ]
        }),
    );
    // The batch reports the totals honestly.
    assert_eq!(result["total"], 2, "{result}");
    assert_eq!(result["succeeded"], 1, "{result}");
    assert_eq!(result["failed"], 1, "{result}");

    let per_uri: std::collections::BTreeMap<String, Value> = result["results"]
        .as_array()
        .expect("per-URI results")
        .iter()
        .map(|entry| {
            (
                entry["document_id"].as_str().unwrap().to_string(),
                entry.clone(),
            )
        })
        .collect();
    let hit = per_uri
        .get(&first)
        .expect("the existing document is reported");
    assert_eq!(hit["status"], "ok", "{hit}");
    assert_eq!(
        hit["error"],
        Value::Null,
        "a success carries no error: {hit}"
    );
    assert_eq!(hit["tags"], json!(["release"]), "{hit}");
    assert!(
        hit["etag"].as_str().is_some(),
        "a success carries its etag: {hit}"
    );
    let miss = per_uri
        .get("doc-missing")
        .expect("the missing document is reported");
    assert_eq!(miss["status"], "failed", "{miss}");
    assert_eq!(
        miss["error"].as_str().unwrap(),
        "NOT_FOUND",
        "the per-URI failure is renamed, not silent: {miss}"
    );
    assert!(miss["tags"].is_null(), "{miss}");

    // The contained failure did not abort the batch: the existing document
    // is searchable through its tag.
    assert!(
        search(&gateway, &context, "Alpha", vec!["release"], Vec::new())
            .join(" ")
            .contains("Alpha"),
        "the batch's successful write is observable"
    );
}

// ---------------------------------------------------------------------------
// E2E arm: the caps are named RESOURCE_LIMIT
// ---------------------------------------------------------------------------

#[test]
fn the_caps_are_named_resource_limits() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(ALL_SCOPES, Arc::clone(&source));
    let context = ctx();
    let document_id = ingest(&gateway, &source, &context, "doc-7", "# T\n\nBody.\n");

    // 33 tags exceeds the 32-per-URI cap.
    let too_many_tags: Vec<Value> = (0..33).map(|i| json!(format!("tag-{i}"))).collect();
    let response = dispatch(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": too_many_tags }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "RESOURCE_LIMIT", "{response}");

    // An attribute value above 4 KiB exceeds the value cap.
    let oversize = "x".repeat(4 * 1024 + 1);
    let response = dispatch(
        &gateway,
        "document.set_attrs",
        &context,
        json!({ "document_id": document_id, "attrs": { "blob": oversize } }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "RESOURCE_LIMIT", "{response}");

    // A 51-URI batch exceeds the 1..=50 cap.
    let entries: Vec<Value> = (0..51)
        .map(|i| json!({ "document_id": format!("doc-{i}"), "tags": ["x"] }))
        .collect();
    let response = dispatch(
        &gateway,
        "document.batch_set_tags",
        &context,
        json!({ "entries": entries }),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "RESOURCE_LIMIT", "{response}");

    // The caps refused the write: the document is untouched (a 32-tag set
    // is legal, and it is searchable).
    let legal: Vec<Value> = (0..32).map(|i| json!(format!("cap-{i}"))).collect();
    let ok_ = ok(
        &gateway,
        "document.set_tags",
        &context,
        json!({ "document_id": document_id, "tags": legal }),
    );
    assert_eq!(ok_["changed"], true, "{ok_}");
}

// ---------------------------------------------------------------------------
// E2E arm: a snapshot pins the tagged state distinctly (the S05 cross-check)
// ---------------------------------------------------------------------------

#[test]
fn a_snapshot_pins_the_tagged_state_distinctly() {
    let source = Arc::new(TestSource::new());
    let gateway = gateway(SNAP_SCOPES, Arc::clone(&source));
    let doc_context = ctx();
    let document_id = ingest(
        &gateway,
        &source,
        &doc_context,
        "doc-8",
        "# Notes\n\nThe fox jumps.\n",
    );
    // The revision identity before any metadata change.
    let before = get_document(&gateway, &doc_context, &document_id);
    let etag_before = before["etag"].as_str().unwrap().to_string();
    // A metadata change moves the revision identity.
    let set = ok(
        &gateway,
        "document.set_tags",
        &doc_context,
        json!({ "document_id": document_id, "tags": ["release"] }),
    );
    let etag_after = set["etag"].as_str().unwrap().to_string();
    assert_ne!(
        etag_before, etag_after,
        "the metadata change moves the etag"
    );

    // Commit the untagged revision identity, then the tagged one.
    let snap_ctx = context(TENANT, &["system:snapshot"]);
    let uri = format!("doc:{document_id}");
    let first = commit(&gateway, &snap_ctx, &[(uri.as_str(), etag_before.as_str())]);
    let second = commit(&gateway, &snap_ctx, &[(uri.as_str(), etag_after.as_str())]);

    // Both manifests are content-addressed and point at revisions, not
    // payload copies.
    for receipt in [&first, &second] {
        let manifest = &receipt["manifest"];
        let id = manifest["id"].as_str().expect("manifest id");
        assert_eq!(id.len(), 64, "the id is a sha256 hex digest: {id}");
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
        let base = &manifest["base"];
        let pinned = base[&uri].as_object().expect("the uri is pinned");
        assert_eq!(pinned.get("present").and_then(Value::as_bool), Some(true));
        let revision = pinned["revision_id"].as_str().expect("a revision id");
        assert_eq!(revision.len(), 64, "revision ids are content-addressed");
        assert!(
            pinned.get("content").is_none(),
            "no payload copy in the base (INV-19)"
        );
    }
    // The two states pin **distinct** revisions: the snapshot distinguishes
    // the tagged state from the untagged one through the revision
    // identity the metadata change moved.
    let first_revision = first["manifest"]["base"][&uri]["revision_id"]
        .as_str()
        .unwrap()
        .to_string();
    let second_revision = second["manifest"]["base"][&uri]["revision_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(
        first_revision, second_revision,
        "the tagged state is a distinct revision from the untagged one"
    );
    // The parent chain advances with the commit.
    assert_eq!(
        second["manifest"]["parent_id"].as_str().unwrap(),
        first["manifest"]["id"].as_str().unwrap(),
        "the second commit parents the first"
    );
}

/// Commit `changes` (each `uri` -> `content`) and return the receipt.
fn commit(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, changes: &[(&str, &str)]) -> Value {
    let mut context = ctx.clone();
    context.idempotency_key = Some(format!(
        "auto:snapshot_commit:{}",
        SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let list = changes
        .iter()
        .map(|(uri, content)| json!({ "uri": uri, "content": content }))
        .collect::<Vec<_>>();
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: "system.snapshot_commit".into(),
        context,
        input: json!({ "changes": list }),
    });
    let value = serde_json::to_value(response).expect("the response serializes");
    assert_eq!(value["status"], "ok", "{value}");
    value["data"].clone()
}
