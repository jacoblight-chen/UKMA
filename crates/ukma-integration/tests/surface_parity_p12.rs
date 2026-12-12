//! G-216 surface parity (S12-S16): the 48 operations added in Phase 12
//! are aligned on every surface — CLI (the `ukma` subcommands), HTTP
//! (the gateway route), MCP (the tool description + the schema) and LSP
//! (the `initialize` custom-request valueSet).
//!
//! The 48 are the registry additions of S01..S14 (S15 adds no ops). Each
//! op is asserted against four *distinct* surface artifacts:
//!
//!   - CLI: `ukma call <op>` / `--run-tool <op>` resolve through
//!     `ukma_cli::resolve_tool` (the CLI's own resolution path).
//!   - HTTP: the op's spec (the `OPERATIONS` table the gateway consumes)
//!     declares a well-formed `POST /api/v1/...` route (`server_method`).
//!     (Actual dispatch of every route is the server's
//!     `every_operation_is_reachable_over_http`.)
//!   - MCP: the tool is in the manifest with a well-formed name,
//!     `tool-manifest.json` carries a non-empty description, and the
//!     composed on-disk input schema file exists.
//!   - LSP: the `initialize` valueSet names the `ukma/<operation_id>`
//!     custom request.
//!
//! The four surfaces project from the single operation registry, so a
//! miss here means a surface lost its projection — the parity the Phase 12
//! closure claims.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use ukma_cli::resolve_tool;
use ukma_mcp::{manifest, LspSession};

/// The 48 operations added in Phase 12 (S01..S14), grouped by slice.
fn phase12_ops() -> &'static [&'static str] {
    &[
        // S01 — the upstream CRUD + test + import-vlm (gateway, 7).
        "gateway.upstream_create",
        "gateway.upstream_list",
        "gateway.upstream_get",
        "gateway.upstream_update",
        "gateway.upstream_delete",
        "gateway.upstream_test",
        "gateway.upstream_import_vlm",
        // S02 — the context-profile policy + overview (gateway, 5).
        "gateway.profile_upsert",
        "gateway.profile_list",
        "gateway.profile_get",
        "gateway.profile_delete",
        "gateway.overview",
        // S03 — keys + capture + logs + data purge (gateway, 6).
        "gateway.key_issue",
        "gateway.key_list",
        "gateway.key_revoke",
        "gateway.key_capture_reset",
        "gateway.logs",
        "gateway.data_purge",
        // S05 — the snapshot commit / log / versions / show (system, 4).
        "system.snapshot_commit",
        "system.snapshot_log",
        "system.snapshot_versions",
        "system.snapshot_show",
        // S06 — the snapshot diff / diff-paths / ignore (system, 3).
        "system.snapshot_diff",
        "system.snapshot_diff_paths",
        "system.snapshot_ignore_rules",
        // S07 — the snapshot restore (system, 1).
        "system.snapshot_restore",
        // S08 — the reindex pair (document + system, 2).
        "document.reindex",
        "system.reindex",
        // S09 — the content metadata (document, 3).
        "document.set_tags",
        "document.batch_set_tags",
        "document.set_attrs",
        // S10 — the FS completion (namespace, 4).
        "namespace.copy",
        "namespace.mkdir",
        "namespace.set_attrs",
        "namespace.get_attrs",
        // S11 — the skill completion (memory, 3).
        "memory.skill_find",
        "memory.skill_validate",
        "memory.skill_audit",
        // S12 — the rule search (memory, 1).
        "memory.rule_search",
        // S13 — the admin groups (system, 4).
        "system.group_create",
        "system.group_list",
        "system.group_delete",
        "system.group_members",
        // S14 — the memory templates + user freeze (system, 5).
        "system.template_list",
        "system.template_get",
        "system.template_publish",
        "system.template_delete",
        "system.user_freeze",
    ]
}

/// The repo root (the test lives in `crates/ukma-integration/tests/`).
fn repo_root() -> &'static Path {
    // `crates/ukma-integration` -> `crates` -> repo root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("manifest dir has a parent")
        .parent()
        .expect("crates dir has a parent")
}

/// The 48 are exactly 48 and unique (the Phase 12 additions, no more,
/// no less, no duplicates).
#[test]
fn the_48_phase12_ops_are_unique_and_complete() {
    let ops = phase12_ops();
    assert_eq!(ops.len(), 48, "Phase 12 adds exactly 48 operations");
    let unique: BTreeSet<&str> = ops.iter().copied().collect();
    assert_eq!(unique.len(), 48, "the 48 are unique");
}

/// The MCP surface: for every one of the 48, the tool is in the manifest
/// with a well-formed name, `tool-manifest.json` carries a non-empty
/// description, and the composed on-disk input schema file exists.
#[test]
fn mcp_surface_has_tool_description_and_schema() {
    let repo = repo_root();
    let manifest_path = repo.join("contracts/mcp/tool-manifest.json");
    let manifest_text = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|e| panic!("cannot read {manifest_path:?}: {e}"));
    let manifest: Value = serde_json::from_str(&manifest_text)
        .unwrap_or_else(|e| panic!("tool-manifest.json is not valid JSON: {e}"));
    let tools = manifest
        .get("tools")
        .and_then(Value::as_array)
        .expect("tool-manifest.json must carry a `tools` array");

    for op in phase12_ops() {
        // (a) the registry projection (the Rust manifest) has the tool.
        let tool =
            manifest::tool_for_operation(op).unwrap_or_else(|| panic!("MCP: no tool for {op}"));
        assert!(
            tool.name.starts_with("ukma_") && tool.name.ends_with("_v1"),
            "MCP: ill-formed tool name {} for {op}",
            tool.name
        );

        // (b) the JSON manifest carries a non-empty description.
        let entry = tools
            .iter()
            .find(|t| t.get("operation_id").and_then(Value::as_str) == Some(*op))
            .unwrap_or_else(|| panic!("MCP: {op} absent from tool-manifest.json"));
        let description = entry
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("MCP: {op} has no description in tool-manifest.json"));
        assert!(
            !description.trim().is_empty(),
            "MCP: empty description for {op}"
        );

        // (c) the composed on-disk input schema file exists.
        let schema_file = repo.join(format!(
            "contracts/mcp/tools/{}.input.schema.json",
            tool.name
        ));
        assert!(
            schema_file.exists(),
            "MCP: on-disk input schema missing for {op}: {}",
            schema_file.display()
        );
    }
}

/// The CLI surface: `ukma call <op>` / `--run-tool <op>` resolve through
/// the CLI's own resolution path to the op's own id.
#[test]
fn cli_surface_resolves_every_op() {
    for op in phase12_ops() {
        let resolved =
            resolve_tool(op).unwrap_or_else(|| panic!("CLI: `ukma call {op}` does not resolve"));
        assert_eq!(
            resolved, *op,
            "CLI: {op} resolved to the wrong op id {resolved}"
        );
    }
}

/// The HTTP surface: the op's spec (the `OPERATIONS` table the gateway
/// consumes) declares a well-formed `POST /api/v1/...` route.
#[test]
fn http_surface_declares_a_route_for_every_op() {
    for op in phase12_ops() {
        let tool =
            manifest::tool_for_operation(op).unwrap_or_else(|| panic!("HTTP: no tool for {op}"));
        assert!(
            tool.rest.starts_with("POST /api/v1/"),
            "HTTP: {op} has no well-formed route: {:?}",
            tool.rest
        );
    }
}

/// The LSP surface: the `initialize` custom-request valueSet names the
/// `ukma/<operation_id>` request for every one of the 48.
#[test]
fn lsp_surface_names_every_op_in_the_value_set() {
    let gateway = ukma_mcp::default_gateway();
    let mut session = LspSession::new(&gateway);
    let response = session
        .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
        .expect("initialize always answers");
    let value: Value = serde_json::from_str(&response).expect("a well-formed response");
    let value_set = value["result"]["capabilities"]["customRequests"]["valueSet"]
        .as_array()
        .expect("a valueSet");
    let names: BTreeSet<String> = value_set
        .iter()
        .map(|entry| entry.as_str().expect("a string entry").to_string())
        .collect();
    for op in phase12_ops() {
        assert!(
            names.contains(&format!("ukma/{op}")),
            "LSP: {op} is missing from the custom request valueSet"
        );
    }
}
