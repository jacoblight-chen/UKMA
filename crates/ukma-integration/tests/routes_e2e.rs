//! Phase 10 S10-S01 / G-101: framework-aware routes, end to end on the real
//! gateway (ADR-079, CAPI-34).
//!
//! Unlike the `routes_golden` fixtures (which drive the domain service with a
//! fake parser), this suite goes through the public gateway: an Express-style
//! source is registered on the code service's source port, analyzed through
//! `code.analyze_repository` (real `UnifiedParser` / tree-sitter), and read
//! back through `code.list_routes`. The assertions cover the three honesty
//! outcomes a deployment can see: a literal route that resolves to its
//! handler, a computed path that never resolves, and a navigation destination.

use std::sync::Arc;

use code_intelligence::domain::SourceFile;
use code_intelligence::service::InMemorySources;
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-routes";
const PROJECT: &str = "project-routes";
const REPO: &str = "repo-routes";
const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "routes-e2e-1";

/// An Express-style module the real TypeScript grammar parses. `getUser` is a
/// real function declaration (so the literal route resolves); `buildUrl` makes
/// the second destination computed (never resolved); `router.push` is a
/// navigation destination.
const EXPRESS_SOURCE: &str = "\
const express = require('express');
const app = express();

function getUser() {
  return { id: 1 };
}

function buildUrl() {
  return '/dynamic';
}

app.get('/users/:id', getUser);
app.get(buildUrl(), getUser);
router.push('/users');
";

fn context(tenant: &str, key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-routes".into(),
        trace_id: "trace-routes".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: Some(REPO.into()),
            workspace_id: None,
            agent_id: Some("agent-routes".into()),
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

/// Build a gateway whose code service is bound to the Express source, granting
/// exactly the scopes a caller needs.
fn gateway_with(scopes: &[&str]) -> Gateway {
    let sources = Arc::new(
        InMemorySources::new()
            .with_commit(COMMIT, vec![SourceFile::new("server.js", EXPRESS_SOURCE)]),
    );
    let gateway = build(&Services::with_code_sources(sources)).expect("gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant("tester", scopes)))
}

fn gateway() -> Gateway {
    gateway_with(&["code:read", "code:index", "code:index_admin"])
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

fn analyze(gateway: &Gateway, key: &str) {
    let handle = ok(
        gateway,
        "code.analyze_repository",
        key,
        json!({
            "revision": {
                "repository_id": REPO,
                "vcs": "git",
                "commit_sha": COMMIT,
                "tree_sha": null,
                "dirty_policy": "reject"
            },
            "parser_profile": PROFILE,
            "include_globs": [],
            "exclude_globs": [],
            "asynchronous": true
        }),
    );
    assert_eq!(
        handle["stage"], "ready",
        "analysis should complete synchronously, got {handle}"
    );
}

fn list_routes(gateway: &Gateway, key: &str, url_prefix: Option<&str>) -> Vec<Value> {
    let data = ok(
        gateway,
        "code.list_routes",
        key,
        json!({
            "repository_id": REPO,
            "revision": COMMIT,
            "url_prefix": url_prefix,
            "framework": null,
            "page": { "cursor": null, "limit": 200 }
        }),
    );
    data["items"].as_array().expect("items array").to_vec()
}

fn find<'a>(items: &'a [Value], framework: &str, method: &str, url: &str) -> &'a Value {
    items
        .iter()
        .find(|item| {
            item["framework"] == framework && item["method"] == method && item["url_pattern"] == url
        })
        .unwrap_or_else(|| panic!("missing route {framework} {method} {url}"))
}

#[test]
fn e2e_express_routes_end_to_end() {
    let gateway = gateway();
    analyze(&gateway, "idem-analyze");

    let routes = list_routes(&gateway, "idem-list", None);
    assert_eq!(routes.len(), 3, "expected 3 routes, got {routes:?}");

    // A literal destination resolves to its handler.
    let literal = find(&routes, "express", "GET", "/users/:id");
    assert_eq!(literal["level"], "route_literal");
    assert_eq!(literal["resolved"], true);
    assert!(
        literal["handler_id"].is_string(),
        "resolved route names its handler"
    );

    // A computed destination is never resolved, even with a readable handler:
    // the handler may be read (and even resolve to a symbol), but the route as
    // a whole is not confirmed because the URL is not a literal.
    let computed = find(&routes, "express", "GET", "buildUrl()");
    assert_eq!(computed["level"], "route_inferred");
    assert_eq!(
        computed["resolved"], false,
        "computed route is never resolved"
    );

    // A navigation destination is recorded under the `navigation` framework.
    let nav = find(&routes, "navigation", "*", "/users");
    assert_eq!(nav["level"], "route_literal");
    assert_eq!(nav["resolved"], true);
}

#[test]
fn e2e_list_routes_url_prefix_filter() {
    let gateway = gateway();
    analyze(&gateway, "idem-analyze-prefix");

    // The computed path does not start with `/users`, so the prefix filter
    // keeps the two literal `/users` destinations only.
    let routes = list_routes(&gateway, "idem-list-prefix", Some("/users"));
    assert_eq!(routes.len(), 2, "prefix filter: got {routes:?}");
    find(&routes, "express", "GET", "/users/:id");
    find(&routes, "navigation", "*", "/users");
}

#[test]
fn e2e_list_routes_requires_the_read_scope() {
    // Granted `code:index` (so analyze would pass) but not `code:read`.
    let gateway = gateway_with(&["code:index", "code:index_admin"]);
    let response = call(
        &gateway,
        "code.list_routes",
        TENANT,
        "idem-list-noscope",
        json!({
            "repository_id": REPO,
            "revision": COMMIT,
            "url_prefix": null,
            "framework": null,
            "page": { "cursor": null, "limit": 200 }
        }),
    );
    assert_eq!(response["status"], "error", "got {response}");
    assert_eq!(
        response["error"]["code"], "FORBIDDEN",
        "missing code:read must be a named refusal, got {response}"
    );
}

#[test]
fn e2e_list_routes_unknown_revision_is_not_found() {
    let gateway = gateway();
    // Analyze `COMMIT`; query a different (never-analyzed) revision.
    analyze(&gateway, "idem-analyze-unknown");
    let other_commit = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let response = call(
        &gateway,
        "code.list_routes",
        TENANT,
        "idem-list-unknown",
        json!({
            "repository_id": REPO,
            "revision": other_commit,
            "url_prefix": null,
            "framework": null,
            "page": { "cursor": null, "limit": 200 }
        }),
    );
    assert_eq!(response["status"], "error", "got {response}");
    assert_eq!(
        response["error"]["code"], "NOT_FOUND",
        "an unanalyzed revision must be NotFound, got {response}"
    );
}
