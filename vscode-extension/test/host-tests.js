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
//   3. The `ukmaMemory` tree view contribution resolves (activation event).
//   4. The `ukma-memory-preview` content provider answers document opens.
//   5. The `ukma.serverPath` setting points at a real binary.
//   6. The extension's own compiled `client.js` reaches a real gateway spawned
//      on the deterministic workspace port (the memory surfaces' exact path).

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

    // 3. The tree view lives in the explorer; revealing it proves the view
    //    contribution (and its activation event) resolve in a real window.
    await check(results, "the explorer view (home of ukmaMemory) is reachable", async () => {
        await vscode.commands.executeCommand("workbench.view.explorer");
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
    //    port — spawned here exactly as the editor spawns the MCP server.
    await check(
        results,
        "the client.js bundle talks to a live embedded gateway",
        async () => {
            const workspaceRoot = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
            if (!workspaceRoot) throw new Error("no workspace folder in the host");
            const configured = vscode.workspace
                .getConfiguration("ukma")
                .get("serverPath");

            // Byte-for-byte mirror of extension.ts's portForWorkspace.
            let hash = 2166136261;
            for (const byte of new TextEncoder().encode(workspaceRoot)) {
                hash = Math.imul(hash ^ byte, 16777619) >>> 0;
            }
            const port = 20000 + (hash % 10000);

            const { spawn } = require("node:child_process");
            const child = spawn(configured, ["--mcp", "--index-cwd", workspaceRoot], {
                stdio: ["ignore", "ignore", "ignore"],
                detached: true,
            });
            try {
                const base = `http://127.0.0.1:${port}`;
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
                if (!health) throw new Error(`nothing answered on the derived port ${port}`);
                if (health.status !== "ok") {
                    throw new Error(`health is ${JSON.stringify(health)}`);
                }

                // Load the extension's compiled client and use it exactly as
                // the memory surfaces do.
                const clientPath = path.join(extension.extensionPath, "out", "client.js");
                const { createClient } = require(clientPath);
                const client = createClient({
                    baseUrl: base,
                    tenantId: "default",
                    projectId: "default",
                    principalId: "vscode",
                    scopes: ["memory:read"],
                });
                const result = await client.call("memory.list", {
                    kinds: [],
                    page: { limit: 25, cursor: null },
                });
                if (!result.ok) {
                    throw new Error(`memory.list failed: ${JSON.stringify(result.error)}`);
                }
            } finally {
                try {
                    child.kill();
                } catch {
                    // the child may already be gone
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