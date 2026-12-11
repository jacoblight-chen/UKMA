# UKMA for JetBrains IDEs

**UKMA** is a self-hosted code-intelligence engine. This plugin is a thin IDE
client — it carries **no** analysis, indexing, or model logic. On startup it
spawns `ukma --mcp --index-cwd <project root>` (Tier 2 auto-index) and talks
to the gateway the child embeds on a workspace-derived port — so **no
separately-running server process is required** — while surfacing the
registered `ukma_*` operations inside IntelliJ, PyCharm, WebStorm, and other
IntelliJ Platform IDEs.

## What you get

- **No separately-running server required** — the plugin spawns the
  `ukma --mcp` gateway itself on project startup (the same serverless
  default as the VS Code extension); `UKMA_BASE_URL` points at an existing
  gateway instead (e.g. a long-lived `ukma daemon`).
- **UKMA tool window** — gateway reachability, the registered `ukma_*` tools
  grouped by domain (`code`, `system`, `memory`, …), and **per-tool result
  rendering**: pick an operation, edit its JSON arguments, press **Run**, and
  read the pretty-printed result (or the error) in the pane.
- **Tools-menu action** — an alternate entry point to the same surface.
- **Thin client, no logic** — all intelligence lives in the `ukma` process
  (the embedded gateway); the plugin only lists tools, invokes them, and
  renders the response. So the plugin stays small and stable while the
  engine evolves.

## Requirements

- An IntelliJ Platform IDE (2024.1 or newer, matching the plugin's build range).
- The **`ukma` binary on PATH** (the plugin spawns `ukma --mcp` itself;
  `UKMA_BASE_URL` targets an existing gateway instead).

## Install

1. **Settings → Plugins → ⚙ → Install plugin from disk…** (self-distributed zip),
   or install from the Marketplace once listed.
2. Restart the IDE.
3. Open the **UKMA** tool window; it shows *reachable* once the spawned
   `ukma --mcp` gateway binds its port.

## How it works

The plugin's project service spawns `ukma --mcp --index-cwd <project root>`
on startup; the child process serves the full gateway (REST surface
`POST /api/v1/{domain}/{operation}`, health `GET /api/v1/health`) on a port
derived from the workspace path. The tool list comes from a one-shot `ukma
manifest` process. Selecting a tool and pressing **Run** POSTs the operation
and its JSON arguments to `POST /api/v1/{domain}/{operation}`; the response
is pretty-printed into the result pane. No source, index, or model data ever
lives in the plugin.

## Feedback

Issues and feature requests go to the UKMA repository.
