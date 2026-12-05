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

// ---------------------------------------------------------------------------
// 7. S11-S06 T3 — the `document.ingest` path: partial -> full when the
//    engine is wired
// ---------------------------------------------------------------------------

use std::io::Cursor;

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};

/// A one-page PDF whose page holds only an image (a scan): no text layer at
/// all. Same shape as the `p4_pdf_docx` fixture, built with `lopdf` so the
/// xref table is real.
fn scanned_pdf() -> Vec<u8> {
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let image_id = document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 1,
            "Height" => 1,
            "ColorSpace" => "DeviceGray",
            "BitsPerComponent" => 8,
        },
        vec![0u8],
    ));
    let resources = dictionary! {
        "XObject" => dictionary! { "Im1" => image_id },
    };
    let content = Content {
        operations: vec![
            Operation::new("q", vec![]),
            Operation::new(
                "cm",
                vec![
                    200.into(),
                    0.into(),
                    0.into(),
                    200.into(),
                    0.into(),
                    0.into(),
                ],
            ),
            Operation::new("Do", vec!["Im1".into()]),
            Operation::new("Q", vec![]),
        ],
    };
    let content_id = document.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        "Contents" => content_id,
        "Resources" => resources,
    });
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }),
    );
    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    document.trailer.set("Root", catalog_id);
    let mut buffer = Vec::new();
    document.save_to(&mut Cursor::new(&mut buffer)).unwrap();
    buffer
}

/// Build a gateway whose document service can ingest a seeded scanned PDF,
/// with (or without) a media engine wired.
fn scan_gateway(provider: Option<Arc<dyn MediaProvider>>) -> Services {
    let mut documents = InMemoryDocuments::new();
    let bytes = scanned_pdf();
    let _ = documents.put("scan1", &bytes);
    let document = match provider {
        Some(provider) => {
            DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
                .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()))
        }
        None => DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents)),
    };
    Services::in_memory().with_document(Arc::new(document))
}

fn ingest_scan_input(media_capability: Option<&str>) -> Value {
    let mut input = json!({
        "source": {
            "source_uri": format!("ukma://{TENANT}/{PROJECT}/media/scan1"),
            "media_type": "application/pdf",
            "content_hash": "sha256:placeholder",
            "revision": "r1",
            "artifact_ref": "scan1"
        },
        "parser_profile": "pdf/1",
        "include_images": true,
        "asynchronous": true
    });
    if let Some(capability) = media_capability {
        input["media_capability"] = json!(capability);
    }
    input
}

#[test]
fn a_scanned_pdf_ingested_without_an_engine_stays_partial_and_unsearchable() {
    // The partial side, at the ingest level: a scan with no engine is
    // committed as `partial` and the missing text is reported (never silently
    // treated as empty) — no OCR text exists to search.
    let gateway = build(&scan_gateway(None)).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
    let handle = ok(
        &gateway,
        "document.ingest",
        &full_ctx(),
        ingest_scan_input(None),
    );
    assert_eq!(
        handle["stage"], "ready",
        "a partial document still commits, got {handle}"
    );
    // The job view names the committed document and, because the document is
    // not complete, its unparsed ratio.
    let view = ok(
        &gateway,
        "document.get_ingest_job",
        &full_ctx(),
        json!({ "job_id": handle["job_id"] }),
    );
    assert_eq!(view["stage"], "ready", "{view}");
    assert!(
        view["partial_ratio"].is_number(),
        "a scanned page has an unparsed ratio, got {view}"
    );
    let document_id = view["result_ref"]
        .as_str()
        .expect("the job names its document");
    let document = ok(
        &gateway,
        "document.get_document",
        &full_ctx(),
        json!({
            "document_id": document_id,
            "include_blocks": false,
            "page": { "cursor": null, "limit": 10 }
        }),
    );
    assert_eq!(
        document["completeness"], "partial",
        "the scan is `partial`, never silently `complete`, got {document}"
    );
    let page = ok(
        &gateway,
        "document.search",
        &full_ctx(),
        search_input("invoice"),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    assert!(
        hits.is_empty(),
        "no OCR text exists without an engine, got {page}"
    );
}

#[test]
fn a_scanned_pdf_ingested_with_a_wired_engine_becomes_searchable() {
    // The full side, at the ingest level: the same scan, with an engine
    // wired and `media_capability: "ocr"`, appends the derived text as a
    // block; that text is indexed and searchable — the honest "partial ->
    // full" transition the operator can verify through `document.ingest`
    // alone.
    let gateway = build(&scan_gateway(Some(Arc::new(ScriptedOcr)))).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
    let job = ok(
        &gateway,
        "document.ingest",
        &full_ctx(),
        ingest_scan_input(Some("ocr")),
    );
    assert_eq!(
        job["stage"], "ready",
        "ingest runs the job to Ready, got {job}"
    );
    let page = ok(
        &gateway,
        "document.search",
        &full_ctx(),
        search_input("invoice"),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    assert!(
        !hits.is_empty(),
        "the derived OCR text is searchable, got {page}"
    );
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
// 8. S11-S06 T4 — the http-media port (audio/video), service-level e2e
// ---------------------------------------------------------------------------

#[cfg(feature = "http-media")]
mod http_media_e2e {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use document_intelligence::media_provider::HttpMediaProvider;

    /// A loopback media service fixture: answers `POST /v1/media/describe`
    /// with a fixed JSON derivation (200), or 404s everything when `fail` is
    /// set. The fixture does not inspect the request body (base64 media
    /// bytes), only the request line.
    fn media_service_fixture(fail: bool, body: Option<&'static str>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the fixture binds loopback");
        let port = listener
            .local_addr()
            .expect("the fixture has a port")
            .port();
        std::thread::spawn(move || {
            for _ in 0..8 {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                let mut request = Vec::new();
                let mut chunk = [0u8; 8192];
                let mut content_length = 0usize;
                let mut headers_complete = false;
                while !headers_complete {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            request.extend_from_slice(&chunk[..n]);
                            if request
                                .windows(4)
                                .position(|window| window == b"\r\n\r\n")
                                .is_some()
                            {
                                let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
                                for line in head.lines().skip(1) {
                                    let (name, value) = line.split_once(':').unwrap_or((line, ""));
                                    if name.trim() == "content-length" {
                                        content_length = value.trim().parse().unwrap_or(0);
                                    }
                                }
                                headers_complete = true;
                            }
                        }
                        Err(_) => break,
                    }
                }
                // Drain the body; the fixture does not inspect it.
                let mut received = 0usize;
                while received < content_length {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => received += n,
                        Err(_) => break,
                    }
                }
                let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
                let is_describe = head.contains("post") && head.contains("/v1/media/describe");
                let (status, payload) = match (fail, is_describe, body) {
                    (true, _, _) => ("404 Not Found", ""),
                    (_, false, _) => ("404 Not Found", ""),
                    (_, true, Some(body)) => ("200 OK", body),
                    (_, true, None) => ("404 Not Found", ""),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                if stream.write_all(response.as_bytes()).is_err() || stream.flush().is_err() {
                    break;
                }
            }
        });
        port
    }

    fn audio_input(capability: &str) -> Value {
        json!({
            "source": {
                "source_uri": format!("ukma://{TENANT}/{PROJECT}/media/wav1"),
                "media_type": "audio/wav",
                "content_hash": "sha256:placeholder",
                "revision": "r1",
                "language_hint": "en",
                "artifact_ref": "wav1"
            },
            "capability": capability
        })
    }

    #[test]
    fn a_loopback_media_service_serves_the_pipeline_end_to_end() {
        // The `http-media` port end to end: an audio artifact is described by
        // the configured service (transcription), the derivation carries the
        // service's provenance, and the derived text is indexed + searchable.
        let port = media_service_fixture(
            false,
            Some(
                r##"{"text": "# Transcript\n\nThe gate works end to end.\n", "provider": "fixture-media", "model": "fixture-1", "cost_units": 3, "truncated": false}"##,
            ),
        );
        let provider = Arc::new(HttpMediaProvider::new(
            format!("http://127.0.0.1:{port}"),
            "test-key",
            "fixture-1",
        ));
        let mut documents = InMemoryDocuments::new();
        let _ = documents.put("wav1", b"RIFF-fake-wav-bytes");
        let document = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
            .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()));
        let gateway = build(&Services::in_memory().with_document(Arc::new(document)))
            .expect("the gateway builds");
        let gateway =
            gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
        let data = ok(
            &gateway,
            "document.describe_media",
            &full_ctx(),
            audio_input("transcription"),
        );
        assert_eq!(data["capability"], "transcription", "{data}");
        assert_eq!(data["provider"], "fixture-media", "{data}");
        assert!(
            data["text"]
                .as_str()
                .is_some_and(|text| text.contains("gate")),
            "the service's text is served, got {data}"
        );
        let page = ok(
            &gateway,
            "document.search",
            &full_ctx(),
            search_input("transcript"),
        );
        let hits = page["items"].as_array().expect("a page carries items");
        assert!(
            !hits.is_empty(),
            "the derived transcription is searchable, got {page}"
        );
    }

    #[test]
    fn a_404_media_service_is_capability_unavailable_in_the_pipeline() {
        // Fail-closed through the full pipeline: a 404 from the service is a
        // `CAPABILITY_UNAVAILABLE`, never an empty derivation.
        let port = media_service_fixture(true, None);
        let provider = Arc::new(HttpMediaProvider::new(
            format!("http://127.0.0.1:{port}"),
            "test-key",
            "fixture-1",
        ));
        let mut documents = InMemoryDocuments::new();
        let _ = documents.put("wav1", b"RIFF-fake-wav-bytes");
        let document = DocumentService::new(Arc::new(DocumentParsers::new()), Arc::new(documents))
            .with_media(provider, Arc::new(InMemoryDerivedArtifacts::new()));
        let gateway = build(&Services::in_memory().with_document(Arc::new(document)))
            .expect("the gateway builds");
        let gateway =
            gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
        let response = dispatch(
            &gateway,
            "document.describe_media",
            &full_ctx(),
            audio_input("transcription"),
        );
        assert_eq!(response["status"], "error", "{response}");
        assert_eq!(
            response["error"]["code"].as_str(),
            Some("CAPABILITY_UNAVAILABLE"),
            "{response}"
        );
    }
}
