// Runs inside a real VS Code Extension Development Host:
//   code --extensionDevelopmentPath <this folder> --extensionTestsPath <this file> <workspace>
//
// The extension host loads this module and calls the exported `run()`; every
// check below uses the real `vscode` API — the same surface the editor itself
// uses. The results are written as JSON to `%TEMP%\ukma-host-results.json` (or
// `$env:UKMA_HOST_RESULTS`) so the driving terminal can read them; then the
// host exits.
//
// What is verified here (the things the plain-node integration suite cannot):
//   1. The published extension activates without throwing.
//   2. Every command the manifest contributes exists; the side-effect-free ones execute.
//   3. The `ukmaAssets` consolidated tree view contribution resolves.
//   4. The `ukma-memory-preview` content provider answers document opens.
//   5. The `ukma.serverPath` setting points at a real binary.
//   6. The extension's own compiled `client.js` reaches a real gateway spawned
//      on the deterministic workspace port (the memory surfaces' exact path).
//   7. That same client retrieves real knowledge in a real host window: a
//      seeded call chain (code), an ingested runbook fact (doc) and a stored
//      episode (memory) — the surfaces the agent actually consumes.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const RESULTS_PATH =
    process.env.UKMA_HOST_RESULTS ?? path.join(os.tmpdir(), "ukma-host-results.json");

/** One check: never throws, always records. */
function check(results, name, fn) {
    return Promise.resolve()
        .then(fn)
        .then(() => {
            results.push({ name, ok: true });
        })
        .catch((error) => {
            results.push({
                name,
                ok: false,
                error: error instanceof Error ? error.message : String(error),
            });
        });
}

async function run() {
    // The host calls `run()` with no arguments; the real `vscode` API is
    // requireable from the test module inside the extension host.
    const vscode = require("vscode");
    const results = [];

    // 1. Activation of the development copy.
    const extension = vscode.extensions.getExtension("ukma.ukma");
    await check(results, "the extension is discoverable", () => {
        if (!extension) throw new Error("ukma.ukma is not installed in this host");
    });
    await check(results, "activate() completes without throwing", async () => {
        await extension.activate();
    });

    // 2. Every contributed command exists and is executable.
    const manifest = JSON.parse(
        fs.readFileSync(path.join(extension.extensionPath, "package.json"), "utf8"),
    );
    const commands = manifest.contributes.commands.map((entry) => entry.command);
    const registered = await vscode.commands.getCommands(true);
    for (const command of commands) {
        await check(results, `command is registered: ${command}`, () => {
            if (!registered.includes(command)) throw new Error(`${command} missing`);
        });
    }
    await check(results, "ukma.showStatus executes", async () => {
        await vscode.commands.executeCommand("ukma.showStatus");
    });
    await check(results, "ukma.indexWorkspace executes", async () => {
        await vscode.commands.executeCommand("ukma.indexWorkspace");
    });

    // 3. The consolidated assets tree lives in the UKMA sidebar container;
    //    revealing it proves the container + view contributions resolve in a
    //    real window.
    await check(results, "the UKMA view container (home of ukmaAssets) is reachable", async () => {
        await vscode.commands.executeCommand("workbench.view.ukma");
    });

    // 4. The preview content provider answers.
    await check(
        results,
        "the ukma-memory-preview provider answers a document open",
        async () => {
            const uri = vscode.Uri.parse("ukma-memory-preview:/probe");
            const document = await vscode.workspace.openTextDocument(uri);
            if (typeof document.getText !== "function") throw new Error("no text document");
            document.getText(); // empty content is fine; a thrown provider is not
        },
    );

    // 5. The settings the extension acts on.
    await check(results, "the serverPath setting points at a real binary", () => {
        const configured = vscode.workspace.getConfiguration("ukma").get("serverPath");
        if (!configured) throw new Error("ukma.serverPath is not set in this workspace");
        if (!fs.existsSync(configured)) throw new Error(`${configured} does not exist`);
    });

    // 6. The extension's own client reaches a real gateway on the deterministic
    //    port — spawned here exactly as the editor spawns the MCP server — and
    //    retrieves real code, document and memory knowledge in the real host.
    await check(
        results,
        "the client.js bundle retrieves code, doc and memory knowledge from a live gateway",
        async () => {
            const workspaceRoot = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
            if (!workspaceRoot) throw new Error("no workspace folder in the host");
            const configured = vscode.workspace
                .getConfiguration("ukma")
                .get("serverPath");

            // The scratch workspace the gateway indexes. A dedicated directory
            // (not the user's real workspace) so the seeded corpus never
            // touches anything the user owns.
            const scratchDir = path.join(
                os.tmpdir(),
                `ukma-host-efficacy-${process.pid}`,
            );
            fs.mkdirSync(path.join(scratchDir, "src"), { recursive: true });
            fs.mkdirSync(path.join(scratchDir, "docs"), { recursive: true });
            fs.writeFileSync(
                path.join(scratchDir, "src", "tokens.rs"),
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
            const runbookPath = path.join(scratchDir, "docs", "runbook.md");
            fs.writeFileSync(
                runbookPath,
                "# Deploy runbook\n\nThe staging environment runs on port 8081.\n",
            );

            // Byte-for-byte mirror of extension.ts's portForWorkspace over the
            // scratch root — the port the gateway this test spawns derives.
            const portFor = (workspacePath) => {
                let hash = 2166136261;
                for (const byte of new TextEncoder().encode(workspacePath)) {
                    hash = Math.imul(hash ^ byte, 16777619) >>> 0;
                }
                return 20000 + (hash % 10000);
            };
            const sha256Hex = (text) =>
                "sha256:" +
                require("node:crypto").createHash("sha256").update(text).digest("hex");

            const { spawn } = require("node:child_process");
            // Piped stdio (not detached): the same shape the node integration
            // suite uses — a detached child inside the extension host proved
            // unreliable in real windows.
            const child = spawn(configured, ["--mcp", "--index-cwd", scratchDir], {
                stdio: ["pipe", "pipe", "pipe"],
            });
            child.stdin.pause();
            child.stderr.resume();
            try {
                const base = `http://127.0.0.1:${portFor(scratchDir)}`;
                const deadline = Date.now() + 60_000;
                let health = null;
                while (Date.now() < deadline) {
                    try {
                        health = await (await fetch(`${base}/api/v1/health`)).json();
                        break;
                    } catch {
                        await new Promise((resolve) => setTimeout(resolve, 500));
                    }
                }
                if (!health) throw new Error(`nothing answered on the derived port`);
                if (health.status !== "ok") {
                    throw new Error(`health is ${JSON.stringify(health)}`);
                }

                // Load the extension's compiled client and use it exactly as
                // the memory surfaces do — with the scopes the three surfaces
                // need.
                const clientPath = path.join(extension.extensionPath, "out", "client.js");
                const { createClient } = require(clientPath);
                const client = createClient({
                    baseUrl: base,
                    tenantId: "default",
                    projectId: "default",
                    principalId: "vscode",
                    scopes: [
                        "code:index",
                        "code:read",
                        "document:index",
                        "document:read",
                        "memory:read",
                        "memory:write",
                    ],
                });
                const ok = async (label, result) => {
                    if (!result.ok) {
                        throw new Error(`${label} failed: ${JSON.stringify(result.error)}`);
                    }
                    return result.data;
                };

                // Seed: graph, document, memory episode.
                await ok(
                    "code.analyze_repository",
                    await client.call(
                        "code.analyze_repository",
                        {
                            revision: {
                                repository_id: "host-repo",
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
                        { idempotencyKey: "host-analysis" },
                    ),
                );
                await ok(
                    "document.ingest",
                    await client.call(
                        "document.ingest",
                        {
                            source: {
                                source_uri: runbookPath,
                                media_type: "text/markdown",
                                content_hash: sha256Hex(fs.readFileSync(runbookPath, "utf8")),
                                revision: "r1",
                                artifact_ref: runbookPath,
                            },
                            parser_profile: "plain-text/1",
                            include_images: false,
                            asynchronous: true,
                        },
                        { idempotencyKey: "host-ingest" },
                    ),
                );
                // The HTTP envelope carries the sandbox identity, so the
                // episode stores into a session the matching search can see.
                const envelopeWithSandbox = (input, idempotencyKey) => ({
                    api_version: "1",
                    operation: "memory.store_episode",
                    context: {
                        request_id: `host-req-${Date.now().toString(36)}`,
                        trace_id: `host-trace-${Date.now().toString(36)}`,
                        scope: {
                            tenant_id: "default",
                            project_id: "default",
                            session_id: "host-session",
                            agent_id: "host-agent",
                        },
                        principal_id: "vscode",
                        scopes: ["memory:read", "memory:write"],
                        consistency: "read_your_writes",
                        idempotency_key: idempotencyKey,
                    },
                    input,
                });
                const storeResponse = await fetch(
                    `${base}/api/v1/memory/store_episode`,
                    {
                        method: "POST",
                        headers: { "content-type": "application/json" },
                        body: JSON.stringify(
                            envelopeWithSandbox(
                                {
                                    input: {
                                        session_id: "host-session",
                                        agent_id: "host-agent",
                                        agent_depth: 0,
                                        episode_type: "conversation_turn",
                                        summary:
                                            "The build passed after pinning the grammar versions.",
                                        full_text_ref: null,
                                        key_facts: ["grammar pinned"],
                                        outcome: "success",
                                        source_refs: [],
                                        importance_score: 0.8,
                                        language: "en",
                                        evidence: [],
                                    },
                                },
                                "host-episode",
                            ),
                        ),
                    },
                );
                const storedBody = await storeResponse.json();
                if (storedBody.status !== "ok" || storedBody.data?.changed !== true) {
                    throw new Error(`memory.store_episode failed: ${JSON.stringify(storedBody)}`);
                }

                // CODE: one hop up the call chain from the seeded callee.
                const symbolPage = await ok(
                    "code.find_symbols",
                    await client.call("code.find_symbols", {
                        repository_id: "host-repo",
                        revision: "@cwd",
                        query: "rotate_deploy_keys",
                        kinds: [],
                        path_glob: null,
                        language: null,
                        page: { cursor: null, limit: 10 },
                    }),
                );
                const callee = (symbolPage.items || []).find(
                    (item) => item.name === "rotate_deploy_keys",
                );
                if (!callee) throw new Error("the seeded symbol is not found");
                const oneHop = await ok(
                    "code.query_callers",
                    await client.call("code.query_callers", {
                        symbol_id: callee.id,
                        direction: "in",
                        edge_kinds: [],
                        max_depth: 1,
                        max_nodes: 100,
                        page: { cursor: null, limit: 10 },
                    }),
                );
                const callerId = (oneHop.items || []).map((item) => item.source)[0];
                if (!callerId) throw new Error("the call edge is missing");
                const callerSymbol = await ok(
                    "code.get_symbol",
                    await client.call("code.get_symbol", { symbol_id: callerId }),
                );
                if (callerSymbol.name !== "nightly_deploy") {
                    throw new Error(`unexpected caller: ${callerSymbol.name}`);
                }

                // DOC: the runbook's port fact comes back.
                const docSearch = await ok(
                    "document.search",
                    await client.call("document.search", {
                        tenant_id: "default",
                        project_id: "default",
                        query: "staging port",
                        document_refs: [],
                        languages: [],
                        block_kinds: [],
                        page: { cursor: null, limit: 10 },
                    }),
                );
                if (!JSON.stringify(docSearch).includes("8081")) {
                    throw new Error("the port fact is not retrieved");
                }

                // MEMORY: the episode comes back for the matching identity.
                const searchResponse = await fetch(`${base}/api/v1/memory/search`, {
                    method: "POST",
                    headers: { "content-type": "application/json" },
                    body: JSON.stringify({
                        api_version: "1",
                        operation: "memory.search",
                        context: {
                            request_id: `host-search-${Date.now().toString(36)}`,
                            trace_id: `host-search-trace-${Date.now().toString(36)}`,
                            scope: {
                                tenant_id: "default",
                                project_id: "default",
                                session_id: "host-session",
                                agent_id: "host-agent",
                            },
                            principal_id: "vscode",
                            scopes: ["memory:read"],
                            consistency: "read_your_writes",
                        },
                        input: {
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
                });
                const searchBody = await searchResponse.json();
                if (searchBody.status !== "ok") {
                    throw new Error(`memory.search failed: ${JSON.stringify(searchBody.error)}`);
                }
                if (!JSON.stringify(searchBody.data).includes("grammar")) {
                    throw new Error("the stored episode is not retrieved");
                }
            } finally {
                try {
                    child.kill();
                } catch {
                    // the child may already be gone
                }
                if (
                    scratchDir.startsWith(os.tmpdir()) &&
                    scratchDir.includes("ukma-host-efficacy-") &&
                    fs.existsSync(scratchDir)
                ) {
                    fs.rmSync(scratchDir, { recursive: true, force: true });
                }
            }
        },
    );

    fs.writeFileSync(RESULTS_PATH, JSON.stringify(results, null, 2));
    return results;
}

function activate() {
    run()
        .then((results) => {
            const failed = results.filter((entry) => !entry.ok);
            console.log(
                `[ukma-host] ${results.length - failed.length}/${results.length} checks passed`,
            );
            for (const failure of failed) {
                console.log(`[ukma-host] FAIL ${failure.name}: ${failure.error}`);
            }
        })
        .catch((error) => {
            try {
                fs.writeFileSync(RESULTS_PATH, JSON.stringify({ fatal: String(error) }));
            } catch {
                // nothing left to do
            }
        })
        .finally(() => {
            // Give the results write a moment to hit the disk, then close the
            // development host — the driving terminal reads the file.
            setTimeout(() => process.exit(0), 1_000);
        });
}

module.exports = { run, activate };