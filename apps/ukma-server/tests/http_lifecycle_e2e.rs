//! End-to-end HTTP API lifecycle (§31.2) on one timeline.
//!
//! `http.rs` proves each HTTP rule (routing, sizing, status mapping, studio)
//! in isolation; this suite drives a complete agent session over the wire —
//! health → store → search → retrieve → update (etag chain) → forget — and
//! asserts the transport, the envelope and the domain stay coherent across
//! the whole flow, including the HTTP status each declared code maps to.

use serde_json::{json, Value};
use ukma_server::{HttpRequest, HttpResponse, Server};

fn body_of(response: &HttpResponse) -> Value {
    serde_json::from_str(&response.body).expect("response body is JSON")
}

fn envelope_with(
    operation: &str,
    scopes: &[&str],
    input: Value,
    idempotency_key: Option<&str>,
    expected_etag: Option<&str>,
    agent_id: Option<&str>,
    session_id: Option<&str>,
) -> String {
    json!({
        "api_version": "1.2.3",
        "operation": operation,
        "context": {
            "request_id": format!("req-http-{operation}"),
            "trace_id": "trace-http-lifecycle",
            "scope": {
                "tenant_id": "tenant-a",
                "project_id": "project-b",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": agent_id,
                "session_id": session_id
            },
            "principal_id": "principal",
            "scopes": scopes,
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": idempotency_key,
            "expected_etag": expected_etag,
            "delegation_token": null
        },
        "input": input
    })
    .to_string()
}

fn post(server: &Server, operation: &str, body: &str) -> HttpResponse {
    // registry route: `<domain>.<name>` → `/api/v1/<domain>/<name>`
    let path = format!("/api/v1/{}", operation.replace('.', "/"));
    server.handle(HttpRequest::new("POST", &path, body))
}

fn ok(server: &Server, operation: &str, body: &str) -> Value {
    let response = post(server, operation, body);
    assert_eq!(
        response.status, 200,
        "{operation} failed: {}",
        response.body
    );
    body_of(&response)["data"].clone()
}

fn episode_input(summary: &str) -> Value {
    json!({
        "input": {
            "session_id": "session-1",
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
            "evidence": []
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
            "plan": false
        }
    })
}

fn memory_ref(id: &str, revision: &str) -> Value {
    json!({ "id": id, "kind": "episodic", "revision": revision })
}

// ---------------------------------------------------------------------------
// The lifecycle
// ---------------------------------------------------------------------------

#[test]
fn full_http_lifecycle_health_through_forget() {
    let server = Server::in_memory();

    // --- health: the registry describes itself ----------------------------
    let health = server.handle(HttpRequest::new("GET", "/api/v1/health", ""));
    assert_eq!(health.status, 200);
    assert!(body_of(&health)["operations"].as_u64().unwrap_or(0) > 0);

    // --- store: born, idempotent on replay --------------------------------
    let stored = ok(
        &server,
        "memory.store_episode",
        &envelope_with(
            "memory.store_episode",
            &["memory:write"],
            episode_input("alpha order shipped"),
            Some("idem-life-1"),
            None,
            None,
            None,
        ),
    );
    let memory_id = stored["resource_id"]
        .as_str()
        .expect("resource id")
        .to_string();
    let etag = stored["etag"].as_str().expect("etag").to_string();
    assert!(memory_id.starts_with("mem:tenant-a:project-b:"));

    let replay = ok(
        &server,
        "memory.store_episode",
        &envelope_with(
            "memory.store_episode",
            &["memory:write"],
            episode_input("alpha order shipped"),
            Some("idem-life-1"),
            None,
            None,
            None,
        ),
    );
    assert_eq!(replay["resource_id"], memory_id.as_str());
    assert_eq!(replay["changed"], false);

    // --- search: one hit inside the scope ---------------------------------
    let page = ok(
        &server,
        "memory.search",
        &envelope_with(
            "memory.search",
            &["memory:read"],
            search_input("alpha"),
            Some("idem-life-2"),
            None,
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert_eq!(page["items"].as_array().expect("items").len(), 1);

    // --- retrieve: the sandbox reader gets the record ----------------------
    let view = ok(
        &server,
        "memory.retrieve",
        &envelope_with(
            "memory.retrieve",
            &["memory:read"],
            json!({
                "memory": memory_ref(&memory_id, &etag),
                "detail": "summary",
                "max_tokens": 512
            }),
            Some("idem-life-3"),
            None,
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert_eq!(view["reference"]["id"], memory_id.as_str());

    // --- update: the etag chain advances; the stale write is a 409 ---------
    let updated = ok(
        &server,
        "memory.update_revision",
        &envelope_with(
            "memory.update_revision",
            &["memory:write"],
            json!({
                "memory": memory_ref(&memory_id, &etag),
                "patch": { "summary": "alpha order delivered" },
                "expected_etag": etag
            }),
            Some("idem-life-4"),
            Some(&etag),
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    let current_etag = updated["etag"].as_str().expect("new etag").to_string();
    assert_ne!(current_etag, etag);

    let stale = post(
        &server,
        "memory.update_revision",
        &envelope_with(
            "memory.update_revision",
            &["memory:write"],
            json!({
                "memory": memory_ref(&memory_id, &etag),
                "patch": { "summary": "stale write" },
                "expected_etag": etag
            }),
            Some("idem-life-5"),
            Some(&etag),
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert_eq!(body_of(&stale)["error"]["code"], "ETAG_MISMATCH");

    // --- forget: tombstone; the record stops answering ---------------------
    let forgotten = ok(
        &server,
        "memory.forget",
        &envelope_with(
            "memory.forget",
            &["memory:forget"],
            json!({
                "memory": memory_ref(&memory_id, &current_etag),
                "reason": "end of lifecycle",
                "expected_etag": current_etag
            }),
            Some("idem-life-6"),
            Some(&current_etag),
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert!(
        forgotten["tombstone_revision"]
            .as_str()
            .is_some_and(|revision| revision.starts_with("tombstone:")),
        "{forgotten}"
    );

    // retrieve after forget: NOT_FOUND maps to 404 on the wire
    let gone = post(
        &server,
        "memory.retrieve",
        &envelope_with(
            "memory.retrieve",
            &["memory:read"],
            json!({
                "memory": memory_ref(&memory_id, "\"x\""),
                "detail": "full",
                "max_tokens": 512
            }),
            Some("idem-life-7"),
            None,
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert_eq!(gone.status, 404, "{}", gone.body);
    assert_eq!(body_of(&gone)["error"]["code"], "NOT_FOUND");

    // and search no longer serves it
    let after = ok(
        &server,
        "memory.search",
        &envelope_with(
            "memory.search",
            &["memory:read"],
            search_input("alpha"),
            Some("idem-life-8"),
            None,
            Some("agent-1"),
            Some("session-1"),
        ),
    );
    assert!(
        after["items"].as_array().expect("items").is_empty(),
        "the tombstone drops out of search: {after}"
    );
}

#[test]
fn http_lifecycle_authorization_denies_before_the_domain() {
    let server = Server::in_memory();
    // No scopes: the request never reaches the domain, and the denial is the
    // closed-set code mapped to 403.
    let denied = post(
        &server,
        "memory.store_episode",
        &envelope_with(
            "memory.store_episode",
            &[],
            episode_input("denied"),
            Some("idem-life-deny"),
            None,
            None,
            None,
        ),
    );
    assert_eq!(denied.status, 403);
    assert_eq!(body_of(&denied)["error"]["code"], "FORBIDDEN");

    // A missing idempotency key on a key-requiring operation is refused as a
    // schema violation before any write happens.
    let no_key = post(
        &server,
        "memory.store_episode",
        &envelope_with(
            "memory.store_episode",
            &["memory:write"],
            episode_input("no key"),
            None,
            None,
            None,
            None,
        ),
    );
    assert_eq!(no_key.status, 400);
    assert_eq!(body_of(&no_key)["error"]["code"], "INVALID_SCHEMA");
}
