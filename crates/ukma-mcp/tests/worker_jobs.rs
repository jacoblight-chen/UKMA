//! M9-S05: the maintenance queue's public surface (`system.list_jobs` /
//! `system.run_job`, ADR-066).
//!
//! The property under test is honesty: a job kind this build cannot run must
//! report `CAPABILITY_UNAVAILABLE` rather than succeed with no work done.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, default_gateway, Gateway, Services};

const TENANT: &str = "tenant-jobs";
const PROJECT: &str = "project-jobs";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-jobs".into(),
        trace_id: "trace-jobs".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: vec!["system:read".into(), "system:manage".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-jobs".into()),
        expected_etag: None,
        delegation_token: None,
    }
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

fn gateway_with(scopes: &[&str]) -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", scopes),
    ))
}

#[test]
fn a_run_job_records_what_it_did() {
    let gateway = default_gateway();
    let empty = call(
        &gateway,
        "system.list_jobs",
        json!({ "kind": null, "limit": 10 }),
    );
    assert_eq!(empty["status"], "ok", "{empty}");
    assert_eq!(empty["data"]["total"], 0);

    let run = call(
        &gateway,
        "system.run_job",
        json!({ "kind": "index_rebuild", "idempotency_key": "manual-1" }),
    );
    assert_eq!(run["status"], "ok", "{run}");
    assert_eq!(run["data"]["kind"], "index_rebuild");
    assert_eq!(run["data"]["status"], "succeeded");
    assert!(run["data"]["checkpoint"].is_string());

    let listed = call(
        &gateway,
        "system.list_jobs",
        json!({ "kind": null, "limit": 10 }),
    );
    assert_eq!(listed["data"]["total"], 1, "{listed}");
    assert_eq!(listed["data"]["jobs"][0]["kind"], "index_rebuild");
}

#[test]
fn a_kind_without_an_algorithm_is_reported() {
    let gateway = default_gateway();
    let run = call(
        &gateway,
        "system.run_job",
        json!({ "kind": "translation_cache_warm", "idempotency_key": "manual-2" }),
    );
    assert_eq!(run["status"], "error", "{run}");
    assert_eq!(run["error"]["code"], "CAPABILITY_UNAVAILABLE");
    // Nothing was recorded, so the job index stays honest.
    let listed = call(
        &gateway,
        "system.list_jobs",
        json!({ "kind": null, "limit": 10 }),
    );
    assert_eq!(listed["data"]["total"], 0);
}

#[test]
fn an_unknown_kind_is_rejected() {
    let gateway = default_gateway();
    let run = call(
        &gateway,
        "system.run_job",
        json!({ "kind": "make_coffee", "idempotency_key": "manual-3" }),
    );
    assert_eq!(run["error"]["code"], "INVALID_ARGUMENT", "{run}");
}

#[test]
fn listing_and_running_need_their_scopes() {
    let read_only = gateway_with(&["system:read"]);
    let run = call(
        &read_only,
        "system.run_job",
        json!({ "kind": "index_rebuild", "idempotency_key": "manual-4" }),
    );
    assert_eq!(run["error"]["code"], "FORBIDDEN", "{run}");

    let manage_only = gateway_with(&["system:manage"]);
    let listed = call(
        &manage_only,
        "system.list_jobs",
        json!({ "kind": null, "limit": 5 }),
    );
    assert_eq!(listed["error"]["code"], "FORBIDDEN", "{listed}");
}
