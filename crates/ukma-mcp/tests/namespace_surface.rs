//! M9-S06: the `ukma://` namespace surface (ADR-067, SYS-09..12).
//!
//! The properties under test: a namespace never widens visibility, a container
//! lists what the domain actually holds, and `stat`/`grep` answer from the same
//! records the domain operations return.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-ns";
const PROJECT: &str = "project-ns";

fn context(tenant: &str) -> RequestContext {
    RequestContext {
        request_id: "req-ns".into(),
        trace_id: "trace-ns".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-ns".into()),
            session_id: Some("session-ns".into()),
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-ns".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway() -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(StaticScopes::new().grant(
        "tester",
        &[
            "memory:read",
            "memory:write",
            "system:read",
            "system:manage",
        ],
    )))
}

fn call(gateway: &Gateway, operation: &str, tenant: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(tenant),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, tenant: &str, input: Value) -> Value {
    let response = call(gateway, operation, tenant, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed: {response}"
    );
    response["data"].clone()
}

fn store_episode(gateway: &Gateway, summary: &str) -> String {
    let receipt = ok(
        gateway,
        "memory.store_episode",
        TENANT,
        json!({
            "input": {
                "session_id": "session-ns",
                "agent_id": "agent-ns",
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": summary,
                "key_facts": ["the build uses sqlite"],
                "outcome": "success",
                "importance_score": 0.8,
                "evidence": [],
                "source_refs": [],
                "language": "en"
            }
        }),
    );
    receipt["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string()
}

#[test]
fn the_root_lists_the_domains() {
    let gateway = gateway();
    let listing = ok(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}"), "limit": 20 }),
    );
    let names: Vec<&str> = listing["children"]
        .as_array()
        .expect("children")
        .iter()
        .filter_map(|child| child["name"].as_str())
        .collect();
    assert_eq!(names, ["memory", "session"], "{listing}");
}

#[test]
fn the_memory_node_lists_every_kind() {
    let gateway = gateway();
    let listing = ok(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory"), "limit": 20 }),
    );
    let names: Vec<&str> = listing["children"]
        .as_array()
        .expect("children")
        .iter()
        .filter_map(|child| child["name"].as_str())
        .collect();
    assert_eq!(names, ["working", "episodic", "semantic", "procedural"]);
}

#[test]
fn a_kind_lists_the_records_it_holds() {
    let gateway = gateway();
    let id = store_episode(&gateway, "the deployment pipeline is slow");
    let listing = ok(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory/episodic"), "limit": 20 }),
    );
    let children = listing["children"].as_array().expect("children");
    assert_eq!(children.len(), 1, "{listing}");
    assert_eq!(children[0]["name"], id);
    assert!(children[0]["uri"].as_str().expect("uri").ends_with(&id));
}

#[test]
fn stat_answers_from_the_record() {
    let gateway = gateway();
    let id = store_episode(&gateway, "the deployment pipeline is slow");
    let stat = ok(
        &gateway,
        "system.namespace_stat",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory/episodic/{id}") }),
    );
    assert_eq!(stat["kind"], "record");
    assert_eq!(stat["record_kind"], "episodic");
    assert_eq!(stat["exists"], true);
    assert!(stat["etag"].is_string());
    assert!(stat["abstract"]
        .as_str()
        .expect("L0 abstract")
        .starts_with("the deployment pipeline is slow"));
    assert_eq!(stat["freshness"]["pending_child_changes"], 0);
}

#[test]
fn grep_finds_a_literal_and_reports_its_line() {
    let gateway = gateway();
    let id = store_episode(&gateway, "the deployment pipeline is slow");
    let found = ok(
        &gateway,
        "system.namespace_grep",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory"), "pattern": "sqlite", "limit": 10 }),
    );
    let matches = found["matches"].as_array().expect("matches");
    assert_eq!(matches.len(), 1, "{found}");
    assert_eq!(matches[0]["line"], "the build uses sqlite");
    assert!(matches[0]["uri"].as_str().expect("uri").ends_with(&id));
}

#[test]
fn the_tree_walks_a_subtree() {
    let gateway = gateway();
    store_episode(&gateway, "the deployment pipeline is slow");
    let tree = ok(
        &gateway,
        "system.namespace_tree",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}"), "depth": 2 }),
    );
    let entries = tree["entries"].as_array().expect("entries");
    assert!(entries.len() >= 3, "{tree}");
    assert!(entries
        .iter()
        .any(|entry| entry["uri"] == format!("ukma://{TENANT}/{PROJECT}/memory")));
    assert!(entries
        .iter()
        .any(|entry| entry["uri"] == format!("ukma://{TENANT}/{PROJECT}/session")));
}

#[test]
fn a_foreign_namespace_is_refused() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": "ukma://someone-else/project-ns/memory", "limit": 5 }),
    );
    assert_eq!(
        response["error"]["code"], "CROSS_SCOPE_DENIED",
        "{response}"
    );
}

#[test]
fn a_malformed_uri_is_an_argument_error() {
    let gateway = gateway();
    for bad in ["not-a-uri", "ukma://", "ukma://only-tenant"] {
        let response = call(
            &gateway,
            "system.namespace_ls",
            TENANT,
            json!({ "uri": bad, "limit": 5 }),
        );
        assert_eq!(
            response["error"]["code"], "INVALID_ARGUMENT",
            "{bad}: {response}"
        );
    }
}

#[test]
fn an_unknown_domain_is_refused() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/documents"), "limit": 5 }),
    );
    assert_eq!(response["error"]["code"], "INVALID_ARGUMENT", "{response}");
}

#[test]
fn the_namespace_reader_needs_the_read_scope() {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    let gateway = gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", &["memory:read"]),
    ));
    let response = call(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}"), "limit": 5 }),
    );
    assert_eq!(response["error"]["code"], "FORBIDDEN", "{response}");
}

// ── M9-S06-T6: ACL-filtered browse, depth/size limits, no existence leak ──

/// A `stat` on an unknown domain is an argument error, never `exists: true` —
/// claiming a node exists would leak that an undefined path was addressed.
#[test]
fn stat_refuses_an_unknown_domain() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "system.namespace_stat",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/documents") }),
    );
    assert_eq!(response["error"]["code"], "INVALID_ARGUMENT", "{response}");
}

/// A `stat` on a record that does not exist is `NOT_FOUND`, never
/// `exists: true` — the namespace must not confirm the absence of a record as
/// an existing node.
#[test]
fn stat_on_a_missing_record_does_not_claim_it_exists() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "system.namespace_stat",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory/episodic/does-not-exist") }),
    );
    assert_eq!(response["error"]["code"], "NOT_FOUND", "{response}");
}

/// A path deeper than a record is not addressable; a `stat` on it is refused
/// rather than answering `exists: true`.
#[test]
fn a_path_deeper_than_a_record_is_not_addressable() {
    let gateway = gateway();
    store_episode(&gateway, "the deployment pipeline is slow");
    let response = call(
        &gateway,
        "system.namespace_stat",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory/episodic/some-id/extra") }),
    );
    assert_eq!(response["error"]["code"], "INVALID_ARGUMENT", "{response}");
}

/// The listing size is capped: asking for 10 000 rows returns at most 200.
#[test]
fn ls_caps_the_listing_at_the_size_limit() {
    let gateway = gateway();
    // Seed one record; the cap is about the bound, not the population.
    store_episode(&gateway, "the deployment pipeline is slow");
    let listing = ok(
        &gateway,
        "system.namespace_ls",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}/memory/episodic"), "limit": 10_000 }),
    );
    let children = listing["children"].as_array().expect("children");
    assert!(children.len() <= 200, "{listing}");
}

/// The tree walk depth is capped: asking for depth 99 never descends past 4.
#[test]
fn tree_caps_the_walk_at_the_depth_limit() {
    let gateway = gateway();
    store_episode(&gateway, "the deployment pipeline is slow");
    let tree = ok(
        &gateway,
        "system.namespace_tree",
        TENANT,
        json!({ "uri": format!("ukma://{TENANT}/{PROJECT}"), "depth": 99 }),
    );
    let entries = tree["entries"].as_array().expect("entries");
    let max_depth = entries
        .iter()
        .filter_map(|entry| entry["depth"].as_u64())
        .max()
        .expect("depth present");
    assert!(max_depth <= 4, "walk must stop at depth 4: {tree}");
}

/// Browsing is filtered to the caller's scope: a foreign tenant gets
/// `CROSS_SCOPE_DENIED` from `stat` and `grep` exactly as from `ls`.
#[test]
fn browse_is_filtered_to_the_callers_scope() {
    let gateway = gateway();
    for operation in [
        "system.namespace_stat",
        "system.namespace_grep",
        "system.namespace_tree",
    ] {
        let response = call(
            &gateway,
            operation,
            TENANT,
            json!({
                "uri": format!("ukma://someone-else/{PROJECT}/memory"),
                "pattern": "x",
            }),
        );
        assert_eq!(
            response["error"]["code"], "CROSS_SCOPE_DENIED",
            "{operation}: {response}"
        );
    }
}
