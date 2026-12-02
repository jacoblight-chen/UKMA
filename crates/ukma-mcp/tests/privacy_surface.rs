//! M9-S08: privacy catalog and masking at the gateway (ADR-069).
//!
//! The properties under test: a masked write never persists the value, the
//! placeholder is stable enough to restore from, and a catalog read only returns
//! the value when the caller asked for it.

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-priv";
const PROJECT: &str = "project-priv";
const EMAIL: &str = "a.person@example.com";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-priv".into(),
        trace_id: "trace-priv".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-priv".into()),
            session_id: Some("session-priv".into()),
        },
        principal_id: "tester".into(),
        scopes: Vec::new(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-priv".into()),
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

fn call(gateway: &Gateway, operation: &str, idempotency: &str, input: Value) -> Value {
    let mut ctx = context();
    ctx.idempotency_key = Some(idempotency.to_string());
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("json")
}

fn ok(gateway: &Gateway, operation: &str, idempotency: &str, input: Value) -> Value {
    let response = call(gateway, operation, idempotency, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed: {response}"
    );
    response["data"].clone()
}

fn append(gateway: &Gateway, idempotency: &str, text: &str) -> Value {
    ok(
        gateway,
        "memory.session_append",
        idempotency,
        json!({
            "session_id": "session-priv",
            "role": "user",
            "text": text
        }),
    )
}

#[test]
fn a_masked_write_catalogues_the_value_it_redacted() {
    let gateway = gateway();
    ok(
        &gateway,
        "memory.privacy_activate",
        "activate-1",
        json!({ "enabled": true }),
    );
    append(&gateway, "append-1", &format!("write to {EMAIL} please"));

    // ADR-064 keeps raw bodies opt-in, so the appended body is redacted by the
    // retention policy either way. What masking adds is the catalog entry: the
    // value is now known and replaceable by a stable placeholder. The masked
    // body itself is asserted at the domain level
    // (`service::privacy_write_tests`).
    let state = ok(
        &gateway,
        "memory.privacy_activate",
        "activate-2",
        json!({ "enabled": true }),
    );
    assert_eq!(state["entries"], json!(1), "{state}");
    assert_eq!(state["catalog_version"], json!(1), "{state}");
}

#[test]
fn activating_masking_is_reported_by_the_state_read() {
    let gateway = gateway();
    let off = ok(
        &gateway,
        "memory.privacy_activate",
        "activate-off-1",
        json!({ "enabled": false }),
    );
    assert_eq!(off["enabled"].as_bool(), Some(false), "{off}");
    let on = ok(
        &gateway,
        "memory.privacy_activate",
        "activate-on-1",
        json!({ "enabled": true }),
    );
    assert_eq!(on["enabled"].as_bool(), Some(true), "{on}");
}

#[test]
fn the_catalog_returns_the_value_only_when_asked() {
    let gateway = gateway();
    let entry = ok(
        &gateway,
        "memory.privacy_upsert",
        "upsert-1",
        json!({ "category": "email", "field": "text", "value": EMAIL }),
    );
    let key = entry["key"].as_str().expect("catalog key").to_string();

    let metadata = ok(
        &gateway,
        "memory.privacy_get",
        "read-1",
        json!({ "key": key.clone(), "raw": false }),
    );
    assert_eq!(
        metadata["value"],
        Value::Null,
        "a metadata read must not disclose the value: {metadata}"
    );

    let disclosed = ok(
        &gateway,
        "memory.privacy_get",
        "read-2",
        json!({ "key": key, "raw": true }),
    );
    assert_eq!(disclosed["value"], json!(EMAIL));
}

#[test]
fn a_scan_reports_offsets_without_values() {
    let gateway = gateway();
    let text = format!("mail {EMAIL} today");
    let scan = ok(
        &gateway,
        "memory.privacy_scan",
        "scan-1",
        json!({ "text": text }),
    );
    assert_eq!(scan["count"], json!(1), "{scan}");
    let detection = &scan["detections"][0];
    assert_eq!(detection["category"], json!("email"));
    assert_eq!(
        detection["offset"],
        json!(text.find(EMAIL).expect("offset") as u64)
    );
    assert!(
        !serde_json::to_string(&scan).unwrap().contains(EMAIL),
        "a scan must not echo the value it found"
    );
}

#[test]
fn an_unknown_category_is_rejected_as_a_config_error() {
    let gateway = gateway();
    let response = call(
        &gateway,
        "memory.privacy_upsert",
        "upsert-bad",
        json!({ "category": "not-a-category", "field": "text", "value": EMAIL }),
    );
    assert_eq!(response["status"], json!("error"), "{response}");
    assert_eq!(
        response["error"]["code"],
        json!("PRIVACY_CONFIG_INVALID"),
        "{response}"
    );
}

#[test]
fn masking_off_still_records_an_explicit_catalog_entry() {
    let gateway = gateway();
    ok(
        &gateway,
        "memory.privacy_activate",
        "activate-plain",
        json!({ "enabled": false }),
    );
    let entry = ok(
        &gateway,
        "memory.privacy_upsert",
        "upsert-plain",
        json!({ "category": "email", "field": "text", "value": EMAIL }),
    );
    assert!(
        entry["placeholder"]
            .as_str()
            .expect("placeholder")
            .starts_with("{{ukma:privacy:email:"),
        "{entry}"
    );
    assert!(
        !serde_json::to_string(&entry).unwrap().contains(EMAIL),
        "the receipt must not echo the value: {entry}"
    );
}
