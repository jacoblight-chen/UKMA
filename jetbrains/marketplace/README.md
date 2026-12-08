# UKMA for JetBrains IDEs

**UKMA** is a self-hosted code-intelligence server. This plugin is a thin IDE
client — it carries **no** analysis, indexing, or model logic; it talks to the
UKMA server over REST and surfaces its `ukma_*` operations inside IntelliJ,
PyCharm, WebStorm, and other IntelliJ Platform IDEs.

## What you get

- **UKMA tool window** — server reachability, the registered `ukma_*` tools
  grouped by domain (`code`, `system`, `memory`, …), and **per-tool result
  rendering**: pick an operation, edit its JSON arguments, press **Run**, and
  read the pretty-printed result (or the error) in the pane.
- **Tools-menu action** — an alternate entry point to the same surface.
- **Thin client, no logic** — all intelligence lives in the UKMA server; the
  plugin only lists tools, invokes them, and renders the response. So the
  plugin stays small and stable while the server evolves.

## Requirements

- An IntelliJ Platform IDE (2024.1 or newer, matching the plugin's build range).
- A running **UKMA server** (the plugin defaults to `http://127.0.0.1:8080`).

## Install

1. **Settings → Plugins → ⚙ → Install plugin from disk…** (self-distributed zip),
   or install from the Marketplace once listed.
2. Restart the IDE.
3. Open the **UKMA** tool window; it shows *reachable* once the server is up.

## How it works

The plugin's REST client calls the UKMA server's `/health`, `/tools`, and
`/call` endpoints. Selecting a tool and pressing **Run** POSTs the operation id
and the JSON arguments to `/call`; the response is pretty-printed into the
result pane. No source, index, or model data ever lives in the plugin.

## Feedback

Issues and feature requests go to the UKMA repository.
