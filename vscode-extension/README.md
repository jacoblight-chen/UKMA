# UKMA VS Code extension (Tier 3)

CodeGraph-style integration: the extension publishes the `ukma` binary to the
editor as an **MCP stdio server** — VS Code spawns

```
ukma --mcp --index-cwd <workspace root>
```

and speaks MCP `2024-11-05` over stdin/stdout. All 334 UKMA tools (code,
compile, document, memory, traceability, system, pro, namespace, kanban,
live, peers, gateway, oauth, skill, mcp, hooks domains) become available to
Copilot in the chat panel;
the workspace is auto-indexed on startup (Tier 2), and the `@cwd` revision
alias works in every tool call.

## Build

```powershell
npm install
npm run compile        # tsc -> out/
```

Load the folder in the VS Code Extensions development host
(“Run Extension”), or package a `.vsix` with `@vscode/vsce` and install it.

## Or wire Copilot without the extension

`ukma install` also writes a project-scoped `.vscode/mcp.json` (the same
`McpStdioServerDefinition` shape this extension publishes), so Copilot picks the
server up without installing anything from the marketplace:

```powershell
ukma install --target copilot-vscode --cwd .   # writes .vscode/mcp.json + instructions
ukma uninstall --target copilot-vscode --yes   # reverses it
```

The difference: the extension starts/stops the server with the editor session
(and offers the two commands below); the `.vscode/mcp.json` route is plain MCP
and is owned by VS Code.

## Resolve the binary

The editor launches `ukma` from `PATH` by default. If the binary lives
elsewhere, set:

```jsonc
// settings.json
{
  "ukma.serverPath": "C:\\path\\to\\ukma",
}
```

A typical checkout builds it with:

```powershell
cargo build -p ukma-cli --release   # -> <workspace>\target\release\ukma
```

The launched binary must be the **0.2.1** build. If an older `ukma` (e.g.
0.1.1) is earlier on `PATH`, the extension will spawn it and the tool set and
wire schemas will silently be the older ones. Point `ukma.serverPath` at the
0.2.1 binary (the one from the build above) to pin it.

## Commands

| Command                        | Effect                                                                                                                              |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------- |
| `UKMA: Re-index Workspace`     | Asks the editor to restart the server with a fresh index of the current tree.                                                       |
| `UKMA: Show Status`            | Opens the `UKMA` output channel (server diagnostics go to stderr and land here).                                                    |
| `UKMA: Refresh All Assets`     | Reloads every domain row (Memory, Namespace, Skills, Documents, Kanban) in the **Knowledge Assets** tree.                           |
| `UKMA: Refresh Memory`         | Searches memory and fills the **Memory** row of the Knowledge Assets tree.                                                          |
| `UKMA: Search Memory`          | Same, always prompting for a query.                                                                                                 |
| `UKMA: Open Memory Record`     | Opens the selected record as a Markdown preview (id, kind, etag, trust, body, key facts).                                           |
| `UKMA: Preview Memory Context` | Renders what an agent would actually be handed — the summaries and key facts that fit the budget, plus what was dropped for budget. |
| `UKMA: Review Extraction`      | Opens a panel listing what `memory.diff` says each proposal would change, with accept/reject.                                       |

## Memory surfaces (Phase 9 M9-S12)

The tree, the preview and the review panel talk to the HTTP gateway rather
than to MCP, because they need typed results instead of tool calls.

**No separate `ukma-server` is required.** The same `ukma --mcp --index-cwd
<workspace root>` process the editor spawns also serves the full HTTP surface
on a background thread. Its port is derived **deterministically from the
workspace root** (FNV-1a 32 over the path string → `20000 + hash % 10000`), so
the extension computes the identical port without reading the process's
stderr. `ukma.baseUrl` defaults to that derived port; an explicit value still
overrides (e.g. `http://127.0.0.1:8080` to target a standalone `ukma-server`).

**Auto-follow (default on).** The spawned gateway runs with `--watch`: the
CLI re-indexes the tree on change and hot-swaps the new snapshot into the
live session, so the index tracks the workspace without a restart. Set
`"ukma.autoFollow": false` to opt out. A workspace-*folder* change still
restarts the gateway (the watch loop follows file changes, not root changes).

```jsonc
{
  "ukma.baseUrl": "", // empty -> derived port (embedded surface)
  "ukma.tenantId": "acme",
  "ukma.projectId": "prod",
  "ukma.scopes": ["memory:read"], // read-only by default
  "ukma.searchLimit": 25,
}
```

If the embedded surface cannot bind (port already taken), the CLI degrades to
stdio-only and logs the reason to stderr; the memory surfaces then need an
explicit `ukma.baseUrl` pointing at a running `ukma-server`.

Deliberate properties:

- **Read-only by default.** `ukma.scopes` is `["memory:read"]`, so the review
  panel renders proposals without offering a decision until you add
  `memory:review`.
- **The etag travels with every row.** Opening a record keeps the etag it was
  read at, so a later write can present it as the precondition.
- **The preview never truncates silently.** Records that do not fit the budget
  are listed as dropped, because a silently shortened context is how an agent
  ends up confidently wrong.
- **The review panel escapes everything.** Its webview content security policy
  allows script only from its own nonce, and every interpolated value goes
  through `escapeHtml`.

## Tests

```sh
npm test     # compiles with tsc, then node --test "test/*.test.mjs"
```

The suite covers the tree model, the context preview, review decisions, HTML
escaping and the request envelope — the parts that can be wrong without a
running editor.

The integration suite also runs a **live end-to-end test**: it spawns the
real `ukma --mcp --index-cwd` binary (the exact process this extension
launches, resolved from `UKMA_BIN` or `PATH`) and drives it over the MCP
stdio protocol to verify the shipped binary serves all three knowledge
surfaces — a 2-hop call-graph walk (`schedule_deploy → nightly_deploy →
rotate_deploy_keys`), a document ingest + search, and the memory write path
plus the honest `§26.4` sandbox boundary (an episodic record stays inside
its sandbox and is invisible to the sandbox-less dev session; the positive
store→retrieval hit is covered by the in-process A/B test). It skips
honestly when no `ukma` binary is on the path.

```sh
UKMA_BIN=/path/to/ukma npm test   # run the live test against a specific binary
```

## Honest boundaries

- The server process is a child of the extension host; it dies with the editor
  session. No state is persisted by this extension.
- The index is a content-addressed **dirty snapshot** of the current tree
  (see the `ukma --index-cwd` semantics); it makes no durability or
  cross-process claim.
- Tool output is a JSON envelope rendered to text for the language model.
