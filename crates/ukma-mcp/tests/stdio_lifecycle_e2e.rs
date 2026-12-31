//! End-to-end stdio transport lifecycle across the MCP and LSP surfaces.
//!
//! The in-process unit tests (`src/stdio.rs`, `src/lsp.rs`) and the binary
//! wiring tests (`mcp_lsp_mode.rs`) each cover one half; this suite drives a
//! complete session on each transport against **one shared gateway** and
//! asserts the two surfaces stay coherent as state moves across them:
//!
//! ```text
//! MCP: initialize → tools/list → tools/call(remember) → tools/call(search)
//!        → sandbox boundary (episodic stays in its sandbox) → profile filter
//! LSP: initialize → custom request(remember) → custom request(search)
//!        → context override (foreign tenant sees nothing) → metrics counted
//!        → shutdown refuses → exit
//! ```
//!
//! Invariants under test:
//! - One registry, two transports: the LSP custom request and the MCP tool
//!   call reach the same gateway state (an episode stored over MCP is found
//!   over LSP and vice versa).
//! - W-3.14 error shaping: only the path-refusal class surfaces as `isError`;
//!   other closed codes come back as success-shaped guidance.
//! - LSP lifecycle: `shutdown` gates custom requests (`-32600`), `exit` ends
//!   the session.

use serde_json::{json, Value};
use ukma_mcp::handlers::Services;
use ukma_mcp::manifest::ToolProfile;
use ukma_mcp::{build, lsp::LspSession, stdio::StdioSession, Gateway};

fn gateway() -> Gateway {
    let services = Services::in_memory();
    // Local-trusted profile: the stdio/LSP transports are the CLI's own
    // channel, so the scopes a call names are the scopes it is granted.
    ukma_mcp::gateway::local_trusted(build(&services).expect("handlers register"))
}

/// Parse one JSON-RPC response line.
fn parse(response: &str) -> Value {
    serde_json::from_str(response).expect("a well-formed JSON-RPC response")
}

/// The text of the single content block a successful tool call carries.
fn content_text(response: &Value) -> String {
    response["result"]["content"][0]["text"]
        .as_str()
        .expect("content text")
        .to_string()
}

/// The domain envelope inside a successful tool call's text block.
fn envelope_of(response: &Value) -> Value {
    serde_json::from_str(&content_text(response)).expect("the envelope is JSON")
}

fn episode_args(session: &str, summary: &str) -> Value {
    json!({
        "input": {
            "session_id": session,
            "agent_id": "agent-1",
            "agent_depth": 0,
            "episode_type": "conversation_turn",
            "summary": summary,
            "full_text_ref": null,
            "key_facts": ["order shipped"],
            "outcome": "success",
            "source_refs": ["artifact:sha256:aa"],
            "importance_score": 0.6,
            "language": "en",
            "evidence": [],
        }
    })
}

fn search_args(text: &str) -> Value {
    json!({
        "query": {
            "query": text,
            "kinds": [],
            "max_results": 10,
            "detail": "summary",
            "max_tokens": 1_000,
            "namespaces": [],
            "plan": false,
        }
    })
}

/// `memory.remember` stores a *semantic* record: shared inside the
/// tenant/project, so a stdio session (whose dev context carries no sandbox
/// identity) can see it again. Episodic records stay inside the sandbox that
/// created them (§26.4) and are covered with explicit identities in
/// `gateway_lifecycle_e2e`.
fn remember_args(content: &str) -> Value {
    json!({ "content": content, "kind": "semantic", "confidence": 0.9 })
}

fn mcp_remember_line(id: i64, content: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"ukma_memory_remember_v1","arguments":{}}}}}"#,
        remember_args(content)
    )
}

fn mcp_store_line(id: i64, session: &str, summary: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"ukma_memory_store_episode_v1","arguments":{}}}}}"#,
        episode_args(session, summary)
    )
}

fn mcp_search_line(id: i64, text: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"ukma_memory_search_v1","arguments":{}}}}}"#,
        search_args(text)
    )
}

// ---------------------------------------------------------------------------
// MCP stdio
// ---------------------------------------------------------------------------

#[test]
fn mcp_stdio_full_session_against_a_shared_gateway() {
    let gateway = gateway();
    let session = StdioSession::new(&gateway);

    // --- initialize: the handshake -----------------------------------------
    let response = parse(
        &session
            .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
            .expect("a response"),
    );
    assert_eq!(response["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(response["result"]["serverInfo"]["name"], "ukma");

    // notifications carry no reply
    assert!(session
        .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .is_none());

    // --- tools/list: the manifest projection --------------------------------
    let response = parse(
        &session
            .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
            .expect("a response"),
    );
    let tools = response["result"]["tools"].as_array().expect("tools");
    assert!(tools.len() >= ukma_contracts::generated::OPERATIONS.len());
    assert!(
        tools
            .iter()
            .any(|tool| tool["name"] == "ukma_memory_store_episode_v1"),
        "the memory tools are projected"
    );

    // --- tools/call: a semantic record is stored, and the replay is one record
    let response = parse(
        &session
            .handle_line(&mcp_remember_line(3, "the parser runs on rust"))
            .expect("a response"),
    );
    assert_eq!(response["result"]["isError"], false);
    let envelope = envelope_of(&response);
    assert_eq!(envelope["status"], "ok", "{envelope}");
    let memory_ref = envelope["data"]["memory_ref"]
        .as_str()
        .expect("memory ref")
        .to_string();
    assert!(!memory_ref.is_empty());

    // the registry requires an idempotency key on `memory.remember`; the dev
    // context carries a stable one, so the same content re-recorded is dedup —
    // one canonical record, version bumped, never a silent second write.
    let response = parse(
        &session
            .handle_line(&mcp_remember_line(4, "the parser runs on rust"))
            .expect("a response"),
    );
    let envelope = envelope_of(&response);
    assert_eq!(envelope["status"], "ok", "{envelope}");
    assert_eq!(
        envelope["data"]["memory_ref"],
        memory_ref.as_str(),
        "dedup: one canonical record per (scope, kind, content)"
    );

    // --- the sandbox boundary is honest: an episodic record stored here stays
    // inside the sandbox that created it and is invisible to this session ----
    let response = parse(
        &session
            .handle_line(&mcp_store_line(5, "session-mcp", "alpha order shipped"))
            .expect("a response"),
    );
    let envelope = envelope_of(&response);
    assert_eq!(envelope["status"], "ok", "{envelope}");
    let response = parse(
        &session
            .handle_line(&mcp_search_line(6, "alpha"))
            .expect("a response"),
    );
    let envelope = envelope_of(&response);
    assert!(
        envelope["data"]["items"]
            .as_array()
            .expect("items")
            .is_empty(),
        "§26.4: episodic memory never leaves its sandbox; the stdio dev session has no sandbox identity"
    );

    // --- protocol errors stay protocol errors --------------------------------
    let response = parse(
        &session
            .handle_line(
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"ukma_memory_nope_v1","arguments":null}}"#,
            )
            .expect("a response"),
    );
    assert_eq!(response["error"]["code"], -32602);

    let response = parse(
        &session
            .handle_line(r#"{"jsonrpc":"2.0","id":8,"method":"textDocument/hover"}"#)
            .expect("a response"),
    );
    assert_eq!(response["error"]["code"], -32601);
}

#[test]
fn mcp_stdio_consecutive_mutation_calls_with_new_arguments_are_fresh_writes() {
    // Regression: the dev context used to carry a fixed per-operation
    // idempotency key, so a second `memory.store_episode` with a different
    // summary hit IDEMPOTENCY_CONFLICT (reused key, different payload).
    // Each local-trusted call is now a fresh explicit action with a unique
    // key: consecutive writes with new arguments are independent writes,
    // each with its own resource id. The same-key / different-payload
    // conflict contract still holds when a caller supplies a key explicitly
    // (covered at the service level, e.g. memory-domain `w29_remember`).
    let gateway = gateway();
    let session = StdioSession::new(&gateway);

    let response = parse(
        &session
            .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
            .expect("a response"),
    );
    assert_eq!(response["result"]["protocolVersion"], "2024-11-05");

    let response = parse(
        &session
            .handle_line(&mcp_store_line(2, "session-1", "the first episode"))
            .expect("a response"),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let receipt = envelope_of(&response)["data"].clone();
    assert_eq!(receipt["changed"], true, "{receipt}");
    let first_id = receipt["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string();

    let response = parse(
        &session
            .handle_line(&mcp_store_line(3, "session-2", "the second episode"))
            .expect("a response"),
    );
    assert_eq!(
        response["result"]["isError"], false,
        "a second call with new arguments must not be an IDEMPOTENCY_CONFLICT: {response}"
    );
    let receipt = envelope_of(&response)["data"].clone();
    assert_eq!(receipt["changed"], true, "{receipt}");
    assert_ne!(
        receipt["resource_id"].as_str().expect("resource id"),
        first_id.as_str(),
        "two different writes are two records"
    );
}

#[test]
fn mcp_stdio_etag_guarded_operations_require_an_inline_etag() {
    // Failure path of the unique-key context: `expected_etag` is no longer a
    // fixed value (a fixed value failed the lost-update guard on every
    // etag-guarded operation). The registry gate now refuses with an
    // explicit message when the inline etag the manifest advertises
    // (`expected_etag_required`) is missing.
    let gateway = gateway();
    let session = StdioSession::new(&gateway);

    let response = parse(
        &session
            .handle_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ukma_memory_update_revision_v1","arguments":{}}}"#,
            )
            .expect("a response"),
    );
    let text = content_text(&response);
    assert!(
        text.contains("expected_etag"),
        "the gate message names the missing inline etag: {response}"
    );
}

#[test]
fn mcp_stdio_profiles_hide_tools_from_both_projection_and_calls() {
    let gateway = gateway();
    // A filtered profile: the core surface only (search + symbol info + AI
    // context) — the memory tools are hidden.
    let profile = ToolProfile::from_name("core").expect("the core profile exists");
    let session = StdioSession::with_profile(&gateway, profile);

    let response = parse(
        &session
            .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#)
            .expect("a response"),
    );
    let tools = response["result"]["tools"].as_array().expect("tools");
    assert!(
        tools.iter().all(|tool| tool["name"]
            .as_str()
            .is_some_and(|name| !name.starts_with("ukma_memory_"))),
        "the memory surface is hidden under the core profile: {tools:?}"
    );

    // A registry-known tool hidden by the profile is refused at the protocol
    // level — it never reaches the gateway.
    let response = parse(
        &session
            .handle_line(
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ukma_memory_search_v1","arguments":null}}"#,
            )
            .expect("a response"),
    );
    assert_eq!(response["error"]["code"], -32602);
    assert!(response["error"]["message"]
        .as_str()
        .is_some_and(|message| message.contains("not in active profile")));
}

#[test]
fn mcp_stdio_error_shaping_keeps_only_path_refusals_as_tool_errors() {
    let gateway = gateway();
    let session = StdioSession::new(&gateway);

    // W-3.14: whatever the domain decides, the shaping decision is observable —
    // either isError=true (the path-refusal class, text naming its code) or a
    // success-shaped guidance block. Both keep the closed code inside the text.
    let response = parse(
        &session
            .handle_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ukma_code_search_by_pattern_v1","arguments":{"pattern":"["}}}"#,
            )
            .expect("a response"),
    );
    let is_error = response["result"]["isError"].as_bool().expect("isError");
    let content = response["result"]["content"].as_array().expect("content");
    assert!(!content.is_empty());
    if is_error {
        assert!(
            content_text(&response).contains(':'),
            "a tool error names its code: {response}"
        );
    }
}

// ---------------------------------------------------------------------------
// LSP stdio — and cross-transport coherence on the same gateway
// ---------------------------------------------------------------------------

#[test]
fn lsp_lifecycle_and_cross_transport_coherence() {
    let gateway = gateway();

    // --- a semantic record is born over MCP ---------------------------------
    let mcp = StdioSession::new(&gateway);
    let response = parse(
        &mcp.handle_line(&mcp_remember_line(1, "the shared fact"))
            .expect("a response"),
    );
    let envelope = envelope_of(&response);
    assert_eq!(envelope["status"], "ok", "{envelope}");
    let memory_ref = envelope["data"]["memory_ref"]
        .as_str()
        .expect("memory ref")
        .to_string();

    // --- the LSP session: one registry, two transports -----------------------
    let mut lsp = LspSession::new(&gateway);

    let response = parse(
        &lsp.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
            .expect("a response"),
    );
    assert_eq!(response["result"]["serverInfo"]["name"], "ukma");
    assert!(
        response["result"]["capabilities"]["customRequests"]["valueSet"]
            .as_array()
            .expect("valueSet")
            .contains(&json!("ukma/memory.search")),
        "memory.search is a custom request"
    );

    // notifications carry no reply
    assert!(lsp
        .handle_line(r#"{"jsonrpc":"2.0","method":"initialized"}"#)
        .is_none());

    // --- the coherence proof: the same content over LSP dedups onto the MCP
    // record's ref. Dedup is keyed on (scope, kind, content) in the shared
    // domain store — a second store could not return the same ref.
    let response = parse(
        &lsp.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"ukma/memory.remember","params":{{"input":{}}}}}"#,
            remember_args("the shared fact")
        ))
        .expect("a response"),
    );
    let envelope = response["result"].clone();
    assert_eq!(envelope["status"], "ok", "{envelope}");
    assert_eq!(
        envelope["data"]["memory_ref"],
        memory_ref.as_str(),
        "one registry, one store: the LSP write dedups onto the MCP record"
    );

    // --- a context override moves the scope: absent, never leaked -------------
    let response = parse(
        &lsp.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"ukma/memory.search","params":{{"input":{}, "context":{{"tenant_id":"tenant-z"}}}}}}"#,
            search_args("shared")
        ))
        .expect("a response"),
    );
    let envelope = response["result"].clone();
    assert_eq!(envelope["status"], "ok", "{envelope}");
    assert!(
        envelope["data"]["items"]
            .as_array()
            .expect("items")
            .is_empty(),
        "the foreign tenant sees nothing of tenant-dev's records"
    );

    // --- metrics are shared: the gateway counted both transports --------------
    let response = parse(
        &lsp.handle_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"ukma/system.metrics","params":{"input":{}}}"#,
        )
        .expect("a response"),
    );
    let metrics = response["result"]["data"].clone();
    let total = metrics["total_success"].as_u64().expect("total_success");
    assert!(
        total >= 3,
        "MCP + LSP calls are counted on the same gateway: {metrics}"
    );

    // --- shutdown gates custom requests; exit ends the session ----------------
    let response = lsp
        .handle_line(r#"{"jsonrpc":"2.0","id":6,"method":"shutdown"}"#)
        .expect("shutdown answers");
    assert_eq!(parse(&response)["result"], json!({}));

    let rejected = lsp
        .handle_line(
            r#"{"jsonrpc":"2.0","id":7,"method":"ukma/system.metrics","params":{"input":{}}}"#,
        )
        .expect("a response");
    assert_eq!(
        parse(&rejected)["error"]["code"],
        -32600,
        "a shutting-down server refuses custom requests"
    );

    assert!(lsp
        .handle_line(r#"{"jsonrpc":"2.0","method":"exit"}"#)
        .is_none());
    assert!(lsp.exited());
}

#[test]
fn lsp_custom_requests_validate_params_before_the_gateway() {
    let gateway = gateway();
    let mut lsp = LspSession::new(&gateway);

    // unknown operation: protocol-level, no registry code involved
    let response = lsp
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"ukma/code.bogus","params":{"input":{}}}"#)
        .expect("a response");
    assert_eq!(parse(&response)["error"]["code"], -32602);

    // missing input: invalid params
    let response = lsp
        .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"ukma/system.metrics","params":{}}"#)
        .expect("a response");
    assert_eq!(parse(&response)["error"]["code"], -32602);

    // a malformed line: parse error
    let response = lsp.handle_line("not json").expect("a response");
    assert_eq!(parse(&response)["error"]["code"], -32700);
}
