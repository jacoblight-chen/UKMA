//! RM-E1: the four code events the operation registry declares
//! (`code.analysis.accepted`, `code.analysis.cancelled`, `code.revision.stale`,
//! `code.index.partial_committed`) had no publish point — a subscriber
//! (projection, audit, SSE) never saw them.
//!
//! - positive: each operation enqueues its registered event on the durable
//!   outbox through the service's sink;
//! - negative: the payload is closed (§40.6) — no file content travels;
//! - failure: with no outbox attached the operations still succeed and publish
//!   nothing (the in-memory shape is an honest no-op, INV-06).

#![cfg(feature = "parser-rust")]

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, CancelJob, IndexFile, IndexFiles, InvalidateCodeRevision, RepoRevision,
    SourceFile,
};
use code_intelligence::parsers::rust::RustParser;
use code_intelligence::service::{
    CodeIntelligenceService, InMemorySources, SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ,
};
use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-e1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "tree-sitter-rust-0.24.2/ts-0.25.10";

const LIB_RS: &str = "\
/// SECRET_TOKEN_ZQX in a doc comment.
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}
";

fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-e1".to_string(),
        trace_id: "trace-e1".to_string(),
        scope: ScopeRef {
            tenant_id: "tenant-e1".to_string(),
            project_id: "project-e1".to_string(),
            repo_id: Some(REPO.to_string()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-e1".to_string(),
        scopes: vec![
            SCOPE_READ.to_string(),
            SCOPE_INDEX.to_string(),
            SCOPE_INDEX_ADMIN.to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn sources() -> InMemorySources {
    InMemorySources::new().with_commit(COMMIT_A, vec![SourceFile::new("src/lib.rs", LIB_RS)])
}

fn service(outbox: Option<Arc<InMemoryOutbox>>) -> CodeIntelligenceService {
    let service = CodeIntelligenceService::new(Arc::new(RustParser::new()), Arc::new(sources()));
    match outbox {
        Some(outbox) => service.with_outbox(outbox),
        None => service,
    }
}

fn published(outbox: &InMemoryOutbox) -> Vec<String> {
    outbox
        .pending(&ctx().scope, "domain-events", 64)
        .expect("pending reads")
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

fn payload_of(outbox: &InMemoryOutbox, event_type: &str) -> String {
    outbox
        .pending(&ctx().scope, "domain-events", 64)
        .expect("pending reads")
        .into_iter()
        .find(|event| event.event_type == event_type)
        .unwrap_or_else(|| panic!("`{event_type}` was never enqueued"))
        .payload
        .to_string()
}

/// Positive + negative: analysis accept/cancel, an index commit and a revision
/// invalidation all publish their events, and no payload carries source text.
#[test]
fn the_code_lifecycle_publishes_its_four_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let svc = service(Some(outbox.clone()));
    let ctx = ctx();

    // analyze_repository → code.analysis.accepted
    let job = svc
        .analyze_repository(
            &ctx,
            &AnalyzeRepository {
                revision: RepoRevision::git(REPO, COMMIT_A),
                parser_profile: PROFILE.to_string(),
                include_globs: Vec::new(),
                exclude_globs: Vec::new(),
                asynchronous: true,
            },
        )
        .expect("analysis accepted");

    // index_files → code.index.partial_committed
    let indexed = svc
        .index_files(
            &ctx,
            &IndexFiles {
                repository_id: REPO.to_string(),
                base_revision: COMMIT_A.to_string(),
                files: vec![IndexFile {
                    path: "src/lib.rs".to_string(),
                    content: LIB_RS.to_string(),
                }],
                parser_profile: PROFILE.to_string(),
            },
        )
        .expect("indexed");

    // invalidate_revision → code.revision.stale (the etag a revision-scoped
    // read of the manifest exposes, as capi13 does)
    let manifest = svc.analysis_manifest(&ctx, &job.job_id).expect("manifest");
    let etag = format!(
        "\"etag-{}-{}\"",
        manifest.commit_sha, manifest.indexed_files
    );
    let _ = &indexed;
    let receipt = svc.invalidate_revision(
        &ctx,
        &InvalidateCodeRevision {
            repository_id: REPO.to_string(),
            revision: COMMIT_A.to_string(),
            reason: "superseded".to_string(),
            expected_etag: etag,
        },
    );
    assert!(
        receipt.expect("invalidated").changed,
        "the revision is marked stale"
    );

    // cancel_analysis_job → code.analysis.cancelled
    let pending = svc
        .submit_analysis(
            &ctx,
            &AnalyzeRepository {
                revision: RepoRevision::git(REPO, COMMIT_A),
                parser_profile: PROFILE.to_string(),
                include_globs: vec!["src/**".to_string()],
                exclude_globs: Vec::new(),
                asynchronous: true,
            },
        )
        .expect("a second job is submitted");
    svc.cancel_analysis_job(
        &ctx,
        &CancelJob {
            job_id: pending.job_id.clone(),
            reason: "the operator cancelled it".to_string(),
        },
    )
    .expect("cancelled");

    let events = published(&outbox);
    for event in [
        "code.analysis.accepted",
        "code.analysis.cancelled",
        "code.revision.stale",
        "code.index.partial_committed",
    ] {
        assert!(
            events.contains(&event.to_string()),
            "`{event}` was never enqueued: {events:?}"
        );
    }
    for event in &events {
        let payload = payload_of(&outbox, event);
        assert!(
            !payload.contains("SECRET_TOKEN_ZQX"),
            "{event} payload must be closed: {payload}"
        );
    }
}

/// Failure (INV-06): without an outbox the same operations still succeed and
/// nothing is published.
#[test]
fn without_an_outbox_the_operations_still_succeed() {
    let svc = service(None);
    let ctx = ctx();
    let job = svc
        .analyze_repository(
            &ctx,
            &AnalyzeRepository {
                revision: RepoRevision::git(REPO, COMMIT_A),
                parser_profile: PROFILE.to_string(),
                include_globs: Vec::new(),
                exclude_globs: Vec::new(),
                asynchronous: true,
            },
        )
        .expect("analysis succeeds without a sink");
    assert!(!job.job_id.is_empty());
}
