# UKMA — code graph rules (Kimi Code)

You have access to the UKMA code-graph MCP tools. **Prefer them over grep and
multi-file reads** for understanding, navigating and analysing code. Fall back
to grep / reads only when no UKMA tool covers the question.

## Setup

The server is started with `ukma --mcp --index-cwd .` (auto-indexes the working
tree as revision `@cwd`). Pass `"commit_sha": "@cwd"` in tool arguments to target
the indexed tree.

## Intent → tool map

| You want to…                | Use the tool                                   |
| --------------------------- | --------------------------------------------- |
| Understand what a symbol does | `ukma_code_get_symbol` / `ukma_code_get_ai_context` |
| Find a symbol by name        | `ukma_code_find_symbols`                      |
| See who calls a symbol       | `ukma_code_query_callers`                   |
| See what a symbol calls      | `ukma_code_query_callees`                  |
| Assess change impact         | `ukma_code_analyze_impact`                 |
| Search by regex / text       | `ukma_code_search_by_pattern`              |
| Find a symbol by signature   | `ukma_code_find_by_signature`              |
| Get context for an edit      | `ukma_code_get_edit_context`               |
| Get context for a PR         | `ukma_code_pr_context`                     |
| Natural-language search      | `ukma_code_get_curated_context`            |
| Repository overview          | `ukma_code_analyze_repository`             |
| Summarise a module           | `ukma_code_get_module_summary`             |
| Track requirements / memory  | `ukma_document_*` / `ukma_memory_*`     |

## Guidance

1. UKMA tools return structured, cross-file results in one call — use them first.
2. Before editing, call `ukma_code_get_edit_context` to gather the surrounding
   context, then `ukma_code_analyze_impact` to check the blast radius.
3. For a PR, call `ukma_code_pr_context` for a consolidated summary.
4. Index first for large repos (`ukma --mcp --index-cwd . --workspace <path>`).
5. Trim the surface with `--profile core|graph|memory`; use `--graph-only` for
   fast structural analysis.

## Kimi-specific

- The MCP server entry is under `mcpServers` in `mcp.json` (the file UKMA
  merges, preserving your other settings).
- Approval: Kimi keeps its rules in its own `config.toml`
  (`[[permission.rules]]`) — UKMA does not touch that file.
- A server added mid-session only joins later sessions: start a new Kimi Code
  session after the wiring. In a local (project) configuration, trust the folder
  when Kimi Code asks — it runs `./.kimi-code/mcp.json` only in a trusted
  folder.
