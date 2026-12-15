//! End-to-end requirements lifecycle across document-intelligence operations.
//!
//! Where `dapi_matrix.rs` exercises each operation in isolation, this suite
//! drives the full lifecycle on a single timeline and asserts the operations
//! interact consistently:
//!
//! ```text
//! ingest(rev-1) ─► extract_requirements ─► verify_consistency (baseline)
//!      │                    │
//!      │                    ├─► review_requirement(Approve) with fresh etag
//!      │                    ├─► list_requirements filters reflect approval
//!      │                    └─► verify_consistency (Unverified findings shrink)
//!      ├─► extract_relations
//!      ├─► ingest(rev-2) ─► compare_revisions(rev-1 → rev-2)
//!      └─► invalidate_revision ─► search fails INDEX_STALE, content still readable
//! ```
//!
//! Invariants under test:
//! - REVIEW-01: approval requires evidence and a matching etag (optimistic concurrency).
//! - CONSISTENCY-01: consistency findings track live requirement state.
//! - PROP-09: invalidation is stale-not-delete; the document remains readable.

use std::collections::BTreeMap;
use std::sync::Arc;

use document_intelligence::domain::{
    ConsistencyCategory, DocumentIngest, DocumentRevisionDiff, DocumentSource, ExtractRelations,
    ExtractRequirements, GetDocument, GetJob, InvalidateDocumentRevision, ListRequirements,
    PageRequest, RequirementStatus, ReviewDecision, ReviewRequirement, SearchDocument,
    ValidationState, VerifyConsistency,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{
    DocumentService, DocumentSourcePort, InMemoryDocuments, EXTRACTOR_PROFILE, SCOPE_ANALYZE,
    SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ, SCOPE_REVIEW,
};
use ukma_contracts::{Consistency as WireConsistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-1";
const PROJECT: &str = "project-1";

const REV_1: &str = "\
# Overview

The system MUST keep evidence for every claim. REQ-12 applies to all modules.

A backup SHOULD run nightly.

Operators MAY disable alerts.

See [the appendix](#appendix) and [a missing section](#nope).

![diagram](diagram.png)

Appendix
========

Final words.
";

const REV_2: &str = "\
# Overview

The system MUST keep evidence for every claim. REV-12 applies to all modules.

A backup SHOULD run nightly.

Operators MAY disable alerts, etc.

See [the appendix](#appendix).

Appendix
========

Final words, revised.
";

fn docs() -> InMemoryDocuments {
    let mut store = InMemoryDocuments::new();
    store.put_text("artifact:rev-1", REV_1);
    store.put_text("artifact:rev-2", REV_2);
    store.put_text(
        "artifact:other",
        "# Other\n\nThe service MUST log every request.\n",
    );
    store
}

fn service() -> DocumentService {
    DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(docs()))
}

fn base_ctx(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-lifecycle".to_string(),
        trace_id: "trace-lifecycle".to_string(),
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

fn full_ctx() -> RequestContext {
    base_ctx(&[
        SCOPE_READ,
        SCOPE_INDEX,
        SCOPE_ANALYZE,
        SCOPE_REVIEW,
        SCOPE_INDEX_ADMIN,
    ])
}

fn source(artifact_ref: &str, revision: &str) -> DocumentSource {
    let store = docs();
    let bytes = store
        .read(&DocumentSource {
            source_uri: "file:///spec.md".to_string(),
            media_type: "text/markdown".to_string(),
            content_hash: String::new(),
            revision: revision.to_string(),
            language_hint: None,
            artifact_ref: artifact_ref.to_string(),
        })
        .expect("artifact");
    let hash = format!("sha256:{}", {
        use sha2::{Digest, Sha256};
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    });
    DocumentSource {
        source_uri: "file:///spec.md".to_string(),
        media_type: "text/markdown".to_string(),
        content_hash: hash,
        revision: revision.to_string(),
        language_hint: Some("en".to_string()),
        artifact_ref: artifact_ref.to_string(),
    }
}

fn ingest(
    svc: &DocumentService,
    ctx: &RequestContext,
    artifact_ref: &str,
    revision: &str,
) -> String {
    svc.ingest(
        ctx,
        &DocumentIngest {
            source: source(artifact_ref, revision),
            parser_profile: "markdown/1".to_string(),
            include_images: true,
            asynchronous: true,
            max_characters: None,
            media_capability: None,
        },
    )
    .expect("ingest")
    .job_id
}

fn document_id(svc: &DocumentService, ctx: &RequestContext, job_id: &str) -> String {
    svc.get_ingest_job(
        ctx,
        &GetJob {
            job_id: job_id.to_string(),
        },
    )
    .expect("job")
    .result_ref
    .expect("committed job exposes the document")
}

fn extract_ids(svc: &DocumentService, ctx: &RequestContext, document: &str) -> Vec<String> {
    svc.extract_requirements(
        ctx,
        &ExtractRequirements {
            document_id: document.to_string(),
            section_refs: Vec::new(),
            extractor_profile: EXTRACTOR_PROFILE.to_string(),
            page: PageRequest::new(50),
        },
    )
    .expect("extract")
    .items
    .into_iter()
    .map(|item| item.id)
    .collect()
}

fn unverified_findings(svc: &DocumentService, ctx: &RequestContext, document: &str) -> usize {
    svc.verify_consistency(
        ctx,
        &VerifyConsistency {
            document_refs: vec![document.to_string()],
            compare_code: false,
            max_findings: 100,
        },
    )
    .expect("consistency")
    .findings
    .into_iter()
    .filter(|finding| finding.category == ConsistencyCategory::Unverified)
    .count()
}

fn search_hits(
    svc: &DocumentService,
    ctx: &RequestContext,
    document: &str,
) -> document_intelligence::domain::Result<usize> {
    svc.search(
        ctx,
        &SearchDocument {
            tenant_id: TENANT.to_string(),
            project_id: PROJECT.to_string(),
            query: "evidence".to_string(),
            document_refs: vec![document.to_string()],
            languages: Vec::new(),
            block_kinds: Vec::new(),
            page: PageRequest::new(10),
            tags: Vec::new(),
            attrs: BTreeMap::new(),
        },
    )
    .map(|page| page.items.len())
}

// ---------------------------------------------------------------------------
// The lifecycle
// ---------------------------------------------------------------------------

#[test]
fn full_requirements_lifecycle_candidate_through_invalidation() {
    let svc = service();
    let ctx = full_ctx();

    // --- ingest rev-1 -----------------------------------------------------
    let document = document_id(&svc, &ctx, &ingest(&svc, &ctx, "artifact:rev-1", "rev-1"));
    assert!(
        svc.get_document(
            &ctx,
            &GetDocument {
                document_id: document.clone(),
                include_blocks: false,
                page: PageRequest::default(),
            },
        )
        .is_ok(),
        "document is committed and readable after ingest"
    );

    // --- extract_requirements: everything starts as an unverified candidate
    let candidates = extract_ids(&svc, &ctx, &document);
    assert!(candidates.len() >= 3, "candidates: {candidates:?}");
    let list = svc
        .list_requirements(
            &ctx,
            &ListRequirements {
                document_id: document.clone(),
                statuses: Vec::new(),
                page: PageRequest::new(50),
            },
        )
        .unwrap();
    assert!(
        list.items
            .iter()
            .all(|item| item.status == RequirementStatus::Candidate),
        "fresh extraction produces only candidates"
    );

    // --- relations resolve anchors on the same timeline -------------------
    let relations = svc
        .extract_relations(
            &ctx,
            &ExtractRelations {
                document_id: document.clone(),
                target_tenant_id: TENANT.to_string(),
                target_project_id: PROJECT.to_string(),
                relation_kinds: vec!["references".to_string()],
                extractor_profile: EXTRACTOR_PROFILE.to_string(),
                page: PageRequest::new(50),
            },
        )
        .expect("relations");
    assert_eq!(
        relations.items.len(),
        1,
        "only #appendix resolves: {:#?}",
        relations.items
    );

    // --- consistency baseline: every candidate is Unverified --------------
    let unverified_before = unverified_findings(&svc, &ctx, &document);
    assert!(unverified_before > 0);

    // --- review: approve one candidate with the fresh etag ----------------
    let candidate_id = candidates[0].clone();
    let etag = list
        .items
        .iter()
        .find(|item| item.id == candidate_id)
        .expect("candidate listed")
        .etag
        .clone();
    let receipt = svc
        .review_requirement(
            &ctx,
            &ReviewRequirement {
                candidate_id: candidate_id.clone(),
                decision: ReviewDecision::Approve,
                rationale: "matches the approved spec baseline".to_string(),
                evidence_ids: vec!["ev-lifecycle-1".to_string()],
                expected_etag: etag,
            },
        )
        .expect("review");
    assert_eq!(receipt.requirement.status, RequirementStatus::Approved);
    assert_eq!(receipt.requirement.verification, ValidationState::Verified);

    // --- the list filters now reflect the approval ------------------------
    let approved = svc
        .list_requirements(
            &ctx,
            &ListRequirements {
                document_id: document.clone(),
                statuses: vec![RequirementStatus::Approved],
                page: PageRequest::new(50),
            },
        )
        .unwrap();
    assert_eq!(approved.items.len(), 1);
    assert_eq!(approved.items[0].id, candidate_id);

    // --- consistency shrank by exactly the approved requirement -----------
    let unverified_after = unverified_findings(&svc, &ctx, &document);
    assert!(
        unverified_after < unverified_before,
        "approval must clear the Unverified finding: before={unverified_before} after={unverified_after}"
    );

    // --- rev-2 arrives; the diff classifies the delta ---------------------
    let document2 = document_id(&svc, &ctx, &ingest(&svc, &ctx, "artifact:rev-2", "rev-2"));
    let diff = svc
        .compare_revisions(
            &ctx,
            &DocumentRevisionDiff {
                from: document.clone(),
                to: document2.clone(),
            },
        )
        .expect("diff");
    assert!(!diff.changes.is_empty());

    // both revisions are searchable while fresh (search checks freshness of
    // every in-scope document before applying the ref filter)
    assert!(search_hits(&svc, &ctx, &document2).expect("rev-2 searchable") >= 1);

    // --- invalidation: stale, not deleted ---------------------------------
    let stale_etag = svc
        .document_manifest(&ctx, &document)
        .expect("manifest")
        .etag;
    svc.invalidate_revision(
        &ctx,
        &InvalidateDocumentRevision {
            document_id: document.clone(),
            reason: "superseded by rev-2".to_string(),
            expected_etag: stale_etag,
        },
    )
    .expect("invalidate");

    assert_eq!(
        search_hits(&svc, &ctx, &document).unwrap_err().code(),
        "INDEX_STALE"
    );
    assert!(
        !svc.get_document(
            &ctx,
            &GetDocument {
                document_id: document.clone(),
                include_blocks: true,
                page: PageRequest::new(2),
            },
        )
        .expect("stale document still readable")
        .blocks
        .items
        .is_empty(),
        "stale-not-delete: content survives invalidation"
    );

    // --- rev-2 itself is untouched by rev-1's invalidation ----------------
    // Its blocks are still readable; note that `document.search` checks
    // freshness of *every* in-scope document before applying the ref filter,
    // so one stale document poisons scope-wide search until it is reindexed.
    assert!(!svc
        .get_document(
            &ctx,
            &GetDocument {
                document_id: document2.clone(),
                include_blocks: true,
                page: PageRequest::new(2),
            },
        )
        .expect("rev-2 untouched")
        .blocks
        .items
        .is_empty());
    assert_eq!(
        search_hits(&svc, &ctx, &document2).unwrap_err().code(),
        "INDEX_STALE",
        "the stale rev-1 blocks scope-wide search — fail-closed, not fail-open"
    );
}

#[test]
fn lifecycle_refuses_second_review_with_stale_etag() {
    let svc = service();
    let ctx = full_ctx();
    let document = document_id(&svc, &ctx, &ingest(&svc, &ctx, "artifact:rev-1", "rev-1"));
    let candidates = extract_ids(&svc, &ctx, &document);

    let list = svc
        .list_requirements(
            &ctx,
            &ListRequirements {
                document_id: document.clone(),
                statuses: Vec::new(),
                page: PageRequest::new(50),
            },
        )
        .unwrap();
    let etag = list.items[0].etag.clone();

    // first writer wins
    svc.review_requirement(
        &ctx,
        &ReviewRequirement {
            candidate_id: candidates[0].clone(),
            decision: ReviewDecision::Approve,
            rationale: "first writer wins".to_string(),
            evidence_ids: vec!["ev-a".to_string()],
            expected_etag: etag.clone(),
        },
    )
    .expect("first review succeeds");

    // the loser reviews a still-Candidate sibling with the stale etag and is
    // refused (candidate etags are per-candidate, so it cannot match)
    assert_eq!(
        svc.review_requirement(
            &ctx,
            &ReviewRequirement {
                candidate_id: candidates[1].clone(),
                decision: ReviewDecision::Reject,
                rationale: "second writer, stale etag".to_string(),
                evidence_ids: vec!["ev-b".to_string()],
                expected_etag: etag,
            },
        )
        .unwrap_err()
        .code(),
        "ETAG_MISMATCH",
        "the loser of the race is refused; the winner's approval stands"
    );

    // and re-reviewing the already-approved winner is a state conflict
    assert_eq!(
        svc.review_requirement(
            &ctx,
            &ReviewRequirement {
                candidate_id: candidates[0].clone(),
                decision: ReviewDecision::Reject,
                rationale: "changed my mind".to_string(),
                evidence_ids: vec!["ev-c".to_string()],
                expected_etag: "\"anything\"".to_string(),
            },
        )
        .unwrap_err()
        .code(),
        "LINK_STATE_CONFLICT",
        "an approved requirement only changes with a new revision"
    );
}

#[test]
fn lifecycle_rejects_cross_tenant_relation_targets() {
    let svc = service();
    let ctx = full_ctx();
    let document = document_id(&svc, &ctx, &ingest(&svc, &ctx, "artifact:rev-1", "rev-1"));
    assert_eq!(
        svc.extract_relations(
            &ctx,
            &ExtractRelations {
                document_id: document,
                target_tenant_id: "tenant-other".to_string(),
                target_project_id: PROJECT.to_string(),
                relation_kinds: Vec::new(),
                extractor_profile: EXTRACTOR_PROFILE.to_string(),
                page: PageRequest::default(),
            },
        )
        .unwrap_err()
        .code(),
        "CROSS_SCOPE_DENIED",
        "tenant isolation holds mid-lifecycle"
    );
}
