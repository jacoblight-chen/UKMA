//! `document.layers` (DAPI-19) contract tests ??tripstream C1 (ADR-090).
//!
//! The L0/L1/L2 layered context contract on `document.*`: L0 is the first
//! heading joined with its first paragraph (200 chars, word boundary), L1
//! the first heading plus successive text blocks (1000 chars, word
//! boundary), L2 the full block text in document order.

use std::sync::Arc;

use document_intelligence::domain::{
    ContextLevel, DocumentIngest, DocumentLayers, DocumentSource, GetJob,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{
    DocumentService, DocumentSourcePort, InMemoryDocuments, SCOPE_INDEX, SCOPE_READ,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-1";
const PROJECT: &str = "project-1";

const MARKDOWN: &str = "\
# Overview

The system MUST keep evidence for every claim. REQ-12 applies to all modules.

A backup SHOULD run nightly. Operators MAY disable alerts.

## Details

The first paragraph of the details section carries the primary context for
the overview layer. A second paragraph extends the bounded overview until it
is cut at a word boundary at one thousand characters. A third paragraph
continues the text so that a bounded overview never sees the tail.

The fourth paragraph exists to prove the L1 bound: the overview stops at the
first thousand characters of joined text, cut at a word boundary, and the
full detail layer (L2) carries every block in document order. The overview
layer never sees the tail of the document, which is the whole point of a
bounded intermediate tier: a caller that only needs orientation reads the
overview, a caller that needs the exact wording reads the detail layer, and
a caller that needs a one-line anchor reads the abstract. The abstract
layer is the first heading joined with the first paragraph, the overview
layer is the first heading plus successive text blocks, and the detail layer
is every text-bearing block in document order. Together the three layers
bound context size by construction rather than by a token budget.
";

fn store() -> InMemoryDocuments {
    let mut store = InMemoryDocuments::new();
    store.put_text("artifact:rev-1", MARKDOWN);
    store
}

fn service() -> (DocumentService, InMemoryDocuments) {
    let side = store();
    let svc = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(side));
    (svc, store())
}

fn ctx(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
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
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "sha256:{}",
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn ingest(svc: &DocumentService, ctx: &RequestContext, store: &InMemoryDocuments) -> String {
    let bytes = store
        .read(&DocumentSource {
            source_uri: "file:///spec.md".to_string(),
            media_type: "text/markdown".to_string(),
            content_hash: String::new(),
            revision: "rev-1".to_string(),
            language_hint: None,
            artifact_ref: "artifact:rev-1".to_string(),
        })
        .expect("artifact");
    let source = DocumentSource {
        source_uri: "file:///spec.md".to_string(),
        media_type: "text/markdown".to_string(),
        content_hash: hash(&bytes),
        revision: "rev-1".to_string(),
        language_hint: Some("en".to_string()),
        artifact_ref: "artifact:rev-1".to_string(),
    };
    let handle = svc
        .ingest(
            ctx,
            &DocumentIngest {
                source,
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
    .expect("the committed job exposes the document")
}

fn layers(document_id: &str) -> DocumentLayers {
    DocumentLayers {
        document_id: document_id.to_string(),
        level: None,
    }
}

#[test]
fn layers_none_level_returns_all_three() {
    let (svc, store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let document_id = ingest(&svc, &ctx, &store);
    let result = svc
        .document_layers(&ctx, &layers(&document_id))
        .expect("layers");
    assert!(result.abstract_line.is_some(), "L0 must be present");
    assert!(result.overview.is_some(), "L1 must be present");
    assert!(result.content.is_some(), "L2 must be present");
    assert!(
        result.block_count > 0,
        "the layer must name its block count"
    );
}

#[test]
fn layers_l0_is_one_line_bounded_and_leads_with_the_heading() {
    let (svc, store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let document_id = ingest(&svc, &ctx, &store);
    let result = svc
        .document_layers(&ctx, &layers(&document_id))
        .expect("layers");
    let l0 = result.abstract_line.expect("L0 present");
    assert!(
        l0.len() <= 200,
        "L0 is bounded to 200 chars, got {} chars",
        l0.len()
    );
    assert!(!l0.contains('\n'), "L0 is one line");
    assert!(
        l0.starts_with("Overview"),
        "the heading leads L0, got `{l0}`"
    );
}

#[test]
fn layers_l1_is_bounded_at_one_thousand_chars() {
    let (svc, store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let document_id = ingest(&svc, &ctx, &store);
    let result = svc
        .document_layers(&ctx, &layers(&document_id))
        .expect("layers");
    let l1 = result.overview.expect("L1 present");
    assert!(
        l1.len() <= 1_000,
        "L1 is bounded to 1000 chars, got {} chars",
        l1.len()
    );
    assert!(
        l1.starts_with("Overview"),
        "the heading leads L1, got `{l1}`"
    );
    assert!(!l1.ends_with(' '), "L1 has no trailing space");
}

#[test]
fn layers_l2_is_the_full_block_text() {
    let (svc, store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let document_id = ingest(&svc, &ctx, &store);
    let result = svc
        .document_layers(&ctx, &layers(&document_id))
        .expect("layers");
    let l2 = result.content.expect("L2 present");
    assert!(
        l2.len() > 1_000,
        "L2 carries the full text, got {} chars",
        l2.len()
    );
    let view = svc
        .get_document(
            &ctx,
            &document_intelligence::domain::GetDocument {
                document_id: document_id.clone(),
                include_blocks: true,
                page: document_intelligence::domain::PageRequest::new(200),
            },
        )
        .expect("document view");
    let block_text: Vec<&str> = view
        .blocks
        .items
        .iter()
        .filter_map(|block| block.text.as_deref())
        .collect();
    assert_eq!(
        l2,
        block_text.join("\n\n"),
        "L2 is the block text in document order"
    );
}

#[test]
fn layers_a_single_level_returns_only_that_layer() {
    let (svc, store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let document_id = ingest(&svc, &ctx, &store);
    let mut request = layers(&document_id);
    request.level = Some(ContextLevel::Overview);
    let result = svc.document_layers(&ctx, &request).expect("L1 read");
    assert!(result.overview.is_some(), "L1 must be present");
    assert!(
        result.abstract_line.is_none(),
        "L0 must be withheld for an L1 request"
    );
    assert!(
        result.content.is_none(),
        "L2 must be withheld for an L1 request"
    );
}

#[test]
fn layers_a_missing_document_is_not_found() {
    let (svc, _store) = service();
    let ctx = ctx(&[SCOPE_READ, SCOPE_INDEX]);
    let error = svc
        .document_layers(&ctx, &layers("missing-1"))
        .expect_err("a missing document must fail");
    assert_eq!(error.code(), "NOT_FOUND");
}

#[test]
fn layers_without_the_scope_is_forbidden() {
    let (svc, _store) = service();
    let ctx = ctx(&[]);
    let error = svc
        .document_layers(&ctx, &layers("any"))
        .expect_err("the scope is required");
    assert_eq!(error.code(), "FORBIDDEN");
}
