//! UKMA N-API FFI bridge — the `ukma-server` gateway for Node.js.
//!
//! Every call this module makes goes through a running `ukma-server` over
//! plain HTTP (one request/response per call, `connection: close`) — the same
//! REST surface an IDE client uses. There is no in-process engine. The only
//! engine symbol touched directly is `index_multi`: `index_repository` computes
//! the content-addressed revision id locally (byte-for-byte the scan the
//! server's `--index-cwd` performs) and then drives
//! `code.analyze_repository` over the wire to `ready`; `parse_file` is the
//! `code.parse_file` operation; the remaining verbs are thin HTTP calls.
//!
//! Every failure is encoded as a named JSON error object (never a thrown
//! exception) so a JS caller can branch on `error.code`: a gateway that cannot
//! be reached is `GATEWAY_UNREACHABLE`; a gateway refusal passes the gateway's
//! own `error.code` through unchanged.
//!
//! The `#[napi]` functions are only reached through the cdylib registration
//! path from Node.js, so the whole module looks dead in non-cdylib builds
//! (e.g. the test harness) — hence the crate-level allow.
#![allow(dead_code)]
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Mutex, OnceLock};

use napi::Result as NapiResult;
use napi_derive::napi;
use serde_json::json;

use ukma_mcp::{index_multi, IndexOptions};

/// Identity every code operation is bound to. Analyze and query must agree on
/// `(tenant, project, repository_id, commit_sha)`, so this bridge fixes it.
const REPOSITORY_ID: &str = "repo";
const TENANT: &str = "napi";
const PROJECT: &str = "napi";
/// The episodic sandbox is `(tenant, project, session, agent)`; the memory
/// context carries the same identity it stores under, or the record is
/// invisible to `same_sandbox`.
const SESSION: &str = "napi-session";
const AGENT: &str = "napi-agent";

/// One gateway client: the endpoint plus the revision `index_repository`
/// resolved. Shareable across the N-API worker threads (`Send + Sync`).
struct Client {
    base_url: String,
    revision: Mutex<Option<String>>,
    /// API key presented as `authorization: Bearer <key>`, when the caller has
    /// one. The HTTP surface grants nothing to an anonymous request, so every
    /// call carries the key that authorises it.
    token: Option<String>,
}

impl Client {
    fn new(base_url: String) -> Self {
        Self {
            base_url,
            revision: Mutex::new(None),
            token: None,
        }
    }

    /// A client that authenticates every call with `token`.
    fn with_token(base_url: String, token: impl Into<String>) -> Self {
        Self {
            base_url,
            revision: Mutex::new(None),
            token: Some(token.into()),
        }
    }

    /// The endpoint, from the unified configuration's `gateway.url`
    /// (ADR-105; the `UKMA_GATEWAY_URL` environment variable wins,
    /// default `http://127.0.0.1:8080`).
    fn from_env() -> Self {
        let url = ukma_config::load()
            .gateway
            .url
            .value
            .clone()
            .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
        match std::env::var("UKMA_API_KEY") {
            Ok(token) if !token.trim().is_empty() => Self::with_token(url, token),
            _ => Self::new(url),
        }
    }
}

/// Process-wide client, lazily created on first use.
fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(Client::from_env)
}

// ---------------------------------------------------------------------------
// Request-context builders (raw JSON; operation routes carry the full context
// in the body envelope — no identity headers are needed)
// ---------------------------------------------------------------------------

fn base_ctx(scopes: &[&str]) -> serde_json::Value {
    json!({
        "request_id": "napi-request",
        "trace_id": "napi-trace",
        "scope": {
            "tenant_id": TENANT,
            "project_id": PROJECT,
            "repo_id": REPOSITORY_ID,
            "workspace_id": null,
            "agent_id": null,
            "session_id": null,
        },
        "principal_id": "napi-principal",
        "scopes": scopes,
        "deadline_at": null,
        "consistency": "eventual",
        "required_generation": null,
        "snapshot_id": null,
        "idempotency_key": null,
        "expected_etag": null,
        "delegation_token": null,
    })
}

/// The code path: exactly `code:read` + `code:index`.
fn code_ctx() -> serde_json::Value {
    base_ctx(&["code:read", "code:index"])
}

/// The memory path: `memory:read` + `memory:write`, with the sandbox identity.
fn memory_ctx() -> serde_json::Value {
    let mut ctx = base_ctx(&["memory:read", "memory:write"]);
    ctx["scope"]["agent_id"] = json!(AGENT);
    ctx["scope"]["session_id"] = json!(SESSION);
    ctx
}

// ---------------------------------------------------------------------------
// Named error encoding (a JSON object, never a thrown exception)
// ---------------------------------------------------------------------------

fn error_json(code: &str, message: &str) -> String {
    json!({ "error": { "code": code, "message": message } }).to_string()
}

fn gateway_unreachable(message: &str) -> String {
    error_json("GATEWAY_UNREACHABLE", message)
}

fn not_ready_json() -> String {
    error_json(
        "INDEX_NOT_READY",
        "call index_repository before querying the code graph",
    )
}

/// A unique idempotency key for a mutating call (the gateway requires a
/// non-null key for `idempotency: required` operations).
fn idempotency_key() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("ukma-napi-{}-{}", std::process::id(), n)
}

// ---------------------------------------------------------------------------
// The one engine touch: a content-addressed scan (mirrors `--index-cwd`)
// ---------------------------------------------------------------------------

/// Scan `root` with `index_multi` and return `(revision id, file count)`.
fn scan(root: &str) -> Result<(String, usize), String> {
    let root_path = std::path::Path::new(root);
    if !root_path.is_dir() {
        return Err(error_json(
            "NOT_FOUND",
            &format!("{root} is not a directory"),
        ));
    }
    match index_multi(&[root_path], &IndexOptions::default()) {
        Ok(indexed) => Ok((indexed.index.commit_sha, indexed.index.files)),
        Err(error) => Err(error_json("SOURCE_UNAVAILABLE", &error.to_string())),
    }
}

// ---------------------------------------------------------------------------
// The HTTP round-trip (one request/response per call, `connection: close`)
// ---------------------------------------------------------------------------

/// Parse `http://host:port` (port defaults to 8080 when absent).
fn parse_endpoint(url: &str) -> Option<(String, u16)> {
    let rest = url.strip_prefix("http://")?;
    let host_port = rest.split_once('?').map(|(host, _)| host).unwrap_or(rest);
    let (host, port) = host_port.rsplit_once(':').unwrap_or((host_port, "8080"));
    let port: u16 = port.parse().ok()?;
    let host = host.trim().to_string();
    if host.is_empty() {
        return None;
    }
    Some((host, port))
}

/// Split an HTTP response into its body (everything after the header block).
fn response_body(raw: &str) -> &str {
    raw.split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or(raw)
}

/// Call one gateway operation. `Ok` is the response `data`; `Err` is a named
/// error JSON (`GATEWAY_UNREACHABLE` on a connection failure, the gateway's
/// own `error.code` on a refusal).
fn call(
    client: &Client,
    operation: &str,
    ctx: &serde_json::Value,
    input: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    call_with_version(client, operation, ctx, input, "1.2.3")
}

/// `call` with an explicit `api_version` (so a test can exercise the major-
/// version gate with a deliberately wrong version).
fn call_with_version(
    client: &Client,
    operation: &str,
    ctx: &serde_json::Value,
    input: &serde_json::Value,
    api_version: &str,
) -> Result<serde_json::Value, String> {
    let Some((domain, name)) = operation.split_once('.') else {
        return Err(error_json(
            "INVALID_ARGUMENT",
            &format!("{operation} is not a dotted operation id"),
        ));
    };
    let path = format!("/api/v1/{domain}/{name}");
    let body = json!({
        "api_version": api_version,
        "operation": operation,
        "context": ctx,
        "input": input,
    })
    .to_string();

    let (host, port) = parse_endpoint(&client.base_url).ok_or_else(|| {
        error_json(
            "INVALID_ARGUMENT",
            "UKMA_GATEWAY_URL must be of the form http://host:port",
        )
    })?;

    let mut stream = match TcpStream::connect((host.as_str(), port)) {
        Ok(stream) => stream,
        Err(error) => {
            return Err(gateway_unreachable(&format!(
                "connect {host}:{port} failed: {error}"
            )))
        }
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));

    let authorization = client
        .token
        .as_ref()
        .map(|token| format!("authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "POST {path} HTTP/1.1\r\nhost: {host}:{port}\r\n{authorization}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(error) = stream.write_all(request.as_bytes()) {
        return Err(gateway_unreachable(&format!("write failed: {error}")));
    }
    if let Err(error) = stream.flush() {
        return Err(gateway_unreachable(&format!("flush failed: {error}")));
    }

    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => raw.push(byte[0]),
            Err(error) => return Err(gateway_unreachable(&format!("read failed: {error}"))),
        }
    }
    let response = String::from_utf8_lossy(&raw).to_string();

    let value: serde_json::Value = match serde_json::from_str(response_body(&response)) {
        Ok(value) => value,
        Err(error) => {
            return Err(gateway_unreachable(&format!(
                "the response is not an envelope: {error}"
            )))
        }
    };
    match value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("error")
    {
        "ok" | "partial" => Ok(value
            .get("data")
            .cloned()
            .unwrap_or(serde_json::Value::Null)),
        _ => Err(error_json(
            value
                .pointer("/error/code")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("INTERNAL"),
            value
                .pointer("/error/safe_message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("the gateway refused the request"),
        )),
    }
}

// ---------------------------------------------------------------------------
// Core (testable: a `Client` pointed at any gateway endpoint)
// ---------------------------------------------------------------------------

/// The capability manifest, merged with the gateway's own `system.capabilities`
/// (so a down gateway is a named `GATEWAY_UNREACHABLE`, not a silent local
/// answer).
fn capabilities_impl(client: &Client) -> String {
    match call(
        client,
        "system.capabilities",
        &base_ctx(&["system:read"]),
        &json!({}),
    ) {
        Ok(data) => json!({
            "version": env!("CARGO_PKG_VERSION"),
            "mode": "gateway (routes through ukma-server)",
            "tools": [
                "parse_file", "search_symbols", "query_callers", "query_callees",
                "index_repository", "memory_search", "capabilities",
            ],
            "languages": [
                "rust", "python", "go", "java", "javascript", "typescript", "c", "cpp",
                "ruby", "php", "swift", "kotlin", "scala", "bash", "lua", "haskell",
                "elixir",
            ],
            "gateway": {
                "spec_version": data.get("spec_version").cloned().unwrap_or(json!("unknown")),
                "api_major": data.get("api_major").cloned().unwrap_or(json!(null)),
            },
        })
        .to_string(),
        Err(error) => error,
    }
}

/// Scan `root` (content-addressed, mirroring `--index-cwd`) and drive
/// `code.analyze_repository` over the wire to `ready`; store the revision.
fn index_repository_impl(client: &Client, root: &str) -> String {
    let (sha, files) = match scan(root) {
        Ok(result) => result,
        Err(error) => return error,
    };
    let input = json!({
        "revision": {
            "repository_id": REPOSITORY_ID,
            "vcs": "git",
            "commit_sha": sha.clone(),
            "tree_sha": null,
            "dirty_policy": "snapshot",
        },
        "parser_profile": "default",
        "include_globs": [],
        "exclude_globs": [],
        "asynchronous": true,
    });
    let mut ctx = code_ctx();
    ctx["idempotency_key"] = json!(idempotency_key());
    match call(client, "code.analyze_repository", &ctx, &input) {
        Ok(data) => {
            *ukma_types::lock::lock_recover(&client.revision) = Some(sha.clone());
            json!({
                "root": root,
                "status": "ok",
                "stage": data.get("stage").cloned().unwrap_or(json!("ready")),
                "files_indexed": files,
                "commit_sha": sha,
            })
            .to_string()
        }
        Err(error) => error,
    }
}

/// Symbol search (`code.find_symbols`) over the indexed revision.
fn search_symbols_impl(client: &Client, query: &str, limit: i32) -> String {
    let Some(revision) = ukma_types::lock::lock_recover(&client.revision).clone() else {
        return not_ready_json();
    };
    let limit = limit.clamp(1, 200) as u32;
    let input = json!({
        "repository_id": REPOSITORY_ID,
        "revision": revision,
        "query": query,
        "kinds": [],
        "path_glob": null,
        "language": null,
        "page": { "cursor": null, "limit": limit },
    });
    match call(client, "code.find_symbols", &code_ctx(), &input) {
        Ok(data) => json!({
            "query": query,
            "limit": limit,
            "results": data.get("items").cloned().unwrap_or(json!([])),
            "next_cursor": data.get("next_cursor").cloned().unwrap_or(json!(null)),
        })
        .to_string(),
        Err(error) => error,
    }
}

/// Bounded traversal (`code.query_callers` / `code.query_callees`) at depth 1.
/// The service resolves the revision by finding the index that contains the
/// symbol, so only the symbol id is needed on the wire.
fn query_traversal_impl(client: &Client, symbol_id: &str, callers: bool) -> String {
    let Some(_revision) = ukma_types::lock::lock_recover(&client.revision).clone() else {
        return not_ready_json();
    };
    let input = json!({
        "symbol_id": symbol_id,
        "direction": if callers { "in" } else { "out" },
        "edge_kinds": [],
        "max_depth": 1,
        "max_nodes": 1000,
        "page": { "cursor": null, "limit": 100 },
    });
    let operation = if callers {
        "code.query_callers"
    } else {
        "code.query_callees"
    };
    match call(client, operation, &code_ctx(), &input) {
        Ok(data) => json!({
            "symbol_id": symbol_id,
            "results": data.get("items").cloned().unwrap_or(json!([])),
            "next_cursor": data.get("next_cursor").cloned().unwrap_or(json!(null)),
        })
        .to_string(),
        Err(error) => error,
    }
}

/// Parse a single source file via `code.parse_file` (the ported-language gate
/// applies: an unported language is a named `CAPABILITY_UNAVAILABLE`).
fn parse_file_impl(client: &Client, path: &str, language: &str) -> String {
    let source = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return error_json("SOURCE_UNAVAILABLE", &format!("cannot read {path}: {e}")),
    };
    let trimmed = language.trim();
    let language_value = if trimmed.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::Value::String(trimmed.to_string())
    };
    let input = json!({
        "path": path,
        "content": source,
        "language": language_value,
    });
    match call(client, "code.parse_file", &code_ctx(), &input) {
        Ok(data) => json!({
            "file": path,
            "language": data.get("language").cloned().unwrap_or(json!(null)),
            "content_hash": data.get("content_hash").cloned().unwrap_or(json!(null)),
            "symbols": data.get("symbols").cloned().unwrap_or(json!([])),
            "edges": data.get("edges").cloned().unwrap_or(json!([])),
            "diagnostics": data.get("diagnostics").cloned().unwrap_or(json!([])),
        })
        .to_string(),
        Err(error) => error,
    }
}

/// Memory search (`memory.search`) over the gateway's memory domain.
fn memory_search_impl(client: &Client, query: &str, top_k: i32) -> String {
    let top_k = top_k.clamp(1, 200) as u32;
    let input = json!({
        "query": {
            "query": query,
            "kinds": [],
            "language": null,
            "after": null,
            "before": null,
            "min_trust": null,
            "max_results": top_k,
            "detail": "summary",
            "max_tokens": 20_000,
            "rerank": "off",
            "namespaces": [],
            "plan": false,
        },
    });
    match call(client, "memory.search", &memory_ctx(), &input) {
        Ok(data) => json!({
            "query": query,
            "top_k": top_k,
            "results": data.get("items").cloned().unwrap_or(json!([])),
            "next_cursor": data.get("next_cursor").cloned().unwrap_or(json!(null)),
        })
        .to_string(),
        Err(error) => error,
    }
}

// ---------------------------------------------------------------------------
// N-API wrappers (thin: the core above carries the logic and is directly
// testable in Rust without the N-API runtime)
// ---------------------------------------------------------------------------

/// The capability manifest (routes through the gateway; doubles as a health
/// check).
#[napi]
fn capabilities() -> String {
    capabilities_impl(client())
}

/// Scan and index a repository root, making its symbols queryable.
#[napi]
async fn index_repository(root: String) -> NapiResult<String> {
    Ok(index_repository_impl(client(), &root))
}

/// Search indexed symbols by substring (case-insensitive on name / qualified
/// name).
#[napi]
async fn search_symbols(query: String, limit: Option<i32>) -> NapiResult<String> {
    Ok(search_symbols_impl(client(), &query, limit.unwrap_or(20)))
}

/// Incoming (caller) edges of a symbol, at depth 1.
#[napi]
async fn query_callers(symbol_id: String) -> NapiResult<String> {
    Ok(query_traversal_impl(client(), &symbol_id, true))
}

/// Outgoing (callee) edges of a symbol, at depth 1.
#[napi]
async fn query_callees(symbol_id: String) -> NapiResult<String> {
    Ok(query_traversal_impl(client(), &symbol_id, false))
}

/// Parse a single source file into symbols and edges (an empty `language`
/// defers to the extension-derived language).
#[napi]
async fn parse_file(path: String, language: String) -> NapiResult<String> {
    Ok(parse_file_impl(client(), &path, &language))
}

/// Search stored memory (episodes / facts) by free text.
#[napi]
async fn memory_search(query: String, top_k: Option<i32>) -> NapiResult<String> {
    Ok(memory_search_impl(client(), &query, top_k.unwrap_or(10)))
}

// ---------------------------------------------------------------------------
// Tests (positive / negative / authorization / version / failure). Placed in
// `lib.rs` because the crate is `cdylib`-only: a `tests/` dir has no rlib to
// link against, but `#[cfg(test)]` unit tests compile into a test binary.
// The core functions above are plain Rust, so they are exercised directly —
// no N-API runtime required.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A temp root with one portable (Rust) source file.
    fn fixture_root() -> std::path::PathBuf {
        // Strip characters that are illegal in Windows paths (e.g. the `:` in a
        // test thread name like `tests::index_repository...`).
        let thread = std::thread::current()
            .name()
            .unwrap_or("t")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect::<String>();
        let dir = std::env::temp_dir().join(format!("ukma-napi-{}-{}", std::process::id(), thread));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src").join("lib.rs"),
            "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { alpha() + 2 }\n",
        )
        .unwrap();
        dir
    }

    /// Bring up a real `ukma-server` over the indexed `root` on an ephemeral
    /// port, and return a client that talks to it (plus the server handle).
    fn live_gateway(root: &std::path::Path) -> (Client, std::thread::JoinHandle<()>) {
        let (gateway, _) =
            ukma_mcp::gateway_with_indexed_cwd(root).expect("the fixture root indexes cleanly");
        // The HTTP surface grants nothing to an anonymous request, so the
        // bridge bootstraps a root key and presents it (the same admission
        // path a deployment's API key takes).
        let mut directory = ukma_security::Directory::new();
        directory
            .bootstrap_root(Some(TEST_API_KEY), TENANT, 1_000)
            .expect("the root key bootstraps");
        let gateway = gateway.with_directory(Arc::new(std::sync::Mutex::new(directory)));
        let server = Arc::new(ukma_server::Server::new(gateway));
        let (handle, addr) = ukma_server::spawn_http_thread(server, "127.0.0.1:0")
            .expect("the server binds an ephemeral port");
        (
            Client::with_token(format!("http://{addr}"), TEST_API_KEY),
            handle,
        )
    }

    /// The API key the test bridge presents.
    const TEST_API_KEY: &str = "ukma_sk_napi_test";

    fn parse(s: &str) -> serde_json::Value {
        serde_json::from_str(s).expect("a well-formed JSON object")
    }

    /// Seed an episode into the gateway's memory under the memory sandbox
    /// identity (so `memory_search` can retrieve it).
    fn seed_episode(client: &Client, summary: &str) {
        let input = json!({
            "input": {
                "session_id": SESSION,
                "agent_id": AGENT,
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": summary,
                "full_text_ref": null,
                "key_facts": ["build passed", "grammar pinned"],
                "outcome": "success",
                "source_refs": [],
                "importance_score": 0.8,
                "language": "en",
                "evidence": [],
            }
        });
        let mut ctx = memory_ctx();
        ctx["idempotency_key"] = json!(idempotency_key());
        call(client, "memory.store_episode", &ctx, &input)
            .expect("store_episode succeeds with memory:write");
    }

    // --- capabilities ------------------------------------------------------

    #[test]
    fn capabilities_reports_the_bridge_and_the_gateway() {
        let (client, _handle) = live_gateway(&fixture_root());
        let v = parse(&capabilities_impl(&client));
        assert_eq!(v["version"], "0.2.1");
        assert_eq!(v["mode"], "gateway (routes through ukma-server)");
        assert_eq!(v["tools"].as_array().unwrap().len(), 7);
        assert!(v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "memory_search"));
        assert!(v["languages"].as_array().unwrap().len() >= 15);
        assert!(v["gateway"]["spec_version"].as_str().is_some());
    }

    // --- positive: index + search + traversal + parse + memory -------------

    #[test]
    fn index_then_search_and_traversal_find_the_symbols() {
        let root = fixture_root();
        let (client, _handle) = live_gateway(&root);

        let index = parse(&index_repository_impl(&client, root.to_str().unwrap()));
        assert_eq!(index["status"], "ok");
        assert_eq!(index["stage"], "ready");
        assert!(index["files_indexed"].as_u64().unwrap() >= 1);

        let search = parse(&search_symbols_impl(&client, "alpha", 10));
        let results = search["results"].as_array().unwrap();
        assert!(
            results.iter().any(|s| s["name"] == "alpha"),
            "alpha not found: {results:?}"
        );

        // `beta` calls `alpha`, so `alpha` has an incoming edge from `beta`.
        let alpha_id = results.iter().find(|s| s["name"] == "alpha").unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let callers = parse(&query_traversal_impl(&client, &alpha_id, true));
        assert!(callers.get("error").is_none(), "callers error: {callers:?}");
        assert!(
            !callers["results"].as_array().unwrap().is_empty(),
            "expected an incoming edge for alpha"
        );
    }

    #[test]
    fn parse_file_on_rust_source_yields_symbols() {
        let (client, _handle) = live_gateway(&fixture_root());
        let path = std::env::temp_dir().join(format!("ukma-napi-parse-{}.rs", std::process::id()));
        std::fs::write(
            &path,
            "pub fn gamma() -> i32 { 3 }\npub fn delta() -> i32 { gamma() + 1 }\n",
        )
        .unwrap();
        let v = parse(&parse_file_impl(&client, path.to_str().unwrap(), "rust"));
        assert_eq!(v["language"], "rust");
        let symbols = v["symbols"].as_array().unwrap();
        assert!(
            symbols.iter().any(|s| s["name"] == "gamma"),
            "gamma not parsed: {symbols:?}"
        );
    }

    #[test]
    fn memory_search_finds_a_seeded_episode() {
        let (client, _handle) = live_gateway(&fixture_root());
        seed_episode(
            &client,
            "The build passed after pinning the grammar versions.",
        );
        let v = parse(&memory_search_impl(&client, "grammar", 5));
        assert!(v.get("error").is_none(), "search error: {v:?}");
        let results = v["results"].as_array().unwrap();
        assert!(
            results
                .iter()
                .any(|r| r["summary"].as_str().unwrap_or("").contains("grammar")),
            "seeded episode not retrieved: {results:?}"
        );
    }

    // --- lifecycle: the bridge follows an edit through a re-index ----------

    #[test]
    fn a_full_lifecycle_index_search_then_edit_reindex_finds_the_new_symbol() {
        let root = fixture_root();
        let (client, _handle) = live_gateway(&root);

        // index → the first revision answers queries
        let index = parse(&index_repository_impl(&client, root.to_str().unwrap()));
        assert_eq!(index["status"], "ok");
        let first_revision = index["commit_sha"]
            .as_str()
            .expect("commit_sha")
            .to_string();
        let search = parse(&search_symbols_impl(&client, "alpha", 10));
        assert!(
            search["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "alpha"),
            "alpha is queryable after the first index"
        );

        // edit: a new function appears in the source
        std::fs::write(
            root.join("src").join("lib.rs"),
            "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { alpha() + 2 }\npub fn epsilon() -> i32 { 42 }\n",
        )
        .expect("the edit lands");

        // The gateway's source set is bound at construction: the running
        // gateway refuses the unseen revision by name rather than guessing.
        let stale = parse(&index_repository_impl(&client, root.to_str().unwrap()));
        assert_eq!(
            stale["error"]["code"], "SOURCE_UNAVAILABLE",
            "the stale gateway names the refusal: {stale}"
        );

        // The supported lifecycle: the host re-points the bridge at a freshly
        // indexed tree (a new gateway over the edited root), and the edit is
        // queryable there — with the pre-existing symbols intact.
        let (client, _handle) = live_gateway(&root);
        let reindex = parse(&index_repository_impl(&client, root.to_str().unwrap()));
        assert_eq!(reindex["status"], "ok", "re-index failed: {reindex}");
        let second_revision = reindex["commit_sha"]
            .as_str()
            .expect("commit_sha")
            .to_string();
        assert_ne!(
            second_revision, first_revision,
            "the edit produces a new content-addressed revision"
        );
        let search = parse(&search_symbols_impl(&client, "epsilon", 10));
        assert!(
            search["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "epsilon"),
            "the edited tree is queryable after the re-index: {search:?}"
        );
        let search = parse(&search_symbols_impl(&client, "alpha", 10));
        assert!(
            search["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "alpha"),
            "alpha survives the re-index"
        );
    }

    // --- negative ----------------------------------------------------------

    #[test]
    fn search_before_index_is_a_named_refusal() {
        // Client-side refusal (no revision resolved) — no server needed.
        let client = Client::new("http://127.0.0.1:1".to_string());
        let v = parse(&search_symbols_impl(&client, "alpha", 10));
        assert_eq!(v["error"]["code"], "INDEX_NOT_READY");
    }

    #[test]
    fn traversal_before_index_is_a_named_refusal() {
        let client = Client::new("http://127.0.0.1:1".to_string());
        let v = parse(&query_traversal_impl(&client, "sym-1", true));
        assert_eq!(v["error"]["code"], "INDEX_NOT_READY");
    }

    #[test]
    fn index_of_a_nonexistent_root_is_a_named_refusal() {
        // The scan is local and fails before any wire call — no server needed.
        let client = Client::new("http://127.0.0.1:1".to_string());
        let v = parse(&index_repository_impl(
            &client,
            "/nonexistent/ukma-napi-root",
        ));
        assert_eq!(v["error"]["code"], "NOT_FOUND");
    }

    #[test]
    fn parse_file_of_a_missing_path_is_source_unavailable() {
        // The local read fails before any wire call — no server needed.
        let client = Client::new("http://127.0.0.1:1".to_string());
        let v = parse(&parse_file_impl(&client, "/nonexistent/file.rs", "rust"));
        assert_eq!(v["error"]["code"], "SOURCE_UNAVAILABLE");
    }

    // --- authorization -----------------------------------------------------

    #[test]
    fn find_symbols_without_code_read_scope_is_forbidden() {
        let (client, _handle) = live_gateway(&fixture_root());
        // A caller that grants no scope is refused by the gateway (deny-by-default).
        let input = json!({
            "repository_id": REPOSITORY_ID,
            "revision": "f".repeat(40),
            "query": "x",
            "kinds": [],
            "path_glob": null,
            "language": null,
            "page": { "cursor": null, "limit": 50 },
        });
        let error = call(&client, "code.find_symbols", &base_ctx(&[]), &input)
            .expect_err("a scope-less caller must be refused");
        let v = parse(&error);
        assert_eq!(v["error"]["code"], "FORBIDDEN");
    }

    // --- version -----------------------------------------------------------

    #[test]
    fn a_wrong_api_major_version_is_a_named_refusal() {
        let (client, _handle) = live_gateway(&fixture_root());
        let input = json!({
            "repository_id": REPOSITORY_ID,
            "revision": "f".repeat(40),
            "query": "x",
            "kinds": [],
            "path_glob": null,
            "language": null,
            "page": { "cursor": null, "limit": 50 },
        });
        // Major 2 does not match the spec's major 1: a named INVALID_SCHEMA.
        let error = call_with_version(&client, "code.find_symbols", &code_ctx(), &input, "2.0.0")
            .expect_err("a wrong api major must be refused");
        let v = parse(&error);
        assert_eq!(v["error"]["code"], "INVALID_SCHEMA");
    }

    // --- failure -----------------------------------------------------------

    #[test]
    fn a_missing_gateway_is_unreachable() {
        // Point at a port where nothing listens: a named GATEWAY_UNREACHABLE.
        let client = Client::new("http://127.0.0.1:1".to_string());
        let v = parse(&capabilities_impl(&client));
        assert_eq!(v["error"]["code"], "GATEWAY_UNREACHABLE");
    }

    #[test]
    fn parse_file_of_an_unported_language_is_capability_unavailable() {
        let (client, _handle) = live_gateway(&fixture_root());
        // The file must exist so the failure is the language gate
        // (`CAPABILITY_UNAVAILABLE`), not a missing source (`SOURCE_UNAVAILABLE`).
        let path = std::env::temp_dir().join(format!("ukma-napi-unported-{}", std::process::id()));
        std::fs::write(&path, "hello world\n").unwrap();
        let v = parse(&parse_file_impl(
            &client,
            path.to_str().unwrap(),
            "not-a-real-language",
        ));
        assert_eq!(v["error"]["code"], "CAPABILITY_UNAVAILABLE");
    }
}
