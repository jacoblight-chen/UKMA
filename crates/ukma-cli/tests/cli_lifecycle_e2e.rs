//! End-to-end CLI lifecycle across commands on one shared gateway.
//!
//! `cli.rs` proves each command in isolation (each against a fresh gateway);
//! this suite drives one session timeline — health → capabilities → write →
//! replay → conflict → search → describe → scoped refusal — through a **single
//! gateway**, so state and the idempotency table carry across commands exactly
//! as they do for a real shell session:
//!
//! ```text
//! health ─► capabilities ─► call remember ─► call remember (replay: same ref)
//!     │                                        │
//!     │        call remember (same key, new content: IDEMPOTENCY_CONFLICT)
//!     ├─► call search (the read path answers)
//!     ├─► describe (the registry describes the operation just called)
//!     └─► call with a scope the operation does not require: FORBIDDEN
//! ```
//!
//! Invariants under test:
//! - One gateway, many commands: the idempotency table survives across calls.
//! - PROP-02 / idempotency: a replay returns the original resource; a
//!   different payload under the same key is a conflict, never a silent
//!   overwrite.
//! - The CLI surfaces the closed error set as typed `CliError::Api` values
//!   with stable exit codes.

use ukma_cli::{exit_code, run, CliError, Parsed};
use ukma_contracts::generated::OPERATIONS;
use ukma_mcp::{default_gateway, Gateway};

fn parse(line: &str) -> Parsed {
    ukma_cli::parse(
        &line
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>(),
    )
    .expect("the command line parses")
}

fn run_on(gateway: &Gateway, line: &str) -> Result<String, CliError> {
    run(gateway, &parse(line), None)
}

// (the command line is whitespace-split, so the JSON body carries no spaces —
// the same constraint a real shell imposes without quoting)
const REMEMBER_BODY: &str =
    r#"{"content":"the-parser-runs-on-rust","kind":"semantic","confidence":0.9}"#;

#[test]
fn full_cli_session_lifecycle_on_one_gateway() {
    let gateway = default_gateway();

    // --- health: the registry describes itself -----------------------------
    let health = run_on(&gateway, "health").expect("health");
    assert!(health.contains("\"spec_version\":\"1.6.0\""), "{health}");
    assert!(health.contains(&format!("\"operations\":{}", OPERATIONS.len())));

    // --- capabilities: the domain/system split -----------------------------
    let capabilities = run_on(&gateway, "capabilities").expect("capabilities");
    assert!(
        capabilities.contains("\"status\": \"ok\""),
        "{capabilities}"
    );

    // --- write: a semantic record is stored --------------------------------
    let stored = run_on(&gateway, &format!("call memory.remember {REMEMBER_BODY}"))
        .expect("remember succeeds");
    assert!(stored.contains("\"status\": \"ok\""), "{stored}");
    let body: serde_json::Value =
        serde_json::from_str(&extract_json(&stored)).expect("the call output is JSON");
    assert_eq!(body["status"], "ok");
    let memory_ref = body["data"]["memory_ref"]
        .as_str()
        .expect("memory ref")
        .to_string();
    assert!(
        memory_ref.starts_with("mem:tenant-dev:project-dev:"),
        "{memory_ref}"
    );

    // --- replay: the same content under the stable CLI key is one record ---
    let replay = run_on(&gateway, &format!("call memory.remember {REMEMBER_BODY}"))
        .expect("the replay succeeds");
    let replay_body: serde_json::Value =
        serde_json::from_str(&extract_json(&replay)).expect("json");
    assert_eq!(
        replay_body["data"]["memory_ref"],
        memory_ref.as_str(),
        "the idempotency table survived across CLI invocations on one gateway"
    );

    // --- conflict: a different payload under the same key is refused -------
    // (the CLI command line is whitespace-split, so the JSON body carries no
    // spaces — the same constraint a real shell imposes without quoting)
    let conflict = run_on(
        &gateway,
        r#"call memory.remember {"content":"a-different-fact","kind":"semantic"}"#,
    )
    .expect_err("the same key with new content conflicts");
    match conflict {
        CliError::Api { code, .. } => assert_eq!(code, "IDEMPOTENCY_CONFLICT"),
        other => panic!("unexpected {other:?}"),
    }

    // --- read: the search path answers on the same gateway -----------------
    let searched = run_on(&gateway, r#"call memory.search {"query":{"query":"parser","kinds":[],"max_results":10,"detail":"summary","max_tokens":1000,"namespaces":[],"plan":false}}"#)
        .expect("search succeeds");
    assert!(searched.contains("\"status\": \"ok\""), "{searched}");

    // --- describe: the registry describes the operation just called --------
    let described = run_on(&gateway, "describe memory.remember").expect("describe");
    assert!(described.contains("memory.remember"), "{described}");
    assert!(described.contains("memory:write"), "{described}");

    // --- tools: the domain filter is the registry projection ---------------
    let tools = run_on(&gateway, "tools --domain memory").expect("tools");
    assert!(tools.contains("ukma_memory_remember_v1"), "{tools}");

    // --- scoped refusal: a scope the operation does not require is refused --
    let refused = run_on(
        &gateway,
        r#"call memory.store_episode --scope memory:read {"input":{"session_id":"s","agent_id":"a","agent_depth":0,"episode_type":"conversation_turn","summary":"x","key_facts":[],"outcome":"success","source_refs":[],"importance_score":0.4,"language":"en","evidence":[]}}"#,
    )
    .expect_err("the write scope is not held");
    match refused {
        CliError::Api { code, .. } => assert_eq!(code, "FORBIDDEN"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn cli_lifecycle_exit_codes_are_stable_across_the_session() {
    let gateway = default_gateway();

    // A usage error exits 2 and never touches the gateway.
    let usage = run_on(&gateway, "call memory.search not-json").unwrap_err();
    assert!(matches!(usage, CliError::BadJson(_)));
    assert_eq!(exit_code(&usage), 2);

    let unknown = run_on(&gateway, "call nope.nope {}").unwrap_err();
    assert!(matches!(unknown, CliError::UnknownOperation(_)));

    // An API error carries the closed-set code; the exit code is the API's.
    let api = run_on(
        &gateway,
        r#"call memory.retrieve {"memory":{"id":"nope","kind":"episodic","revision":"r"},"detail":"full","max_tokens":8}"#,
    )
    .unwrap_err();
    let api_code = match api {
        CliError::Api { code, .. } => code,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(api_code, "NOT_FOUND");
    assert_eq!(
        exit_code(&CliError::Api {
            code: api_code,
            message: String::new()
        }),
        1,
        "an API failure exits 1"
    );
}

/// The JSON envelope inside a `call` output (the CLI prints it verbatim).
fn extract_json(text: &str) -> String {
    let start = text
        .find('{')
        .unwrap_or_else(|| panic!("no JSON in `{text}`"));
    text[start..].to_string()
}
