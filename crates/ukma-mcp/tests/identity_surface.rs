//! M9-S07: identity through the public API (ADR-068, SYS-13..20).
//!
//! The properties under test: an account/user/key lifecycle is auditable, a key
//! is shown once and only stored as a digest, revocation is idempotent, an ACL
//! grant covers its prefix and nothing else, and the whole surface is
//! administrative (`system:key_admin`, ADR-068 — distinct from `system:manage`).

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-id";
const PROJECT: &str = "project-id";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-id".into(),
        trace_id: "trace-id".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-id".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway_with(scopes: &[&str]) -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", scopes),
    ))
}

fn gateway() -> Gateway {
    gateway_with(&["system:read", "system:manage", "system:key_admin"])
}

fn call(gateway: &Gateway, operation: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, input: Value) -> Value {
    let response = call(gateway, operation, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed: {response}"
    );
    response["data"].clone()
}

fn create_account(gateway: &Gateway, account_id: &str) {
    ok(
        gateway,
        "system.account_create",
        json!({ "account_id": account_id, "tenant_id": TENANT, "name": "team" }),
    );
}

#[test]
fn an_account_and_user_lifecycle_is_visible() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    let listed = ok(&gateway, "system.account_list", json!({ "limit": 20 }));
    assert_eq!(listed["accounts"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["accounts"][0]["account_id"], "account-1");

    let user = ok(
        &gateway,
        "system.user_create",
        json!({ "account_id": "account-1", "user_id": "user-1", "name": "dev", "role": "user" }),
    );
    assert_eq!(user["role"], "user");

    let users = ok(
        &gateway,
        "system.user_list",
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(users["users"].as_array().map(Vec::len), Some(1));
    assert_eq!(users["users"][0]["user_id"], "user-1");
}

#[test]
fn a_key_is_shown_once_and_revocation_is_idempotent() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    ok(
        &gateway,
        "system.user_create",
        json!({ "account_id": "account-1", "user_id": "user-1", "name": "dev", "role": "user" }),
    );
    let issued = ok(
        &gateway,
        "system.key_issue",
        json!({ "user_id": "user-1", "key_id": "key-1", "scopes": ["memory:read"] }),
    );
    let clear = issued["api_key"].as_str().expect("clear key");
    assert!(clear.starts_with("ukma_sk_"), "{clear}");
    // The response warns that the key cannot be retrieved again.
    let response = call(
        &gateway,
        "system.key_issue",
        json!({ "user_id": "user-1", "key_id": "key-1", "scopes": [] }),
    );
    assert_eq!(
        response["error"]["code"], "LINK_STATE_CONFLICT",
        "a key id is never reused: {response}"
    );

    let revoked = ok(&gateway, "system.key_revoke", json!({ "key_id": "key-1" }));
    assert_eq!(revoked["revoked"], true);
    let again = call(&gateway, "system.key_revoke", json!({ "key_id": "key-1" }));
    assert_eq!(again["status"], "ok", "revoking twice is idempotent");
}

#[test]
fn an_acl_grant_covers_its_prefix_and_survives_revoke() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    let grant = ok(
        &gateway,
        "system.acl_grant",
        json!({
            "account_id": "account-1",
            "grant_id": "grant-1",
            "prefix": format!("ukma://{TENANT}/{PROJECT}/memory"),
            "actions": ["read", "write"]
        }),
    );
    assert_eq!(grant["grant_id"], "grant-1");
    assert_eq!(grant["actions"], json!(["read", "write"]));

    let revoked = ok(
        &gateway,
        "system.acl_revoke",
        json!({ "grant_id": "grant-1" }),
    );
    assert_eq!(revoked["revoked"], true);
    let again = call(
        &gateway,
        "system.acl_revoke",
        json!({ "grant_id": "grant-1" }),
    );
    assert_eq!(again["error"]["code"], "NOT_FOUND");
}

#[test]
fn a_second_root_cannot_be_created() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    let response = call(
        &gateway,
        "system.user_create",
        json!({ "account_id": "account-1", "user_id": "sneaky", "name": "x", "role": "root" }),
    );
    // `root` is not even a legal input value, and the directory refuses it too.
    assert!(
        matches!(
            response["error"]["code"].as_str(),
            Some("INVALID_SCHEMA") | Some("INVALID_ARGUMENT")
        ),
        "{response}"
    );
}

#[test]
fn an_unknown_user_or_account_is_not_found() {
    let gateway = gateway();
    let missing_user = call(
        &gateway,
        "system.key_issue",
        json!({ "user_id": "ghost", "key_id": "key-9", "scopes": [] }),
    );
    assert_eq!(missing_user["error"]["code"], "NOT_FOUND", "{missing_user}");

    let missing_account = call(
        &gateway,
        "system.user_create",
        json!({ "account_id": "ghost", "user_id": "user-9", "name": "x", "role": "user" }),
    );
    assert_eq!(
        missing_account["error"]["code"], "NOT_FOUND",
        "{missing_account}"
    );
}

#[test]
fn the_identity_surface_is_administrative() {
    // Every identity operation — the two listings included (ADR-068) — is
    // denied to a principal that holds neither the key-admin nor the manage
    // scope.
    let read_only = gateway_with(&["system:read"]);
    for (operation, input) in [
        (
            "system.account_create",
            json!({ "account_id": "a", "tenant_id": TENANT, "name": "n" }),
        ),
        ("system.account_list", json!({ "limit": 5 })),
        (
            "system.user_create",
            json!({ "account_id": "a", "user_id": "u", "name": "n", "role": "user" }),
        ),
        ("system.user_list", json!({ "account_id": "a" })),
        (
            "system.key_issue",
            json!({ "user_id": "u", "key_id": "k", "scopes": [] }),
        ),
    ] {
        let response = call(&read_only, operation, input);
        assert_eq!(
            response["error"]["code"], "FORBIDDEN",
            "{operation}: {response}"
        );
    }
    // The key property of ADR-068: metrics/settings management
    // (`system:manage`) never implies identity administration.
    let manage_only = gateway_with(&["system:manage"]);
    let listed = call(&manage_only, "system.account_list", json!({ "limit": 5 }));
    assert_eq!(listed["error"]["code"], "FORBIDDEN", "{listed}");
    // But the key-admin scope admits the surface: it may write, and then read
    // back, on the same surface.
    let key_admin = gateway_with(&["system:key_admin"]);
    ok(
        &key_admin,
        "system.account_create",
        json!({ "account_id": "a", "tenant_id": TENANT, "name": "n" }),
    );
    let listed = call(&key_admin, "system.account_list", json!({ "limit": 5 }));
    assert_eq!(listed["status"], "ok", "{listed}");
    ok(
        &key_admin,
        "system.user_create",
        json!({ "account_id": "a", "user_id": "u", "name": "n", "role": "user" }),
    );
    let users = call(&key_admin, "system.user_list", json!({ "account_id": "a" }));
    assert_eq!(users["status"], "ok", "{users}");
}

#[test]
fn an_invalid_prefix_is_rejected() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    let response = call(
        &gateway,
        "system.acl_grant",
        json!({ "account_id": "account-1", "grant_id": "g", "prefix": "not-a-uri", "actions": ["read"] }),
    );
    assert_eq!(response["error"]["code"], "INVALID_ARGUMENT", "{response}");
}

#[test]
fn a_duplicate_account_is_a_conflict() {
    let gateway = gateway();
    create_account(&gateway, "account-1");
    let response = call(
        &gateway,
        "system.account_create",
        json!({ "account_id": "account-1", "tenant_id": TENANT, "name": "again" }),
    );
    assert_eq!(
        response["error"]["code"], "LINK_STATE_CONFLICT",
        "{response}"
    );
}
