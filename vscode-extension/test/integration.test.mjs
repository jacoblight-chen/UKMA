// Live integration tests for the surfaces the pure unit tests stub out:
//
// 1. The MCP stdio protocol against the real `ukma` binary — exactly what the
//    editor does with the `ukma` MCP server definition provider
//    (`ukma --mcp --index-cwd <workspace>`: initialize → tools/list → tools/call).
// 2. The embedded HTTP gateway on the deterministic port the extension derives
//    from the workspace root — the surface the memory tree, the context preview
//    and the review panel talk to through `client.ts`. If the TypeScript port
//    mirror drifts from the Rust `port_for_workspace`, this test cannot connect.
// 3. The compiled bundle (`out/extension.js`) loaded under a stub `vscode`
//    module: every contributed command, the MCP provider and the tree view are
//    wired, and the provider hands the editor the documented server definition.
//
// Every test skips honestly when no `ukma` binary is reachable.

import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import Module from "node:module";

const EXTENSION_ROOT = path.resolve(new URL(".", import.meta.url).pathname.slice(1), "..");
const OUT = path.join(EXTENSION_ROOT, "out", "extension.js");

/**
 * Resolve the `ukma` binary: `$UKMA_BIN` wins; otherwise the *newest* of the
 * installed CLI and the repo builds. Picking the newest matters: an older
 * globally installed CLI (missing recent gateway fixes such as
 * `with_file_documents`) would otherwise shadow the repo build and fail tests
 * against a binary the workspace no longer ships.
 */
function ukmaBinary() {
    if (process.env.UKMA_BIN && fs.existsSync(process.env.UKMA_BIN)) {
        return process.env.UKMA_BIN;
    }
    const candidates = [
        path.join(os.homedir(), "AppData", "Local", "UKMA", "bin", "ukma.exe"),
        path.join(EXTENSION_ROOT, "..", "target", "debug", "ukma.exe"),
        path.join(EXTENSION_ROOT, "..", "target-gnu", "release", "ukma.exe"),
    ].filter((candidate) => fs.existsSync(candidate));
    if (candidates.length === 0) return null;
    return candidates.reduce((newest, candidate) =>
        fs.statSync(candidate).mtimeMs > fs.statSync(newest).mtimeMs ? candidate : newest,
    );
}

/**
 * Byte-for-byte mirror of `portForWorkspace` in `src/extension.ts`
 * (FNV-1a 32 over the UTF-8 bytes, `20000 + hash % 10000`).
 */
function portForWorkspace(workspacePath) {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(workspacePath)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

/**
 * Byte-for-byte mirror of `canonicaliseWorkspaceRoot` in `src/extension.ts`:
 * fold the drive letter, normalise separators, strip a trailing slash. The
 * server definition passes this canonical form as `--index-cwd`, so the string
 * the CLI hashes for its port byte-matches the string the client hashed.
 */
function canonicaliseRoot(p) {
    let out = p.replace(/\\/g, "/");
    if (/^[A-Za-z]:\//.test(out)) out = out[0].toLowerCase() + out.slice(1);
    out = out.replace(/\/+$/, "");
    return out.length > 0 ? out : "/";
}

/** The `sha256:<hex>` content hash `document.ingest` expects. */
function sha256Hex(text) {
    return "sha256:" + createHash("sha256").update(text).digest("hex");
}

let scratchCounter = 0;
function scratchWorkspace() {
    scratchCounter += 1;
    const dir = path.join(
        os.tmpdir(),
        `ukma-vse-e2e-${process.pid}-${scratchCounter}`,
    );
    fs.mkdirSync(path.join(dir, "src"), { recursive: true });
    fs.writeFileSync(
        path.join(dir, "src", "lib.rs"),
        "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { alpha() }\n",
    );
    return dir;
}

/**
 * A scratch tree that exercises all three retrieval surfaces, shaped like the
 * A/B harness corpus: a Rust call chain (for the code graph) and a runbook
 * document (for `document.search`).
 */
function retrievalWorkspace() {
    scratchCounter += 1;
    const dir = path.join(
        os.tmpdir(),
        `ukma-vse-retrieval-${process.pid}-${scratchCounter}`,
    );
    fs.mkdirSync(path.join(dir, "src"), { recursive: true });
    fs.mkdirSync(path.join(dir, "docs"), { recursive: true });
    fs.writeFileSync(
        path.join(dir, "src", "tokens.rs"),
        [
            "pub fn rotate_deploy_keys(now: i64) -> bool {",
            "    validate_principal(now)",
            "}",
            "",
            "fn validate_principal(now: i64) -> bool {",
            "    now > 0",
            "}",
            "",
            "pub fn nightly_deploy() -> bool {",
            "    rotate_deploy_keys(1)",
            "}",
            "",
            "pub fn schedule_deploy() -> bool {",
            "    nightly_deploy()",
            "}",
            "",
        ].join("\n"),
    );
    fs.writeFileSync(
        path.join(dir, "docs", "runbook.md"),
        "# Deploy runbook\n\nThe staging environment runs on port 8081.\n",
    );
    return dir;
}

/**
 * One live `ukma --mcp --index-cwd <dir>` process, kept open so a test can
 * issue sequential `tools/call` requests (a later call may depend on an
 * earlier response, e.g. `query_callers` needs the `find_symbols` id).
 * Responses are newline-delimited JSON-RPC, delivered in request order.
 */
function runMcpSession(workspace, { requestTimeoutMs = 120_000 } = {}) {
    const child = spawn(ukmaBinary(), ["--mcp", "--index-cwd", workspace], {
        stdio: ["pipe", "pipe", "pipe"],
    });
    const lines = [];
    let buffer = "";
    child.stdout.on("data", (chunk) => {
        buffer += chunk.toString();
        let newline;
        while ((newline = buffer.indexOf("\n")) >= 0) {
            const line = buffer.slice(0, newline).trim();
            buffer = buffer.slice(newline + 1);
            if (line) lines.push(line);
        }
    });
    child.stderr.resume();
    let nextId = 0;
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    async function call(method, params) {
        const id = ++nextId;
        child.stdin.write(
            JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n",
        );
        const deadline = Date.now() + requestTimeoutMs;
        for (; ;) {
            for (let i = 0; i < lines.length; i += 1) {
                let parsed;
                try {
                    parsed = JSON.parse(lines[i]);
                } catch {
                    continue; // a non-JSON line (e.g. a banner) is not a response
                }
                if (parsed.id === id) {
                    lines.splice(0, i + 1);
                    return parsed;
                }
            }
            if (Date.now() > deadline) {
                throw new Error(`timed out waiting for a ${method} response`);
            }
            await sleep(20);
        }
    }
    async function close() {
        child.kill();
        await new Promise((resolve) => child.once("close", resolve));
    }
    return { call, close };
}

/** Unwrap a `tools/call` JSON-RPC response into the gateway body. */
function callBody(response, label) {
    if (response.error) {
        throw new Error(`${label} JSON-RPC error: ${JSON.stringify(response.error)}`);
    }
    const result = response.result;
    assert.equal(
        result.isError,
        false,
        `${label} must succeed: ${JSON.stringify(result.content)}`,
    );
    const body = JSON.parse(result.content[0].text);
    assert.equal(body.status, "ok", `${label} envelope: ${JSON.stringify(body.error)}`);
    return body;
}

/** Spawn `ukma --mcp --index-cwd <dir>` with piped stdio. */
function spawnMcp(workspace) {
    const child = spawn(
        ukmaBinary(),
        ["--mcp", "--index-cwd", workspace],
        { stdio: ["pipe", "pipe", "pipe"] },
    );
    return child;
}

/**
 * Write one JSON-RPC request per line, then collect `count` response lines
 * (ignoring notifications), then kill the child.
 */
async function exchange(requests, count, { timeoutMs = 120_000 } = {}) {
    const child = spawnMcp(requests.workspace);
    const lines = [];
    let buffer = "";
    let settle;
    const collected = new Promise((resolve) => {
        settle = resolve;
    });
    child.stdout.on("data", (chunk) => {
        buffer += chunk.toString();
        let newline;
        while ((newline = buffer.indexOf("\n")) >= 0) {
            const line = buffer.slice(0, newline).trim();
            buffer = buffer.slice(newline + 1);
            if (!line) continue;
            lines.push(JSON.parse(line));
            if (lines.length >= count) settle();
        }
    });
    child.stderr.resume();
    child.stdin.write(requests.messages.map((message) => JSON.stringify(message)).join("\n") + "\n");

    const timer = setTimeout(() => settle(), timeoutMs);
    await collected;
    clearTimeout(timer);
    child.kill();
    return lines;
}

const initialize = {
    jsonrpc: "2.0",
    id: 1,
    method: "initialize",
    params: {
        protocolVersion: "2024-11-05",
        capabilities: {},
        clientInfo: { name: "vscode-integration-test", version: "0" },
    },
};

// ---------------------------------------------------------------------------
// 1. MCP stdio, against the real binary
// ---------------------------------------------------------------------------

test("the binary answers initialize, tools/list and tools/call over stdio", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    const workspace = scratchWorkspace();
    try {
        const lines = await exchange(
            {
                workspace,
                messages: [
                    initialize,
                    {
                        jsonrpc: "2.0",
                        id: 2,
                        method: "tools/list",
                        params: {},
                    },
                    {
                        jsonrpc: "2.0",
                        id: 3,
                        method: "tools/call",
                        params: {
                            name: "ukma_memory_search_v1",
                            arguments: {
                                query: {
                                    query: "grammar",
                                    detail: "summary",
                                    kinds: ["episodic"],
                                    max_results: 5,
                                    max_tokens: 2000,
                                },
                            },
                        },
                    },
                    {
                        jsonrpc: "2.0",
                        id: 4,
                        method: "tools/call",
                        params: { name: "ukma_does_not_exist_v1", arguments: {} },
                    },
                ],
            },
            4,
        );
        const byId = new Map(lines.map((line) => [line.id, line]));

        // initialize: the server names itself.
        assert.equal(byId.get(1).result.serverInfo.name, "ukma");
        assert.ok(byId.get(1).result.capabilities.tools, "the tools capability is declared");

        // tools/list: the full registry surface is exposed.
        const tools = byId.get(2).result.tools;
        assert.ok(tools.length >= 200, `expected the registry surface, got ${tools.length}`);
        assert.ok(
            tools.some((tool) => tool.name === "ukma_memory_search_v1"),
            "the memory search tool is listed",
        );

        // tools/call: a schema-complete input gets the success envelope.
        const call = byId.get(3).result;
        assert.equal(call.isError, false);
        const body = JSON.parse(call.content[0].text);
        assert.equal(body.status, "ok");
        assert.ok(Array.isArray(body.data.items), "the search answers with items");

        // A tool outside the registry is a protocol-level error, never a crash.
        assert.equal(byId.get(4).error.code, -32602);
        assert.match(byId.get(4).error.message, /unknown tool/);
    } finally {
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});

// ---------------------------------------------------------------------------
// 2. The embedded HTTP gateway on the deterministic port
// ---------------------------------------------------------------------------

test("the embedded gateway listens on the port the extension derives", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    const workspace = scratchWorkspace();
    const port = portForWorkspace(workspace);
    const child = spawnMcp(workspace);
    try {
        // Poll the derived port until the embedded surface answers (the index
        // of a one-file tree is fast, but the process must also boot).
        const base = `http://127.0.0.1:${port}`;
        let health = null;
        const deadline = Date.now() + 60_000;
        while (Date.now() < deadline) {
            try {
                const response = await fetch(`${base}/api/v1/health`);
                health = await response.json();
                break;
            } catch {
                await new Promise((resolve) => setTimeout(resolve, 500));
            }
        }
        assert.ok(health, `nothing answered on the derived port ${port}`);
        assert.equal(health.status, "ok");

        // The exact route and envelope `client.ts` posts for the memory tree.
        const envelope = {
            api_version: "1",
            operation: "memory.search",
            context: {
                request_id: "vse-test-req",
                trace_id: "vse-test-trace",
                scope: { tenant_id: "default", project_id: "default" },
                principal_id: "vscode",
                scopes: ["memory:read"],
                consistency: "read_your_writes",
            },
            input: {
                query: {
                    query: "grammar",
                    kinds: [],
                    max_results: 25,
                    detail: "summary",
                    max_tokens: 20000,
                    plan: false,
                },
            },
        };
        const response = await fetch(`${base}/api/v1/memory/search`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify(envelope),
        });
        const body = await response.json();
        assert.equal(body.status, "ok", JSON.stringify(body.error));
        assert.ok(Array.isArray(body.data.items), "the tree's data shape is an item page");
    } finally {
        child.kill();
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});

// ---------------------------------------------------------------------------
// 3. The compiled bundle under a stub `vscode` module
// ---------------------------------------------------------------------------

/** A `vscode` stub that records what `activate` registers. */
function vscodeStub(configValues) {
    const registeredCommands = new Map();
    const registeredProviders = [];
    const registeredViews = [];
    const contentProviders = new Map();
    let mcpProvider = null;

    const stub = {
        StatusBarAlignment: { Left: 1, Right: 2 },
        ViewColumn: { Active: -1 },
        TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
        EventEmitter: class {
            constructor() {
                this.event = () => ({ dispose() { } });
            }
            fire() { }
            dispose() { }
        },
        McpStdioServerDefinition: class {
            constructor(label, command, args, env, version) {
                this.label = label;
                this.command = command;
                this.args = args;
                this.env = env;
                this.version = version;
            }
        },
        commands: {
            registerCommand(name, handler) {
                registeredCommands.set(name, handler);
                return { dispose() { } };
            },
        },
        window: {
            createOutputChannel: () => ({
                appendLine() { },
                show() { },
                dispose() { },
            }),
            createStatusBarItem: () => ({
                text: "",
                tooltip: "",
                show() { },
                dispose() { },
            }),
            createTreeView: (id) => {
                registeredViews.push(id);
                return { dispose() { } };
            },
            showInputBox: async () => undefined,
            showWarningMessage: () => { },
            showTextDocument: async () => { },
            createWebviewPanel: () => ({ webview: { onDidReceiveMessage: () => ({ dispose() { } }) } }),
        },
        workspace: {
            workspaceFolders: undefined,
            getConfiguration: () => ({
                get: (key) => configValues[key],
            }),
            onDidChangeWorkspaceFolders: () => ({ dispose() { } }),
            registerTextDocumentContentProvider: (scheme, provider) => {
                contentProviders.set(scheme, provider);
                return { dispose() { } };
            },
        },
        lm: {
            registerMcpServerDefinitionProvider: (id, provider) => {
                mcpProvider = { id, provider };
                registeredProviders.push(id);
                return { dispose() { } };
            },
        },
    };
    return {
        stub,
        registeredCommands,
        registeredProviders,
        registeredViews,
        contentProviders,
        mcpProviderRef: () => mcpProvider,
    };
}

test("the compiled bundle activates and wires every contributed surface", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    assert.ok(fs.existsSync(OUT), "run `npm run compile` first (out/extension.js missing)");

    const manifest = JSON.parse(
        fs.readFileSync(path.join(EXTENSION_ROOT, "package.json"), "utf8"),
    );
    const contributed = manifest.contributes.commands.map((command) => command.command);
    const configValues = { serverPath: binary, baseUrl: "", scopes: ["memory:read"] };
    const host = vscodeStub(configValues);

    // Intercept `require("vscode")` for the bundle only.
    const originalLoad = Module._load;
    Module._load = function (request, parent, isMain) {
        if (request === "vscode") return host.stub;
        return originalLoad.call(this, request, parent, isMain);
    };
    let extension;
    try {
        const require = createRequire(import.meta.url);
        delete require.cache[OUT];
        extension = require(OUT);
    } finally {
        Module._load = originalLoad;
    }

    const subscriptions = [];
    const context = { subscriptions };
    extension.activate(context);

    // Every command the manifest contributes is registered.
    assert.deepEqual(
        [...host.registeredCommands.keys()].sort(),
        [...contributed].sort(),
        "the registered commands match the manifest exactly",
    );
    // Every tree view the manifest contributes exists (manifest-driven, so a
    // new domain view is covered without editing this assertion). The views
    // live in the `ukma` sidebar container; flatten every contributed group
    // so the assertion survives the views moving between containers.
    const contributedViews = Object.values(manifest.contributes.views)
        .flat()
        .map((view) => view.id);
    assert.deepEqual(host.registeredViews.sort(), contributedViews.sort());
    assert.ok(host.contentProviders.has("ukma-memory-preview"));
    // The MCP server definition provider is registered under the manifest id.
    assert.deepEqual(host.registeredProviders, ["ukma"]);

    // The provider hands the editor exactly the documented server definition:
    // the configured binary, spawned with `--mcp --index-cwd <canonicalised
    // workspace root>`. The arg is canonicalised (drive letter folded, slashes
    // normalised) so the string the CLI hashes for its port byte-matches the
    // string the client hashed — a raw Windows path can vary in casing.
    const workspace = scratchWorkspace();
    try {
        host.stub.workspace.workspaceFolders = [{ uri: { fsPath: workspace } }];
        const provider = host.mcpProviderRef().provider;
        const definitions = provider.provideMcpServerDefinitions({});
        assert.equal(definitions.length, 1);
        const definition = definitions[0];
        assert.equal(definition.command, binary);
        const canonical = canonicaliseRoot(workspace);
        // `--watch` rides along by default (autoFollow): the CLI re-indexes on
        // change and hot-swaps the live session, so the index follows the
        // workspace without a restart.
        assert.deepEqual(definition.args, ["--mcp", "--index-cwd", canonical, "--watch"]);
    } finally {
        fs.rmSync(workspace, { recursive: true, force: true });
    }

    // Deactivate is a no-op that must not throw.
    extension.deactivate();
    assert.ok(subscriptions.length >= 5, "the extension disposed through subscriptions");
});

// ---------------------------------------------------------------------------
// 4. Retrieval quality — the binary the extension launches actually retrieves
//    seeded code, document and memory knowledge (not just that endpoints
//    respond). This is the "does the extension help the agent?" test, run
//    through the exact `ukma --mcp --index-cwd <workspace>` process the
//    extension's MCP server definition spawns, on the same gold-shaped corpus
//    the A/B harness uses.
// ---------------------------------------------------------------------------

test("the binary the extension launches serves code, doc and memory knowledge", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    const workspace = retrievalWorkspace();
    const session = runMcpSession(workspace);
    try {
        await session.call("initialize", {
            protocolVersion: "2024-11-05",
            capabilities: {},
            clientInfo: { name: "vscode-retrieval-test", version: "0" },
        });

        // --- code surface: materialise the graph, then walk it ---
        callBody(
            await session.call("tools/call", {
                name: "ukma_code_analyze_repository_v1",
                arguments: {
                    revision: {
                        repository_id: "repo",
                        vcs: "git",
                        commit_sha: "@cwd",
                        tree_sha: null,
                        dirty_policy: "snapshot",
                    },
                    parser_profile: "default",
                    include_globs: [],
                    exclude_globs: [],
                    asynchronous: true,
                },
            }),
            "code.analyze_repository",
        );

        // Symbol search finds the callee by name.
        const symbolPage = callBody(
            await session.call("tools/call", {
                name: "ukma_code_find_symbols_v1",
                arguments: {
                    repository_id: "repo",
                    revision: "@cwd",
                    query: "rotate_deploy_keys",
                    kinds: [],
                    path_glob: null,
                    language: null,
                    page: { cursor: null, limit: 10 },
                },
            }),
            "code.find_symbols",
        );
        const symbol = (symbolPage.data.items || []).find(
            (item) => item.name === "rotate_deploy_keys",
        );
        assert.ok(symbol, "rotate_deploy_keys is found by symbol search");

        // One hop: the direct caller of the callee (a text scan cannot resolve
        // this — the caller name never sits on the callee's line).
        const oneHop = callBody(
            await session.call("tools/call", {
                name: "ukma_code_query_callers_v1",
                arguments: {
                    symbol_id: symbol.id,
                    direction: "in",
                    edge_kinds: [],
                    max_depth: 1,
                    max_nodes: 100,
                    page: { cursor: null, limit: 10 },
                },
            }),
            "code.query_callers (1 hop)",
        );
        const oneHopCallerId = (oneHop.data.items || []).map((item) => item.source)[0];
        assert.ok(oneHopCallerId, "the one-hop call edge is present");
        const oneHopSymbol = callBody(
            await session.call("tools/call", {
                name: "ukma_code_get_symbol_v1",
                arguments: { symbol_id: oneHopCallerId },
            }),
            "code.get_symbol (1 hop)",
        );
        assert.equal(
            oneHopSymbol.data.name,
            "nightly_deploy",
            "the one-hop caller resolves to nightly_deploy",
        );

        // Two hops: walk the edge again to the entry point
        // (schedule_deploy -> nightly_deploy -> rotate_deploy_keys).
        const twoHop = callBody(
            await session.call("tools/call", {
                name: "ukma_code_query_callers_v1",
                arguments: {
                    symbol_id: oneHopCallerId,
                    direction: "in",
                    edge_kinds: [],
                    max_depth: 1,
                    max_nodes: 100,
                    page: { cursor: null, limit: 10 },
                },
            }),
            "code.query_callers (2 hops)",
        );
        const twoHopCallerId = (twoHop.data.items || []).map((item) => item.source)[0];
        assert.ok(twoHopCallerId, "the two-hop call edge is present");
        const twoHopSymbol = callBody(
            await session.call("tools/call", {
                name: "ukma_code_get_symbol_v1",
                arguments: { symbol_id: twoHopCallerId },
            }),
            "code.get_symbol (2 hops)",
        );
        assert.equal(
            twoHopSymbol.data.name,
            "schedule_deploy",
            "the entry point is two call edges away",
        );

        // --- document surface: ingest the runbook, then search it ---
        const runbookPath = path.join(workspace, "docs", "runbook.md");
        const runbook = fs.readFileSync(runbookPath, "utf8");
        const ingest = callBody(
            await session.call("tools/call", {
                name: "ukma_document_ingest_v1",
                arguments: {
                    source: {
                        source_uri: runbookPath,
                        media_type: "text/markdown",
                        content_hash: sha256Hex(runbook),
                        revision: "r1",
                        artifact_ref: runbookPath,
                    },
                    parser_profile: "plain-text/1",
                    include_images: false,
                    asynchronous: true,
                },
            }),
            "document.ingest",
        );
        assert.equal(ingest.data.stage, "ready", "the runbook ingests");
        // The binary's MCP context is the development scope
        // (`tenant-dev/project-dev`, hardcoded in `dev_context`), so the
        // search must read that same scope to see the ingested runbook.
        const docSearch = callBody(
            await session.call("tools/call", {
                name: "ukma_document_search_v1",
                arguments: {
                    tenant_id: "tenant-dev",
                    project_id: "project-dev",
                    query: "staging port",
                    document_refs: [],
                    languages: [],
                    block_kinds: [],
                    page: { cursor: null, limit: 10 },
                },
            }),
            "document.search",
        );
        assert.ok(
            JSON.stringify(docSearch.data).includes("8081"),
            "the runbook's port fact is retrieved",
        );

        // --- memory surface: the write path works, and the §26.4 sandbox
        //     boundary is honestly enforced in the real binary ------------
        // The MCP stdio dev context carries no sandbox identity
        // (`session_id: None, agent_id: None`), so an episodic record stored
        // under a concrete session/agent stays inside that sandbox and is
        // invisible to this sandbox-less session — exactly the boundary the
        // Rust e2e asserts in `stdio_lifecycle_e2e.rs`. This proves the
        // binary's memory write path works AND the isolation is enforced (not
        // silently bypassed). The *positive* store→retrieval hit is covered
        // by the in-process A/B test (`agent_knowledge_ab.rs`), which runs
        // with a matching identity context.
        const episode = callBody(
            await session.call("tools/call", {
                name: "ukma_memory_store_episode_v1",
                arguments: {
                    input: {
                        session_id: "vse-session",
                        agent_id: "vse-agent",
                        agent_depth: 0,
                        episode_type: "conversation_turn",
                        summary: "The build passed after pinning the grammar versions.",
                        full_text_ref: null,
                        key_facts: ["build passed", "grammar pinned"],
                        outcome: "success",
                        source_refs: [],
                        importance_score: 0.8,
                        language: "en",
                        evidence: [],
                    },
                },
            }),
            "memory.store_episode",
        );
        assert.equal(
            episode.data.changed,
            true,
            "the episode commits through the real binary (memory write path works)",
        );
        const memSearch = callBody(
            await session.call("tools/call", {
                name: "ukma_memory_search_v1",
                arguments: {
                    query: {
                        query: "did the build pass after the dependency change?",
                        kinds: [],
                        max_results: 5,
                        detail: "summary",
                        max_tokens: 2000,
                        rerank: "off",
                        namespaces: [],
                        plan: false,
                    },
                },
            }),
            "memory.search",
        );
        assert.equal(
            (memSearch.data.items || []).length,
            0,
            "§26.4: the episodic record stays in its sandbox; the sandbox-less dev session does not see it (boundary enforced, not bypassed)",
        );
    } finally {
        await session.close();
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});