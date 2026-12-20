//! The server's development-profile document path fetches `http(s)://`
//! artifact refs end to end (ADR-094 T4).
//!
//! `apps/ukma-server` builds `document-intelligence` with the `http-media`
//! feature, so the `FileDocumentSourcePort` wired by `with_file_documents()`
//! (the same builder `gateway_with_indexed_cwd` uses) carries a `ureq` agent.
//! These tests prove the enabled capability against a loopback HTTP fixture:
//! the positive path (fetch -> parse -> index -> search runs to `ready`), the
//! failure path (a 404 source is `SourceUnavailable`, never a hang or a wrong
//! success), and the authorization gate (an ingest without `document:index` is
//! `FORBIDDEN`). No new dependency: the fixture server is a bare `TcpListener`.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::build;
use ukma_mcp::gateway::StaticScopes;

const TENANT: &str = "tenant-serverhttp";
const PROJECT: &str = "project-serverhttp";
const PRINCIPAL: &str = "principal-serverhttp";
/// The scopes the ingest/search path needs: `document:index` (ingest) and
/// `document:read` (search / job view).
const ALL_SCOPES: &[&str] = &["document:index", "document:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-serverhttp".into(),
        trace_id: "trace-serverhttp".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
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

/// A gateway built exactly the way the server's development profile builds
/// one: `with_file_documents()` wires the `FileDocumentSourcePort`, which now
/// reads `http(s)://` refs because the server enables `http-media`.
fn file_gateway(scopes: &[&str]) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services::in_memory().with_file_documents();
    let gateway = build(&services).expect("the dev gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Dispatch one operation. A derived idempotency key is filled when the
/// context has none, so unrelated calls never collide; a placeholder
/// `expected_etag` satisfies the gateway's concurrency precondition.
fn dispatch(gateway: &ukma_mcp::Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let mut ctx = context(scopes);
    let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    ctx.expected_etag = Some("\"auto-etag\"".to_string());
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let response = dispatch(gateway, operation, scopes, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error(gateway: &ukma_mcp::Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let response = dispatch(gateway, operation, scopes, input);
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

/// Build a `document.ingest` input. `content_hash` is `sha256:placeholder` so
/// the source skips byte verification; the fetch's correctness is proven by the
/// search over the served text instead.
fn ingest_input(artifact_ref: &str, media_type: &str, parser_profile: &str) -> Value {
    json!({
        "source": {
            "source_uri": artifact_ref,
            "media_type": media_type,
            "content_hash": "sha256:placeholder",
            "revision": "r1",
            "artifact_ref": artifact_ref
        },
        "parser_profile": parser_profile,
        "include_images": false,
        "asynchronous": true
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

/// A minimal loopback HTTP fixture server (no new dependency): serves `body`
/// with 200 for `path` and 404 for anything else, announcing `Content-Length`
/// so an over-large body is refused before a byte is read. The ingest path
/// reads its source twice (submission, then the job run), so the server serves
/// several connections before retiring.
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

const HTTP_BODY: &str = "# UKMA Server HTTP Source\n\nThe server fetches this document over \
http. The amber lantern glowed at dusk before the rain.\n";

/// Cell 1 (positive) — the enabled capability: the server's dev profile
/// fetches an `http(s)://` source and runs the ingest to `ready`, with the
/// served text retrievable by search.
#[test]
fn the_server_ingests_an_http_source_end_to_end() {
    let gateway = file_gateway(ALL_SCOPES);
    let port = http_fixture("/fixture.md", HTTP_BODY);
    let url = format!("http://127.0.0.1:{port}/fixture.md");
    let job = ok(
        &gateway,
        "document.ingest",
        ALL_SCOPES,
        ingest_input(&url, "text/markdown", "plain-text/1"),
    );
    assert_eq!(
        job["stage"], "ready",
        "an http source ingests over the wire, got {job}"
    );
    let page = ok(
        &gateway,
        "document.search",
        ALL_SCOPES,
        search_input("lantern"),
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
        joined.to_ascii_lowercase().contains("lantern"),
        "a hit carries the matched term, got {joined}"
    );
}

/// Cell 2 (failure) — a 404 `http(s)://` source is `SourceUnavailable`
/// (never a hang, never a silent success).
#[test]
fn the_server_reports_a_404_http_source_as_unavailable() {
    let gateway = file_gateway(ALL_SCOPES);
    let port = http_fixture("/fixture.md", HTTP_BODY);
    let response = error(
        &gateway,
        "document.ingest",
        ALL_SCOPES,
        ingest_input(
            &format!("http://127.0.0.1:{port}/missing.md"),
            "text/markdown",
            "plain-text/1",
        ),
    );
    assert_eq!(code(&response), "SOURCE_UNAVAILABLE");
}

/// Cell 3 (authorization) — an ingest without `document:index` is refused,
/// with the http source enabled.
#[test]
fn the_server_forbids_an_http_ingest_without_the_index_scope() {
    let gateway = file_gateway(&["document:read"]);
    let port = http_fixture("/fixture.md", HTTP_BODY);
    let response = error(
        &gateway,
        "document.ingest",
        &["document:read"],
        ingest_input(
            &format!("http://127.0.0.1:{port}/fixture.md"),
            "text/markdown",
            "plain-text/1",
        ),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}
