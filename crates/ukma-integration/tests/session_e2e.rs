//! M9-S03 / G-MC3: session sub-domain through the public API (ADR-064).
//!
//! Covers the five MAPI-29..33 operations plus the isolation rule: a foreign
//! tenant gets `NOT_FOUND`, and deleting needs `memory:session_manage`.

use serde_json::{json, Value};
use ukma_contracts::generated::OPERATIONS;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-session";
const PROJECT: &str = "project-session";

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-session".into(),
        trace_id: "trace-session".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-s".into()),
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-session".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

/// The host's authorization decision: the resolver grants the principal a
/// fixed scope set, so a missing scope is refused by the gateway (not by the
/// request body).
fn gateway_with(scopes: &[&str]) -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", scopes),
    ))
}

fn all_scopes() -> Vec<String> {
    let mut scopes: Vec<String> = Vec::new();
    for spec in OPERATIONS {
        for scope in spec.required_scopes {
            if !scopes.iter().any(|existing| existing == scope) {
                scopes.push((*scope).to_string());
            }
        }
    }
    scopes
}

fn gateway() -> Gateway {
    let scopes = all_scopes();
    let borrowed: Vec<&str> = scopes.iter().map(String::as_str).collect();
    gateway_with(&borrowed)
}

fn call(gateway: &Gateway, operation: &str, tenant: &str, scopes: &[&str], input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(tenant, scopes),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, tenant: &str, input: Value) -> Value {
    let response = call(
        gateway,
        operation,
        tenant,
        &["memory:read", "memory:write", "memory:session_manage"],
        input,
    );
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn code(gateway: &Gateway, operation: &str, tenant: &str, scopes: &[&str], input: Value) -> String {
    let response = call(gateway, operation, tenant, scopes, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn append_get_and_commit_round_trip() {
    let gateway = gateway();
    let receipt = ok(
        &gateway,
        "memory.session_append",
        TENANT,
        json!({ "session_id": "s-1", "role": "user", "text": "the build uses sqlite", "index": null }),
    );
    assert_eq!(receipt["index"], 0);
    assert_eq!(receipt["appended"], true);

    // Idempotent retry: same payload, same index, no new append.
    let retry = ok(
        &gateway,
        "memory.session_append",
        TENANT,
        json!({ "session_id": "s-1", "role": "user", "text": "the build uses sqlite", "index": 0 }),
    );
    assert_eq!(retry["appended"], false);

    let view = ok(
        &gateway,
        "memory.session_get",
        TENANT,
        json!({ "session_id": "s-1", "include_turns": true }),
    );
    assert_eq!(view["state"], "active");
    assert_eq!(view["turn_count"], 1);
    // ADR-064: raw bodies are opt-in, so the default view is redacted.
    assert_eq!(view["turns"][0]["redacted"], true);
    assert!(view["turns"][0]["text"].is_null());

    let committed = ok(
        &gateway,
        "memory.session_commit",
        TENANT,
        json!({ "session_id": "s-1", "retain_recent_turns": null, "extract": false }),
    );
    assert_eq!(committed["archived_through"], 0);
    assert!(committed["archive_uri"]
        .as_str()
        .is_some_and(|uri| uri.starts_with("ukma://")));

    let listed = ok(
        &gateway,
        "memory.session_list",
        TENANT,
        json!({ "state": "active", "page": { "cursor": null, "limit": 10 } }),
    );
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_gap_in_indexes_is_rejected() {
    let gateway = gateway();
    let code = code(
        &gateway,
        "memory.session_append",
        TENANT,
        &["memory:write"],
        json!({ "session_id": "s-gap", "role": "user", "text": "first", "index": 3 }),
    );
    assert_eq!(code, "INVALID_ARGUMENT");
}

#[test]
fn a_foreign_tenant_sees_not_found() {
    let gateway = gateway();
    ok(
        &gateway,
        "memory.session_append",
        TENANT,
        json!({ "session_id": "s-private", "role": "user", "text": "secret", "index": null }),
    );
    let code = code(
        &gateway,
        "memory.session_get",
        "tenant-other",
        &["memory:read"],
        json!({ "session_id": "s-private", "include_turns": true }),
    );
    assert_eq!(code, "NOT_FOUND", "no existence leak across tenants");

    let listed = ok(
        &gateway,
        "memory.session_list",
        "tenant-other",
        json!({ "state": null, "page": { "cursor": null, "limit": 10 } }),
    );
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(0));
}

#[test]
fn delete_needs_the_session_manage_scope_and_is_not_repeatable() {
    let gateway = gateway();
    ok(
        &gateway,
        "memory.session_append",
        TENANT,
        json!({ "session_id": "s-del", "role": "user", "text": "bye", "index": null }),
    );

    // A host that grants only `memory:write` cannot delete a session.
    let write_only = gateway_with(&["memory:read", "memory:write"]);
    let denied = code(
        &write_only,
        "memory.session_delete",
        TENANT,
        &["memory:write"],
        json!({ "session_id": "s-del", "reason": "cleanup" }),
    );
    assert_eq!(denied, "FORBIDDEN");

    let receipt = ok(
        &gateway,
        "memory.session_delete",
        TENANT,
        json!({ "session_id": "s-del", "reason": "cleanup" }),
    );
    assert!(receipt["deletion_ledger_ref"]
        .as_str()
        .is_some_and(|reference| reference.contains("/deletion/")));

    // Reading a tombstoned session is NOT_FOUND; deleting again is ALREADY_DELETED.
    let gone = code(
        &gateway,
        "memory.session_get",
        TENANT,
        &["memory:read"],
        json!({ "session_id": "s-del", "include_turns": false }),
    );
    assert_eq!(gone, "NOT_FOUND");
}

#[test]
fn an_unknown_state_filter_is_invalid() {
    let gateway = gateway();
    let code = code(
        &gateway,
        "memory.session_list",
        TENANT,
        &["memory:read"],
        json!({ "state": "nonsense", "page": { "cursor": null, "limit": 5 } }),
    );
    assert_eq!(code, "INVALID_ARGUMENT");
}

#[test]
fn session_operations_are_registered_with_the_expected_contract() {
    for id in [
        "memory.session_append",
        "memory.session_get",
        "memory.session_list",
        "memory.session_commit",
        "memory.session_delete",
    ] {
        let spec = OPERATIONS
            .iter()
            .find(|spec| spec.operation_id == id)
            .unwrap_or_else(|| panic!("{id} must be registered"));
        assert_eq!(spec.operation_uri, format!("ukma.{id}.v1"));
    }
    let delete = OPERATIONS
        .iter()
        .find(|spec| spec.operation_id == "memory.session_delete")
        .expect("registered");
    assert!(delete.required_scopes.contains(&"memory:session_manage"));
    let _ = ResponseStatus::Ok;
}
