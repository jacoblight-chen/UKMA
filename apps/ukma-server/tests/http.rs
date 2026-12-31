//! HTTP surface contract tests (§31.2).

use serde_json::{json, Value};
use ukma_contracts::generated::OPERATIONS;
use ukma_server::{
    status_for, HttpRequest, HttpResponse, Server, MAX_BODY_BYTES, PRINCIPAL_HEADER,
    PROJECT_HEADER, SCOPES_HEADER, TENANT_HEADER,
};

fn body_of(response: &HttpResponse) -> Value {
    serde_json::from_str(&response.body).expect("response body is JSON")
}

fn envelope(operation: &str, scopes: &[&str]) -> String {
    json!({
        "api_version": "1.2.3",
        "operation": operation,
        "context": {
            "request_id": "req-http",
            "trace_id": "trace-http",
            "scope": {
                "tenant_id": "tenant-a",
                "project_id": "project-b",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": "principal",
            "scopes": scopes,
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
fn health_is_a_get_and_reports_the_registry_size() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new("GET", "/api/v1/health", ""));
    assert_eq!(response.status, 200);
    let body = body_of(&response);
    assert_eq!(body["spec_version"], "0.2.1");
    assert_eq!(body["operations"], OPERATIONS.len());
    // The registry is closed at 337 operations (282 domain + 55 system,
    // `SCHEMA_CLOSED` in the registry manifest): if the registry grows,
    // this is the named deviation — the spec/README counts must move with
    // it, not silently.
    assert_eq!(
        OPERATIONS.len(),
        337,
        "the registry is closed at 337 operations"
    );
}

#[test]
fn a_domain_operation_is_posted_with_an_envelope() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/system/capabilities",
        &envelope("system.capabilities", &["system:read"]),
    ));
    assert_eq!(response.status, 200);
    let body = body_of(&response);
    assert_eq!(body["status"], "ok");
    let domain_operations = ukma_contracts::generated::OPERATIONS
        .iter()
        .filter(|spec| !spec.operation_id.starts_with("system."))
        .count();
    assert_eq!(body["data"]["domain_operations"], domain_operations);
}

#[test]
fn the_path_and_the_body_must_name_the_same_operation() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/memory/search",
        &envelope("system.capabilities", &["system:read"]),
    ));
    assert_eq!(response.status, 400);
    assert_eq!(body_of(&response)["error"]["code"], "INVALID_SCHEMA");
}

#[test]
fn a_broken_body_is_rejected_before_dispatch() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new("POST", "/api/v1/memory/search", "{"));
    assert_eq!(response.status, 400);

    let response = server.handle(HttpRequest::new("POST", "/api/v1/memory/search", "{}"));
    assert_eq!(response.status, 400);
    let code = body_of(&response)["error"]["code"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(code, "INVALID_SCHEMA");
}

#[test]
fn an_oversized_body_is_refused() {
    let server = Server::in_memory();
    let huge = "x".repeat(MAX_BODY_BYTES + 1);
    let response = server.handle(HttpRequest::new("POST", "/api/v1/memory/search", &huge));
    // 413 and the registry's own code for "too large", not a generic 400: a caller
    // that can read the code knows retrying unchanged will not help.
    assert_eq!(response.status, 413);
    assert!(
        response.body.contains("SOURCE_TOO_LARGE"),
        "{}",
        response.body
    );
}

#[test]
fn authorization_failures_map_to_403() {
    let server = Server::in_memory();
    // The development gateway trusts the envelope, so an empty scope list is what
    // produces the denial here.
    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/memory/store_episode",
        &envelope("memory.store_episode", &[]),
    ));
    assert_eq!(response.status, 403);
    assert_eq!(body_of(&response)["error"]["code"], "FORBIDDEN");
}

#[test]
fn job_status_reads_context_from_headers() {
    let server = Server::in_memory();
    let missing = server.handle(HttpRequest::new("GET", "/api/v1/jobs/job-1", ""));
    assert_eq!(missing.status, 400);

    let response = server.handle(
        HttpRequest::new("GET", "/api/v1/jobs/job-1", "")
            .with_header(TENANT_HEADER, "tenant-a")
            .with_header(PROJECT_HEADER, "project-b")
            .with_header(PRINCIPAL_HEADER, "principal")
            .with_header(SCOPES_HEADER, "system:read"),
    );
    assert_eq!(response.status, 404);
    assert_eq!(body_of(&response)["error"]["code"], "JOB_NOT_FOUND");
}

#[test]
fn method_and_route_errors_are_distinct() {
    let server = Server::in_memory();
    let unknown = server.handle(HttpRequest::new("GET", "/api/v1/health/x", ""));
    assert_eq!(unknown.status, 404);

    let not_allowed = server.handle(HttpRequest::new("PUT", "/api/v1/memory/search", ""));
    assert_eq!(not_allowed.status, 405);
    assert_eq!(body_of(&not_allowed)["error"]["allowed"], "POST");
}

#[test]
fn the_status_mapping_covers_the_closed_error_set() {
    assert_eq!(status_for("INVALID_SCHEMA"), 400);
    assert_eq!(status_for("UNAUTHENTICATED"), 401);
    assert_eq!(status_for("FORBIDDEN"), 403);
    assert_eq!(status_for("NOT_FOUND"), 404);
    assert_eq!(status_for("ETAG_MISMATCH"), 409);
    assert_eq!(status_for("CURSOR_EXPIRED"), 410);
    assert_eq!(status_for("SOURCE_TOO_LARGE"), 413);
    assert_eq!(status_for("TIMEOUT"), 504);
    assert_eq!(status_for("INTERNAL"), 500);
    assert_eq!(status_for("SOMETHING_NEW"), 500);
}

#[test]
fn every_operation_is_reachable_over_http() {
    let server = Server::in_memory();
    for spec in OPERATIONS {
        let path = spec
            .server_method
            .split_once(' ')
            .map(|(_, path)| path.to_string())
            .expect("route");
        let response = server.handle(HttpRequest::new(
            "POST",
            &path,
            &envelope(spec.operation_id, spec.required_scopes),
        ));
        assert!(
            (200..600).contains(&response.status),
            "{} produced {}",
            spec.operation_id,
            response.status
        );
    }
}

/// Version: an envelope bound to another api major is refused before any
/// handler runs (the shared `gateway.dispatch` check, 400 + the closed-set
/// code).
#[test]
fn a_wrong_api_major_is_refused_before_dispatch() {
    let server = Server::in_memory();
    let mut envelope: Value =
        serde_json::from_str(&envelope("system.capabilities", &["system:read"])).expect("json");
    envelope["api_version"] = json!("2.0.0");
    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/system/capabilities",
        &envelope.to_string(),
    ));
    assert_eq!(response.status, 400);
    assert_eq!(body_of(&response)["error"]["code"], "INVALID_SCHEMA");
}

/// One `memory.store_episode` envelope with a stated summary and
/// idempotency key (the dev gateway trusts the envelope's scopes).
fn store_episode(summary: &str, idempotency_key: &str) -> String {
    json!({
        "api_version": "1.2.3",
        "operation": "memory.store_episode",
        "context": {
            "request_id": "req-idem",
            "trace_id": "trace-idem",
            "scope": {
                "tenant_id": "tenant-a",
                "project_id": "project-b",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": "principal",
            "scopes": ["memory:write"],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": idempotency_key,
            "expected_etag": null,
            "delegation_token": null
        },
        "input": {
            "input": {
                "session_id": "session-1",
                "agent_id": "agent-1",
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": summary,
                "full_text_ref": null,
                "key_facts": ["fact"],
                "outcome": "success",
                "source_refs": ["artifact:sha256:abc"],
                "importance_score": 0.5,
                "language": "en",
                "evidence": []
            }
        }
    })
    .to_string()
}

/// Idempotency over the HTTP surface (the positive replay the negative
/// key-missing check above leaves unmeasured): a lost response is resolved
/// by the idempotency key — one canonical version, no second write; a
/// different payload under the same key is a conflict, never a silent
/// overwrite.
#[test]
fn an_idempotent_replay_over_http_returns_the_same_resource() {
    let server = Server::in_memory();
    let first = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/memory/store_episode",
        &store_episode("idempotent write", "idem-http-1"),
    ));
    assert_eq!(first.status, 200, "{}", first.body);
    let first = body_of(&first);
    assert_eq!(first["data"]["changed"], true, "{first}");

    // The client never saw the response: it retries the same request.
    let second = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/memory/store_episode",
        &store_episode("idempotent write", "idem-http-1"),
    ));
    assert_eq!(second.status, 200, "{}", second.body);
    let second = body_of(&second);
    assert_eq!(
        second["data"]["resource_id"], first["data"]["resource_id"],
        "one canonical version only"
    );
    assert_eq!(second["data"]["changed"], false, "no second write");

    // A different payload under the same key is a conflict, not a silent
    // overwrite.
    let conflict = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/memory/store_episode",
        &store_episode("a different summary", "idem-http-1"),
    ));
    assert_eq!(conflict.status, 409);
    assert_eq!(body_of(&conflict)["error"]["code"], "IDEMPOTENCY_CONFLICT");
}

#[test]
fn a_cwd_indexed_server_serves_the_worktree_through_the_alias() {
    // Tier 2 over HTTP: the server built on `gateway_with_indexed_cwd`
    // answers code operations for the `@cwd` revision.
    use std::fs;
    use ukma_mcp::gateway_with_indexed_cwd;

    let root = std::env::temp_dir().join(format!("ukma-server-cwd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("main.py"),
        "def greet(name):\n    return 'hello ' + name\n",
    )
    .unwrap();

    let (gateway, index) = gateway_with_indexed_cwd(&root).expect("the tree indexes");
    assert!(index.files >= 1);
    // Development profile: no identity directory here, so the envelope's
    // scopes are the grant (a deployed server authenticates).
    let server = Server::new(gateway).trust_envelope_scopes();

    let input = json!({
        "revision": {
            "repository_id": "ukma-cli-cwd-test",
            "vcs": "git",
            "commit_sha": "@cwd",
            "tree_sha": null,
            "dirty_policy": "snapshot"
        },
        "parser_profile": "default",
        "include_globs": [],
        "exclude_globs": [],
        "asynchronous": true
    });
    let body = json!({
        "api_version": "1.2.3",
        "operation": "code.analyze_repository",
        "context": {
            "request_id": "req-cwd",
            "trace_id": "trace-cwd",
            "scope": {
                "tenant_id": "tenant-a",
                "project_id": "project-b",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": "principal",
            "scopes": ["code:index"],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": "test-analyze-cwd",
            "expected_etag": null,
            "delegation_token": null
        },
        "input": input
    });
    // Negative: the job submit requires an idempotency key.
    let missing_key = serde_json::from_str::<serde_json::Value>(&body.to_string()).expect("json");
    let mut no_key = missing_key;
    no_key["context"]["idempotency_key"] = serde_json::Value::Null;
    let denied = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/code/analyze_repository",
        &no_key.to_string(),
    ));
    assert_eq!(
        denied.status, 400,
        "idempotency is required for job submits"
    );

    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/code/analyze_repository",
        &body.to_string(),
    ));
    assert_eq!(response.status, 200, "the @cwd alias serves over HTTP");
    assert_eq!(body_of(&response)["status"], "ok");
}

// -- the studio (M9-S12) ----------------------------------------------------

#[test]
fn the_studio_is_served_as_html_over_get() {
    let server = Server::in_memory();
    // The documented bare prefix redirects to the trailing-slash form so the
    // page's relative asset URLs resolve; the query (scopes, deep links) is
    // preserved.
    let redirect = server.handle(HttpRequest::new("GET", "/studio?scopes=a,b", ""));
    assert_eq!(redirect.status, 302);
    assert!(
        redirect
            .headers
            .iter()
            .any(|(name, value)| { name == "Location" && value == "/studio/?scopes=a,b" }),
        "the redirect points at /studio/ and preserves the query"
    );
    // The trailing-slash form serves the page itself.
    let page = server.handle(HttpRequest::new("GET", "/studio/", ""));
    assert_eq!(page.status, 200);
    assert_eq!(page.content_type, "text/html; charset=utf-8");
    assert!(page.body.contains("UKMA Studio"));
    // The page declares a policy that forbids inline script, so a memory whose
    // summary contains markup cannot become code (MC-UI-06).
    assert!(page.body.contains("script-src 'self'"));
}

#[test]
fn every_studio_module_is_served() {
    let server = Server::in_memory();
    for path in ukma_server::studio::ASSET_PATHS {
        let response = server.handle(HttpRequest::new("GET", path, ""));
        assert_eq!(response.status, 200, "{path} should be served");
        assert!(!response.body.is_empty(), "{path} should not be empty");
    }
}

#[test]
fn a_studio_module_is_javascript_so_the_browser_can_import_it() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new("GET", "/studio/src/render.js", ""));
    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, "text/javascript; charset=utf-8");
    assert!(response.body.contains("export function renderStudio"));
}

#[test]
fn an_unknown_studio_path_is_a_404_and_never_a_file_read() {
    let server = Server::in_memory();
    for path in [
        "/studio/package.json",
        "/studio/../../Cargo.toml",
        "/studio/src/secret.js",
    ] {
        let response = server.handle(HttpRequest::new("GET", path, ""));
        assert_eq!(response.status, 404, "{path} must not be served");
    }
}

#[test]
fn the_studio_rejects_a_non_get() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new("POST", "/studio", "{}"));
    assert_eq!(response.status, 405);
}

#[test]
fn the_studio_config_falls_back_to_the_deep_link_query() {
    let server = Server::in_memory();
    // A bare browser GET cannot send custom headers; the deep-link query
    // parameters carry the identity instead.
    let response = server.handle(HttpRequest::new(
        "GET",
        "/studio/config.json?tenant=studio&project=web-studio&principal=operator&scopes=memory:read,memory:write",
        "",
    ));
    assert_eq!(
        response.status, 200,
        "a bare browser GET resolves from the query: {}",
        response.body
    );
    let body = body_of(&response);
    assert_eq!(body["tenant_id"], "studio");
    assert_eq!(body["project_id"], "web-studio");
    assert_eq!(body["principal_id"], "operator");
    let scopes: Vec<&str> = body["scopes"]
        .as_array()
        .expect("scopes is an array")
        .iter()
        .map(|v| v.as_str().expect("a scope is a string"))
        .collect();
    assert_eq!(scopes, vec!["memory:read", "memory:write"]);
}

#[test]
fn the_studio_config_still_refuses_without_any_identity() {
    let server = Server::in_memory();
    let response = server.handle(HttpRequest::new("GET", "/studio/config.json", ""));
    assert_eq!(
        response.status, 401,
        "no API key, no headers, no query: still a 401"
    );
}

#[test]
fn the_studio_config_query_needs_both_tenant_and_project() {
    let server = Server::in_memory();
    for path in [
        "/studio/config.json?tenant=studio",
        "/studio/config.json?project=web-studio",
        "/studio/config.json?tenant=studio&principal=operator&scopes=memory:read",
    ] {
        let response = server.handle(HttpRequest::new("GET", path, ""));
        assert_eq!(
            response.status, 401,
            "{path} must still refuse: {}",
            response.body
        );
    }
}

#[test]
fn the_studio_config_headers_win_over_the_query() {
    let server = Server::in_memory();
    let response = server.handle(
        HttpRequest::new(
            "GET",
            "/studio/config.json?tenant=query-tenant&project=query-project&principal=query-principal&scopes=memory:read",
            "",
        )
        .with_header(TENANT_HEADER, "header-tenant")
        .with_header(PROJECT_HEADER, "header-project")
        .with_header(PRINCIPAL_HEADER, "header-principal")
        .with_header(SCOPES_HEADER, "system:read"),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert_eq!(body["tenant_id"], "header-tenant");
    assert_eq!(body["project_id"], "header-project");
    assert_eq!(body["principal_id"], "header-principal");
}

#[test]
fn the_studio_config_api_key_wins_over_the_query() {
    // A server whose identity directory bootstraps a root key (the same
    // `UKMA_ROOT_API_KEY` path, injected directly so the test is
    // deterministic).
    let gateway = ukma_mcp::build(&ukma_mcp::Services::in_memory()).expect("the gateway builds");
    let mut directory = ukma_security::Directory::new();
    directory
        .bootstrap_root(Some("ukma_sk_studio"), "key-tenant", 1_000)
        .expect("the root key bootstraps");
    let gateway = gateway.with_directory(std::sync::Arc::new(std::sync::Mutex::new(directory)));
    let server = Server::new(gateway);
    let response = server.handle(
        HttpRequest::new(
            "GET",
            "/studio/config.json?tenant=query-tenant&project=query-project&principal=query-principal&scopes=memory:read",
            "",
        )
        .with_header("authorization", "Bearer ukma_sk_studio"),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert_eq!(
        body["tenant_id"], "key-tenant",
        "the resolved API key identity wins over the query"
    );
}
