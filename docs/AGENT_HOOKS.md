# Agent hooks

Four lifecycle points, one JSON protocol. An agent runtime calls `ukma hook` and
gets a JSON outcome back; nothing else is shared.

```sh
echo '{"event":"turn_end","session_id":"s1","user_message":"…","assistant_message":"…"}' \
  | ukma hook --event turn_end
```

## The contract

| event | what `ukma` does |
|---|---|
| `session_start` | `memory.search` with planning; returns up to `top_k` records in `inject` |
| `turn_end` | `memory.session_append` for the user and assistant messages, in that order |
| `session_end` | `memory.session_commit` (archives the range and publishes an artifact) |
| `error` | nothing is repaired; the failure text comes back in `reason` |

Output:

```json
{ "ok": true, "event": "turn_end", "injected": 0, "appended": 2,
  "extraction_requested": false, "committed": false }
```

A degraded run is still a success from the agent's point of view:

```json
{ "ok": false, "event": "session_end", "code": "NOT_FOUND",
  "reason": "session s1 not found" }
```

**`ukma hook` exits 0 even when `ok` is false.** The only non-zero exits are usage
errors (an unknown `--event`, an unreadable stdin). A hook that can stop an agent
is a hook nobody leaves enabled.

## Environment

| Variable | Meaning |
|---|---|
| `UKMA_PROFILE` / `UKMA_DB_PATH` | which storage profile the hook writes to (default: in-memory) |
| `UKMA_TENANT_ID` / `UKMA_PROJECT_ID` | the scope the hook acts in |
| `UKMA_SESSION_ID` | the session when the event body omits it |
| `UKMA_AGENT_ID` | the turn author |
| `UKMA_HOOK_SCOPES` | comma-separated scopes; default `memory:read,memory:write` |

With no profile configured the hook uses an in-memory store, which means a
`turn_end` in one process is not visible to a `session_end` in the next. That is
deliberate: a development machine should not need a database to try a plugin, and
a deployment should configure one.

## Installing

```sh
ukma hook install --hook-target claude-code --cwd . --binary ukma
ukma hook install --hook-target copilot     --cwd . --binary ukma
ukma hook install --hook-target codex       --cwd . --binary ukma
```

| target | files | lifecycle hooks |
|---|---|---|
| `claude-code` | `.claude/settings.json`, `.mcp.json` | yes — `SessionStart`, `UserPromptSubmit`, `Stop` |
| `copilot` | `.vscode/mcp.json` | no — an MCP server only |
| `codex` | `.codex/mcp.json` | no — an MCP server only |

The installer **merges** into an existing file and never replaces it: unrelated
keys survive, a non-object config is reported rather than overwritten, and a
second run reports `"noop": true` instead of rewriting anything.

The hook timeout written into the config is `1500` ms (`HOOK_TIMEOUT_MS`), so the
runtime and the plugin agree on one number.
