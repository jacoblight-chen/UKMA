//! Database Intelligence surface E2E (DBAPI-01..06).
//!
//! The full public path: register a connection through the gateway, build the
//! profile by introspecting a real (SQLite) database, plan and execute a
//! query against the profile, generate grounded content — every hop through
//! the registry-driven dispatch, nothing reaching into the service directly.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_domain_stores::SqliteClient;
use ukma_integration::{ctx, env_with_services};
use ukma_mcp::Services;

/// Seed a SQLite file with one table and two rows; returns its path.
fn seeded_database(name: &str) -> String {
    let path = std::env::temp_dir().join(format!(
        "ukma-db-surface-{}-{name}.sqlite",
        std::process::id()
    ));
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

fn env() -> ukma_integration::Env {
    let services = Services::in_memory().with_db_driver(Arc::new(SqliteClient));
    env_with_services(services)
}

#[test]
fn the_full_database_surface_runs_end_to_end() {
    let endpoint = seeded_database("happy");
    let env = env();
    let context = ctx();

    // DBAPI-01: register the connection dynamically.
    let connected = env.ok(
        "database.connect",
        &context,
        json!({
            "connection_id": "main",
            "engine": "sqlite",
            "endpoint": endpoint,
            "database": "",
        }),
    );
    assert_eq!(connected["created"], json!(true));
    assert_eq!(connected["connection"]["engine"], json!("sqlite"));

    // DBAPI-03: the connection is listed in scope.
    let listed = env.ok("database.connections", &context, json!({}));
    let connections = listed["connections"].as_array().expect("connections");
    assert!(
        connections
            .iter()
            .any(|view| view["connection_id"] == json!("main")),
        "{connections:?}"
    );

    // DBAPI-04: the profile is built by introspecting the live schema.
    let profile = env.ok(
        "database.profile",
        &context,
        json!({"connection_id": "main", "refresh": false}),
    );
    let tables = profile["tables"].as_array().expect("tables");
    assert!(
        tables.iter().any(|table| table["name"] == json!("users")),
        "{tables:?}"
    );

    // DBAPI-05: the question is planned against the profile and executed.
    let execution = env.ok(
        "database.query",
        &context,
        json!({"connection_id": "main", "query": "show user emails", "max_rows": 10}),
    );
    assert_eq!(execution["plan"]["strategy"], json!("profile_match"));
    assert_eq!(execution["plan"]["row_limit"], json!(10));
    let rows = execution["result"]["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter().any(|row| {
            row.as_array()
                .into_iter()
                .flat_map(|cells| cells.iter())
                .any(|cell| cell == &json!("ada@example.com"))
        }),
        "{rows:?}"
    );

    // DBAPI-06: the content is grounded in exactly those rows.
    let generated = env.ok(
        "database.generate",
        &context,
        json!({
            "connection_id": "main",
            "query": "list the users",
            "instruction": "be brief",
        }),
    );
    assert_eq!(generated["generator"], json!("rule-based/1"));
    let content = generated["content"].as_str().expect("content");
    assert!(content.contains("ada@example.com"), "{content}");
    assert!(content.contains("be brief"), "{content}");

    // DBAPI-02: disconnect drops the connection and its profile.
    let ack = env.ok(
        "database.disconnect",
        &context,
        json!({"connection_id": "main"}),
    );
    assert_eq!(ack["profile_dropped"], json!(true));
    assert_eq!(
        env.error(
            "database.profile",
            &context,
            json!({"connection_id": "main", "refresh": false})
        ),
        "NOT_FOUND"
    );
    let _ = std::fs::remove_file(&endpoint);
}

#[test]
fn the_surface_refuses_unknown_connections_and_engines() {
    let env = env();
    let context = ctx();
    assert_eq!(
        env.error(
            "database.query",
            &context,
            json!({"connection_id": "ghost", "query": "users"}),
        ),
        "NOT_FOUND"
    );
    assert_eq!(
        env.error(
            "database.connect",
            &context,
            json!({
                "connection_id": "x",
                "engine": "oracle",
                "endpoint": "db.internal:1521",
            }),
        ),
        "INVALID_ARGUMENT"
    );
}

#[test]
fn a_passthrough_statement_is_validated_against_the_profile() {
    let endpoint = seeded_database("passthrough");
    let env = env();
    let context = ctx();
    env.ok(
        "database.connect",
        &context,
        json!({"connection_id": "main", "engine": "sqlite", "endpoint": endpoint}),
    );
    env.ok(
        "database.profile",
        &context,
        json!({"connection_id": "main", "refresh": false}),
    );
    let execution: Value = env.ok(
        "database.query",
        &context,
        json!({
            "connection_id": "main",
            "query": "SELECT id, email FROM users WHERE id = 1",
            "max_rows": 5,
        }),
    );
    assert_eq!(execution["plan"]["strategy"], json!("passthrough"));
    // The ceiling LIMIT is appended, never silently dropped — and it is
    // `max_rows + 1` by contract (the planner fetches one row beyond the
    // ceiling so truncation is an observed fact, not a guess; see the
    // planner's stated contract and the driver store's truncation reporting).
    assert!(
        execution["plan"]["sql"]
            .as_str()
            .expect("sql")
            .contains("LIMIT 6"),
        "{execution:?}"
    );
    // A table outside the profile is a named refusal, not a guess.
    assert_eq!(
        env.error(
            "database.query",
            &context,
            json!({"connection_id": "main", "query": "SELECT * FROM secrets"}),
        ),
        "INVALID_ARGUMENT"
    );
    let _ = std::fs::remove_file(&endpoint);
}
