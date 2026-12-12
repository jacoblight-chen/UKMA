//! MAPI-53 / `memory.chat` handler e2e (ADR-093): the positive turn arm.
//!
//! Installs a scripted LLM into the process-wide runtime **before** the
//! runtime is first read (a second `install_llm_runtime` is a no-op), seeds an
//! episodic record, and drives `memory.chat` through the public gateway: the
//! turn runs on the wired provider, recalls the seeded episode
//! (`injected_memories == 1`), and is captured in the session (a user turn and
//! an assistant turn). The honest `MODEL_UNAVAILABLE` arm lives in
//! `chat_e2e.rs` — the two arms are mutually exclusive in one process because
//! the runtime is a `OnceLock` fixed on its first read.
#![cfg(feature = "chat")]

use std::sync::Arc;

use intelligence_core::llm_provider::NullLlm;
use memory_domain::domain::{EpisodeInput, EpisodeOutcome, EpisodeType, GetSession, StoreEpisode};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use ukma_composition::llm::{install_llm_runtime, LlmRuntime};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-chat";
const PROJECT: &str = "project-chat";
const PRINCIPAL: &str = "principal-chat";
const AGENT: &str = "agent-chat";
const SESSION: &str = "session-chat";

fn ctx(scopes: &[&str], idem: &str) -> RequestContext {
    RequestContext {
        request_id: "req-chat".into(),
        trace_id: "trace-chat".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(idem.into()),
        expected_etag: None,
        delegation_token: None,
    }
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

/// With a provider installed before the runtime is first read, `memory.chat`
/// runs the turn on it, recalls the seeded episode, and captures both turns.
#[test]
fn the_chat_turn_runs_on_the_wired_provider_and_is_captured() {
    // Install the provider BEFORE `llm_runtime()` is first read: a second
    // installation is a no-op, so the first access must find it.
    install_llm_runtime(LlmRuntime::with_provider(Arc::new(NullLlm::new("ok"))));

    let memory = Arc::new(MemoryService::new());
    // Seed one episodic record so the turn's recall has something to find.
    memory
        .store_episode(
            &ctx(&["memory:read", "memory:write"], "idem-seed"),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: "The database migration uses Alembic.".into(),
                    full_text_ref: None,
                    key_facts: Vec::new(),
                    outcome: EpisodeOutcome::Success,
                    importance_score: 0.5,
                    evidence: Vec::new(),
                    source_refs: Vec::new(),
                    language: String::new(),
                },
            },
        )
        .expect("episode stored");

    let mut services = Services::in_memory();
    services.memory = Arc::clone(&memory);
    services.llm = json!({"status": "wired"});
    let gateway = build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(
            StaticScopes::new().grant(PRINCIPAL, &["memory:read", "memory:write"]),
        ));

    // The request context needs `memory:write`: the agent's turn capture
    // appends to the session, which is a write.
    let ctx = ctx(&["memory:read", "memory:write"], "idem-chat");
    let response = dispatch(
        &gateway,
        &ctx,
        json!({
            "session_id": SESSION,
            "message": "Which database migration tool do we use?"
        }),
    );

    assert_eq!(
        response["status"], "ok",
        "a wired runtime must serve the turn: {response}"
    );
    let data = &response["data"];
    assert_eq!(
        data["response"], "ok",
        "the provider's content is the response: {data}"
    );
    assert_eq!(
        data["injected_memories"], 1,
        "recalled the seeded episode: {data}"
    );

    // The turn is captured: a user turn and an assistant turn.
    let view = memory
        .session_get(
            &ctx,
            &GetSession {
                session_id: SESSION.into(),
                include_turns: true,
            },
        )
        .expect("session readable");
    assert_eq!(view.turn_count, 2, "both turns captured: {view:?}");
    assert!(view.turns.iter().any(|t| t.role == "user"));
    assert!(view.turns.iter().any(|t| t.role == "assistant"));
}
