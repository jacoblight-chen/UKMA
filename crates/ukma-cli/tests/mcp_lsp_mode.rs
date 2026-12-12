//! End-to-end tests for the `--mcp` / `--lsp` serve modes: the real `ukma`
//! binary, driven through a real stdio session. The in-process tests
//! (`cli.rs`, the `ukma-mcp` unit tests) cover the session and the command
//! surface; these cover the binary's wiring of the flags into the stdio
//! loops. The embedded-HTTP degradation is exercised implicitly: a busy
//! derived port degrades to stdio-only, and the assertions here do not
//! depend on it.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// Spawn `ukma` with the named serve-mode arguments, feed the JSON-RPC
/// lines, close stdin (EOF ends the session and the process exits) and
/// collect the output.
fn serve(args: &[&str], lines: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ukma"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the ukma binary spawns");
    let mut stdin = child.stdin.take().expect("a piped stdin");
    for line in lines {
        stdin.write_all(line.as_bytes()).expect("writes the line");
        stdin.write_all(b"\n").expect("writes the newline");
    }
    drop(stdin);
    child.wait_with_output().expect("the session ends on EOF")
}

/// The stdout lines are one JSON-RPC response per request line (the
/// `exit` notification carries no response).
fn stdout_lines(output: &Output) -> Vec<serde_json::Value> {
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("not a JSON-RPC line: `{line}`: {e}"))
        })
        .collect()
}

/// `ukma --mcp`: the binary serves the MCP stdio protocol — initialize,
/// the full tool projection, and a tool call through the gateway.
#[test]
fn the_mcp_mode_serves_initialize_tools_and_a_call() {
    let output = serve(
        &["--mcp"],
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ukma_system_capabilities_v1","arguments":null}}"#,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = stdout_lines(&output);
    assert_eq!(lines.len(), 3, "one response per request line");
    assert_eq!(lines[0]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "1.2.3");
    let tools = lines[1]["result"]["tools"].as_array().expect("a tool list");
    assert_eq!(
        tools.len(),
        ukma_contracts::generated::OPERATIONS.len(),
        "every registered operation is a tool"
    );
    let text = lines[2]["result"]["content"][0]["text"]
        .as_str()
        .expect("an envelope text");
    assert!(text.contains("capabilities"), "{text}");
    let compact = text.replace(char::is_whitespace, "");
    assert!(
        compact.contains("\"api_version\":\"1.2.3\""),
        "the served envelope carries the pinned version"
    );
}

/// `ukma --mcp --profile core`: the flag selects the surface profile in
/// the served session (8 tools, a graph tool hidden).
#[test]
fn the_mcp_mode_with_profile_core_exposes_the_core_tools_only() {
    let output = serve(
        &["--mcp", "--profile", "core"],
        &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = stdout_lines(&output);
    let tools = lines[0]["result"]["tools"].as_array().expect("a tool list");
    assert_eq!(tools.len(), 8, "core exposes the 8 search/context tools");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name"))
        .collect();
    assert!(names.contains(&"ukma_code_find_symbols_v1"), "{names:?}");
    assert!(
        !names.contains(&"ukma_code_index_files_v1"),
        "a graph tool is hidden from the core profile: {names:?}"
    );
}

/// `ukma --lsp`: the binary serves the LSP stdio protocol — initialize,
/// a custom request through the gateway, `shutdown` (later requests are
/// rejected), and `exit`.
#[test]
fn the_lsp_mode_serves_initialize_a_custom_request_and_shutdown() {
    let output = serve(
        &["--lsp"],
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"ukma/system.metrics","params":{"input":{}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"ukma/system.metrics","params":{"input":{}}}"#,
            r#"{"jsonrpc":"2.0","method":"exit"}"#,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = stdout_lines(&output);
    assert_eq!(lines.len(), 4, "the exit notification carries no response");
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], "1.2.3");
    assert_eq!(lines[1]["result"]["status"], "ok");
    assert_eq!(lines[2]["result"], serde_json::json!({}));
    assert_eq!(lines[3]["error"]["code"], -32600);
}
