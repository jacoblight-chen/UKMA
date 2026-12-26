//! Phase 11 / T1-T2: `FileDocumentSourcePort` (ADR-094), end to end.
//!
//! A development-profile document source that reads a **real file on disk**
//! (or a `file://` reference; `http(s)://` behind the `http-media` feature)
//! drives `document.ingest` end to end, replacing the dev-only in-memory
//! artifact store. The five classes are exercised (positive, invalid schema,
//! authorization, version/CAS + idempotency, cross-scope) plus the ADR-094
//! source-level scenarios (the `file://` prefix, the size cap, content-hash
//! verification, a missing file, and an `http(s)://` reference that fails
//! closed without the HTTP feature).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::DocumentService;
use document_intelligence::FileDocumentSourcePort;
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-filesrc";
const PROJECT: &str = "project-filesrc";
const PRINCIPAL: &str = "principal-filesrc";
/// The scopes the ingest/search path needs: `document:index` (ingest) and
/// `document:read` (search / job view).
const ALL_SCOPES: &[&str] = &["document:index", "document:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str], key: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-filesrc".into(),
        trace_id: "trace-filesrc".into(),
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
        idempotency_key: key.map(|key| key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn full_ctx(key: Option<&str>) -> RequestContext {
    context(TENANT, ALL_SCOPES, key)
}

/// A gateway whose document service reads from the local filesystem.
fn file_gateway(scopes: &[&str]) -> ukma_mcp::Gateway {
    file_gateway_with_source(scopes, FileDocumentSourcePort::new())
}

/// A gateway with a size-capped file source (the ADR-094 cap arm).
fn file_gateway_capped(scopes: &[&str], cap: u64) -> ukma_mcp::Gateway {
    file_gateway_with_source(scopes, FileDocumentSourcePort::new().with_max_bytes(cap))
}

fn file_gateway_with_source(scopes: &[&str], source: FileDocumentSourcePort) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(source),
        )),
        memory: Arc::new(MemoryService::new()),
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    let gateway = build(&services).expect("the gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Dispatch one operation. A derived idempotency key is filled when the
/// context has none, so unrelated calls never collide; a placeholder
/// `expected_etag` satisfies the gateway's concurrency precondition.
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

fn error(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"].clone()
}

fn code(response: &Value) -> String {
    response["code"]
        .as_str()
        .expect("an error envelope carries a code")
        .to_string()
}

/// `sha256:<hex>` of the given bytes (the same format the source verifies).
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    format!(
        "sha256:{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// Write a markdown fixture to a unique temp path; returns the path and the
/// real `sha256:` of its bytes.
fn write_fixture(name: &str, body: &str) -> (std::path::PathBuf, String) {
    let unique = format!(
        "{name}-{}-{}.md",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(unique);
    std::fs::write(&path, body).expect("fixture writes");
    (path, sha256_hex(body.as_bytes()))
}

/// Build a `document.ingest` input. `source_uri` is informational; the
/// source resolves the artifact from `artifact_ref` (the local path).
fn ingest_input(
    artifact_ref: &str,
    media_type: &str,
    content_hash: &str,
    parser_profile: &str,
    asynchronous: bool,
) -> Value {
    json!({
        "source": {
            "source_uri": artifact_ref,
            "media_type": media_type,
            "content_hash": content_hash,
            "revision": "r1",
            "artifact_ref": artifact_ref
        },
        "parser_profile": parser_profile,
        "include_images": false,
        "asynchronous": asynchronous
    })
}

fn search_input(tenant: &str, query: &str) -> Value {
    json!({
        "tenant_id": tenant,
        "project_id": PROJECT,
        "query": query,
        "document_refs": [],
        "languages": [],
        "block_kinds": [],
        "page": { "cursor": null, "limit": 50 }
    })
}

// ---------------------------------------------------------------------------
// Smoke: the dev-profile builder wires the file-backed document service.
// ---------------------------------------------------------------------------

#[test]
fn with_file_documents_builds_a_gateway() {
    // The builder (T1 wiring in `Services`) must produce a runnable gateway
    // whose `document.ingest` reads from the local filesystem.
    let services = ukma_mcp::Services::in_memory().with_file_documents();
    let gateway = build(&services).expect("the dev gateway builds");
    let _ = gateway;
}

// ---------------------------------------------------------------------------
// 1. positive — the ADR-094 end-to-end path (T2)
// ---------------------------------------------------------------------------

const MARKDOWN: &str = "# UKMA File Source\n\nThe quick brown fox jumps over the lazy dog. \
This document was ingested from a real file on disk via the FileDocumentSourcePort.\n";

#[test]
fn ingest_reads_a_real_file_and_searches_end_to_end() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-filesrc", MARKDOWN);

    // Ingest reads the real file, parses, indexes and runs the job to Ready.
    let job = ok(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            &hash,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(
        job["stage"], "ready",
        "ingest runs the job to Ready, got {job}"
    );

    // The indexed content is retrievable by search.
    let page = ok(
        &gateway,
        "document.search",
        &full_ctx(None),
        search_input(TENANT, "fox"),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    assert!(
        !hits.is_empty(),
        "the fixture text is searchable, got {page}"
    );
    let joined: String = hits
        .iter()
        .map(|hit| hit["snippet"].as_str().unwrap_or("").to_string())
        .collect::<String>();
    assert!(
        joined.to_ascii_lowercase().contains("fox"),
        "a hit snippet carries the matched term, got {joined}"
    );
}

#[test]
fn ingest_resolves_a_file_uri_reference() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-fileuri", MARKDOWN);
    // The `file://` prefix is stripped before the local read.
    let ref_with_scheme = format!("file://{}", path.to_string_lossy());
    let job = ok(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &ref_with_scheme,
            "text/markdown",
            &hash,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(
        job["stage"], "ready",
        "a file:// reference ingests, got {job}"
    );
}

// ---------------------------------------------------------------------------
// 2. invalid schema
// ---------------------------------------------------------------------------

#[test]
fn ingest_rejects_an_empty_parser_profile() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-noprof", MARKDOWN);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(&path.to_string_lossy(), "text/markdown", &hash, "", true),
    );
    assert_eq!(code(&response), "INVALID_SCHEMA");
}

#[test]
fn ingest_rejects_a_synchronous_contract() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-sync", MARKDOWN);
    // `document.ingest` is asynchronous by contract; a synchronous request is refused.
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            &hash,
            "plain-text/1",
            false,
        ),
    );
    assert_eq!(code(&response), "INVALID_SCHEMA");
}

#[test]
fn ingest_rejects_an_unsupported_media_type() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, _hash) = write_fixture("ukma-badmedia", MARKDOWN);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "application/x-unknown",
            "",
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "UNSUPPORTED_MEDIA_TYPE");
}

// ---------------------------------------------------------------------------
// 3. authorization
// ---------------------------------------------------------------------------

#[test]
fn ingest_is_forbidden_without_the_index_scope() {
    // The resolver grants only a read scope, so the ingest is refused.
    let gateway = file_gateway(&["document:read"]);
    let (path, hash) = write_fixture("ukma-forbidden", MARKDOWN);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            &hash,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

// ---------------------------------------------------------------------------
// 4. version/CAS + idempotency
// ---------------------------------------------------------------------------

#[test]
fn replaying_the_same_ingest_joins_the_existing_job() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-idem", MARKDOWN);
    let input = ingest_input(
        &path.to_string_lossy(),
        "text/markdown",
        &hash,
        "plain-text/1",
        true,
    );
    let first = ok(&gateway, "document.ingest", &full_ctx(None), input.clone());
    // The same dedup key (tenant|project|artifact_ref|revision|profile)
    // joins the live job, so the replay returns the same job id.
    let second = ok(&gateway, "document.ingest", &full_ctx(None), input);
    assert_eq!(
        first["job_id"], second["job_id"],
        "a replay joins the existing job, got {first} vs {second}"
    );
}

#[test]
fn a_reused_idempotency_key_with_a_different_payload_conflicts() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path_a, hash_a) = write_fixture("ukma-conflict-a", MARKDOWN);
    let (path_b, hash_b) = write_fixture("ukma-conflict-b", MARKDOWN);
    // First write under a shared idempotency key.
    ok(
        &gateway,
        "document.ingest",
        &full_ctx(Some("shared-key")),
        ingest_input(
            &path_a.to_string_lossy(),
            "text/markdown",
            &hash_a,
            "plain-text/1",
            true,
        ),
    );
    // Reusing the key for a different artifact is a conflict, never a silent
    // second write.
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(Some("shared-key")),
        ingest_input(
            &path_b.to_string_lossy(),
            "text/markdown",
            &hash_b,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "IDEMPOTENCY_CONFLICT");
}

// ---------------------------------------------------------------------------
// 5. cross-scope
// ---------------------------------------------------------------------------

#[test]
fn a_foreign_tenant_cannot_search_the_indexed_document() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, hash) = write_fixture("ukma-xscope", MARKDOWN);
    ok(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            &hash,
            "plain-text/1",
            true,
        ),
    );
    // A search bound to a different tenant is refused (not a silent empty
    // result set).
    let response = error(
        &gateway,
        "document.search",
        &full_ctx(None),
        search_input("tenant-foreign", "fox"),
    );
    assert_eq!(code(&response), "CROSS_SCOPE_DENIED");
}

// ---------------------------------------------------------------------------
// ADR-094 source-level scenarios
// ---------------------------------------------------------------------------

#[test]
fn an_overlarge_source_is_refused_by_the_size_cap() {
    // A 64-byte cap; the fixture is far larger, so the read is refused before
    // a byte is ingested.
    let gateway = file_gateway_capped(ALL_SCOPES, 64);
    let (path, hash) = write_fixture("ukma-oversize", MARKDOWN);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            &hash,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "SOURCE_TOO_LARGE");
}

#[test]
fn a_content_hash_mismatch_fails_the_read() {
    let gateway = file_gateway(ALL_SCOPES);
    let (path, _hash) = write_fixture("ukma-badhash", MARKDOWN);
    // A declared hash that does not match the bytes is a failure, never a
    // silent success.
    let wrong = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &path.to_string_lossy(),
            "text/markdown",
            wrong,
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE");
}

#[test]
fn a_missing_file_is_source_unavailable() {
    let gateway = file_gateway(ALL_SCOPES);
    let missing = std::env::temp_dir().join(format!(
        "ukma-missing-{}-{}.md",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &missing.to_string_lossy(),
            "text/markdown",
            "sha256:placeholder",
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE");
}

#[cfg(not(feature = "http-media"))]
#[test]
fn an_http_reference_fails_closed_without_the_http_feature() {
    // This test binary links `document-intelligence` with its default features,
    // so `http-media` is off: an `http(s)://` reference must fail closed
    // (`SourceUnavailable`) rather than guess or hang.
    let gateway = file_gateway(ALL_SCOPES);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            "http://intranet.example.invalid/spec.md",
            "text/markdown",
            "sha256:placeholder",
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE");
}

// ---------------------------------------------------------------------------
// ADR-094 T4: the http fixture server e2e (behind `http-media`)
// ---------------------------------------------------------------------------

/// A minimal loopback HTTP fixture server (no new dependency): serves `body`
/// with 200 for `path` and 404 for anything else, announcing `Content-Length`
/// so an over-large body is refused before a byte is read. The ingest path
/// reads its source twice (submission, then the job run), so the server
/// serves several connections before retiring.
#[cfg(feature = "http-media")]
fn http_fixture(path: &str, body: &str) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds loopback");
    let port = listener.local_addr().expect("a bound address").port();
    let path = path.to_string();
    let body = body.to_string();
    std::thread::spawn(move || {
        for _ in 0..8 {
            let (mut stream, _peer) = match listener.accept() {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|window| window == b"\r\n\r\n") {
                match std::io::Read::read(&mut stream, &mut chunk) {
                    Ok(0) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    Err(_) => break,
                }
            }
            let request = String::from_utf8_lossy(&buf);
            let requested = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, served) = if requested == path {
                ("200 OK", body.as_str())
            } else {
                ("404 Not Found", "not found")
            };
            let response = format!(
                "HTTP/1.0 {status}\r\nContent-Type: text/markdown; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{served}",
                served.len()
            );
            let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            let _ = std::io::Write::flush(&mut stream);
        }
    });
    port
}

#[cfg(feature = "http-media")]
const HTTP_BODY: &str = "# UKMA HTTP Source\n\nThe http fixture server serves this document. \
The lazy fox waited at the gate before the rain.\n";

#[cfg(feature = "http-media")]
#[test]
fn an_http_fixture_server_serves_ingest_end_to_end() {
    let gateway = file_gateway(ALL_SCOPES);
    let port = http_fixture("/fixture.md", HTTP_BODY);
    let url = format!("http://127.0.0.1:{port}/fixture.md");
    let hash = sha256_hex(HTTP_BODY.as_bytes());
    // The fetch goes over the wire (`ureq`, ADR-094): fetch -> parse ->
    // index -> search, all inside the job.
    let job = ok(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(&url, "text/markdown", &hash, "plain-text/1", true),
    );
    assert_eq!(job["stage"], "ready", "an http source ingests, got {job}");
    let page = ok(
        &gateway,
        "document.search",
        &full_ctx(None),
        search_input(TENANT, "gate"),
    );
    let hits = page["items"].as_array().expect("a page carries items");
    assert!(
        !hits.is_empty(),
        "the served text is searchable, got {page}"
    );
    let joined: String = hits
        .iter()
        .map(|hit| hit["snippet"].as_str().unwrap_or("").to_string())
        .collect::<String>();
    assert!(
        joined.to_ascii_lowercase().contains("gate"),
        "a hit carries the matched term, got {joined}"
    );
}

#[cfg(feature = "http-media")]
#[test]
fn an_http_404_is_source_unavailable() {
    let gateway = file_gateway(ALL_SCOPES);
    let port = http_fixture("/fixture.md", HTTP_BODY);
    let response = error(
        &gateway,
        "document.ingest",
        &full_ctx(None),
        ingest_input(
            &format!("http://127.0.0.1:{port}/missing.md"),
            "text/markdown",
            "sha256:placeholder",
            "plain-text/1",
            true,
        ),
    );
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE");
}
