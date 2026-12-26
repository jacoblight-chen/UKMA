//! Phase 12 S04 / G-204: gateway proxy data plane, end to end (ADR-104).
//!
//! Drives the public gateway to register an upstream, a context profile
//! and a gateway API key, then talks to the `GatewayProxy` listener over
//! raw loopback sockets. Exercises the capability report (T1: `running` /
//! `stopped`), the `/v1/chat/completions` route (T2: the round trip with
//! data-plane bookkeeping, T3: streaming refused, the fallback chain,
//! budget hard-refusal, unauthenticated fail-closed) and the
//! `UKMA_LLM_VIA_GATEWAY` arm of the LLM runtime (T4).

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::{AtRestEncryption, GatewayProxy, MemoryService};
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_composition::llm::LlmRuntime;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-proxy";
const PROJECT: &str = "project-proxy";
const PRINCIPAL: &str = "principal-proxy";
/// The scopes a gateway operator needs (the admin arms).
const ALL_SCOPES: &[&str] = &["gateway:write", "gateway:read", "gateway:admin"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Process-wide serialisation for the test that mutates process-global
/// environment (the via-gateway arm).
static STATE_LOCK: Mutex<()> = Mutex::new(());

/// A request context for a call in `tenant`, requesting `scopes`.
fn ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-gw".into(),
        trace_id: "trace-gw".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// A test-only sealer: reversibly "seals" with a prefix so the domain can
/// round-trip a key without real key material.
struct TestSealing;

impl AtRestEncryption for TestSealing {
    fn seal(
        &self,
        plaintext: &str,
        _scope: &str,
    ) -> Result<String, memory_domain::domain::MemoryError> {
        Ok(format!("sealed:{plaintext}"))
    }
    fn open(
        &self,
        sealed: &str,
        _scope: &str,
    ) -> Result<String, memory_domain::domain::MemoryError> {
        sealed
            .strip_prefix("sealed:")
            .map(str::to_string)
            .ok_or_else(|| memory_domain::domain::MemoryError::GatewayUnavailable {
                detail: "not a sealed value".to_string(),
            })
    }
}

/// Build a gateway over the given memory service, granting the resolver
/// `scopes`.
fn mount(scopes: &[&str], memory: Arc<MemoryService>) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory,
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
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// A sealer + gateway pair sharing one memory service (the data plane
/// records into the same instance the gateway reads).
fn system_shared(scopes: &[&str]) -> (Arc<MemoryService>, ukma_mcp::Gateway) {
    let memory = Arc::new(MemoryService::new().with_at_rest_encryption(Arc::new(TestSealing)));
    (memory.clone(), mount(scopes, memory))
}

/// Dispatch one operation, filling a derived idempotency key and a placeholder
/// etag.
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

/// Issue one key through the gateway; returns the data payload.
fn issue_key(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, label: &str) -> Value {
    ok(
        gateway,
        "gateway.key_issue",
        ctx,
        json!({ "label": label, "capture_enabled": true }),
    )
}

/// Register one upstream through the gateway.
fn create_upstream(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    identifier: &str,
    base_url: &str,
    model_aliases: &[&str],
) -> Value {
    ok(
        gateway,
        "gateway.upstream_create",
        ctx,
        json!({
            "identifier": identifier,
            "base_url": base_url,
            "api_key": "sk-upstream-key",
            "model_aliases": model_aliases,
            "capability_tags": ["chat"]
        }),
    )
}

/// Register (or re-register) the context profile through the gateway.
fn upsert_profile(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    primary: &str,
    fallback_chain: &[&str],
    token_budget: u64,
) {
    ok(
        gateway,
        "gateway.profile_upsert",
        ctx,
        json!({
            "identifier": "chat-profile",
            "capability_tags": ["chat"],
            "primary_upstream": primary,
            "fallback_chain": fallback_chain,
            "token_budget": token_budget,
            "timeout_seconds": 10
        }),
    );
}

/// A free loopback port (bind, read, release).
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = listener.local_addr().expect("the address").port();
    drop(listener);
    port
}

/// A scripted chat-completion fixture: answers exactly `answers`
/// connections with `content` (the Content-Length is computed at runtime).
fn chat_fixture(content: &str, answers: u32) -> (u16, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the fixture binds");
    let port = listener.local_addr().expect("the address").port();
    let content = content.to_string();
    let handle = std::thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        // A generous deadline so the fixture survives heavy `--all-targets`
        // CPU contention: the proxy's per-hop timeout is up to 1000s, so the
        // fixture must stay ready well past the point where a starved accept
        // loop would otherwise bail early (the root of the load-induced flake
        // where the scripted upstream is reported unreachable).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        for _ in 0..answers {
            let accepted = loop {
                match listener.accept() {
                    Ok(stream) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() > deadline {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => return,
                }
            };
            let (mut stream, _addr) = accepted;
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(120)));
            let mut buffer: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 4096];
            while let std::io::Result::Ok(read) = stream.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                let complete = buffer
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .is_some_and(|pos| {
                        let header = String::from_utf8_lossy(&buffer[..pos]).to_string();
                        let content_length = header
                            .lines()
                            .find_map(|line| {
                                let mut parts = line.splitn(2, ':');
                                let name = parts.next()?.trim().to_ascii_lowercase();
                                (name == "content-length")
                                    .then(|| parts.next()?.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        buffer.len() >= pos + 4 + content_length
                    });
                if complete {
                    break;
                }
            }
            let body = serde_json::json!({
                "id": "c1",
                "choices": [{ "message": { "content": content.clone() } }],
                "usage": { "total_tokens": 3 }
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body.as_bytes());
        }
    });
    (port, handle)
}

/// One raw-socket HTTP call to the proxy (reads to EOF; the proxy
/// answers with `Connection: close`).
fn http_call(
    port: u16,
    method: &str,
    path: &str,
    tenant: &str,
    project: &str,
    secret: &str,
    body: &str,
) -> (u16, Value) {
    use std::io::{Read, Write};
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", port)).expect("connects to the proxy");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-UKMA-Tenant: {tenant}\r\nX-UKMA-Project: {project}\r\nAuthorization: Bearer {secret}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("writes the request");
    let mut response: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => response.extend_from_slice(&chunk[..read]),
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&response).to_string();
    let status = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse::<u16>().ok())
        .unwrap_or(0);
    let body_text = text.split("\r\n\r\n").last().unwrap_or("");
    let value = serde_json::from_str(body_text).unwrap_or(Value::Null);
    (status, value)
}

/// T1: the capability report is `running` while the listener runs and
/// `stopped` after `stop()`.
#[test]
fn the_proxy_listener_lifecycle_is_positive() {
    let (memory, _gateway) = system_shared(ALL_SCOPES);
    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    assert_eq!(proxy.status(), "running");
    proxy.stop();
    assert_eq!(proxy.status(), "stopped");
}

/// T2: an authenticated chat round trip flows through the proxy to the
/// fixture upstream; the data plane records the log (privacy-masked) and
/// the upstream usage.
#[test]
fn a_chat_round_trip_flows_through_the_proxy() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);

    let (fixture_port, fixture) = chat_fixture("hello back", 1);
    create_upstream(
        &gateway,
        &ctx,
        "up-fixture",
        &format!("http://127.0.0.1:{fixture_port}"),
        &["m1"],
    );
    upsert_profile(&gateway, &ctx, "up-fixture", &[], 1000);
    let issued = issue_key(&gateway, &ctx, "proxy");
    let secret = issued["secret"]
        .as_str()
        .expect("the secret renders at issue")
        .to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    assert_eq!(proxy.status(), "running");
    let (status, body) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        &secret,
        r#"{"model":"m1","messages":[{"role":"user","content":"hello"}]}"#,
    );
    proxy.stop();
    fixture.join().expect("the fixture ends");
    assert_eq!(status, 200, "the chat round trip succeeds: {body}");
    assert_eq!(body["id"], "chatcmpl-proxy");
    assert_eq!(body["choices"][0]["message"]["content"], "hello back");
    assert_eq!(body["usage"]["attempts"][0], "up-fixture");

    // Data-plane bookkeeping: the logged record (the raw text renders in
    // the masked body) and the upstream usage counters.
    let logs = ok(&gateway, "gateway.logs", &ctx, json!({}));
    assert_eq!(logs["total"], 1, "one logged record: {logs}");
    let body_text = logs["logs"][0]["body"].as_str().expect("the masked body");
    assert!(
        body_text.contains("hello back"),
        "the response content is in the masked body: {body_text}"
    );
    let overview = ok(&gateway, "gateway.overview", &ctx, json!({}));
    let usage = overview["usage"].as_array().expect("the usage array");
    let entry = usage
        .iter()
        .find(|entry| entry["upstream"] == "up-fixture")
        .expect("the usage entry");
    assert_eq!(entry["requests"], 1);
    assert_eq!(entry["failures"], 0);
}

/// T2: `/v1/models` aggregates the upstream model aliases, deduped.
#[test]
fn the_models_route_aggregates_upstream_aliases_deduped() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    create_upstream(
        &gateway,
        &ctx,
        "up-a",
        "http://127.0.0.1:1/v1",
        &["m1", "shared"],
    );
    create_upstream(
        &gateway,
        &ctx,
        "up-b",
        "http://127.0.0.1:2/v1",
        &["shared", "m2"],
    );
    let issued = issue_key(&gateway, &ctx, "models");
    let secret = issued["secret"].as_str().expect("renders").to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    assert_eq!(proxy.status(), "running");
    let (status, body) = http_call(port, "GET", "/v1/models", TENANT, PROJECT, &secret, "");
    proxy.stop();
    assert_eq!(status, 200, "the models route answers: {body}");
    assert_eq!(body["object"], "list");
    let ids: std::collections::BTreeSet<String> = body["data"]
        .as_array()
        .expect("the data array")
        .iter()
        .map(|model| model["id"].as_str().expect("an id").to_string())
        .collect();
    let expected: std::collections::BTreeSet<String> = ["m1", "m2", "shared"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(ids, expected, "the aggregated, deduped alias list");
}

/// T3: streaming is refused honestly over HTTP (structured 400).
#[test]
fn streaming_is_refused_honestly_over_http() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "stream");
    let secret = issued["secret"].as_str().expect("renders").to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    let (status, body) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        &secret,
        r#"{"model":"m1","stream":true,"messages":[{"role":"user","content":"hello"}]}"#,
    );
    proxy.stop();
    assert_eq!(status, 400, "streaming is refused: {body}");
    assert_eq!(body["error"]["code"], "invalid_argument");
    let message = body["error"]["message"].as_str().expect("the message");
    assert!(
        message.contains("not-supported-v1"),
        "the refusal names the gap: {message}"
    );
}

/// T3: a failing primary upstream falls back (the attempt log names both
/// hops); an exhausted chain is a 502 naming the chain.
#[test]
fn a_failing_primary_falls_back_and_an_exhausted_chain_is_502() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);

    let (fixture_port, fixture) = chat_fixture("via fallback", 1);
    let dead_a = format!("http://127.0.0.1:{}", free_port());
    let dead_b = format!("http://127.0.0.1:{}", free_port());
    create_upstream(&gateway, &ctx, "up-dead", &dead_a, &["m1"]);
    create_upstream(&gateway, &ctx, "up-dead-2", &dead_b, &["m1"]);
    create_upstream(
        &gateway,
        &ctx,
        "up-fixture",
        &format!("http://127.0.0.1:{fixture_port}"),
        &["m1"],
    );
    upsert_profile(&gateway, &ctx, "up-dead", &["up-fixture"], 1000);
    let issued = issue_key(&gateway, &ctx, "fallback");
    let secret = issued["secret"].as_str().expect("renders").to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");

    // The dead primary is skipped; the fallback serves.
    let (status, body) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        &secret,
        r#"{"model":"m1","messages":[{"role":"user","content":"hello"}]}"#,
    );
    assert_eq!(status, 200, "the fallback serves: {body}");
    assert_eq!(
        body["usage"]["attempts"],
        json!(["up-dead", "up-fixture"]),
        "the attempt log names both hops"
    );
    assert_eq!(body["choices"][0]["message"]["content"], "via fallback");

    // Both hops dead: the chain is exhausted.
    upsert_profile(&gateway, &ctx, "up-dead", &["up-dead-2"], 1000);
    let (status, body) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        &secret,
        r#"{"model":"m1","messages":[{"role":"user","content":"hello"}]}"#,
    );
    proxy.stop();
    fixture.join().expect("the fixture ends");
    assert_eq!(status, 502, "the exhausted chain is 502: {body}");
    assert_eq!(body["error"]["code"], "upstream_unreachable");
    let message = body["error"]["message"].as_str().expect("the message");
    assert!(
        message.contains("up-dead") && message.contains("up-dead-2"),
        "the error names the exhausted chain: {message}"
    );
}

/// T3: a request over the profile budget is hard-refused (429).
#[test]
fn an_over_budget_request_is_hard_refused() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    // A dead upstream suffices: the budget check fires before routing,
    // so the hop is never attempted.
    create_upstream(
        &gateway,
        &ctx,
        "up-budget",
        "http://127.0.0.1:1/v1",
        &["m1"],
    );
    upsert_profile(&gateway, &ctx, "up-budget", &[], 10);
    let issued = issue_key(&gateway, &ctx, "budget");
    let secret = issued["secret"].as_str().expect("renders").to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    // A 40-character message estimates to 40 / 4 + 1 = 11 tokens > 10.
    let content = "x".repeat(40);
    let body = format!(
        "{{\"model\":\"m1\",\"messages\":[{{\"role\":\"user\",\"content\":\"{content}\"}}]}}"
    );
    let (status, body) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        &secret,
        &body,
    );
    proxy.stop();
    assert_eq!(status, 429, "the over-budget request is refused: {body}");
    assert_eq!(body["error"]["code"], "budget_exceeded");
}

/// T3: an unauthenticated request fails closed with one message (no
/// existence leak), and the secret never renders in the error.
#[test]
fn an_unauthenticated_request_fails_closed_with_one_message() {
    let (memory, gateway) = system_shared(ALL_SCOPES);
    let ctx = ctx(TENANT, ALL_SCOPES);
    let issued = issue_key(&gateway, &ctx, "auth");
    let secret = issued["secret"].as_str().expect("renders").to_string();

    let port = free_port();
    let mut proxy = GatewayProxy::start(memory, port).expect("the proxy starts");
    let request = r#"{"model":"m1","messages":[]}"#;
    // A wrong secret against a tenant with a key.
    let (status, known) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        TENANT,
        PROJECT,
        "sk-wrong-secret",
        request,
    );
    assert_eq!(status, 503, "fail-closed: {known}");
    assert_eq!(known["error"]["code"], "gateway_unavailable");
    // A wrong secret against a tenant with no keys: the same message.
    let (status, unknown) = http_call(
        port,
        "POST",
        "/v1/chat/completions",
        "tenant-nobody",
        PROJECT,
        "sk-wrong-secret",
        request,
    );
    assert_eq!(status, 503, "fail-closed: {unknown}");
    proxy.stop();
    let message_known = known["error"]["message"].as_str().expect("the message");
    let message_unknown = unknown["error"]["message"].as_str().expect("the message");
    assert_eq!(
        message_known, message_unknown,
        "one failure message, no existence leak"
    );
    assert!(
        !known.to_string().contains(&secret),
        "the secret never renders in an error: {known}"
    );
}

/// T4: the `UKMA_LLM_VIA_GATEWAY` arm resolves the gateway base URL and
/// model when the flag, the key and the model are all present, and stays
/// fail-closed (the direct arm) when any of them is missing.
#[test]
fn the_via_gateway_arm_resolves_or_stays_direct() {
    let _guard = STATE_LOCK
        .lock()
        .expect("the via-gateway state lock is not poisoned");
    let via_gateway_vars = [
        "UKMA_LLM_VIA_GATEWAY",
        "UKMA_GATEWAY_KEY",
        "UKMA_GATEWAY_PORT",
        "UKMA_LLM_MODEL",
    ];
    for name in via_gateway_vars {
        std::env::remove_var(name);
    }
    // No flag: never via the gateway.
    assert!(
        LlmRuntime::via_gateway_config().is_none(),
        "without the flag the arm stays direct"
    );
    // Flag + model, no key: stays direct.
    std::env::set_var("UKMA_LLM_VIA_GATEWAY", "1");
    std::env::set_var("UKMA_LLM_MODEL", "m1");
    assert!(
        LlmRuntime::via_gateway_config().is_none(),
        "without the key the arm stays direct"
    );
    // Flag + key + model: resolves on the default port.
    std::env::set_var("UKMA_GATEWAY_KEY", "sk-proxy-key");
    let (base_url, model) =
        LlmRuntime::via_gateway_config().expect("the arm resolves on the default port");
    assert_eq!(base_url, "http://127.0.0.1:8787/v1");
    assert_eq!(model, "m1");
    // An explicit port is honoured.
    std::env::set_var("UKMA_GATEWAY_PORT", "9999");
    let (base_url, _) =
        LlmRuntime::via_gateway_config().expect("the arm resolves on the explicit port");
    assert_eq!(base_url, "http://127.0.0.1:9999/v1");
    for name in via_gateway_vars {
        std::env::remove_var(name);
    }
}
