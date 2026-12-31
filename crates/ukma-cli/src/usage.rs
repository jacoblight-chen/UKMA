//! Usage and registry listing text (M9-S18-T5, split out of `lib.rs`).

use std::collections::BTreeMap;

use ukma_mcp::manifest;

/// Usage text.
pub fn usage() -> String {
    [
        "ukma — UKMA command-line client (spec 1.2.3)",
        "",
        "  ukma health                              health payload",
        "  ukma capabilities                        system.capabilities",
        "  ukma tools [--domain <domain>]           registered MCP tools",
        "  ukma routes                              REST routes",
        "  ukma describe <operation>                one operation from the registry",
        "  ukma manifest                            tool-manifest.json",
        "  ukma call <operation> <json> [options]   dispatch one operation",
        "  ukma import <file> [--import-key <key>]",
        "  [--import-preview]                       import a chat-log history file",
        "                                           (memory.import_history)",
        "",
        "  ukma worker --once [--db <path>] [--kind <kind>]",
        "                                           run one maintenance pass",
        "  ukma worker --loop [--interval <secs>]   keep running passes",
        "",
        "agent hooks (session lifecycle over JSON on stdin):",
        "  ukma hook --event <kind>                 run one hook; one JSON event in,",
        "                                           one JSON outcome out (exit 0 even",
        "                                           when the hook degrades)",
        "  ukma hook install --hook-target <id>     write the hook + mcp config",
        "                                           (claude-code | copilot | codex |",
        "                                           cursor | trae | antigravity | zcode |",
        "                                           kimicode | codebuddy | qoder)",
        "",
        "diagnostics and LLM configuration:",
        "  ukma doctor [--probe]                    self-check table (engine, gateway,",
        "                                           llm, hooks, embedding); --probe",
        "                                           probes the remote gateway",
        "  ukma statusline [--probe]                one-line status for a status line",
        "  ukma llm-setup [--show] [--list-presets]",
        "        [--base-url <url>] [--api-key <key>]",
        "        [--model <model>] [--timeout-secs <n>]",
        "        [--config <path>] [--llm-check]",
        "                                           read/write the LLM config file",
        "  ukma db-setup [--show] [--list-engines] [--check]",
        "        [--engine <sqlite|postgres|mysql>] [--endpoint <endpoint>]",
        "        [--connection-id <id>] [--database <db>]",
        "        [--credential-env <VAR>] [--remove <id>] [--config <path>]",
        "                                           read/write the database config",
        "                                           file (~/.ukma/db.json); the",
        "                                           credential is an environment",
        "                                           variable name, never a value",
        "  ukma chat [query] [--code <repo>]",
        "        [--revision <rev>] [--symbol <name>]",
        "        [--intent explain|modify|debug|test]",
        "        [--evolve] [--review approve|reject]",
        "                                           one bot turn (or a REPL with",
        "                                           no query); --evolve runs the",
        "                                           evolution chain; offline, the",
        "                                           reply degrades to retrieval-only",
        "",
        "  ukma --run-tool <name> [--tool-args json]  run one tool and exit",
        "  ukma --mcp [--index-cwd <path>]          serve the MCP stdio protocol",
        "  ukma --lsp [--index-cwd <path>]          serve the LSP stdio protocol",
        "",
        "setup (CodeGraph `install` / `init` / `uninstall` / `upgrade` parity):",
        "  ukma init [dir]                          create .ukma/ and index the project",
        "                                           (documents: parses every md/txt/html/pdf/docx",
        "                                           into .ukma/documents.db; the analysis stage —",
        "                                           requirement candidates + architecture doc —",
        "                                           needs a wired LLM and an `openai`-feature build;",
        "                                           --no-documents skips the document stage;",
        "                                           --derive-tenant seeds profile.tenant_id from",
        "                                           the OS user account (opt-in; off by default))",
        "  ukma sync [dir] [--force]                incremental refresh of .ukma/index.db",
        "  ukma sync [dir] --verify                 also hash unchanged stats (finds a",
        "                                           same-size edit with a restored mtime)",
        "  ukma status [dir] [--verify]             snapshot revision + pending files",
        "  ukma daemon start|stop|status [dir]      shared per-project daemon",
        "  ukma uninit [dir] --yes                  remove the .ukma/ directory",
        "  ukma install [--target <id>] [--dry-run] [--no-rules] [--yes]",
        "                                           wire the MCP server into agents; a bare run on a",
        "                                           terminal opens the agent menu (CodeGraph install",
        "                                           parity): pick agents (detected ones pre-selected),",
        "                                           confirm the rules files, confirm the apply",
        "                                           (`n` = preview). --yes and a piped stdin run it",
        "                                           without prompts (detected agents, rules on).",
        "  ukma uninstall [--target <id>] --yes [--keep-cli]",
        "                                           remove the agent wiring and the CLI",
        "                                           (--keep-cli keeps the binary)",
        "  ukma upgrade [--check] [--from <file> [--sha256 <hex>]]",
        "                                           install a newer ukma binary",
        "  ukma model list                        which manifest models are installed",
        "  ukma model install <name> [--from <dir> [--sha256 <hex>]]",
        "                                           provision a model (offline `--from`",
        "                                           or pinned-sha256 download) into the",
        "                                           canonical dir; fail-closed without a digest",
        "  ukma model status <name>               the installed model's ledger",
        "  ukma --version                           print the version",
        "",
        "setup options: --target <id>|all --dry-run --yes --home <dir> --cwd <dir>",
        "               --binary <path> --rules/--no-rules --install-dir <dir>",
        "               --manifest <path-or-url> --from <dir> (model) --sha256 <hex>",
        "",
        "cache: --no-cache  ignore .ukma/index.db and rescan the tree",
        "       --force     discard the cache and rescan (`ukma sync`)",
        "",
        "options: --tenant <id> --project <id> --principal <id> --scope <scope>",
        "",
        "indexing (CodeGraph-style):",
        "  --index-cwd <path>        index the working tree as revision `@cwd`",
        "  --workspace <path>        index an extra root (repeatable, merged)",
        "  --exclude <glob>          skip matching paths (repeatable)",
        "  --max-files <n>           cap on files indexed",
        "  --watch                  re-index on change (mtime polling)",
        "  --profile <all|core|graph|memory|security>",
        "                            filter the MCP tool surface (with --mcp)",
        "  --split-identifiers / --no-split-identifiers",
        "                            split camelCase ids (default: split)",
        "  --full-body-embedding / --no-full-body-embedding",
        "                            embed the symbol body (default: off)",
        "  --graph-only              structural (keyword-only) ranking",
        "  --embedding-model <bge-small|jina-code-v2|granite-97m|qwen3-embedding-0.6b-int8|bge-m3-int8|static|static-code|model2vec>",
        "                            select the embedding model (default:",
        "                            qwen3-embedding-0.6b-int8; static-code/",
        "                            model2vec are aliases of static and use",
        "                            the provisioned model2vec directory)",
        "                            (ONNX models degrade to the static channel",
        "                             when the runtime is absent; CODEGRAPH_SKIP_",
        "                             MEMORY_CHECK bypasses the ~1.5GB RAM gate)",
        "",
        "With --index-cwd/--workspace, the scanned tree becomes revision `@cwd`:",
        "use \"commit_sha\": \"@cwd\" in a --tool-args revision.",
    ]
    .join("\n")
}

/// One table of the registered tools, optionally filtered by domain.
pub(crate) fn tools(domain: Option<&str>) -> String {
    let mut by_domain: BTreeMap<&str, usize> = BTreeMap::new();
    let mut lines = Vec::new();
    for tool in manifest::tools() {
        *by_domain.entry(tool.domain).or_default() += 1;
        if let Some(wanted) = domain {
            if tool.domain != wanted {
                continue;
            }
        }
        lines.push(format!(
            "{:<44} {:<32} {}",
            tool.name, tool.operation_id, tool.rest
        ));
    }
    let summary: Vec<String> = by_domain
        .iter()
        .map(|(domain, count)| format!("{domain}={count}"))
        .collect();
    lines.push(format!(
        "total={} ({})",
        manifest::tools().len(),
        summary.join(", ")
    ));
    lines.join("\n")
}

/// The REST route table projected from the registry, plus the server's
/// non-operation routes.
///
/// The operation routes come from the manifest (the registry is the only
/// authority). The remaining routes are the ones the HTTP surface resolves
/// *before* the registry (`ukma_mcp::rest`): health, metrics, the job
/// status/stream pair and the SSE chat stream. They are listed here so
/// `ukma routes` shows every path the server answers.
pub(crate) fn routes() -> String {
    let mut lines: Vec<String> = manifest::tools()
        .into_iter()
        .map(|tool| format!("{:<48} {}", tool.rest, tool.operation_id))
        .collect();
    lines.push(format!("{:<48} {}", "GET /api/v1/health", "system.health"));
    lines.push(format!(
        "{:<48} {}",
        "GET /api/v1/jobs/{job_id}", "system.get_job"
    ));
    lines.push(format!(
        "{:<48} {}",
        "GET /api/v1/jobs/{job_id}/stream", "system.get_job (NDJSON stream)"
    ));
    lines.push(format!(
        "{:<48} {}",
        "GET /api/v1/llm/chat/stream", "chat stream (SSE)"
    ));
    lines.push(format!("{:<48} {}", "GET /metrics", "prometheus"));
    lines.join("\n")
}
