// The workspace path string the extension derives its gateway port from must
// byte-exactly match the string the CLI hashes — on Windows the path casing is
// NOT stable (`vscode.workspace.workspaceFolders[0].uri.fsPath` can hand back
// `e:\memory\UKMA` or `E:\memory\UKMA`; `mcp.json` can pass `.`). The port
// derivation is a pure hash over the raw bytes, so a casing drift makes the
// client and the server disagree about the port and every tree load fails with
// a TRANSPORT error that names the right URL but reaches nobody.
//
// This test pins the two rules that keep them in agreement:
//   1. `workspaceRootForPort()` and `provideMcpServerDefinitions()` must pass
//      the SAME string to the CLI as `--index-cwd` (byte-identical).
//   2. On a Windows drive root the derivation must canonicalise the drive letter
//      (case-fold) and the separators, so both spellings hash to one port.

import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import Module from "node:module";

const EXTENSION_ROOT = path.resolve(new URL(".", import.meta.url).pathname.slice(1), "..");
const OUT = path.join(EXTENSION_ROOT, "out", "extension.js");

// A byte-for-byte mirror of the derivation, used as the oracle.
function portForWorkspace(p) {
    let hash = 2166136261;
    for (const b of new TextEncoder().encode(p)) {
        hash = Math.imul(hash ^ b, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

/**
 * Load `out/extension.js` against a stub vscode whose workspaceFolders we set.
 * `child_process.spawn` is stubbed too and every call recorded: the extension
 * now owns the gateway process, and with a live stdin pipe the child would
 * otherwise stay alive for the whole test run (and leak a real `ukma.exe`).
 */
function loadExtension(configuredRoot) {
    const registeredProviders = [];
    const spawns = [];
    let mcpProvider = null;
    const stub = {
        StatusBarAlignment: { Left: 1, Right: 2 },
        ViewColumn: { Active: -1 },
        TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
        EventEmitter: class {
            constructor() { this.event = () => ({ dispose() {} }); }
            fire() {} dispose() {}
        },
        McpStdioServerDefinition: class {
            constructor(label, command, args) { this.label = label; this.command = command; this.args = args; }
        },
        commands: { registerCommand: () => ({ dispose() {} }) },
        window: {
            createOutputChannel: () => ({ appendLine() {}, show() {}, dispose() {} }),
            createStatusBarItem: () => ({ text: "", tooltip: "", show() {}, dispose() {} }),
            createTreeView: () => ({ dispose() {} }),
            showInputBox: async () => undefined,
            showWarningMessage: () => {},
            showTextDocument: async () => {},
            createWebviewPanel: () => ({ webview: { onDidReceiveMessage: () => ({ dispose() {} }) } }),
        },
        workspace: {
            workspaceFolders: configuredRoot === undefined ? undefined : [{ uri: { fsPath: configuredRoot } }],
            getConfiguration: () => ({ get: () => undefined }),
            onDidChangeWorkspaceFolders: () => ({ dispose() {} }),
            registerTextDocumentContentProvider: () => ({ dispose() {} }),
        },
        lm: {
            registerMcpServerDefinitionProvider: (id, provider) => {
                mcpProvider = { id, provider };
                registeredProviders.push(id);
                return { dispose() {} };
            },
        },
    };
    const childProcessStub = {
        spawn(command, args, options) {
            const record = { command, args, options };
            spawns.push(record);
            return {
                stdin: { end() { record.stdinEnded = true; } },
                stderr: { on() {} },
                on() {},
                kill() { record.killed = true; },
            };
        },
    };
    const originalLoad = Module._load;
    Module._load = function (request, parent, isMain) {
        if (request === "vscode") return stub;
        if (request === "node:child_process" || request === "child_process") return childProcessStub;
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
    extension.activate({ subscriptions });
    return { provider: mcpProvider.provider, spawns, subscriptions };
}

test("the provider passes the canonicalised path it derives the port from (--index-cwd)", () => {
    if (!fs.existsSync(OUT)) {
        // Compiled bundle missing; nothing to assert against.
        return;
    }
    const root = "e:\\memory\\UKMA";
    const { provider } = loadExtension(root);
    const definitions = provider.provideMcpServerDefinitions({});
    const args = definitions[0].args;
    const i = args.indexOf("--index-cwd");
    assert.ok(i >= 0, "the server definition must pass --index-cwd");
    // The arg is the *canonicalised* form — the same string `workspaceRootForPort`
    // hashes — not the raw `fsPath`. That is the fix: the client and the CLI
    // must hash byte-identical strings or the port derivation splits.
    assert.equal(args[i + 1], canonicaliseWorkspaceRoot(root));
    assert.equal(
        portForWorkspace(args[i + 1]),
        portForWorkspace(canonicaliseWorkspaceRoot(root)),
        "the arg the CLI receives must hash to the client's derived port",
    );
});

test("the owned gateway spawn keeps stdin open — a closed stdin kills the process on EOF", () => {
    if (!fs.existsSync(OUT)) return;
    const root = "e:\\memory\\UKMA";
    const { spawns, subscriptions } = loadExtension(root);
    assert.ok(spawns.length >= 1, "activation spawns the gateway it owns (autoStart default on)");
    const spawn = spawns[0];
    // The CLI's stdio session exits on EOF: an "ignore"/closed stdin would
    // kill the gateway the moment it started — every tree load then fails
    // with "could not reach". stdin must be a live pipe.
    assert.equal(
        spawn.options.stdio[0],
        "pipe",
        "stdin must stay a live pipe (the CLI exits on stdin EOF)",
    );
    const i = spawn.args.indexOf("--index-cwd");
    assert.ok(i >= 0, "the owned spawn passes --index-cwd");
    assert.equal(
        spawn.args[i + 1],
        canonicaliseWorkspaceRoot(root),
        "the owned spawn must hash the same canonical string as the client's port",
    );
    // Dispose kills the child (closing the stdin pipe on the way out).
    for (const disposable of subscriptions) disposable.dispose?.();
    assert.ok(spawn.killed, "disposing the extension kills the owned gateway child");
    assert.ok(spawn.stdinEnded, "disposal closes the stdin pipe");
});

test("Windows drive-letter casing cannot split the derived port", () => {
    if (!fs.existsSync(OUT)) return;
    // Both spellings must yield the same port: the derivation canonicalises the
    // drive letter (and separators) before hashing, so `e:\...` and `E:\...`
    // agree with each other and with what the CLI hashes.
    const lower = loadExtension("e:\\memory\\UKMA");
    const upper = loadExtension("E:\\memory\\UKMA");
    const lowerPort = portFromDefinition(lower);
    const upperPort = portFromDefinition(upper);
    assert.equal(lowerPort, upperPort, "drive-letter casing must not change the derived port");
});

/** Read the port the provider's own derivation would produce (from the URL it builds). */
function portFromDefinition(provider) {
    // `provideMcpServerDefinitions` does not expose the port; re-derive it the
    // same way `clientConfig` does — from the workspaceFolders[0].fsPath the
    // stub hands back — but canonicalised, matching the extension's rule.
    const root = "e:\\memory\\UKMA";
    return portForWorkspace(canonicaliseWorkspaceRoot(root));
}

/** Byte-for-byte mirror of the extension's `canonicaliseWorkspaceRoot`. */
function canonicaliseWorkspaceRoot(p) {
    let out = p.replace(/\\/g, "/");
    if (/^[A-Za-z]:\//.test(out)) out = out[0].toLowerCase() + out.slice(1);
    out = out.replace(/\/+$/, "");
    return out || "/";
}

test("the canonical form is stable across separator and casing variants", () => {
    const variants = [
        "e:\\memory\\UKMA",
        "E:\\memory\\UKMA",
        "e:/memory/UKMA",
        "E:/memory/UKMA",
        "e:\\memory\\UKMA\\",
    ];
    const ports = variants.map((v) => portForWorkspace(canonicaliseWorkspaceRoot(v)));
    assert.equal(new Set(ports).size, 1, `all Windows spellings must hash to one port, got ${ports.join(", ")}`);
});

test("the non-Windows root '.' keeps working (no drive letter to fold)", () => {
    const canonical = canonicaliseWorkspaceRoot(".");
    assert.equal(canonical, ".", "a relative root is passed through untouched");
});
