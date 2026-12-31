//! RM-B1: the idempotency key a caller sends is scoped by its tenant and
//! project before it reaches the domain's replay ledger.
//!
//! The domain keeps ONE `idempotency` map shared by every operation, keyed by
//! `RequestContext::idempotency_key`. The gateway projection
//! (`OpContext::to_request_context`) is the single place that applies the
//! scope prefix (`tenant ␟ project ␟ key`), so two tenants that pick the same
//! key (`"k1"`) are two ledger entries — neither replays the other's receipt
//! nor learns that the other's key exists (IDEMPOTENCY_CONFLICT).
//!
//! - positive: same tenant, same key, same input → the original receipt;
//! - negative: another tenant with the same key → its own write, its own id;
//! - authorization: a refused call never touches the ledger;
//! - version: another key in the same scope is a separate entry;
//! - failure: same tenant, same key, different input → IDEMPOTENCY_CONFLICT.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::{Gateway, ScopeResolver};
use ukma_mcp::{build, Services};

const PRINCIPAL: &str = "principal";
const SESSION: &str = "session-1";
const AGENT: &str = "agent-1";

const MEMORY_SCOPES: &[&str] = &["memory:read", "memory:write", "memory:manage"];

/// A resolver that grants exactly the scopes the envelope asked for, so a
/// test can withhold one scope (the gateway asks the resolver, never the
/// envelope — the resolver is the authority here).
struct EchoScopes;

impl ScopeResolver for EchoScopes {
    fn granted_scopes(&self, _principal_id: &str, requested: &[String]) -> Vec<String> {
        requested.to_vec()
    }
}

fn gateway() -> Gateway {
    let services = Services::in_memory();
    let gateway = build(&services).expect("handlers register");
    gateway.with_scope_resolver(Arc::new(EchoScopes))
}

fn envelope(
    tenant: &str,
    operation: &str,
    input: Value,
    key: &str,
    scopes: &[&str],
) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: format!("req-{operation}-{tenant}-{key}"),
            trace_id: "trace-idempotency".into(),
            scope: ScopeRef {
                tenant_id: tenant.into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some(AGENT.into()),
                session_id: Some(SESSION.into()),
            },
            principal_id: PRINCIPAL.into(),
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(key.into()),
            expected_etag: None,
            delegation_token: None,
        },
        input,
    }
}

fn dispatch(gateway: &Gateway, request: RequestEnvelope<Value>) -> Value {
    serde_json::to_value(gateway.dispatch(request)).expect("response serialises")
}

fn episode_input(summary: &str) -> Value {
    json!({
        "input": {
            "session_id": SESSION,
            "agent_id": AGENT,
            "agent_depth": 0,
            "episode_type": "conversation_turn",
            "summary": summary,
            "full_text_ref": null,
            "key_facts": ["order shipped"],
            "outcome": "success",
            "source_refs": ["artifact:sha256:aa"],
            "importance_score": 0.6,
            "language": "en",
            "evidence": [],
        }
    })
}

/// Positive + negative: the same key `k1` in two tenants is two independent
/// writes, and the first tenant's replay still answers with its own receipt.
#[test]
fn the_same_key_in_two_tenants_stays_in_two_scopes() {
    let gateway = gateway();
    let input = episode_input("alpha order shipped");

    let first = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            input.clone(),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(first["status"], "ok", "{first}");
    let first_id = first["data"]["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string();
    assert!(first_id.starts_with("mem:tenant-a:"), "{first_id}");

    let second = dispatch(
        &gateway,
        envelope(
            "tenant-b",
            "memory.store_episode",
            input.clone(),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(second["status"], "ok", "{second}");
    let second_id = second["data"]["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string();
    assert!(
        second_id.starts_with("mem:tenant-b:"),
        "tenant-b must not receive tenant-a's receipt: {second}"
    );
    assert_ne!(first_id, second_id);

    // The replay of tenant-a is still tenant-a's own receipt (the second
    // tenant's write did not overwrite the ledger entry).
    let replay = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            input.clone(),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(replay["status"], "ok", "{replay}");
    assert_eq!(replay["data"]["resource_id"], first_id.as_str());
    assert_eq!(replay["data"]["changed"], false);
}

/// Failure: the same tenant reusing its key with a different payload is a
/// conflict — and the conflict does not name or touch the other tenant.
#[test]
fn a_same_key_different_payload_is_a_conflict_inside_the_scope() {
    let gateway = gateway();
    let first = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("alpha order shipped"),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(first["status"], "ok", "{first}");

    let conflict = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("a different payload entirely"),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(conflict["status"], "error", "{conflict}");
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");

    // The other tenant's same key is unaffected by the conflict.
    let other = dispatch(
        &gateway,
        envelope(
            "tenant-b",
            "memory.store_episode",
            episode_input("a different payload entirely"),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(other["status"], "ok", "{other}");
}

/// Authorization: a call refused by the scope check never writes the ledger —
/// the later authorized call with the same key and a different payload is a
/// fresh write, not a conflict.
#[test]
fn a_refused_call_never_writes_the_ledger() {
    let gateway = gateway();
    let refused = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("first attempt"),
            "k1",
            &["memory:read"],
        ),
    );
    assert_eq!(refused["status"], "error", "{refused}");
    assert_eq!(refused["error"]["code"], "FORBIDDEN");

    let allowed = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("after the refusal"),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(allowed["status"], "ok", "{allowed}");
    assert_eq!(allowed["data"]["changed"], true);
}

/// Version: a different key in the same scope is a separate write.
#[test]
fn a_different_key_is_a_separate_write() {
    let gateway = gateway();
    let first = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("note one"),
            "k1",
            MEMORY_SCOPES,
        ),
    );
    let second = dispatch(
        &gateway,
        envelope(
            "tenant-a",
            "memory.store_episode",
            episode_input("note two"),
            "k2",
            MEMORY_SCOPES,
        ),
    );
    assert_eq!(second["status"], "ok", "{second}");
    assert_eq!(second["data"]["changed"], true);
    assert_ne!(first["data"]["resource_id"], second["data"]["resource_id"]);
}
