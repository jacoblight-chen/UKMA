//! S12-S08 reindex contract tests (G-208).
//!
//! Covers the two reindex seams (`document.reindex`, `system.reindex`) and the
//! end-to-end reindex pipeline. Invariants asserted:
//! - a reindex re-parses the *current* source and reports `changed` honestly
//!   (true when the bytes changed, false when they did not);
//! - `vector` mode re-parses the retained artifact and never reads the source;
//! - `semantic`/`full` modes fail closed when the source is gone, preserving
//!   the previous index;
//! - reindex requires `document:index` (FORBIDDEN otherwise); a missing
//!   document is `NotFound`;
//! - a system reindex walks every in-scope document (in id order), advances the
//!   job to `ready`, contains a per-document failure (the walk continues and the
//!   failure is reported, never silent), honours cancellation (leaving the job
//!   `cancelled`) and exposes the checkpoint as the last processed document.
//!
//! The source is wrapped in [`TestSource`] so a test can make an artifact
//! disappear, mutate its bytes (re-reads then see the new bytes because the
//! request hash is the placeholder, which skips hash verification), and arm the
//! cancel gate on a specific read.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use document_intelligence::domain::{
    DocumentError, DocumentIngest, DocumentSource, GetDocument, GetJob, PageRequest,
    ReindexDocument, ReindexMode, ReindexSystem, SearchDocument,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{
    DocumentService, DocumentSourcePort, InMemoryDocuments, SCOPE_INDEX, SCOPE_READ,
};
use ukma_contracts::{Consistency as WireConsistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-1";
const PROJECT: &str = "project-1";

/// The cancel-gate arming configuration: arm `gate` on the Nth read.
type Arm = (Arc<AtomicBool>, u64);

/// A source port that can (a) make an artifact disappear per-ref, (b) expose a
/// global fail flag, (c) count reads, and (d) arm the cancel gate on a specific
/// read. Delegates the actual byte read to an [`InMemoryDocuments`] store.
#[derive(Clone)]
struct TestSource {
    inner: Arc<Mutex<InMemoryDocuments>>,
    fail: Arc<AtomicBool>,
    fail_refs: Arc<Mutex<BTreeSet<String>>>,
    reads: Arc<AtomicU64>,
    arm_at: Arc<Mutex<Option<Arm>>>,
}

impl TestSource {
    fn new(store: InMemoryDocuments) -> Self {
        Self {
            inner: Arc::new(Mutex::new(store)),
            fail: Arc::new(AtomicBool::new(false)),
            fail_refs: Arc::new(Mutex::new(BTreeSet::new())),
            reads: Arc::new(AtomicU64::new(0)),
            arm_at: Arc::new(Mutex::new(None)),
        }
    }

    /// Overwrite an artifact's bytes; subsequent reads see the new bytes.
    fn update(&self, artifact_ref: &str, text: &str) {
        self.inner
            .lock()
            .expect("store")
            .put_text(artifact_ref, text);
    }

    /// Make a specific artifact unreadable (source 404).
    fn fail_ref(&self, artifact_ref: &str) {
        self.fail_refs
            .lock()
            .expect("fail_refs")
            .insert(artifact_ref.to_string());
    }

    /// Reset the read counter (used to target a reindex read after the ingests).
    fn reset_reads(&self) {
        self.reads.store(0, Ordering::SeqCst);
    }

    /// Arm the cancel gate on the Nth read (1-based, after the last reset).
    fn set_arm(&self, gate: Arc<AtomicBool>, nth: u64) {
        *self.arm_at.lock().expect("arm_at") = Some((gate, nth));
    }
}

impl DocumentSourcePort for TestSource {
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>, DocumentError> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((gate, at)) = self.arm_at.lock().expect("arm_at").as_ref() {
            if n == *at {
                gate.store(true, Ordering::SeqCst);
            }
        }
        if self.fail.load(Ordering::SeqCst)
            || self
                .fail_refs
                .lock()
                .expect("fail_refs")
                .contains(&source.artifact_ref)
        {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            });
        }
        self.inner.lock().expect("store").read(source)
    }
}

fn build(source: TestSource, gate: Option<Arc<AtomicBool>>) -> DocumentService {
    let svc = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(source));
    match gate {
        Some(gate) => svc.with_cancel_signal(gate),
        None => svc,
    }
}

/// A context carrying `document:read` + `document:index` (the ingest seam needs
/// `index`; the introspection seam needs `read`).
fn index_read_ctx() -> RequestContext {
    ctx_with(&[SCOPE_READ, SCOPE_INDEX])
}

fn ctx_with(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-reindex".to_string(),
        trace_id: "trace-reindex".to_string(),
        scope: ScopeRef {
            tenant_id: TENANT.to_string(),
            project_id: PROJECT.to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: WireConsistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// Build a source request with the placeholder hash so [`InMemoryDocuments::read`]
/// skips hash verification and returns the *current* bytes (lets a test mutate
/// stored bytes and have the reindex see them).
fn make_source(artifact_ref: &str, revision: &str) -> DocumentSource {
    DocumentSource {
        source_uri: "file:///doc.md".to_string(),
        media_type: "text/markdown".to_string(),
        content_hash: "sha256:placeholder".to_string(),
        revision: revision.to_string(),
        language_hint: Some("en".to_string()),
        artifact_ref: artifact_ref.to_string(),
    }
}

/// Build a service over a fresh store holding the given artifacts.
fn rig(artifacts: &[(&str, &str)]) -> (DocumentService, TestSource) {
    let mut store = InMemoryDocuments::new();
    for (ref_, text) in artifacts {
        store.put_text(ref_, text);
    }
    let source = TestSource::new(store);
    (build(source.clone(), None), source)
}

/// Like [`rig`] but wires a cancel signal into the service.
fn rig_with_gate(artifacts: &[(&str, &str)]) -> (DocumentService, TestSource, Arc<AtomicBool>) {
    let mut store = InMemoryDocuments::new();
    for (ref_, text) in artifacts {
        store.put_text(ref_, text);
    }
    let source = TestSource::new(store);
    let gate = Arc::new(AtomicBool::new(false));
    (build(source.clone(), Some(gate.clone())), source, gate)
}

/// Ingest an artifact and return the resulting document id.
fn ingest(svc: &DocumentService, ctx: &RequestContext, artifact_ref: &str) -> String {
    let handle = svc
        .ingest(
            ctx,
            &DocumentIngest {
                source: make_source(artifact_ref, "rev-1"),
                parser_profile: "markdown/1".to_string(),
                include_images: true,
                asynchronous: true,
                max_characters: None,
                media_capability: None,
            },
        )
        .expect("ingest");
    svc.get_ingest_job(
        ctx,
        &GetJob {
            job_id: handle.job_id.clone(),
        },
    )
    .expect("job")
    .result_ref
    .expect("committed job exposes the document")
}

fn reindex(
    svc: &DocumentService,
    ctx: &RequestContext,
    document_id: &str,
    mode: ReindexMode,
) -> Result<document_intelligence::domain::ReindexResult, DocumentError> {
    svc.document_reindex(
        ctx,
        &ReindexDocument {
            document_id: document_id.to_string(),
            mode,
        },
    )
}

fn system_reindex(
    svc: &DocumentService,
    ctx: &RequestContext,
    mode: ReindexMode,
) -> document_intelligence::domain::ReindexReport {
    svc.system_reindex(ctx, &ReindexSystem { mode })
        .expect("system reindex")
}

fn job_stage(svc: &DocumentService, ctx: &RequestContext, job_id: &str) -> String {
    svc.get_ingest_job(
        ctx,
        &GetJob {
            job_id: job_id.to_string(),
        },
    )
    .expect("job")
    .stage
}

/// The block texts of a document, in order (the index as read back).
fn block_texts(svc: &DocumentService, ctx: &RequestContext, document_id: &str) -> Vec<String> {
    svc.get_document(
        ctx,
        &GetDocument {
            document_id: document_id.to_string(),
            include_blocks: true,
            page: PageRequest {
                cursor: None,
                limit: 200,
            },
        },
    )
    .expect("get_document")
    .blocks
    .items
    .iter()
    .filter_map(|block| block.text.clone())
    .collect()
}

fn search_hits(svc: &DocumentService, ctx: &RequestContext, query: &str) -> usize {
    svc.search(
        ctx,
        &SearchDocument {
            tenant_id: TENANT.to_string(),
            project_id: PROJECT.to_string(),
            query: query.to_string(),
            document_refs: Vec::new(),
            languages: Vec::new(),
            block_kinds: Vec::new(),
            page: PageRequest {
                cursor: None,
                limit: 200,
            },
            tags: Vec::new(),
            attrs: BTreeMap::new(),
        },
    )
    .expect("search")
    .items
    .len()
}

// ---------------------------------------------------------------------------
// document.reindex
// ---------------------------------------------------------------------------

#[test]
fn reindex_document_reparses_updated_source_reports_changed() {
    let (svc, source) = rig(&[("art:1", "# A\n\nalpha content\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    source.update("art:1", "# A\n\nbeta content\n");

    let res = reindex(&svc, &ctx, &doc_id, ReindexMode::Full).expect("reindex");
    assert!(res.changed, "a mutated source must report changed=true");
    assert_eq!(res.mode, "full");
    assert!(
        res.generation.starts_with("gen-"),
        "a new generation is minted"
    );
    assert!(res.block_count > 0);
    assert!(!res.content_hash.is_empty());
    // The reindexed index reflects the updated source.
    let texts = block_texts(&svc, &ctx, &doc_id);
    assert!(
        texts.iter().any(|t| t.contains("beta")),
        "the reindex must reflect the updated source"
    );
}

#[test]
fn reindex_document_unchanged_source_reports_not_changed() {
    let (svc, _) = rig(&[("art:1", "# A\n\nstable content\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    let first = reindex(&svc, &ctx, &doc_id, ReindexMode::Full).expect("reindex");
    assert!(
        !first.changed,
        "reindexing unchanged bytes must report changed=false"
    );

    // A second reindex (different mode, same bytes) is also unchanged.
    let second = reindex(&svc, &ctx, &doc_id, ReindexMode::Semantic).expect("reindex");
    assert!(!second.changed);
}

#[test]
fn reindex_document_missing_source_fails_closed() {
    let (svc, source) = rig(&[("art:1", "# A\n\ncontent\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    source.fail_ref("art:1"); // the source disappears

    let err = reindex(&svc, &ctx, &doc_id, ReindexMode::Semantic).unwrap_err();
    assert!(
        matches!(err, DocumentError::SourceUnavailable { .. }),
        "a missing source must fail closed: {err:?}"
    );
    // The previous index is preserved, not corrupted.
    let texts = block_texts(&svc, &ctx, &doc_id);
    assert!(
        texts.iter().any(|t| t.contains("content")),
        "fail-closed must preserve the previous index"
    );
}

#[test]
fn reindex_document_vector_mode_uses_retained_artifact() {
    let (svc, source) = rig(&[("art:1", "# A\n\nretained content\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    // The source becomes unreadable; vector mode must not need it (it re-parses
    // the retained artifact, so no source read occurs).
    source.fail_ref("art:1");

    let res = reindex(&svc, &ctx, &doc_id, ReindexMode::Vector)
        .expect("vector reindex uses the retained artifact, not the source");
    assert_eq!(res.mode, "vector");
    assert!(
        !res.changed,
        "the retained artifact equals the ingested bytes"
    );
}

#[test]
fn reindex_document_requires_index_scope() {
    let (svc, _) = rig(&[("art:1", "# A\n\ncontent\n")]);
    let ingest_ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ingest_ctx, "art:1");

    let ctx = ctx_with(&[SCOPE_READ]); // no document:index
    let err = reindex(&svc, &ctx, &doc_id, ReindexMode::Full).unwrap_err();
    assert!(
        matches!(err, DocumentError::Forbidden { .. }),
        "a reindex without document:index must be FORBIDDEN: {err:?}"
    );
}

#[test]
fn reindex_document_unknown_document_not_found() {
    let (svc, _) = rig(&[]);
    let ctx = index_read_ctx();

    let err = reindex(&svc, &ctx, "does-not-exist", ReindexMode::Full).unwrap_err();
    assert!(
        matches!(err, DocumentError::NotFound { .. }),
        "reindexing a missing document must be NotFound: {err:?}"
    );
}

// ---------------------------------------------------------------------------
// system.reindex
// ---------------------------------------------------------------------------

#[test]
fn system_reindex_reindexes_all_in_scope_documents_to_ready() {
    let (svc, _) = rig(&[
        ("art:1", "# A\n\ndoc one\n"),
        ("art:2", "# B\n\ndoc two\n"),
        ("art:3", "# C\n\ndoc three\n"),
    ]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");
    ingest(&svc, &ctx, "art:3");

    let report = system_reindex(&svc, &ctx, ReindexMode::Full);
    assert_eq!(report.total, 3);
    assert_eq!(
        report.processed, 3,
        "every in-scope document must be reindexed"
    );
    assert_eq!(report.failed, 0);
    assert!(!report.cancelled);
    assert_eq!(report.results.len(), 3);
    assert!(report.results.iter().all(|r| r.status == "ok"));

    // The job is advanced to `ready`.
    assert_eq!(job_stage(&svc, &ctx, &report.job_id), "ready");
}

#[test]
fn system_reindex_single_document_failure_is_contained_and_reported() {
    let (svc, source) = rig(&[("art:1", "# A\n\ndoc one\n"), ("art:2", "# B\n\ndoc two\n")]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");

    // doc-2's source disappears: the walk must continue and report the failure
    // (never silent), and the job still completes.
    source.fail_ref("art:2");

    let report = system_reindex(&svc, &ctx, ReindexMode::Semantic);
    assert_eq!(report.total, 2);
    assert_eq!(report.processed, 1, "the first document still reindexes");
    assert_eq!(
        report.failed, 1,
        "the failed document is contained, not fatal"
    );
    assert!(!report.cancelled);
    assert_eq!(report.results.len(), 2, "every document has a report entry");
    assert!(
        report.results.iter().any(|r| r.status == "failed"),
        "the failure must be reported, never silent"
    );
    assert!(
        report
            .results
            .iter()
            .all(|r| r.status == "ok" || r.status == "failed"),
        "report entries are always well-formed"
    );
    // The job still advances to ready (the failure is not fatal).
    assert_eq!(job_stage(&svc, &ctx, &report.job_id), "ready");
}

#[test]
fn system_reindex_requires_index_scope() {
    let (svc, _) = rig(&[("art:1", "# A\n\ncontent\n")]);
    let ingest_ctx = index_read_ctx();
    ingest(&svc, &ingest_ctx, "art:1");

    let ctx = ctx_with(&[SCOPE_READ]); // no document:index
    let err = svc
        .system_reindex(
            &ctx,
            &ReindexSystem {
                mode: ReindexMode::Full,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, DocumentError::Forbidden { .. }),
        "a system reindex without document:index must be FORBIDDEN: {err:?}"
    );
}

#[test]
fn system_reindex_cancel_leaves_job_cancelled_with_partial_result() {
    let (svc, source, gate) =
        rig_with_gate(&[("art:1", "# A\n\ndoc one\n"), ("art:2", "# B\n\ndoc two\n")]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");

    // Arm the cancel gate on the first reindex read (doc-1). doc-1 then
    // completes; the walk hits the gate before doc-2 and cancels.
    source.reset_reads();
    source.set_arm(gate, 1);

    let report = system_reindex(&svc, &ctx, ReindexMode::Full);
    assert_eq!(report.total, 2);
    assert_eq!(report.processed, 1, "doc-1 reindexes before the gate fires");
    assert!(
        report.cancelled,
        "the walk must stop and report cancellation"
    );
    assert!(
        report.failed < 1,
        "cancellation is not a per-document failure"
    );

    // The job is left `cancelled` (observable via the introspection seam).
    assert_eq!(job_stage(&svc, &ctx, &report.job_id), "cancelled");
}

#[test]
fn begin_system_reindex_returns_a_receipt_and_cancel_stops_the_walk() {
    let (svc, _source, _gate) =
        rig_with_gate(&[("art:1", "# A\n\ndoc one\n"), ("art:2", "# B\n\ndoc two\n")]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");

    // The first half: a receipt, before any document is walked.
    let receipt = svc
        .begin_system_reindex(
            &ctx,
            &ReindexSystem {
                mode: ReindexMode::Full,
            },
        )
        .expect("begin");
    assert_eq!(
        receipt.state, "running",
        "the receipt reports the job running"
    );
    assert_eq!(receipt.total, 2);
    assert_eq!(receipt.processed, 0, "the walk has not started");
    assert!(receipt.results.is_empty());

    // A cancel between the halves stops the walk before its first document.
    svc.cancel_system_reindex(&receipt.job_id);
    let report = svc
        .complete_system_reindex(&ctx, &receipt.job_id, ReindexMode::Full)
        .expect("complete");
    assert!(report.cancelled, "the walk stopped at the gate");
    assert_eq!(report.processed, 0, "no document was walked");
    assert_eq!(report.state, "cancelled");
    assert_eq!(job_stage(&svc, &ctx, &report.job_id), "cancelled");
}

#[test]
fn completing_an_unknown_reindex_job_is_not_found() {
    let (svc, _source) = rig(&[("art:1", "# A\n\ndoc one\n")]);
    let ctx = index_read_ctx();
    let err = svc
        .complete_system_reindex(&ctx, "reindex-never-begun", ReindexMode::Full)
        .unwrap_err();
    assert!(
        matches!(err, DocumentError::NotFound { .. }),
        "an unknown job must be NotFound, not a silent no-op: {err:?}"
    );
}

#[test]
fn system_reindex_checkpoint_is_last_processed_document() {
    let (svc, _) = rig(&[("art:1", "# A\n\ndoc one\n"), ("art:2", "# B\n\ndoc two\n")]);
    let ctx = index_read_ctx();
    let doc1 = ingest(&svc, &ctx, "art:1");
    let doc2 = ingest(&svc, &ctx, "art:2");

    let report = system_reindex(&svc, &ctx, ReindexMode::Full);
    // The checkpoint is the last (max) document id in the sorted walk.
    let last = report.results.last().expect("results");
    assert_eq!(
        report.checkpoint.as_deref(),
        Some(last.document_id.as_str()),
        "the checkpoint must be the last processed document id"
    );
    // The walk covered both documents, in (sorted) id order.
    let ids: Vec<&str> = report
        .results
        .iter()
        .map(|r| r.document_id.as_str())
        .collect();
    let mut expected = vec![doc1.as_str(), doc2.as_str()];
    expected.sort_unstable();
    assert_eq!(ids, expected, "documents are walked in sorted id order");
}

// ---------------------------------------------------------------------------
// end-to-end reindex
// ---------------------------------------------------------------------------

#[test]
fn reindex_e2e_reflects_new_content_in_search_and_get() {
    let (svc, source) = rig(&[("art:1", "# A\n\nalpha only\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    // Before the reindex, only the original term is searchable.
    assert_eq!(search_hits(&svc, &ctx, "alpha"), 1);

    source.update("art:1", "# A\n\nbeta only\n");
    reindex(&svc, &ctx, &doc_id, ReindexMode::Full).expect("reindex");

    // The reindex is reflected in both read-back seams.
    assert_eq!(
        search_hits(&svc, &ctx, "beta"),
        1,
        "the new term must be searchable after the reindex"
    );
    let texts = block_texts(&svc, &ctx, &doc_id);
    assert!(
        texts.iter().any(|t| t.contains("beta")),
        "get_document must reflect the reindexed content"
    );
}

#[test]
fn reindex_e2e_two_reindexes_are_byte_identical() {
    let (svc, _) = rig(&[("art:1", "# A\n\nstable content\n")]);
    let ctx = index_read_ctx();
    let doc_id = ingest(&svc, &ctx, "art:1");

    let first = reindex(&svc, &ctx, &doc_id, ReindexMode::Full).expect("reindex 1");
    let texts_first = block_texts(&svc, &ctx, &doc_id);

    let second = reindex(&svc, &ctx, &doc_id, ReindexMode::Full).expect("reindex 2");
    let texts_second = block_texts(&svc, &ctx, &doc_id);

    assert!(
        !first.changed && !second.changed,
        "unchanged bytes must report changed=false on both reindexes"
    );
    assert_eq!(
        texts_first, texts_second,
        "two consecutive reindexes of the same bytes must be byte-identical"
    );
    assert_eq!(
        first.content_hash, second.content_hash,
        "the content identity must be stable across reindexes"
    );
}

#[test]
fn reindex_e2e_system_is_fail_closed() {
    let (svc, source) = rig(&[("art:1", "# A\n\nkept\n"), ("art:2", "# B\n\ngone\n")]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");

    source.fail_ref("art:2"); // doc-2's source disappears

    let report = system_reindex(&svc, &ctx, ReindexMode::Full);
    assert_eq!(report.processed, 1);
    assert_eq!(
        report.failed, 1,
        "the gone source is contained and reported"
    );
    assert!(
        report.results.iter().any(|r| r.status == "failed"),
        "the failure must surface in the report (never silent)"
    );
    // The surviving document's index is intact and readable.
    let kept = report
        .results
        .iter()
        .find(|r| r.status == "ok")
        .expect("an ok entry");
    let texts = block_texts(&svc, &ctx, &kept.document_id);
    assert!(
        texts.iter().any(|t| t.contains("kept")),
        "the surviving document's index must be preserved"
    );
}

#[test]
fn reindex_e2e_partial_completion_is_reported_per_document() {
    let (svc, source) = rig(&[("art:1", "# A\n\ndoc one\n"), ("art:2", "# B\n\ndoc two\n")]);
    let ctx = index_read_ctx();
    ingest(&svc, &ctx, "art:1");
    ingest(&svc, &ctx, "art:2");

    source.fail_ref("art:1"); // doc-1 fails; doc-2 succeeds

    let report = system_reindex(&svc, &ctx, ReindexMode::Semantic);
    assert_eq!(report.total, 2);
    assert_eq!(report.processed, 1, "the good document still reindexes");
    assert_eq!(report.failed, 1, "the failed document is reported");
    // Per-document: exactly one `ok` and one `failed` (the walk is in sorted id
    // order, so we assert the counts, not a fixed position).
    let statuses: Vec<&str> = report.results.iter().map(|r| r.status.as_str()).collect();
    assert_eq!(
        statuses.iter().filter(|s| **s == "ok").count(),
        1,
        "exactly one document succeeds"
    );
    assert_eq!(
        statuses.iter().filter(|s| **s == "failed").count(),
        1,
        "exactly one document is reported as failed"
    );
    // The failed entry carries an error (never silent).
    let failed = report
        .results
        .iter()
        .find(|r| r.status == "failed")
        .expect("a failed entry");
    assert!(
        failed.error.as_deref().is_some_and(|e| !e.is_empty()),
        "the failed entry must carry an error, not be silent"
    );
}
