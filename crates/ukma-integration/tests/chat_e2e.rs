//! MAPI-53 / `memory.chat` handler e2e (ADR-093): the honest failure arm.
//!
//! The chat surface is feature-gated (`chat`). This test drives the public
//! gateway with **no LLM provider wired** and pins the handler's honest
//! behaviour: `memory.chat` answers `MODEL_UNAVAILABLE` naming the missing
//! variable, and never fakes a model. The positive turn arm (recall, tool
//! loop, capture) is covered at the `ChatAgent` level (memory-extraction) and
//! in `chat_e2e_positive.rs`.
//!
//! The honest and positive arms are deliberately in separate files: the
//! process-wide runtime is a `OnceLock` where `llm_runtime()` is
//! `get_or_init(from_env)` and a second `install_llm_runtime` is a no-op, so
//! the first read in a process fixes the provider for that process.
#![cfg(feature = "chat")]

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-chat";
const PROJECT: &str = "project-chat";
const PRINCIPAL: &str = "principal-chat";
const SESSION: &str = "session-chat";

fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-chat".into(),
        trace_id: "trace-chat".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-chat".into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: PRINCIPAL.into(),
        scopes: vec!["memory:read".to_string(), "memory:write".to_string()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-chat".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn gateway() -> ukma_mcp::Gateway {
    build(&Services::in_memory())
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(
            StaticScopes::new().grant(PRINCIPAL, &["memory:read", "memory:write"]),
        ))
}

fn dispatch(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: "memory.chat".into(),
        context: ctx.clone(),
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

/// The chat handler is registered when the feature is on, and an unwired
/// runtime fails closed with `MODEL_UNAVAILABLE` — naming the missing
/// variable, never a credential, never a fake answer.
#[test]
fn the_chat_handler_fails_closed_without_a_provider() {
    // Clean the environment so `llm_runtime()` (get_or_init from_env) is
    // built unwired; nothing else in this binary reads it first.
    for name in [
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_VIA_GATEWAY",
        "UKMA_LLM_GW_KEY",
        "UKMA_LLM_TIMEOUT_SECS",
    ] {
        std::env::remove_var(name);
    }
    let gateway = gateway();

    // With the `chat` feature every registered operation has a handler.
    assert!(
        gateway.unhandled().is_empty(),
        "every registered operation has a handler: {:?}",
        gateway.unhandled()
    );

    let ctx = ctx();
    let response = dispatch(
        &gateway,
        &ctx,
        json!({
            "session_id": SESSION,
            "message": "Which database migration tool do we use?"
        }),
    );

    assert_eq!(
        response["status"], "error",
        "an unwired runtime must fail closed, not fake a model: {response}"
    );
    let error = &response["error"];
    assert_eq!(error["code"], "MODEL_UNAVAILABLE");
    let message = error["safe_message"].as_str().unwrap_or_default();
    assert!(
        message.contains("UKMA_LLM_BASE_URL"),
        "names the missing variable: {message}"
    );
    assert!(
        !message.contains("sk-") && !message.contains("api_key="),
        "never includes credential material: {message}"
    );
}
