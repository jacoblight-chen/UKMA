//! M9-S04 / G-MC3: extraction through the public API (ADR-065, MAPI-34..36).
//!
//! Verifies the three operations end to end on the real gateway, plus the
//! contract that makes the design safe: `memory.extract` records inert
//! proposals, `memory.diff` predicts without writing, and only
//! `memory.review_extraction` changes memory.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-extract";
const PROJECT: &str = "project-extract";

fn context(tenant: &str, key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-extract".into(),
        trace_id: "trace-extract".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-e".into()),
            session_id: None,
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

fn gateway_with(scopes: &[&str]) -> Gateway {
    let gateway = build(&Services::in_memory()).expect("gateway builds");
    gateway.with_scope_resolver(std::sync::Arc::new(
        StaticScopes::new().grant("tester", scopes),
    ))
}

fn gateway() -> Gateway {
    gateway_with(&["memory:read", "memory:write", "memory:session_manage"])
}

fn call(gateway: &Gateway, operation: &str, tenant: &str, key: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(tenant, key),
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, key: &str, input: Value) -> Value {
    let response = call(gateway, operation, TENANT, key, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn extract(gateway: &Gateway, key: &str, content: &str) -> String {
    let receipt = ok(
        gateway,
        "memory.extract",
        &format!("idem-extract-{key}"),
        json!({
            "source": "session",
            "session_id": "s-e",
            "proposals": [{
                "kind": "semantic",
                "key": key,
                "payload": { "content": content },
                "confidence": 0.9
            }]
        }),
    );
    receipt["extraction_id"]
        .as_str()
        .expect("extraction id")
        .to_string()
}

#[test]
fn extract_record_diff_review_round_trip() {
    let gateway = gateway();
    let extraction = extract(&gateway, "the sky", "the sky is blue");

    let diff = ok(
        &gateway,
        "memory.diff",
        "idem-diff",
        json!({ "extraction_id": extraction }),
    );
    assert_eq!(diff["state"], "pending");
    assert_eq!(diff["entries"][0]["change"], "create");

    let reviewed = ok(
        &gateway,
        "memory.review_extraction",
        "idem-review",
        json!({
            "extraction_id": extraction,
            "decisions": [{
                "proposal_id": format!("{extraction}:0"),
                "accept": true,
                "reason": null
            }]
        }),
    );
    assert_eq!(reviewed["accepted"], 1);
    assert_eq!(reviewed["state"], "applied");
    assert_eq!(reviewed["applied"][0]["change"], "created");

    // Memory now holds the claim, and a fresh extraction of the same claim is a
    // predicted update rather than a duplicate.
    let again = extract(&gateway, "the sky", "the sky is grey today");
    let diff = ok(
        &gateway,
        "memory.diff",
        "idem-diff-2",
        json!({ "extraction_id": again }),
    );
    assert_eq!(diff["entries"][0]["change"], "update");
    assert!(diff["entries"][0]["before_etag"].is_string());
}

#[test]
fn a_reviewed_extraction_cannot_be_reviewed_twice() {
    let gateway = gateway();
    let extraction = extract(&gateway, "the sky", "the sky is blue");
    let decision = json!({
        "extraction_id": extraction,
        "decisions": [{
            "proposal_id": format!("{extraction}:0"),
            "accept": false,
            "reason": "noise"
        }]
    });
    ok(
        &gateway,
        "memory.review_extraction",
        "idem-review-1",
        decision.clone(),
    );
    let response = call(
        &gateway,
        "memory.review_extraction",
        TENANT,
        "idem-review-2",
        decision,
    );
    assert_eq!(response["error"]["code"], "LINK_STATE_CONFLICT");
}

#[test]
fn a_foreign_tenant_cannot_read_an_extraction() {
    let gateway = gateway();
    let extraction = extract(&gateway, "the sky", "the sky is blue");
    let response = call(
        &gateway,
        "memory.diff",
        "tenant-other",
        "idem-diff",
        json!({ "extraction_id": extraction }),
    );
    assert_eq!(response["error"]["code"], "NOT_FOUND");
}

#[test]
fn writing_an_extraction_needs_the_write_scope() {
    let gateway = gateway_with(&["memory:read"]);
    let response = call(
        &gateway,
        "memory.extract",
        TENANT,
        "idem-extract-forbidden",
        json!({
            "source": "session",
            "session_id": null,
            "proposals": [{
                "kind": "semantic",
                "key": "the sky",
                "payload": { "content": "the sky is blue" },
                "confidence": 0.9
            }]
        }),
    );
    assert_eq!(response["error"]["code"], "FORBIDDEN");
}

#[test]
fn session_commit_with_extract_records_a_durable_request() {
    let gateway = gateway();
    ok(
        &gateway,
        "memory.session_append",
        "idem-append-x",
        json!({ "session_id": "s-x", "role": "user", "text": "remember the sky", "index": null }),
    );
    let committed = ok(
        &gateway,
        "memory.session_commit",
        "idem-commit-x",
        json!({ "session_id": "s-x", "retain_recent_turns": null, "extract": true }),
    );
    let job_id = committed["job_id"].as_str().expect("job id");
    assert!(job_id.starts_with("job:extract:s-x:"), "{job_id}");
    assert_eq!(committed["archived_through"], 0);

    // Without `extract` there is no request, and no invented job id.
    ok(
        &gateway,
        "memory.session_append",
        "idem-append-y",
        json!({ "session_id": "s-y", "role": "user", "text": "another turn", "index": null }),
    );
    let quiet = ok(
        &gateway,
        "memory.session_commit",
        "idem-commit-y",
        json!({ "session_id": "s-y", "retain_recent_turns": null, "extract": false }),
    );
    assert!(quiet["job_id"].is_null());
}
