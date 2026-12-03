//! M9-S14: skill and rule operations at the gateway (ADR-072).
//!
//! The properties under test: the three operations are reachable through the
//! gateway, a read-only principal is refused the two writes, and a re-register
//! of identical content is idempotent rather than a new version.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-skill";
const PROJECT: &str = "project-skill";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-skill".into(),
        trace_id: "trace-skill".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-skill".into()),
            session_id: Some("session-skill".into()),
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-skill".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway(scopes: &[&str]) -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", scopes),
    ))
}

fn call(gateway: &Gateway, operation: &str, key: &str, input: Value) -> Value {
    let mut ctx = context();
    ctx.idempotency_key = Some(key.to_string());
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, key: &str, input: Value) -> Value {
    let response = call(gateway, operation, key, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed: {response}"
    );
    response["data"].clone()
}

fn register_body() -> Value {
    json!({
        "name": "release-notes",
        "description": "Draft release notes from merged pull requests.",
        "body": "# Release notes\n\nGroup merged PRs by milestone.\n",
        "requires": ["memory:read"],
    })
}

#[test]
fn a_skill_can_be_registered_listed_and_its_uri_addressed() {
    let gateway = gateway(&["memory:read", "memory:procedure_write"]);
    let registered = ok(
        &gateway,
        "memory.skill_register",
        "skill-1",
        register_body(),
    );
    assert_eq!(registered["version"], json!(1), "{registered}");
    assert_eq!(
        registered["uri"],
        json!("ukma://tenant-skill/project-skill/skills/release-notes/SKILL.md"),
        "{registered}"
    );

    let page = ok(
        &gateway,
        "memory.skill_list",
        "skill-list-1",
        json!({ "page": { "limit": 10 } }),
    );
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1), "{page}");
    assert_eq!(page["items"][0]["name"], json!("release-notes"));

    // Same content, new idempotency key: a no-op rather than a second version.
    let again = ok(
        &gateway,
        "memory.skill_register",
        "skill-2",
        register_body(),
    );
    assert_eq!(again["version"], json!(1), "{again}");
    assert_eq!(again["created"], json!(false), "{again}");
}

#[test]
fn a_rule_compiles_through_the_gateway() {
    let gateway = gateway(&["memory:read", "memory:manage"]);
    let view = ok(
        &gateway,
        "memory.rule_compile",
        "rule-1",
        json!({
            "name": "stale-decision",
            "expression": "kind == decision && trust <= 0.4",
            "action": "flag_for_review"
        }),
    );
    assert_eq!(view["rule_id"], json!("rule:stale-decision"), "{view}");
    assert_eq!(view["clauses"].as_array().map(Vec::len), Some(2), "{view}");
    assert_eq!(view["created"], json!(true), "{view}");
}

#[test]
fn a_bad_expression_is_reported_as_an_invalid_argument() {
    let gateway = gateway(&["memory:read", "memory:manage"]);
    let response = call(
        &gateway,
        "memory.rule_compile",
        "rule-bad-1",
        json!({ "name": "broken", "expression": "nosuchfield == x", "action": "flag" }),
    );
    assert_eq!(response["status"], json!("error"), "{response}");
    assert_eq!(
        response["error"]["code"],
        json!("INVALID_ARGUMENT"),
        "{response}"
    );
}

#[test]
fn a_read_only_principal_cannot_register_a_skill_or_compile_a_rule() {
    let gateway = gateway(&["memory:read"]);
    let registered = call(
        &gateway,
        "memory.skill_register",
        "skill-denied-1",
        register_body(),
    );
    assert_eq!(registered["status"], json!("error"), "{registered}");
    assert_eq!(
        registered["error"]["code"],
        json!("FORBIDDEN"),
        "{registered}"
    );

    let compiled = call(
        &gateway,
        "memory.rule_compile",
        "rule-denied-1",
        json!({ "name": "stale", "expression": "kind == decision", "action": "flag" }),
    );
    assert_eq!(compiled["status"], json!("error"), "{compiled}");
    assert_eq!(compiled["error"]["code"], json!("FORBIDDEN"), "{compiled}");
}
