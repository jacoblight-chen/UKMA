//! RM-E5 (gateway level): the wire-facing request types that now carry
//! `#[serde(deny_unknown_fields)]` refuse an undeclared field through the
//! MCP surface with `INVALID_SCHEMA` — the caller is told, not served a quietly
//! different request — while the declared shape still reaches the service.
//!
//! The refusal is a *schema* outcome, not a scope refusal: the same caller that
//! is allowed past the gate on the clean payload is refused on the typo.

use serde_json::{json, Value};
use ukma_mcp::{handlers::default_gateway, StdioSession};

/// Run one `tools/call` line against a fresh default gateway and return the
/// guidance / error text the surface produced.
fn call(name: &str, arguments: &Value) -> String {
    let gateway = default_gateway();
    let session = StdioSession::new(&gateway);
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    );
    let response = session.handle_line(&line).expect("a response");
    let value: Value = serde_json::from_str(&response).expect("a well-formed response");
    value["result"]["content"][0]["text"]
        .as_str()
        .expect("a text block")
        .to_string()
}

fn with_extra(mut value: Value) -> Value {
    value
        .as_object_mut()
        .expect("an arguments object")
        .insert("nope".to_string(), json!("nope"));
    value
}

/// Negative: an undeclared field is `INVALID_SCHEMA` on every one of the seven
/// memory-domain operations whose request type was tightened.
#[test]
fn an_undeclared_field_is_invalid_schema_not_a_dropped_field() {
    let cases = [
        ("ukma_gateway_overview_v1", json!({})),
        ("ukma_gateway_context_remaining_v1", json!({})),
        ("ukma_gateway_logs_v1", json!({})),
        ("ukma_kanban_board_list_v1", json!({})),
        ("ukma_kanban_board_create_v1", json!({"board_id": "b1"})),
        (
            "ukma_kanban_card_create_v1",
            json!({"board_id": "b1", "card_id": "c1", "title": "t"}),
        ),
    ];
    for (name, payload) in &cases {
        let text = call(name, &with_extra(payload.clone()));
        // The gateway's safe message is deliberately generic
        // (`input does not match the request schema`); the *named* field is
        // pinned one layer down, in `memory-domain`'s `unknown_fields` test.
        assert!(
            text.starts_with("INVALID_SCHEMA"),
            "{name}: an undeclared field must be INVALID_SCHEMA, got `{text}`"
        );
    }
}

/// Positive: the same operations with only declared fields are not refused as
/// schema violations — the tightening did not change the legal shape.
#[test]
fn the_declared_shape_is_not_a_schema_violation() {
    let cases = [
        ("ukma_gateway_overview_v1", json!({})),
        ("ukma_gateway_context_remaining_v1", json!({})),
        ("ukma_gateway_logs_v1", json!({})),
        ("ukma_kanban_board_list_v1", json!({})),
        ("ukma_kanban_board_create_v1", json!({"board_id": "b1"})),
    ];
    for (name, payload) in &cases {
        let text = call(name, payload);
        assert!(
            !text.starts_with("INVALID_SCHEMA"),
            "{name}: the declared shape must not be INVALID_SCHEMA, got `{text}`"
        );
    }
}
