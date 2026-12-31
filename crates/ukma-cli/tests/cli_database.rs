//! The Database Intelligence surface over the CLI (L5, DBAPI-01..06).
//!
//! The CLI reaches the six database operations through two doors — `call
//! <operation>` and `--run-tool <tool>` — both resolved against the same
//! registry manifest. These tests pin all three layers the CLI adds on top of
//! the gateway:
//!
//! 1. **resolution**: every one of the six operations resolves under both its
//!    MCP tool name (`ukma_database_connect_v1`) and its canonical op id
//!    (`database.connect`), and `tools database` lists all six;
//! 2. **dispatch**: `call` and `--run-tool` execute the full read path
//!    (connections → profile → query → generate) against a live connection
//!    registered through the gateway;
//! 3. **the mutating ops work**: `connect` / `disconnect` are
//!    `idempotency: required` on the registry, and the CLI mints a
//!    deterministic key per operation (`cli-<operation>`) — the full six-op
//!    surface is usable from the command line, key handling included.

use std::sync::Arc;

use serde_json::json;
use ukma_adapter_dbclient::SqliteClient;
use ukma_cli::{parse, run, CliError};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::{build, Gateway, Services};

/// The six operations, both naming forms each.
const TOOLS: [(&str, &str); 6] = [
    ("ukma_database_connect_v1", "database.connect"),
    ("ukma_database_disconnect_v1", "database.disconnect"),
    ("ukma_database_connections_v1", "database.connections"),
    ("ukma_database_profile_v1", "database.profile"),
    ("ukma_database_query_v1", "database.query"),
    ("ukma_database_generate_v1", "database.generate"),
];

fn parse_line(line: &str) -> ukma_cli::Parsed {
    let owned: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    parse(&owned).expect("the command line parses")
}

/// Parse a command line whose JSON argument contains spaces: the tokens are
/// handed over as they would arrive from a real shell (one quoted argument),
/// not split on whitespace.
fn parse_tokens(tokens: &[&str]) -> ukma_cli::Parsed {
    let owned: Vec<String> = tokens.iter().map(|token| token.to_string()).collect();
    parse(&owned).expect("the command line parses")
}

/// Seed a SQLite file with one table; returns its path.
fn seeded_database(name: &str) -> String {
    let path =
        std::env::temp_dir().join(format!("ukma-db-cli-{}-{name}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let connection = rusqlite::Connection::open(&path).expect("created");
        connection
            .execute_batch(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL); \
                 INSERT INTO users (email) VALUES ('ada@example.com');",
            )
            .expect("seeded");
    }
    path.to_string_lossy().to_string()
}

/// A gateway with the sqlite driver, and one connection already registered
/// under the CLI's default scope — the same scope `Options::context` uses.
fn gateway_with_connection(endpoint: &str) -> Gateway {
    let services = Services::in_memory().with_db_driver(Arc::new(SqliteClient));
    // Local-trusted profile: the CLI channel already authenticated the caller,
    // so the envelope's scopes are granted (the gateway default denies).
    let gateway =
        ukma_mcp::gateway::local_trusted(build(&services).expect("the dev gateway builds"));
    let context = RequestContext {
        request_id: "seed-connect".into(),
        trace_id: "trace-seed".into(),
        scope: ScopeRef {
            tenant_id: "tenant-dev".into(),
            project_id: "project-dev".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "principal-dev".into(),
        scopes: vec![
            database_intelligence::service::SCOPE_CONNECT.to_string(),
            database_intelligence::service::SCOPE_READ.to_string(),
            database_intelligence::service::SCOPE_QUERY.to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        // The registry declares connect idempotency-required; the seed goes
        // through the gateway like any client, key included.
        idempotency_key: Some("seed-main".into()),
        expected_etag: None,
        delegation_token: None,
    };
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: "database.connect".into(),
        context,
        input: json!({
            "connection_id": "main",
            "engine": "sqlite",
            "endpoint": endpoint,
            "database": "",
        }),
    });
    assert!(
        response.error.is_none(),
        "the seed connection must register: {:?}",
        response.error
    );
    gateway
}

#[test]
fn every_tool_resolves_under_both_its_name_and_its_op_id() {
    for (tool, operation) in TOOLS {
        assert_eq!(
            ukma_cli::resolve_tool(tool).as_deref(),
            Some(operation),
            "{tool} must resolve to {operation}"
        );
        assert_eq!(
            ukma_cli::resolve_tool(operation).as_deref(),
            Some(operation),
            "{operation} must resolve to itself"
        );
    }
    assert!(ukma_cli::resolve_tool("ukma_database_nope_v1").is_none());
}

#[test]
fn the_tools_listing_shows_all_six_database_tools() {
    let gateway = ukma_mcp::default_gateway();
    let out = run(&gateway, &parse_line("tools database"), None).expect("tools runs");
    for (_, operation) in TOOLS {
        assert!(out.contains(operation), "missing {operation} in:\n{out}");
    }
}

#[test]
fn call_runs_the_full_read_path_over_a_live_connection() {
    let endpoint = seeded_database("call");
    let gateway = gateway_with_connection(&endpoint);

    // DBAPI-03 over the CLI.
    let listed =
        run(&gateway, &parse_line("call database.connections {}"), None).expect("connections runs");
    assert!(listed.contains("\"connection_id\": \"main\""), "{listed}");

    // DBAPI-04 over the CLI.
    let profile = run(
        &gateway,
        &parse_line(r#"call database.profile {"connection_id":"main","refresh":false}"#),
        None,
    )
    .expect("profile runs");
    assert!(profile.contains("\"users\""), "{profile}");

    // DBAPI-05 over the CLI — the question contains spaces, so the JSON
    // argument goes over as one shell-quoted token.
    let query = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.query",
            r#"{"connection_id":"main","query":"show user emails"}"#,
        ]),
        None,
    )
    .expect("query runs");
    assert!(query.contains("ada@example.com"), "{query}");

    // DBAPI-06 over the CLI (the question contains spaces: one token).
    let generated = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.generate",
            r#"{"connection_id":"main","query":"list users"}"#,
        ]),
        None,
    )
    .expect("generate runs");
    assert!(generated.contains("rule-based/1"), "{generated}");

    let _ = std::fs::remove_file(&endpoint);
}

#[test]
fn run_tool_dispatches_the_database_ops_under_their_mcp_names() {
    let endpoint = seeded_database("run-tool");
    let gateway = gateway_with_connection(&endpoint);

    // The `--run-tool` door answers by MCP tool name, not op id.
    let output = run(
        &gateway,
        &parse_line(r#"--run-tool ukma_database_profile_v1 --tool-args {"connection_id":"main"}"#),
        None,
    )
    .expect("run-tool runs");
    assert!(output.contains("\"users\""), "{output}");

    let output = run(
        &gateway,
        &parse_line(r#"--run-tool ukma_database_connections_v1 --tool-args {}"#),
        None,
    )
    .expect("run-tool runs");
    assert!(output.contains("\"main\""), "{output}");

    let _ = std::fs::remove_file(&endpoint);
}

#[test]
fn the_mutating_ops_succeed_with_the_cli_derived_idempotency_key() {
    // The registry declares connect/disconnect idempotency-required, and the
    // CLI mints a unique key per call, so the full six-op surface is usable
    // from the command line: connect succeeds, and re-connecting the same
    // connection id is a state-based no-op (`created: false`), never a new
    // effect.
    let gateway = ukma_mcp::default_gateway();
    let connected = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.connect",
            r#"{"connection_id":"cli-x","engine":"sqlite","endpoint":":memory:"}"#,
        ]),
        None,
    )
    .expect("connect runs with the derived key");
    assert!(connected.contains("\"created\": true"), "{connected}");

    let replay = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.connect",
            r#"{"connection_id":"cli-x","engine":"sqlite","endpoint":":memory:"}"#,
        ]),
        None,
    )
    .expect("the replay returns the stored result");
    assert!(replay.contains("\"created\": false"), "{replay}");

    // DBAPI-02 over the CLI.
    let ack = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.disconnect",
            r#"{"connection_id":"cli-x"}"#,
        ]),
        None,
    )
    .expect("disconnect runs");
    assert!(ack.contains("\"connection_id\": \"cli-x\""), "{ack}");
}

#[test]
fn an_unknown_connection_through_the_cli_is_a_named_not_found() {
    let gateway = ukma_mcp::default_gateway();
    let error = run(
        &gateway,
        &parse_tokens(&[
            "call",
            "database.profile",
            r#"{"connection_id":"ghost","refresh":false}"#,
        ]),
        None,
    )
    .expect_err("a ghost connection is refused");
    match error {
        CliError::Api { code, message } => {
            assert_eq!(code, "NOT_FOUND");
            assert!(
                message.contains("ghost"),
                "the refusal must name the missing connection: {message}"
            );
        }
        other => panic!("expected an API refusal, got {other:?}"),
    }
}
