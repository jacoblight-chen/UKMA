//! W-3.14 goldens — success-shaped error shaping on the MCP surface.
//!
//! The plan row: a capability-missing outcome (NotIndexed / WSL / a missing
//! model, etc.) is a *guidance* response — the JSON-RPC call succeeds, the
//! tool result is `isError: false`, and the block names the registry code plus
//! a "what to do instead" line. `isError` is reserved for the path-refusal
//! class (`PathRefusalError`): in the closed error union, a refused path (the
//! policy gate rejecting an operation on grounds of retention / protection /
//! safety) is `POLICY_DENIED`, the one outcome surfaced as a tool error.
//!
//! Honest boundary: no error-shaping op is registered in the frozen 291-op
//! registry (SCHEMA_CLOSED); the shaping is a surface-layer policy over the
//! closed error set, and it does not add a wire field to any registered
//! operation's response.

use serde_json::{json, Value};
use ukma_mcp::{handlers::default_gateway, StdioSession};

/// Run one `tools/call` line against a fresh default gateway.
fn call(name: &str, arguments: &Value) -> Value {
    let gateway = default_gateway();
    let session = StdioSession::new(&gateway);
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    );
    let response = session.handle_line(&line).expect("a response");
    serde_json::from_str(&response).expect("a well-formed response")
}

/// A path-refusal trigger: `memory.open_agent_scope` with a grant depth above
/// the max depth (3) is refused by the policy gate (`POLICY_DENIED`) — the
/// one path-refusal-class outcome. The spec declares `POLICY_DENIED`, so the
/// gateway surfaces it unchanged. Every other grant field is valid, so the
/// refusal is the policy gate, not validation.
fn path_refusal_arguments() -> Value {
    json!({
        "grant": {
            "parent_agent_id": "agent-main",
            "child_agent_id": "agent-child",
            "session_id": "s1",
            "task_id": "task-1",
            "depth": 4,
            "allowed_scopes": ["memory:read"],
            "allowed_tools": [],
            "expires_at": "2001-09-09T01:46:40Z",
            "max_context_tokens": 4096
        }
    })
}

#[test]
fn a_capability_or_validation_outcome_is_a_success_shaped_guidance() {
    // Empty input for a mutating operation: the gateway rejects it with a code
    // from the closed set. The outcome is a *guidance* response on the
    // success path: no protocol error, `isError: false`, and a block that
    // names the code and carries a what-to-do line.
    let value = call("ukma_memory_store_episode_v1", &Value::Null);
    assert!(
        value.get("error").is_none(),
        "the protocol itself succeeded"
    );
    assert_eq!(
        value["result"]["isError"], false,
        "a capability / validation outcome is guidance, not a tool error"
    );
    let text = value["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("INVALID_SCHEMA") || text.starts_with("FORBIDDEN"),
        "the guidance starts with a registry code, got `{text}`"
    );
    assert!(
        text.contains("—"),
        "the guidance carries a what-to-do line, got `{text}`"
    );
}

#[test]
fn a_policy_gate_refusal_is_the_only_tool_error() {
    // A grant depth above what the parent may delegate: the policy gate
    // refuses the path. This is the one outcome surfaced as an MCP tool
    // error (`isError: true`), with the code and the safe message.
    let value = call("ukma_memory_open_agent_scope_v1", &path_refusal_arguments());
    assert!(
        value.get("error").is_none(),
        "the protocol itself succeeded"
    );
    assert_eq!(
        value["result"]["isError"], true,
        "a path refusal is the one hard tool error"
    );
    let text = value["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("POLICY_DENIED:"),
        "the tool error names the registry code, got `{text}`"
    );
    assert!(
        text.contains("depth"),
        "the tool error carries the safe message, got `{text}`"
    );
}

#[test]
fn the_two_states_exhaust_the_surface() {
    // The two states exhaust the surface: a guidance outcome is `isError:
    // false` with a what-to-do line; a path refusal is `isError: true` without
    // one. The two outcomes never mix.
    let guidance = call("ukma_memory_store_episode_v1", &Value::Null);
    let refusal = call("ukma_memory_open_agent_scope_v1", &path_refusal_arguments());

    let g = guidance["result"]["content"][0]["text"].as_str().unwrap();
    let r = refusal["result"]["content"][0]["text"].as_str().unwrap();

    assert_eq!(guidance["result"]["isError"], false);
    assert_eq!(refusal["result"]["isError"], true);
    assert!(
        g.contains("—"),
        "the guidance state carries a what-to-do line"
    );
    assert!(
        !r.contains("—"),
        "the tool-error state carries no what-to-do line"
    );
}
