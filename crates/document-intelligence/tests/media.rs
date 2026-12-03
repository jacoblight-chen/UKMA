//! M9-S15: media ingestion (ADR-073).
//!
//! The properties under test are the ones ADR-073 promises and the ones that go
//! wrong quietly:
//! - a deployment with no provider reports `CAPABILITY_UNAVAILABLE`, never an
//!   empty document;
//! - the format allow-list and the cost ceiling are checked around the provider,
//!   and the allow-list is checked before the bytes are read;
//! - the derivation is indexed, marked as derived, and its provenance is readable
//!   from the document itself.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use document_intelligence::domain::{DescribeMedia, DocumentSource, GetDocument, PageRequest};
use document_intelligence::media::{
    InMemoryDerivedArtifacts, MediaCapability, MediaDerivation, MediaProvider, MediaSpec,
    MAX_MEDIA_BYTES,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use document_intelligence::DocumentError;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-media";
const PROJECT: &str = "project-media";

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-media".into(),
        trace_id: "trace-media".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-media".into()),
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-media".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

/// A provider that records how often it was asked and returns fixed text.
struct StubProvider {
    capabilities: Vec<MediaCapability>,
    text: String,
    cost_units: u32,
    calls: AtomicUsize,
}

impl StubProvider {
    fn new(capabilities: Vec<MediaCapability>, text: &str) -> Arc<Self> {
        Self::cost(capabilities, text, 3)
    }

    fn cost(capabilities: Vec<MediaCapability>, text: &str, cost_units: u32) -> Arc<Self> {
        Arc::new(Self {
            capabilities,
            text: text.to_string(),
            cost_units,
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl MediaProvider for StubProvider {
    fn capabilities(&self) -> Vec<MediaCapability> {
        self.capabilities.clone()
    }

    fn describe(
        &self,
        _spec: &MediaSpec<'_>,
        bytes: &[u8],
    ) -> document_intelligence::Result<MediaDerivation> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert!(!bytes.is_empty(), "the provider must receive the bytes");
        Ok(MediaDerivation {
            text: self.text.clone(),
            provider: "stub".into(),
            model: "stub-1".into(),
            cost_units: self.cost_units,
            truncated: false,
        })
    }
}

/// A service with no media wired: the honest default for this build.
fn bare() -> DocumentService {
    DocumentService::new(
        Arc::new(DocumentParsers::new()),
        Arc::new(InMemoryDocuments::new()),
    )
}

/// A service with a provider and somewhere to put its output.
fn wired(provider: Arc<StubProvider>, artifacts: InMemoryDerivedArtifacts) -> DocumentService {
    DocumentService::new(
        Arc::new(DocumentParsers::new()),
        Arc::new(InMemoryDocuments::new()),
    )
    .with_media(provider, Arc::new(artifacts))
}

/// A service whose artifact store already holds `artifact-media`.
fn wired_with_bytes(provider: Arc<StubProvider>, bytes: &[u8]) -> (DocumentService, String) {
    let mut documents = InMemoryDocuments::new();
    let hash = documents.put("artifact-media", bytes);
    let service = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
        .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()));
    (service, hash)
}

fn request(artifact_ref: &str, media_type: &str, capability: &str) -> DescribeMedia {
    DescribeMedia {
        source: DocumentSource {
            source_uri: format!("ukma://{TENANT}/{PROJECT}/media/{artifact_ref}"),
            media_type: media_type.into(),
            content_hash: format!("sha256:{}", "0".repeat(64)),
            revision: "r1".into(),
            language_hint: Some("en".into()),
            artifact_ref: artifact_ref.into(),
        },
        capability: capability.into(),
        max_cost_units: None,
    }
}

#[test]
fn mc_media_01_a_deployment_without_a_provider_reports_capability_unavailable() {
    let service = bare();
    assert!(service.media_capabilities().is_empty());
    let error = service
        .describe_media(
            &context(&["document:index"]),
            &request("a", "image/png", "ocr"),
        )
        .expect_err("no provider");
    assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
}

#[test]
fn mc_media_02_a_provider_that_lacks_the_capability_is_also_unavailable() {
    // The provider exists but only does descriptions: asking it to transcribe is
    // still a missing capability, not an empty transcript.
    let provider = StubProvider::new(vec![MediaCapability::Description], "# x\n");
    let service = wired(provider.clone(), InMemoryDerivedArtifacts::new());
    assert_eq!(
        service.media_capabilities(),
        vec![MediaCapability::Description]
    );
    let error = service
        .describe_media(
            &context(&["document:index"]),
            &request("a", "audio/mpeg", "transcription"),
        )
        .expect_err("unsupported capability");
    assert_eq!(error.code(), "CAPABILITY_UNAVAILABLE");
    assert_eq!(provider.calls(), 0, "the provider must not be reached");
}

#[test]
fn mc_media_03_an_unsupported_media_type_is_refused_before_any_read() {
    let provider = StubProvider::new(vec![MediaCapability::Ocr], "# x\n");
    let service = wired(provider.clone(), InMemoryDerivedArtifacts::new());
    let error = service
        .describe_media(
            &context(&["document:index"]),
            &request("a", "audio/mpeg", "ocr"),
        )
        .expect_err("refused");
    assert_eq!(error.code(), "UNSUPPORTED_MEDIA_TYPE");
    assert_eq!(provider.calls(), 0, "the provider must not be reached");
}

#[test]
fn mc_media_04_an_unknown_capability_token_is_an_invalid_argument() {
    let service = wired(
        StubProvider::new(vec![MediaCapability::Ocr], "# x\n"),
        InMemoryDerivedArtifacts::new(),
    );
    let error = service
        .describe_media(
            &context(&["document:index"]),
            &request("a", "image/png", "summarise"),
        )
        .expect_err("refused");
    match error {
        DocumentError::InvalidArgument { field, .. } => assert_eq!(field, "capability"),
        other => panic!("unexpected: {other}"),
    }
}

#[test]
fn mc_media_05_a_request_needs_the_index_scope() {
    let service = wired(
        StubProvider::new(vec![MediaCapability::Ocr], "# x\n"),
        InMemoryDerivedArtifacts::new(),
    );
    let error = service
        .describe_media(
            &context(&["document:read"]),
            &request("a", "image/png", "ocr"),
        )
        .expect_err("refused");
    assert_eq!(error.code(), "FORBIDDEN");
}

#[test]
fn mc_media_06_the_cost_ceiling_is_enforced_on_what_the_provider_reports() {
    assert_eq!(MAX_MEDIA_BYTES, 64 * 1024 * 1024);
    let (service, hash) = wired_with_bytes(
        StubProvider::cost(vec![MediaCapability::Ocr], "# x\n", 50),
        b"bytes",
    );
    let mut describe = request("artifact-media", "image/png", "ocr");
    describe.source.content_hash = hash;
    describe.max_cost_units = Some(10);
    let error = service
        .describe_media(&context(&["document:index"]), &describe)
        .expect_err("ceiling");
    assert!(matches!(
        error,
        DocumentError::CostCeilingExceeded {
            ceiling: 10,
            actual: 50
        }
    ));
    assert_eq!(error.code(), "RESOURCE_LIMIT");
}

#[test]
fn mc_media_07_a_missing_artifact_is_unavailable_not_empty() {
    let service = wired(
        StubProvider::new(vec![MediaCapability::Ocr], "# x\n"),
        InMemoryDerivedArtifacts::new(),
    );
    // The default in-memory store holds nothing under `a`.
    let error = service
        .describe_media(
            &context(&["document:index"]),
            &request("a", "image/png", "ocr"),
        )
        .expect_err("missing");
    assert_eq!(error.code(), "SOURCE_UNAVAILABLE");
}

#[test]
fn mc_media_08_a_derivation_is_indexed_and_carries_its_provenance() {
    // A markdown derivation is proven indexed by the same parser that reads an
    // authored document, so the assertion is about the wiring, not the parser.
    let mut documents = InMemoryDocuments::new();
    let bytes = b"\x89PNG\r\n\x1a\n-not-really-a-png";
    let hash = documents.put("artifact-media", bytes);
    let service = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
        .with_media(
            StubProvider::new(
                vec![MediaCapability::Ocr],
                "# Receipt\n\nThe total is 42.00 and the tax is 3.50.\n",
            ),
            Arc::new(InMemoryDerivedArtifacts::new()),
        );
    let description = service
        .describe_media(
            &context(&["document:index"]),
            &DescribeMedia {
                source: DocumentSource {
                    source_uri: format!("ukma://{TENANT}/{PROJECT}/media/artifact-media"),
                    media_type: "image/png".into(),
                    content_hash: hash.clone(),
                    revision: "r1".into(),
                    language_hint: Some("en".into()),
                    artifact_ref: "artifact-media".into(),
                },
                capability: "ocr".into(),
                max_cost_units: None,
            },
        )
        .expect("derived");
    assert_eq!(description.capability, "ocr");
    assert_eq!(description.source_hash, hash);
    assert_eq!(description.derived_media_type, "text/markdown");
    assert_eq!(description.provider, "stub");
    assert!(description.derived_hash.starts_with("sha256:"));
    assert!(description.produced_at.ends_with('Z'));

    let document = service
        .get_document(
            &context(&["document:read"]),
            &GetDocument {
                document_id: description.document_id.clone(),
                include_blocks: true,
                page: PageRequest {
                    cursor: None,
                    limit: 50,
                },
            },
        )
        .expect("indexed");
    let provenance = document.media.clone().expect("provenance recorded");
    assert_eq!(provenance.capability, "ocr");
    assert_eq!(provenance.source_hash, hash);
    assert_eq!(provenance.artifact_ref, description.artifact_ref);

    let text: String = document
        .blocks
        .items
        .iter()
        .filter_map(|block| block.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("42.00"),
        "derived text must be indexed: {text}"
    );
}

#[test]
fn mc_media_09_a_derivation_produces_the_same_artifact_reference_each_time() {
    let provider = StubProvider::new(vec![MediaCapability::Ocr], "# a\n");
    let mut documents = InMemoryDocuments::new();
    let hash = documents.put("artifact-media", b"bytes");
    let service = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
        .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()));
    let first = service
        .describe_media(
            &context(&["document:index"]),
            &DescribeMedia {
                source: DocumentSource {
                    source_uri: format!("ukma://{TENANT}/{PROJECT}/media/artifact-media"),
                    media_type: "image/png".into(),
                    content_hash: hash.clone(),
                    revision: "r1".into(),
                    language_hint: None,
                    artifact_ref: "artifact-media".into(),
                },
                capability: "ocr".into(),
                max_cost_units: None,
            },
        )
        .expect("derived");
    let second = service
        .describe_media(
            &context(&["document:index"]),
            &DescribeMedia {
                source: DocumentSource {
                    source_uri: format!("ukma://{TENANT}/{PROJECT}/media/artifact-media"),
                    media_type: "image/png".into(),
                    content_hash: hash,
                    revision: "r2".into(),
                    language_hint: None,
                    artifact_ref: "artifact-media".into(),
                },
                capability: "ocr".into(),
                max_cost_units: None,
            },
        )
        .expect("derived again");
    assert_eq!(
        first.artifact_ref, second.artifact_ref,
        "the same bytes and capability must not accumulate artifacts"
    );
}
