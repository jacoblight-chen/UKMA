//! RM-E1: the six document events the operation registry declares
//! (`document.ingest.accepted`, `document.ingest.cancelled`,
//! `document.extraction.proposed`, `document.relation.proposed`,
//! `document.requirement.reviewed`, `document.revision.stale`) had no publish
//! point — a subscriber (projection, audit, SSE) never saw them.
//!
//! - positive: each operation enqueues its registered event on the durable
//!   outbox through the service's sink;
//! - negative: the payload is closed (§40.6) — the document's text never
//!   travels on the event;
//! - failure: with no outbox attached the operations still succeed and publish
//!   nothing (the in-memory shape is an honest no-op, INV-06).

use std::sync::Arc;

use document_intelligence::domain::{
    DocumentIngest, DocumentSource, ExtractRelations, ExtractRequirements,
    InvalidateDocumentRevision, ListRequirements, PageRequest, ReviewDecision, ReviewRequirement,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{
    DocumentService, DocumentSourcePort, InMemoryDocuments, EXTRACTOR_PROFILE, SCOPE_ANALYZE,
    SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ, SCOPE_REVIEW,
};
use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use ukma_contracts::{Consistency as WireConsistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-e1";
const PROJECT: &str = "project-e1";

const BODY: &str = "\
# Overview

The system MUST keep evidence for every claim. REQ-12 applies to all modules.

See [the appendix](#appendix).
";

fn docs() -> InMemoryDocuments {
    let mut store = InMemoryDocuments::new();
    store.put_text("artifact:rev-1", BODY);
    store.put_text(
        "artifact:rev-2",
        "# Second\n\nThe service MUST log every request.\n",
    );
    store
}

fn service(outbox: Option<Arc<InMemoryOutbox>>) -> DocumentService {
    let service = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(docs()));
    match outbox {
        Some(outbox) => service.with_outbox(outbox),
        None => service,
    }
}

fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-e1".to_string(),
        trace_id: "trace-e1".to_string(),
        scope: ScopeRef {
            tenant_id: TENANT.to_string(),
            project_id: PROJECT.to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-e1".to_string(),
        scopes: vec![
            SCOPE_READ.to_string(),
            SCOPE_INDEX.to_string(),
            SCOPE_ANALYZE.to_string(),
            SCOPE_REVIEW.to_string(),
            SCOPE_INDEX_ADMIN.to_string(),
        ],
        deadline_at: None,
        consistency: WireConsistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn source(artifact_ref: &str, revision: &str) -> DocumentSource {
    let store = docs();
    let probe = DocumentSource {
        source_uri: "file:///spec.md".to_string(),
        media_type: "text/markdown".to_string(),
        content_hash: String::new(),
        revision: revision.to_string(),
        language_hint: None,
        artifact_ref: artifact_ref.to_string(),
    };
    let bytes = store.read(&probe).expect("artifact");
    let hash = format!("sha256:{}", {
        use sha2::{Digest, Sha256};
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    });
    DocumentSource {
        content_hash: hash,
        language_hint: Some("en".to_string()),
        ..probe
    }
}

fn events(outbox: &InMemoryOutbox) -> Vec<String> {
    outbox
        .pending(&ctx().scope, "domain-events", 64)
        .expect("pending reads")
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

/// Positive + negative: the whole lifecycle publishes all six events, and no
/// payload carries the document's text.
#[test]
fn the_document_lifecycle_publishes_its_six_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let svc = service(Some(outbox.clone()));
    let ctx = ctx();

    // ingest → document.ingest.accepted
    let job_id = svc
        .ingest(
            &ctx,
            &DocumentIngest {
                source: source("artifact:rev-1", "rev-1"),
                parser_profile: "markdown/1".to_string(),
                include_images: true,
                asynchronous: true,
                max_characters: None,
                media_capability: None,
            },
        )
        .expect("ingest")
        .job_id;
    let document = svc
        .get_ingest_job(
            &ctx,
            &document_intelligence::domain::GetJob {
                job_id: job_id.clone(),
            },
        )
        .expect("job")
        .result_ref
        .expect("committed job exposes the document");

    // extract_requirements → document.extraction.proposed
    let extracted = svc
        .extract_requirements(
            &ctx,
            &ExtractRequirements {
                document_id: document.clone(),
                section_refs: Vec::new(),
                extractor_profile: EXTRACTOR_PROFILE.to_string(),
                page: PageRequest::new(50),
            },
        )
        .expect("extract");
    let candidate = extracted.items.first().expect("a candidate").id.clone();

    // review_requirement → document.requirement.reviewed
    let listed = svc
        .list_requirements(
            &ctx,
            &ListRequirements {
                document_id: document.clone(),
                statuses: Vec::new(),
                page: PageRequest::new(50),
            },
        )
        .expect("list");
    let etag = listed
        .items
        .iter()
        .find(|item| item.id == candidate)
        .expect("candidate listed")
        .etag
        .clone();
    svc.review_requirement(
        &ctx,
        &ReviewRequirement {
            candidate_id: candidate,
            decision: ReviewDecision::Approve,
            rationale: "matches the approved spec baseline".to_string(),
            evidence_ids: vec!["ev-e1".to_string()],
            expected_etag: etag,
        },
    )
    .expect("review");

    // extract_relations → document.relation.proposed
    svc.extract_relations(
        &ctx,
        &ExtractRelations {
            document_id: document.clone(),
            relation_kinds: Vec::new(),
            extractor_profile: EXTRACTOR_PROFILE.to_string(),
            target_tenant_id: TENANT.to_string(),
            target_project_id: PROJECT.to_string(),
            page: PageRequest::new(50),
        },
    )
    .expect("relations");

    // invalidate_revision → document.revision.stale
    let document_etag = svc
        .get_document(
            &ctx,
            &document_intelligence::domain::GetDocument {
                document_id: document.clone(),
                include_blocks: false,
                page: PageRequest::new(1),
            },
        )
        .expect("document")
        .etag;
    svc.invalidate_revision(
        &ctx,
        &InvalidateDocumentRevision {
            document_id: document.clone(),
            reason: "the source moved on".to_string(),
            expected_etag: document_etag,
        },
    )
    .expect("invalidated");

    // cancel_ingest_job → document.ingest.cancelled
    let second = svc
        .submit_ingest(
            &ctx,
            &DocumentIngest {
                source: source("artifact:rev-2", "rev-2"),
                parser_profile: "markdown/1".to_string(),
                include_images: true,
                asynchronous: true,
                max_characters: None,
                media_capability: None,
            },
        )
        .expect("second job submitted")
        .job_id;
    svc.cancel_ingest_job(
        &ctx,
        &document_intelligence::domain::CancelJob {
            job_id: second,
            reason: "the operator cancelled it".to_string(),
        },
    )
    .expect("cancelled");

    let published = events(&outbox);
    for event in [
        "document.ingest.accepted",
        "document.ingest.cancelled",
        "document.extraction.proposed",
        "document.relation.proposed",
        "document.requirement.reviewed",
        "document.revision.stale",
    ] {
        assert!(
            published.contains(&event.to_string()),
            "`{event}` was never enqueued: {published:?}"
        );
    }
    for event in &published {
        let payload = outbox
            .pending(&ctx.scope, "domain-events", 64)
            .expect("pending reads")
            .into_iter()
            .find(|candidate| candidate.event_type == *event)
            .expect("the event is pending")
            .payload
            .to_string();
        assert!(
            !payload.contains("keep evidence for every claim"),
            "{event} payload must be closed: {payload}"
        );
    }
}

/// Positive + negative + failure: the three operations that carry the
/// remaining registered document events publish them
/// (`document.tags.updated`, `document.attrs.updated`,
/// `document.index.rebuilt`), a no-op metadata re-set publishes nothing, and no
/// payload carries the tag/attribute values.
#[test]
fn metadata_and_reindex_operations_publish_their_events() {
    use document_intelligence::domain::{ReindexDocument, ReindexMode, SetDocAttrs, SetDocTags};
    use std::collections::BTreeMap;

    let outbox = Arc::new(InMemoryOutbox::new());
    let svc = service(Some(outbox.clone()));
    let ctx = ctx();

    let job_id = svc
        .ingest(
            &ctx,
            &DocumentIngest {
                source: source("artifact:rev-1", "rev-1"),
                parser_profile: "markdown/1".to_string(),
                include_images: true,
                asynchronous: true,
                max_characters: None,
                media_capability: None,
            },
        )
        .expect("ingest")
        .job_id;
    let document = svc
        .get_ingest_job(&ctx, &document_intelligence::domain::GetJob { job_id })
        .expect("job")
        .result_ref
        .expect("committed job exposes the document");

    // set_document_tags → document.tags.updated (exactly once)
    svc.set_document_tags(
        &ctx,
        &SetDocTags {
            document_id: document.clone(),
            tags: vec!["tag-text-marker".to_string()],
        },
    )
    .expect("tags");
    // A no-op re-set changes nothing, so nothing is published.
    let repeat = svc
        .set_document_tags(
            &ctx,
            &SetDocTags {
                document_id: document.clone(),
                tags: vec!["tag-text-marker".to_string()],
            },
        )
        .expect("tags noop");
    assert!(!repeat.changed, "the second set must be a no-op");

    // set_document_attrs → document.attrs.updated
    svc.set_document_attrs(
        &ctx,
        &SetDocAttrs {
            document_id: document.clone(),
            attrs: BTreeMap::from([("owner".to_string(), "attr-value-marker".to_string())]),
        },
    )
    .expect("attrs");

    // document_reindex → document.index.rebuilt
    svc.document_reindex(
        &ctx,
        &ReindexDocument {
            document_id: document.clone(),
            mode: ReindexMode::Vector,
        },
    )
    .expect("reindex");

    let pending = outbox
        .pending(&ctx.scope, "domain-events", 64)
        .expect("pending reads");
    let published: Vec<String> = pending
        .iter()
        .map(|event| event.event_type.clone())
        .collect();

    for event in [
        "document.tags.updated",
        "document.attrs.updated",
        "document.index.rebuilt",
    ] {
        let count = published.iter().filter(|name| *name == event).count();
        assert_eq!(count, 1, "`{event}` must be enqueued once: {published:?}");
    }

    for event in &pending {
        let payload = event.payload.to_string();
        assert!(
            !payload.contains("tag-text-marker"),
            "{} payload must carry a count, not the tags: {payload}",
            event.event_type
        );
        assert!(
            !payload.contains("attr-value-marker"),
            "{} payload must carry a count, not a value: {payload}",
            event.event_type
        );
        assert!(
            !payload.contains("keep evidence for every claim"),
            "{} payload must be closed: {payload}",
            event.event_type
        );
    }
}

/// Failure (INV-06): without an outbox the same operations still succeed and
/// nothing is published — the in-memory shape is an honest no-op.
#[test]
fn without_an_outbox_the_operations_still_succeed() {
    let svc = service(None);
    let ctx = ctx();
    let job_id = svc
        .ingest(
            &ctx,
            &DocumentIngest {
                source: source("artifact:rev-1", "rev-1"),
                parser_profile: "markdown/1".to_string(),
                include_images: true,
                asynchronous: true,
                max_characters: None,
                media_capability: None,
            },
        )
        .expect("ingest succeeds without a sink")
        .job_id;
    assert!(!job_id.is_empty());
}
