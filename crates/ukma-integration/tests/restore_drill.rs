//! MC-BACKUP-02/03 and G-MC7: a real scope survives an export/import drill.
//!
//! Two independent gateways share one pack store but no memory state at all, so
//! anything the second gateway can answer must have travelled through the pack.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::generated::OPERATIONS;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};
use ukma_pack::PackStore;

const TENANT: &str = "tenant-drill";
const PROJECT: &str = "project-drill";

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-drill".into(),
        trace_id: "trace-drill".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-d".into()),
            session_id: None,
        },
        principal_id: "drill".into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-drill".into()),
        expected_etag: None,
        delegation_token: None,
    }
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

/// One gateway with its own memory state and a shared pack store, granting the
/// principal exactly `scopes`.
fn gateway_with(store: &Arc<PackStore>, scopes: &[&str]) -> Gateway {
    let services = Services {
        packs: Arc::clone(store),
        ..Services::in_memory()
    };
    build(&services)
        .expect("gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant("drill", scopes)))
}

/// One gateway that may do everything the registry declares.
fn gateway(store: &Arc<PackStore>) -> Gateway {
    let scopes = all_scopes();
    let borrowed: Vec<&str> = scopes.iter().map(String::as_str).collect();
    gateway_with(store, &borrowed)
}

fn call(gateway: &Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(scopes),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let response = call(gateway, operation, scopes, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn code(gateway: &Gateway, operation: &str, scopes: &[&str], input: Value) -> String {
    let response = call(gateway, operation, scopes, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

const MANAGE: &[&str] = &["system:manage"];
const SESSION: &[&str] = &["memory:read", "memory:write", "memory:session_manage"];
const READ: &[&str] = &["memory:read"];

/// Put three turns and a commit into one session, so the drill has real
/// canonical records (not synthetic ones) to carry.
fn seed(gateway: &Gateway) {
    for (index, text) in [
        "the deploy key rotates on Fridays",
        "staging is on 8081",
        "rollbacks are manual",
    ]
    .iter()
    .enumerate()
    {
        let receipt = ok(
            gateway,
            "memory.session_append",
            SESSION,
            json!({ "session_id": "s-drill", "role": "user", "text": text, "index": index }),
        );
        assert_eq!(receipt["appended"], true);
    }
    let committed = ok(
        gateway,
        "memory.session_commit",
        SESSION,
        json!({ "session_id": "s-drill", "retain_recent_turns": null, "extract": false }),
    );
    assert!(
        committed["archive_uri"]
            .as_str()
            .is_some_and(|uri| uri.starts_with("ukma://")),
        "the commit must produce a durable artifact: {committed}"
    );
}

/// MC-BACKUP-02 / MC-BACKUP-03
#[test]
fn a_pack_export_and_import_moves_a_real_scope() {
    let store = Arc::new(PackStore::in_memory());
    let source = gateway(&store);
    seed(&source);

    let before = ok(
        &source,
        "memory.session_get",
        READ,
        json!({ "session_id": "s-drill", "include_turns": true }),
    );
    let before_turns = before["turn_count"].as_u64().expect("turn count");

    let exported = ok(
        &source,
        "system.pack_export",
        MANAGE,
        json!({ "kind": "full", "encrypt": false }),
    );
    assert_eq!(exported["kind"], "full");
    assert_eq!(exported["encrypted"], false);
    assert_eq!(exported["spec_version"], "1.0.0");
    assert!(
        exported["entries"].as_u64().unwrap_or_default() >= 1,
        "the pack carries the session record: {exported}"
    );
    assert_eq!(
        exported["digest"].as_str().map(str::len),
        Some(64),
        "the digest is a SHA-256 hex string"
    );
    let pack_id = exported["pack_id"].as_str().expect("pack id").to_string();
    let exported_revision = exported["revision"].as_u64().expect("revision");

    // A second gateway owns no memory state of its own: everything it reports
    // below came from the pack.
    let target = gateway(&store);
    let empty = ok(
        &target,
        "memory.session_list",
        READ,
        json!({ "state": null, "page": { "cursor": null, "limit": 10 } }),
    );
    assert_eq!(
        empty["items"].as_array().map(Vec::len),
        Some(0),
        "the target starts empty, or the drill proves nothing"
    );

    let imported = ok(
        &target,
        "system.pack_import",
        MANAGE,
        json!({ "pack_id": pack_id, "conflict": "overwrite" }),
    );
    assert_eq!(imported["verified"], true);
    assert_eq!(imported["applied"], exported["entries"]);
    assert_eq!(imported["remaining"], 0);
    assert_eq!(
        imported["revision"].as_u64(),
        Some(exported_revision),
        "the restored revision must equal the exported one"
    );

    let after = ok(
        &target,
        "memory.session_get",
        READ,
        json!({ "session_id": "s-drill", "include_turns": true }),
    );
    assert_eq!(after["turn_count"].as_u64(), Some(before_turns));
    assert_eq!(after["state"], before["state"]);
    assert_eq!(after["turn_count"], before["turn_count"]);

    // Re-importing the same pack is idempotent under `skip`.
    let again = ok(
        &target,
        "system.pack_import",
        MANAGE,
        json!({ "pack_id": imported["pack_id"], "conflict": "skip" }),
    );
    assert_eq!(again["applied"], 0);
    assert_eq!(again["skipped"], exported["entries"]);
}

/// A second export of the same state is byte-for-byte the same pack content.
#[test]
fn two_exports_of_one_scope_share_a_digest() {
    let store = Arc::new(PackStore::in_memory());
    let gateway = gateway(&store);
    seed(&gateway);

    let first = ok(
        &gateway,
        "system.pack_export",
        MANAGE,
        json!({ "kind": "full", "pack_id": "drill-a" }),
    );
    let second = ok(
        &gateway,
        "system.pack_export",
        MANAGE,
        json!({ "kind": "full", "pack_id": "drill-b" }),
    );
    assert_eq!(first["digest"], second["digest"]);
    assert_ne!(first["pack_id"], second["pack_id"]);
}

/// The pack surface is administrative and a missing pack is a reported
/// `NOT_FOUND`, not an empty success.
#[test]
fn the_pack_surface_is_guarded_and_reports_a_missing_pack() {
    let store = Arc::new(PackStore::in_memory());
    let reader = gateway_with(&store, &["memory:read"]);
    let manager = gateway_with(&store, MANAGE);

    assert_eq!(
        code(
            &reader,
            "system.pack_export",
            &["memory:read"],
            json!({ "kind": "full" }),
        ),
        "FORBIDDEN"
    );
    assert_eq!(
        code(
            &reader,
            "system.pack_import",
            &["memory:read"],
            json!({ "pack_id": "x" }),
        ),
        "FORBIDDEN"
    );
    assert_eq!(
        code(
            &manager,
            "system.pack_import",
            MANAGE,
            json!({ "pack_id": "no-such-pack" }),
        ),
        "NOT_FOUND"
    );
    assert_eq!(
        code(
            &manager,
            "system.pack_export",
            MANAGE,
            json!({ "kind": "unsupported" }),
        ),
        "INVALID_ARGUMENT"
    );
}
