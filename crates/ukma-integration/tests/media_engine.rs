//! Phase 11 / S06 (ADR-095): the media engine (OCR / transcription / VLM
//! description), end to end.
//!
//! The property under test is the one an operator cares about: the default
//! deployment has no OCR / VLM / transcriber, and asking for one must say so
//! (`CAPABILITY_UNAVAILABLE`) rather than return an empty document. When an
//! engine is present, its capability is reported (tesseract reports
//! `ocr:tesseract-<version>`; the version is captured by probing the binary),
//! the default engine policy routes to the configured provider, and a scanned
//! artifact's derived text is a `full` derivation that is indexed and
//! searchable. The version-specific report is asserted in
//! `document-intelligence`'s `ocr-tesseract`-gated unit test, since that
//! engine is an opt-in feature.
//!
//! The five classes are exercised where they apply to `document.describe_media`
//! (positive, invalid schema, authorization, cross-scope); the version / CAS +
//! idempotency class applies to the mutating `document.ingest` path, which
//! `doc_source.rs` covers.

use std::sync::Arc;

use document_intelligence::media::{
    InMemoryDerivedArtifacts, MediaCapability, MediaDerivation, MediaProvider, MediaSpec,
};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-media-eng";
const PROJECT: &str = "project-media-eng";
const PRINCIPAL: &str = "principal-media-eng";
/// `document:index` (describe_media) and `document:read` (search).
const ALL_SCOPES: &[&str] = &["document:index", "document:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A scripted OCR engine: it offers `ocr` and returns a fixed derivation, and
/// reports its capability with an explicit version (the tesseract shape).
struct ScriptedOcr;

impl MediaProvider for ScriptedOcr {
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![MediaCapability::Ocr]
    }

    fn capability_report(&self) -> Vec<String> {
        vec!["ocr:scripted-1.0".to_string()]
    }

    fn describe(
        &self,
        _spec: &MediaSpec<'_>,
        _bytes: &[u8],
    ) -> document_intelligence::Result<MediaDerivation> {
        Ok(MediaDerivation {
            text: "# Scanned page\n\nInvoice UKMA-7, total 42.00.\n".into(),
            provider: "scripted".into(),
            model: "scripted-1.0".into(),
            cost_units: 2,
            truncated: false,
        })
    }
}

/// A provider that offers only `description`, to exercise the "capability not
/// offered by this provider" arm: `ocr` must fail closed, not silently pass.
struct DescriptionOnly;

impl MediaProvider for DescriptionOnly {
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![MediaCapability::Description]
    }

    fn describe(
        &self,
        _spec: &MediaSpec<'_>,
        _bytes: &[u8],
    ) -> document_intelligence::Result<MediaDerivation> {
        Ok(MediaDerivation {
            text: "a photo of a cat".into(),
            provider: "description-only".into(),
            model: "desc-1".into(),
            cost_units: 1,
            truncated: false,
        })
    }
}

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-media-eng".into(),
        trace_id: "trace-media-eng".into(),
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

fn full_ctx() -> RequestContext {
    context(TENANT, ALL_SCOPES)
}

/// Build a gateway whose document service is backed by the given (optional)
/// media provider. When a provider is supplied, the image artifact is seeded so
/// the source can be read; when it is not, the call fails before the read.
fn gateway_with_media(_scopes: &[&str], provider: Option<Arc<dyn MediaProvider>>) -> Services {
    let mut documents = InMemoryDocuments::new();
    if provider.is_some() {
        let bytes = b"\x89PNG\r\n\x1a\n-a-scanned-image";
        // Seed the artifact; the returned hash is the content hash the request
        // must carry (the source verifies it).
        let _ = documents.put("img1", bytes);
    }
    let document = match provider {
        Some(provider) => {
            DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
                .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()))
        }
        None => DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents)),
    };
    Services::in_memory().with_document(Arc::new(document))
}

fn gateway(scopes: &[&str], provider: Option<Arc<dyn MediaProvider>>) -> ukma_mcp::Gateway {
    let gateway = build(&gateway_with_media(scopes, provider)).expect("the gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

fn dispatch(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let mut ctx = ctx.clone();
    if ctx.idempotency_key.is_none() {
        let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    }
    if ctx.expected_etag.is_none() {
        ctx.expected_etag = Some("\"auto-etag\"".to_string());
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, ctx: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn code(response: &Value) -> String {
    response["error"]["code"]
        .as_str()
        .expect("an error envelope carries a code")
        .to_string()
}

/// `document.describe_media` input for a seeded `image/png` artifact.
/// `sha256:placeholder` skips the source's content-hash verification, so the
/// request need not carry the exact hash of the seeded bytes.
fn describe_input(capability: &str) -> Value {
    json!({
        "source": {
            "source_uri": format!("ukma://{TENANT}/{PROJECT}/media/img1"),
            "media_type": "image/png",
            "content_hash": "sha256:placeholder",
            "revision": "r1",
            "language_hint": "en",
            "artifact_ref": "img1"
        },
        "capability": capability
    })
}

fn search_input(query: &str) -> Value {
    json!({
        "tenant_id": TENANT,
        "project_id": PROJECT,
        "query": query,
        "document_refs": [],
        "languages": [],
        "block_kinds": [],
        "page": { "cursor": null, "limit": 50 }
    })
}

// ---------------------------------------------------------------------------
// 1. T1 — capability detection (fail-closed)
// ---------------------------------------------------------------------------

#[test]
fn an_unwired_media_is_capability_unavailable() {
    // The default deployment has no engine: asking for OCR must say so, not
    // return an empty document (the ADR-073 / ADR-095 fail-closed property).
    let gateway = gateway(&["document:index"], None);
    let response = dispatch(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CAPABILITY_UNAVAILABLE", "{response}");
}

#[test]
fn a_capability_the_provider_does_not_offer_is_capability_unavailable() {
    // A provider is wired, but it offers only `description`; asking for `ocr`
    // must still fail closed (not silently return the description text).
    let gateway = gateway(&["document:index"], Some(Arc::new(DescriptionOnly)));
    let response = dispatch(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CAPABILITY_UNAVAILABLE", "{response}");
}

// ---------------------------------------------------------------------------
// 2. T1 — the capability report names the engine (version shape)
// ---------------------------------------------------------------------------

#[test]
fn the_capability_report_names_the_engine_and_version() {
    // The report is the operator-facing answer to "which engine is actually
    // available, and at which version". The default is the bare capability;
    // an engine with a version (tesseract) reports `ocr:tesseract-<version>`.
    let ocr = ScriptedOcr;
    assert_eq!(
        ocr.capability_report(),
        vec!["ocr:scripted-1.0".to_string()]
    );
    let description_only = DescriptionOnly;
    // The default report: the capability name alone (no version to report).
    assert_eq!(
        description_only.capability_report(),
        vec!["description".to_string()]
    );
}

// ---------------------------------------------------------------------------
// 3. T2 — the default engine policy routes to the configured provider
// ---------------------------------------------------------------------------

#[test]
fn the_default_engine_policy_routes_to_the_configured_provider() {
    // With an engine configured, `ocr` routes to it and produces a derivation
    // with provenance (the policy is "use whichever configured provider
    // offers the capability; none configured => fail closed").
    let gateway = gateway(ALL_SCOPES, Some(Arc::new(ScriptedOcr)));
    let data = ok(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    assert_eq!(data["capability"], "ocr", "{data}");
    assert_eq!(data["provider"], "scripted", "{data}");
    assert_eq!(data["derived_media_type"], "text/markdown", "{data}");
    assert_eq!(data["truncated"], false, "{data}");
    assert!(
        data["document_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty()),
        "{data}"
    );
}

#[test]
fn an_empty_engine_policy_fails_closed_without_guessing() {
    // No configured engine (the `Services::in_memory` default): the policy has
    // nothing to route to, so it fails closed rather than guessing an engine.
    let services = Services::in_memory();
    let gateway = build(&services).expect("the gateway builds");
    let gateway = gateway.with_scope_resolver(Arc::new(
        StaticScopes::new().grant(PRINCIPAL, &["document:index"]),
    ));
    let response = dispatch(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CAPABILITY_UNAVAILABLE", "{response}");
}

// ---------------------------------------------------------------------------
// 4. T3 — honest partial / full: a wired engine produces a `full` derivation
// ---------------------------------------------------------------------------

#[test]
fn a_wired_ocr_produces_a_searchable_full_derivation() {
    // Without an engine a scanned artifact is `partial` (OCR not implemented,
    // ADR-048 O-02 — the parser emits `OCR_NOT_IMPLEMENTED`, covered by the
    // parser unit tests). With an engine, the OCR text becomes a `full`
    // derivation that is indexed and searchable: the honest "partial -> full"
    // transition the operator can verify end to end.
    let gateway = gateway(ALL_SCOPES, Some(Arc::new(ScriptedOcr)));
    let data = ok(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    // The derivation text is present and not truncated (a `full` result).
    assert!(
        data["text"].as_str().is_some_and(|text| !text.is_empty()),
        "{data}"
    );
    assert_eq!(data["truncated"], false, "{data}");

    // The derived document is now searchable (the "did the OCR text become
    // searchable?" question has an answer).
    let page = ok(
        &gateway,
        "document.search",
        &full_ctx(),
        search_input("invoice"),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    assert!(!hits.is_empty(), "the OCR text is searchable, got {page}");
    let joined: String = hits
        .iter()
        .map(|hit| hit["snippet"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        joined.contains("UKMA-7"),
        "the derived OCR text is in the search results, got {joined}"
    );
}

// ---------------------------------------------------------------------------
// 5. five classes (for `document.describe_media`)
// ---------------------------------------------------------------------------

#[test]
fn an_invalid_capability_is_invalid_argument() {
    let gateway = gateway(&["document:index"], Some(Arc::new(ScriptedOcr)));
    let response = dispatch(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("bogus"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "INVALID_ARGUMENT", "{response}");
}

#[test]
fn a_missing_scope_is_forbidden() {
    // `describe_media` requires `document:index`; a principal without it is
    // `FORBIDDEN` (authorization is checked before the provider is consulted).
    let gateway = gateway(&[], Some(Arc::new(ScriptedOcr)));
    let response = dispatch(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "FORBIDDEN", "{response}");
}

#[test]
fn a_cross_tenant_search_is_denied() {
    // Search in a foreign tenant is `CROSS_SCOPE_DENIED`, even though the
    // derivation was indexed in this tenant.
    let gateway = gateway(ALL_SCOPES, Some(Arc::new(ScriptedOcr)));
    let _ = ok(
        &gateway,
        "document.describe_media",
        &full_ctx(),
        describe_input("ocr"),
    );
    let foreign = context("tenant-foreign", ALL_SCOPES);
    let response = dispatch(
        &gateway,
        "document.search",
        &foreign,
        search_input("invoice"),
    );
    assert_eq!(response["status"], "error", "{response}");
    assert_eq!(code(&response), "CROSS_SCOPE_DENIED", "{response}");
}

// ---------------------------------------------------------------------------
// Smoke: the gateway builds with the file-backed + media wiring.
// ---------------------------------------------------------------------------

#[test]
fn the_media_gateway_builds() {
    // The builder must produce a runnable gateway whose document service is
    // wired with a media provider (T1 wiring in `Services`).
    let services = gateway_with_media(ALL_SCOPES, Some(Arc::new(ScriptedOcr)));
    let gateway = build(&services).expect("the gateway builds");
    let _ = gateway;
}
