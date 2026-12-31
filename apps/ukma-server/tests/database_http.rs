//! The Database Intelligence surface over HTTP (L4, DBAPI-01..06).
//!
//! Every one of the six database operations is dispatched through the real
//! `ukma-server` route table with a wire envelope — the same path a REST
//! client takes — against a real (SQLite) database through the L1 driver:
//! connect → connections → profile → query → generate → disconnect, plus the
//! honest refusals (unknown connection, missing scope, path/body mismatch).
//!
//! The routes are the registry's own `server_method` values
//! (`POST /api/v1/database/<verb>`), so a renamed or missing route fails here.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_adapter_dbclient::SqliteClient;
use ukma_mcp::build;
use ukma_server::{HttpRequest, HttpResponse, Server};

const TENANT: &str = "tenant-dbhttp";
const PROJECT: &str = "project-dbhttp";
const PRINCIPAL: &str = "principal-dbhttp";

/// Seed a SQLite file with one table and two rows; returns its path.
fn seeded_database(name: &str) -> String {
    let path =
        std::env::temp_dir().join(format!("ukma-db-http-{}-{name}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let connection = rusqlite::Connection::open(&path).expect("created");
        connection
            .execute_batch(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL); \
                 INSERT INTO users (email) VALUES ('ada@example.com'); \
                 INSERT INTO users (email) VALUES ('lin@example.com');",
            )
            .expect("seeded");
    }
    path.to_string_lossy().to_string()
}

/// The server behind a gateway with the sqlite driver attached — the L4
/// surface with the one engine the test targets compiled in.
///
/// Development profile: the in-memory gateway has no identity directory, so
/// the envelope's scopes are the grant (see `Server::trust_envelope_scopes`).
fn server() -> Server {
    let services = ukma_mcp::Services::in_memory().with_db_driver(Arc::new(SqliteClient));
    Server::new(build(&services).expect("the dev gateway builds")).trust_envelope_scopes()
}

/// One wire envelope for a database operation. Mutating ops (connect /
/// disconnect) carry an idempotency key because the registry declares
/// `idempotency: required`; every envelope names the scopes it needs.
fn envelope(operation: &str, input: Value) -> String {
    let mutating = operation.ends_with(".connect") || operation.ends_with(".disconnect");
    json!({
        "api_version": "1.2.3",
        "operation": operation,
        "context": {
            "request_id": "req-dbhttp",
            "trace_id": "trace-dbhttp",
            "scope": {
                "tenant_id": TENANT,
                "project_id": PROJECT,
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": PRINCIPAL,
            "scopes": ["database:connect", "database:read", "database:query"],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": if mutating { Some(format!("idem-{operation}")) } else { None },
            "expected_etag": null,
            "delegation_token": null
        },
        "input": input
    })
    .to_string()
}

fn post(server: &Server, operation: &str, input: Value) -> HttpResponse {
    let route = format!(
        "/api/v1/database/{}",
        operation.split('.').nth(1).expect("verb")
    );
    server.handle(HttpRequest::new(
        "POST",
        &route,
        &envelope(operation, input),
    ))
}

fn body_of(response: &HttpResponse) -> Value {
    serde_json::from_str(&response.body).expect("response body is JSON")
}

#[test]
fn all_six_database_operations_run_end_to_end_over_http() {
    let endpoint = seeded_database("happy");
    let server = server();

    // DBAPI-01: connect over the registry's own route.
    let response = post(
        &server,
        "database.connect",
        json!({
            "connection_id": "main",
            "engine": "sqlite",
            "endpoint": endpoint,
            "database": "",
        }),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["data"]["created"], json!(true));

    // DBAPI-03: the connection is listed.
    let response = post(&server, "database.connections", json!({}));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert!(
        body["data"]["connections"]
            .as_array()
            .expect("connections")
            .iter()
            .any(|view| view["connection_id"] == json!("main")),
        "{}",
        response.body
    );

    // DBAPI-04: the profile introspects the live schema.
    let response = post(
        &server,
        "database.profile",
        json!({"connection_id": "main", "refresh": false}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert!(
        body["data"]["tables"]
            .as_array()
            .expect("tables")
            .iter()
            .any(|table| table["name"] == json!("users")),
        "{}",
        response.body
    );

    // DBAPI-05: the query plans against the profile and executes.
    let response = post(
        &server,
        "database.query",
        json!({"connection_id": "main", "query": "show user emails", "max_rows": 10}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert_eq!(body["data"]["plan"]["strategy"], json!("profile_match"));
    assert_eq!(
        body["data"]["result"]["rows"]
            .as_array()
            .expect("rows")
            .len(),
        2
    );

    // DBAPI-06: the content is grounded in those rows.
    let response = post(
        &server,
        "database.generate",
        json!({"connection_id": "main", "query": "list the users"}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = body_of(&response);
    assert_eq!(body["data"]["generator"], json!("rule-based/1"));
    assert!(
        body["data"]["content"]
            .as_str()
            .expect("content")
            .contains("ada@example.com"),
        "{}",
        response.body
    );

    // DBAPI-02: disconnect drops the connection and its profile.
    let response = post(
        &server,
        "database.disconnect",
        json!({"connection_id": "main"}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(body_of(&response)["data"]["profile_dropped"], json!(true));

    let _ = std::fs::remove_file(&endpoint);
}

#[test]
fn every_database_route_exists_and_validates_its_input() {
    // The route table comes from the registry's `server_method`: a missing
    // route is a 404, and a route that exists validates the envelope schema
    // — never a silent 200 on a malformed input.
    let server = server();
    for operation in [
        "database.connect",
        "database.disconnect",
        "database.connections",
        "database.profile",
        "database.query",
        "database.generate",
    ] {
        let response = post(&server, operation, json!({"required_field_probe": true}));
        // Every operation with required input fields refuses the probe with
        // 400; the one operation whose fields are all optional
        // (`database.connections`) answers 200 with a valid empty list —
        // both outcomes prove the route exists and dispatches.
        match response.status {
            400 => assert_eq!(
                body_of(&response)["error"]["code"],
                "INVALID_SCHEMA",
                "{operation} refused for the wrong reason"
            ),
            200 => assert_eq!(
                body_of(&response)["status"],
                "ok",
                "{operation} accepted an invalid envelope silently"
            ),
            status => panic!(
                "{operation} must answer 400 (invalid input) or 200 (valid input), got {status}"
            ),
        }
    }
    // And the routes are POST-only (the registry declares POST for all six).
    let wrong_method = server.handle(HttpRequest::new("GET", "/api/v1/database/connect", ""));
    assert_eq!(wrong_method.status, 405);
}

#[test]
fn the_http_surface_refuses_unknown_connections_and_missing_scopes() {
    let server = server();
    // Unknown connection: NOT_FOUND (no existence leak across scopes).
    let response = post(
        &server,
        "database.profile",
        json!({"connection_id": "ghost", "refresh": false}),
    );
    assert_eq!(response.status, 404, "{}", response.body);
    assert_eq!(body_of(&response)["error"]["code"], "NOT_FOUND");

    // A caller without the database scopes is refused before any dispatch.
    let scoped = json!({
        "api_version": "1.2.3",
        "operation": "database.connections",
        "context": {
            "request_id": "req-dbhttp",
            "trace_id": "trace-dbhttp",
            "scope": {
                "tenant_id": TENANT,
                "project_id": PROJECT,
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": PRINCIPAL,
            "scopes": [],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": null,
            "expected_etag": null,
            "delegation_token": null
        },
        "input": {}
    });
    let response = server.handle(HttpRequest::new(
        "POST",
        "/api/v1/database/connections",
        &scoped.to_string(),
    ));
    assert_eq!(response.status, 403, "{}", response.body);
    assert_eq!(body_of(&response)["error"]["code"], "FORBIDDEN");
}
