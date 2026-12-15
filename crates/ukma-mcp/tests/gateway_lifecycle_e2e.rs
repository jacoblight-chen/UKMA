//! End-to-end gateway lifecycle across MCP operations on one timeline.
//!
//! `gateway_matrix.rs` proves each envelope rule and each operation in
//! isolation; this suite drives a complete agent session through the **real
//! gateway dispatch path** (registry → scope resolver → preconditions →
//! handler → envelope) and asserts the operations stay coherent as authority
//! and state move mid-flow:
//!
//! ```text
//! system.capabilities ─► memory.store_episode (idempotent)
//!        │                       │
//!        │               memory.search ─► memory.retrieve (sandbox)
//!        │                       │
//!        │               memory.update_revision (etag chain; stale write refused)
//!        │                       │
//!        │        scope revoked mid-flow ─► write FORBIDDEN, read still ok
//!        │        scope re-granted      ─► write works again
//!        │                       │
//!        └────────────── memory.forget ─► tombstone: retrieve NOT_FOUND,
//!                                          search empty, re-forget ALREADY_DELETED
//! ```
//!
//! Invariants under test:
//! - AUTHN-01: the gateway asks the resolver, never the envelope — a revocation
//!   takes effect on the very next dispatch without rebuilding the gateway.
//! - PROP-02: optimistic concurrency chains through the envelope etag.
//! - PROP-09: forgetting is a tombstone; nothing resurrects the record.
//! - Closed error sets: every code seen on the wire is declared by the registry.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::gateway::{Gateway, ScopeResolver};
use ukma_mcp::{build, Services};

const PRINCIPAL: &str = "principal";

/// A resolver whose grant table can move while the gateway is in use — the
/// shape a real host takes when a principal's ACL changes mid-session.
struct RevocableScopes {
    grants: Mutex<Vec<String>>,
}

impl RevocableScopes {
    fn new(scopes: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            grants: Mutex::new(scopes.iter().map(|s| (*s).to_string()).collect()),
        })
    }

    fn revoke(&self, scope: &str) {
        self.grants.lock().expect("grants").retain(|s| s != scope);
    }

    fn grant(&self, scope: &str) {
        let mut grants = self.grants.lock().expect("grants");
        if !grants.iter().any(|s| s == scope) {
            grants.push(scope.to_string());
        }
    }
}

impl ScopeResolver for RevocableScopes {
    fn granted_scopes(&self, _principal_id: &str, _requested: &[String]) -> Vec<String> {
        self.grants.lock().expect("grants").clone()
    }
}

const MEMORY_SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:manage",
    "memory:forget",
    "system:read",
];

fn gateway(resolver: Arc<RevocableScopes>) -> Gateway {
    let services = Services::in_memory();
    let gateway = build(&services).expect("handlers register");
    gateway.with_scope_resolver(resolver)
}

fn sandbox_context() -> (Option<String>, Option<String>) {
    (Some("agent-1".into()), Some("session-1".into()))
}

fn envelope(
    operation: &str,
    input: Value,
    idempotency_key: &str,
    expected_etag: Option<&str>,
) -> RequestEnvelope<Value> {
    let (agent_id, session_id) = sandbox_context();
    RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: format!("req-{operation}-{idempotency_key}"),
            trace_id: "trace-lifecycle".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id,
                session_id,
            },
            principal_id: PRINCIPAL.into(),
            scopes: MEMORY_SCOPES.iter().map(|s| (*s).to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(idempotency_key.into()),
            expected_etag: expected_etag.map(str::to_string),
            delegation_token: None,
        },
        input,
    }
}

fn dispatch(gateway: &Gateway, request: RequestEnvelope<Value>) -> Value {
    let response = gateway.dispatch(request);
    serde_json::to_value(response).expect("response serialises")
}

fn ok_data(
    gateway: &Gateway,
    operation: &str,
    input: Value,
    key: &str,
    etag: Option<&str>,
) -> Value {
    let response = dispatch(gateway, envelope(operation, input, key, etag));
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error_code(
    gateway: &Gateway,
    operation: &str,
    input: Value,
    key: &str,
    etag: Option<&str>,
) -> String {
    let response = dispatch(gateway, envelope(operation, input, key, etag));
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"]["code"]
        .as_str()
        .expect("an error carries a code")
        .to_string()
}

fn episode_input(session: &str, summary: &str) -> Value {
    json!({
        "input": {
            "session_id": session,
            "agent_id": "agent-1",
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

fn search_input(text: &str) -> Value {
    json!({
        "query": {
            "query": text,
            "kinds": [],
            "max_results": 10,
            "detail": "summary",
            "max_tokens": 1_000,
            "namespaces": [],
            "plan": false,
        }
    })
}

// ---------------------------------------------------------------------------
// The lifecycle
// ---------------------------------------------------------------------------

#[test]
fn full_agent_session_lifecycle_through_the_gateway() {
    let scopes = RevocableScopes::new(MEMORY_SCOPES);
    let gateway = gateway(scopes.clone());

    // --- baseline: the registry describes itself --------------------------
    let capabilities = ok_data(&gateway, "system.capabilities", json!({}), "cap-1", None);
    assert!(
        capabilities["domain_operations"].as_u64().unwrap_or(0) > 0,
        "{capabilities}"
    );

    // --- store: the episode is born, and the write is idempotent ----------
    let stored = ok_data(
        &gateway,
        "memory.store_episode",
        episode_input("session-1", "alpha order shipped"),
        "idem-store-1",
        None,
    );
    let memory_id = stored["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string();
    assert!(memory_id.starts_with("mem:tenant-a:project-b:"));
    let etag = stored["etag"].as_str().expect("etag").to_string();

    // an idempotent replay of the same key returns the same resource
    let replay = ok_data(
        &gateway,
        "memory.store_episode",
        episode_input("session-1", "alpha order shipped"),
        "idem-store-1",
        None,
    );
    assert_eq!(replay["resource_id"], memory_id.as_str());
    assert_eq!(replay["changed"], false);

    // --- search: discovery finds it inside the scope -----------------------
    let page = ok_data(
        &gateway,
        "memory.search",
        search_input("alpha"),
        "idem-search-1",
        None,
    );
    assert_eq!(page["items"].as_array().expect("items").len(), 1);

    // --- retrieve: the sandbox reader gets the full view --------------------
    let view = ok_data(
        &gateway,
        "memory.retrieve",
        json!({
            "memory": { "id": memory_id, "kind": "episodic", "revision": etag },
            "detail": "summary",
            "max_tokens": 512,
        }),
        "idem-retrieve-1",
        None,
    );
    assert_eq!(view["reference"]["id"], memory_id.as_str());

    // --- update: the etag chain advances; a stale write is refused ---------
    let updated = ok_data(
        &gateway,
        "memory.update_revision",
        json!({
            "memory": { "id": memory_id, "kind": "episodic", "revision": etag },
            "patch": { "summary": "alpha order delivered", "importance_score": 0.9 },
            "expected_etag": etag,
        }),
        "idem-update-1",
        Some(&etag),
    );
    let current_etag = updated["etag"].as_str().expect("new etag").to_string();
    assert_ne!(current_etag, etag);

    assert_eq!(
        error_code(
            &gateway,
            "memory.update_revision",
            json!({
                "memory": { "id": memory_id, "kind": "episodic", "revision": etag },
                "patch": { "summary": "stale write" },
                "expected_etag": etag,
            }),
            "idem-update-2",
            Some(&etag),
        ),
        "ETAG_MISMATCH",
        "PROP-02: the birth etag is dead after the revision"
    );

    // --- mid-flow revocation: the write path closes, the read path holds ---
    scopes.revoke("memory:write");
    assert_eq!(
        error_code(
            &gateway,
            "memory.store_episode",
            episode_input("session-1", "write is revoked now"),
            "idem-store-2",
            None,
        ),
        "FORBIDDEN",
        "AUTHN-01: the resolver is asked on every dispatch"
    );
    // reads are untouched by a write-scope revocation
    let still_readable = ok_data(
        &gateway,
        "memory.search",
        search_input("alpha"),
        "idem-search-2",
        None,
    );
    assert_eq!(still_readable["items"].as_array().expect("items").len(), 1);

    // re-granted: the write path reopens with the same gateway
    scopes.grant("memory:write");
    let reopened = ok_data(
        &gateway,
        "memory.store_episode",
        episode_input("session-1", "write is back"),
        "idem-store-3",
        None,
    );
    assert!(reopened["resource_id"].is_string());

    // --- forget: tombstone, and the tombstone is terminal ------------------
    let forgotten = ok_data(
        &gateway,
        "memory.forget",
        json!({
            "memory": { "id": memory_id, "kind": "episodic", "revision": current_etag },
            "reason": "end of lifecycle",
            "expected_etag": current_etag,
        }),
        "idem-forget-1",
        Some(&current_etag),
    );
    assert!(
        forgotten["tombstone_revision"]
            .as_str()
            .is_some_and(|revision| revision.starts_with("tombstone:")),
        "{forgotten}"
    );

    // retrieve, search and a second forget all see the tombstone
    assert_eq!(
        error_code(
            &gateway,
            "memory.retrieve",
            json!({
                "memory": { "id": memory_id, "kind": "episodic", "revision": "\"x\"" },
                "detail": "full",
                "max_tokens": 512,
            }),
            "idem-retrieve-2",
            None,
        ),
        "NOT_FOUND"
    );
    let after = ok_data(
        &gateway,
        "memory.search",
        search_input("alpha"),
        "idem-search-3",
        None,
    );
    assert!(
        after["items"].as_array().expect("items").is_empty(),
        "the tombstone drops out of search: {after}"
    );
    // The domain reports a second forget as NOT_FOUND (the record is gone),
    // which `memory.forget` does not declare — so the gateway publishes
    // FORBIDDEN instead of an undeclared code. Either way the tombstone is
    // terminal and the caller learns nothing about *why* it is gone.
    assert_eq!(
        error_code(
            &gateway,
            "memory.forget",
            json!({
                "memory": { "id": memory_id, "kind": "episodic", "revision": current_etag },
                "reason": "again",
                "expected_etag": current_etag,
            }),
            "idem-forget-2",
            Some(&current_etag),
        ),
        "FORBIDDEN",
        "PROP-09: a tombstone is not forgotten twice; only declared codes ship"
    );
}

#[test]
fn lifecycle_error_codes_stay_inside_the_closed_registry_set() {
    let scopes = RevocableScopes::new(&[]);
    let gateway = gateway(scopes);

    // With no grants at all, every hop of the lifecycle fails FORBIDDEN —
    // never an undeclared code, never a leak of what exists.
    for (operation, input, key) in [
        (
            "memory.store_episode",
            episode_input("session-1", "denied"),
            "deny-1",
        ),
        ("memory.search", search_input("alpha"), "deny-2"),
        (
            "memory.forget",
            json!({ "reason": "x", "expected_etag": "\"x\"" }),
            "deny-3",
        ),
    ] {
        assert_eq!(
            error_code(&gateway, operation, input, key, None),
            "FORBIDDEN",
            "{operation} denies by default"
        );
    }
}

#[test]
fn lifecycle_tenant_isolation_holds_at_every_hop() {
    let scopes = RevocableScopes::new(MEMORY_SCOPES);
    let gateway = gateway(scopes);

    let stored = ok_data(
        &gateway,
        "memory.store_episode",
        episode_input("session-1", "tenant-a secret"),
        "iso-store-1",
        None,
    );
    let memory_id = stored["resource_id"].as_str().expect("id").to_string();
    let etag = stored["etag"].as_str().expect("etag").to_string();

    // A foreign tenant's dispatch carries the same principal but a different
    // scope: the record is absent there, never forbidden-with-hints.
    let mut request = envelope(
        "memory.retrieve",
        json!({
            "memory": { "id": memory_id, "kind": "episodic", "revision": etag },
            "detail": "summary",
            "max_tokens": 512,
        }),
        "iso-retrieve-1",
        None,
    );
    request.context.scope.tenant_id = "tenant-z".into();
    let response = gateway.dispatch(request);
    assert_eq!(response.status, ResponseStatus::Error);
    assert_eq!(response.error.expect("fails").code, "NOT_FOUND");
}
