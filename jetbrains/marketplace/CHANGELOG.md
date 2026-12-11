# UKMA JetBrains plugin — changelog

The Marketplace upload UI requires a changelog entry per release. Keep one entry
per version, newest first.

## 0.2.0

- Serverless default (parity with the VS Code extension): the plugin now
  **spawns its own `ukma --mcp` gateway** on project startup — a new
  project-scoped `UkmaPluginService` starts
  `ukma --mcp --index-cwd <project root>` (Tier 2 auto-index), and
  `UkmaClient` targets the port derived from the workspace path. No
  separately-running `ukma-server` process is required.
- `UKMA_BASE_URL` (environment) overrides the target for an existing
  gateway (e.g. a long-lived `ukma daemon`); `UKMA_BIN` selects the
  binary.
- Tool list now comes from a one-shot `ukma manifest` process; tool calls
  go to the registry's REST surface
  (`POST /api/v1/{domain}/{operation}`) with the full envelope.

## 0.1.0

- Initial release.
- UKMA tool window: server reachability, the registered `ukma_*` tool list
  grouped by domain, and per-tool result rendering (argument editor + result
  pane, **Run** action).
- Tools-menu action as an alternate entry point.
- Thin REST client over the UKMA server (v1: expected a running server at
  `http://127.0.0.1:8080`); no analysis, indexing, or model logic in the
  plugin. (Superseded by 0.2.0's serverless default.)
