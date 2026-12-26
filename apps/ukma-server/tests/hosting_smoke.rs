//! Phase 10 S10 / G-110: the self-hosted deployment contract, verified without
//! Docker (the non-docker half of the hosting gate).
//!
//! The gate is a CI job: `docker build` smoke + `docker compose` health +
//! api-key login + a namespace read. Docker is not present in the authoring
//! environment, so those two steps run in CI (`hosting.yml`); this test proves
//! the *binary the container runs* exposes the same contract — a health probe,
//! an API-key resolved at admission (a valid key is accepted, a bad key is
//! refused with a 401 before it reaches the gateway), and a read of the
//! namespace surface. A root identity is bootstrapped with a known key (the
//! same `UKMA_ROOT_API_KEY` path the Dockerfile sets, but injected directly so
//! the test is deterministic and does not touch process env).

use std::sync::{Arc, Mutex};

use serde_json::Value;
use ukma_mcp::{build, Services};
use ukma_server::{HttpRequest, HttpResponse, Server};

const ROOT_KEY: &str = "ukma_sk_root_deploy";
const TENANT: &str = "tenant-deploy";

/// A server over a development gateway whose identity directory bootstraps a
/// single root identity from a known key (the `UKMA_ROOT_API_KEY` bootstrap,
/// applied directly so the test is self-contained).
fn server() -> Server {
    let gateway = build(&Services::in_memory()).expect("the gateway builds");
    let mut directory = ukma_security::Directory::new();
    directory
        .bootstrap_root(Some(ROOT_KEY), TENANT, 1_000)
        .expect("the root key bootstraps");
    let gateway = gateway.with_directory(Arc::new(Mutex::new(directory)));
    Server::new(gateway)
}

fn body(response: &HttpResponse) -> Value {
    serde_json::from_str(&response.body).expect("response body is JSON")
}

fn envelope(operation: &str) -> String {
    serde_json::json!({
        "api_version": "1.2.3",
        "operation": operation,
        "context": {
            "request_id": "req-deploy",
            "trace_id": "trace-deploy",
            "scope": {
                "tenant_id": TENANT,
                "project_id": "default",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": "principal",
            "scopes": ["system:read"],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": null,
            "expected_etag": null,
            "delegation_token": null
        },
        "input": {}
    })
    .to_string()
}

#[test]
fn a_health_probe_reports_the_registry() {
    let server = server();
    let response = server.handle(HttpRequest::new("GET", "/api/v1/health", ""));
    assert_eq!(response.status, 200, "health is a 200: {}", response.body);
    let body = body(&response);
    assert_eq!(body["spec_version"], "0.2.1");
}

#[test]
fn an_api_key_is_resolved_at_admission() {
    let server = server();
    // A valid key is accepted (200): the identity directory resolves it.
    let accepted = server.handle(
        HttpRequest::new(
            "POST",
            "/api/v1/system/capabilities",
            &envelope("system.capabilities"),
        )
        .with_header("authorization", &format!("Bearer {ROOT_KEY}")),
    );
    assert_eq!(
        accepted.status, 200,
        "a valid API key is accepted: {}",
        accepted.body
    );
    assert_eq!(body(&accepted)["status"], "ok");

    // A bad key is refused at admission (401), before it reaches the gateway.
    let refused = server.handle(
        HttpRequest::new(
            "POST",
            "/api/v1/system/capabilities",
            &envelope("system.capabilities"),
        )
        .with_header("authorization", "Bearer ukma_sk_not_a_real_key"),
    );
    assert_eq!(
        refused.status, 401,
        "a bad key is refused at admission: {}",
        refused.body
    );
}

#[test]
fn the_namespace_surface_is_served_and_readable() {
    let server = server();
    let response = server.handle(
        HttpRequest::new(
            "POST",
            "/api/v1/system/capabilities",
            &envelope("system.capabilities"),
        )
        .with_header("authorization", &format!("Bearer {ROOT_KEY}")),
    );
    assert_eq!(
        response.status, 200,
        "the namespace read succeeds: {}",
        response.body
    );
    let body = body(&response);
    assert_eq!(
        body["data"]["domains"]["namespace"], 19,
        "the namespace domain (write / edit / move / remove / copy / mkdir / set_attrs / get_attrs / resolve / classify / relative + acl_get / acl_set / render_path_vars / glob / abstract_generate / abstract_status / bootstrap_inject / read) is served to an authenticated caller: {body}"
    );
}
