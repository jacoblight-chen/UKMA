//! M9-S01 / G-MC1: memory survives a restart through the **public API**.
//!
//! The first gateway commits an episode and is dropped without any explicit
//! flush: durability is the gateway's post-commit hook (ADR-021, ADR-037), not a
//! caller responsibility. The second gateway is built over the same file and
//! must answer `memory.search` from the restored canonical state.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_composition::{memory_service, AdapterProfileConfig, AdapterProfileKind};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-persist";
const PROJECT: &str = "project-persist";
const SESSION: &str = "session-1";
const AGENT: &str = "agent-1";

fn db_path() -> String {
    // One file per call: the tests in this binary run in parallel, and SQLite
    // refuses concurrent writers to the same file.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ordinal = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let dir = std::env::temp_dir().join(format!("ukma-s01-e2e-{}-{ordinal}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("memory.sqlite").to_string_lossy().into_owned()
}

fn config(path: &str) -> AdapterProfileConfig {
    AdapterProfileConfig {
        kind: AdapterProfileKind::Sqlite {
            path: path.to_string(),
        },
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
    }
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-persist".into(),
        trace_id: "trace-persist".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-persist-1".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn envelope(operation: &str, input: Value) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(),
        input,
    }
}

fn gateway(path: &str) -> ukma_mcp::Gateway {
    let service = memory_service(&config(path)).expect("profile builds");
    let services = Services::in_memory().with_memory(Arc::new(service));
    // Local-trusted profile: this test drives the gateway directly as the CLI
    // does, so the envelope's scopes are granted (the gateway default denies).
    ukma_mcp::gateway::local_trusted(build(&services).expect("gateway builds"))
}

#[test]
fn episode_written_through_the_api_is_searchable_after_restart() {
    let path = db_path();
    let _ = std::fs::remove_file(&path);

    let first = gateway(&path);
    let stored = first.dispatch(envelope(
        "memory.store_episode",
        json!({
            "input": {
                "session_id": SESSION,
                "agent_id": AGENT,
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": "the persistence profile uses sqlite wal",
                "full_text_ref": null,
                "key_facts": ["sqlite"],
                "outcome": "success",
                "source_refs": [],
                "importance_score": 0.8,
                "language": "en",
                "evidence": []
            }
        }),
    ));
    assert!(
        matches!(stored.status, ResponseStatus::Ok | ResponseStatus::Partial),
        "store_episode must succeed: {:?}",
        stored.error
    );
    // No explicit flush: dropping the gateway models a process exit.
    drop(first);

    let second = gateway(&path);
    let found = second.dispatch(envelope(
        "memory.search",
        json!({
            "query": {
                "query": "sqlite",
                "kinds": [],
                "language": null,
                "after": null,
                "before": null,
                "min_trust": null,
                "max_results": 10,
                "detail": "summary",
                "max_tokens": 1000
            }
        }),
    ));
    assert!(
        matches!(found.status, ResponseStatus::Ok | ResponseStatus::Partial),
        "search must succeed: {:?}",
        found.error
    );
    let rendered = serde_json::to_string(&found.data).expect("json");
    assert!(
        rendered.contains("sqlite wal"),
        "the restored episode must be returned, got: {rendered}"
    );
}

#[test]
fn read_only_operations_do_not_require_a_flush() {
    let path = db_path();
    let _ = std::fs::remove_file(&path);
    let gateway = gateway(&path);
    let response = gateway.dispatch(envelope(
        "memory.search",
        json!({
            "query": {
                "query": "nothing",
                "kinds": [],
                "language": null,
                "after": null,
                "before": null,
                "min_trust": null,
                "max_results": 5,
                "detail": "title",
                "max_tokens": 200
            }
        }),
    ));
    assert!(matches!(
        response.status,
        ResponseStatus::Ok | ResponseStatus::Partial
    ));
}
