//! M9-S16: context compilation at the gateway (MAPI-45).
//!
//! The properties under test: the operation is reachable, it compiles what the
//! caller's scope can see, and it is reproducible — the same store compiles to the
//! same digest, which is what makes two compilations comparable.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-compile";
const PROJECT: &str = "project-compile";

fn context_in(tenant: &str, key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-compile".into(),
        trace_id: "trace-compile".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-compile".into()),
            session_id: Some("session-compile".into()),
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway() -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", &["memory:read", "memory:write"]),
    ))
}

fn call(gateway: &Gateway, operation: &str, key: &str, input: Value) -> Value {
    call_in(gateway, TENANT, operation, key, input)
}

fn call_in(gateway: &Gateway, tenant: &str, operation: &str, key: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context_in(tenant, key),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn store(gateway: &Gateway, key: &str, summary: &str) {
    let response = call(
        gateway,
        "memory.store_episode",
        key,
        json!({
            "input": {
                "session_id": "session-compile",
                "agent_id": "agent-compile",
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": summary,
                "full_text_ref": null,
                "key_facts": [],
                "outcome": "success",
                "importance_score": 0.5,
                "evidence": [],
                "source_refs": [],
                "language": ""
            }
        }),
    );
    assert_eq!(response["status"], json!("ok"), "store failed: {response}");
}

#[test]
fn a_wiki_cites_the_records_it_compiled() {
    let gateway = gateway();
    store(&gateway, "store-1", "the build uses sqlite");
    store(&gateway, "store-2", "the deploy targets fly.io");
    let response = call(
        &gateway,
        "memory.compile_context",
        "compile-1",
        json!({ "kind": "wiki", "max_items": 10 }),
    );
    assert_eq!(response["status"], json!("ok"), "{response}");
    let data = &response["data"];
    assert_eq!(data["kind"], json!("wiki"));
    let sections = data["sections"].as_array().expect("sections");
    assert!(!sections.is_empty(), "{data}");
    for section in sections {
        let cited = section["source_ids"].as_array().expect("source_ids");
        assert!(!cited.is_empty(), "a section cites nothing: {data}");
    }
    assert!(data["markdown"]
        .as_str()
        .is_some_and(|markdown| markdown.contains("the build uses sqlite")));
    assert!(data["uri"]
        .as_str()
        .is_some_and(|uri| uri.contains("/compile/wiki/")));
}

#[test]
fn the_same_store_compiles_to_the_same_digest_twice() {
    let gateway = gateway();
    store(&gateway, "store-1", "the build uses sqlite");
    let first = call(
        &gateway,
        "memory.compile_context",
        "compile-a",
        json!({ "kind": "daily_report" }),
    );
    let second = call(
        &gateway,
        "memory.compile_context",
        "compile-b",
        json!({ "kind": "daily_report" }),
    );
    assert_eq!(
        first["data"]["digest"], second["data"]["digest"],
        "compilation is not reproducible over the gateway"
    );
    assert_eq!(first["data"]["uri"], second["data"]["uri"]);
}

#[test]
fn an_unknown_shape_is_rejected_as_an_invalid_argument() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "memory.compile_context",
        "compile-bad",
        json!({ "kind": "sitemap" }),
    );
    assert_eq!(response["status"], json!("error"), "{response}");
    assert_eq!(
        response["error"]["code"],
        json!("INVALID_ARGUMENT"),
        "{response}"
    );
}

#[test]
fn an_empty_store_compiles_to_an_explicit_statement() {
    let gateway = gateway();
    // A tenant nobody has written to: a compilation of no records must say so
    // rather than render an empty string that reads like success.
    let response = call_in(
        &gateway,
        "tenant-compile-empty",
        "memory.compile_context",
        "compile-empty",
        json!({ "kind": "knowledge_graph" }),
    );
    assert_eq!(response["status"], json!("ok"), "{response}");
    let markdown = response["data"]["markdown"].as_str().expect("markdown");
    assert!(
        markdown.contains("No records matched"),
        "an empty compilation must say so: {markdown}\n{response}"
    );
}
