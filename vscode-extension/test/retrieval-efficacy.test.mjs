// Retrieval-efficacy tests: does the extension actually hand the agent the
// code, document and memory knowledge it advertises?
//
// The sibling `integration.test.mjs` proves the stdio MCP transport works and
// that the §26.4 sandbox boundary is enforced (a negative). This suite covers
// the transport the extension's own UI runs on — the embedded HTTP gateway on
// the deterministic workspace port that `client.ts` posts to for the memory
// tree, the context preview and the review panel — and closes the loop from
// retrieval to the agent-visible surface:
//
//   1. CODE:  the compiled `out/client.js` (the extension's real HTTP client)
//      walks the call graph through the gateway: find_symbols → query_callers
//      1 hop → 2 hops (schedule_deploy → nightly_deploy → rotate_deploy_keys).
//      A text-grep agent cannot resolve call edges; the graph can.
//   2. DOC:   the same client ingests the runbook and retrieves the port fact
//      with a lexical negative control that must NOT retrieve it.
//   3. MEMORY: through the gateway's envelope (which may carry a sandbox
//      identity in `context.scope`), an episode stored under a session/agent
//      sandbox is retrieved by a matching-identity search — the positive
//      store→retrieval hit the stdio test cannot produce (its dev context is
//      sandbox-less). A different-session search must see nothing (§26.4),
//      and the retrieved page must render through the compiled tree + context
//      preview modules into text the agent actually sees.
//   4-6. PER-DOMAIN A/B SCOREBOARDS: one seeded corpus, three domains, each
//      with its own bare-vs-extension recall@1 and context-chars measurement.
//      The bare arm is the realistic no-extension agent: grep over disk for
//      the question's words (it does not know the answers); a question counts
//      as answered only when the answer token appears on a matched line —
//      what flat text can actually hand an agent. Expected per domain:
//        code    — bare 1/3 (lexical only), extension 3/3 (graph edges);
//        doc     — bare 1/2, extension 1/2 (parity on lexical facts, plus a
//                  disjoint-query negative control neither arm leaks through);
//        memory  — bare 0/2 (episodes never touch disk), extension 2/2
//                  (stemmer-bridged hits), with the §26.4 session wall held.
//
// Every test skips honestly when no `ukma` binary is reachable. Run with
// `npm test` (compile first, so `out/*.js` reflect `src/*.ts`).

import test, { after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const EXTENSION_ROOT = path.resolve(new URL(".", import.meta.url).pathname.slice(1), "..");
const OUT_CLIENT = path.join(EXTENSION_ROOT, "out", "client.js");
const OUT_TREE = path.join(EXTENSION_ROOT, "out", "memoryTree.js");
const OUT_PREVIEW = path.join(EXTENSION_ROOT, "out", "contextPreview.js");

/**
 * Resolve the `ukma` binary: `$UKMA_BIN` wins; otherwise the *newest* of the
 * installed CLI and the repo builds — an older installed CLI missing recent
 * gateway fixes would otherwise shadow the repo build under test.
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
 * (FNV-1a 32 over the UTF-8 bytes, `20000 + hash % 10000`) — the port the
 * extension's client derives from the workspace root.
 */
function portForWorkspace(workspacePath) {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(workspacePath)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

/** The `sha256:<hex>` content hash `document.ingest` expects. */
function sha256Hex(text) {
    return "sha256:" + createHash("sha256").update(text).digest("hex");
}

let scratchCounter = 0;

/**
 * The gold corpus: a Rust call chain two edges deep (code graph), a runbook
 * with one lexical fact (documents), shaped like the A/B harness corpus.
 */
function retrievalWorkspace() {
    scratchCounter += 1;
    const dir = path.join(
        os.tmpdir(),
        `ukma-vse-efficacy-${process.pid}-${scratchCounter}`,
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
    fs.writeFileSync(
        path.join(dir, "docs", "policy.md"),
        "# Key rotation policy\n\nDeploy keys rotate every Friday at midnight UTC.\n",
    );
    return dir;
}

/**
 * Spawn the exact process the extension's MCP server definition spawns
 * (`ukma --mcp --index-cwd <workspace>`) and wait for the embedded HTTP
 * gateway on the deterministic port to answer health.
 */
async function spawnGateway(workspace, { deadlineMs = 60_000 } = {}) {
    const child = spawn(ukmaBinary(), ["--mcp", "--index-cwd", workspace], {
        stdio: ["pipe", "pipe", "pipe"],
    });
    child.stdin.pause();
    child.stderr.resume();
    const base = `http://127.0.0.1:${portForWorkspace(workspace)}`;
    const deadline = Date.now() + deadlineMs;
    while (Date.now() < deadline) {
        try {
            const response = await fetch(`${base}/api/v1/health`);
            const health = await response.json();
            if (health.status === "ok") {
                return { child, base };
            }
        } catch {
            // not listening yet
        }
        await new Promise((resolve) => setTimeout(resolve, 500));
    }
    child.kill();
    throw new Error(`the embedded gateway never answered on the derived port`);
}

/**
 * A raw envelope POST — the same wire shape `client.ts` builds, with the two
 * extensions `buildContext` does not cover: a sandbox identity in
 * `context.scope` (the wire `ScopeRef` allows `session_id`/`agent_id`) and an
 * idempotency key for the create operations.
 */
async function rawCall(base, operation, input, { scopes, sessionId, agentId, idempotencyKey } = {}) {
    const scope = { tenant_id: "default", project_id: "default" };
    if (sessionId) scope.session_id = sessionId;
    if (agentId) scope.agent_id = agentId;
    const context = {
        request_id: `eff-req-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
        trace_id: `eff-trace-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
        scope,
        principal_id: "vscode-efficacy",
        scopes,
        consistency: "read_your_writes",
    };
    if (idempotencyKey) context.idempotency_key = idempotencyKey;
    const response = await fetch(`${base}/api/v1/${operation.replace(/\./g, "/")}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
            api_version: "1",
            operation,
            context,
            input,
        }),
    });
    const body = await response.json();
    assert.equal(
        body.status,
        "ok",
        `${operation} envelope: ${JSON.stringify(body.error)}`,
    );
    return body.data;
}

/** The compiled client the extension ships (`out/client.js`, CJS). */
function extensionClient(base, scopes) {
    assert.ok(
        fs.existsSync(OUT_CLIENT),
        "run `npm run compile` first (out/client.js missing)",
    );
    const { createClient } = require(OUT_CLIENT);
    return createClient({
        baseUrl: base,
        tenantId: "default",
        projectId: "default",
        principalId: "vscode-efficacy",
        scopes,
    });
}

/** Unwrap a client call: ok + data, with the error surfaced when not. */
function expectOk(result, label) {
    assert.equal(result.ok, true, `${label}: ${JSON.stringify(result.error)}`);
    return result.data;
}

// ---------------------------------------------------------------------------
// 1. CODE — the extension's HTTP client walks the call graph
// ---------------------------------------------------------------------------

test("the extension's HTTP client retrieves code knowledge through the call graph", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    const workspace = retrievalWorkspace();
    const { child, base } = await spawnGateway(workspace);
    try {
        const client = extensionClient(base, ["code:index", "code:read"]);

        // Materialise the graph exactly the way an agent session does.
        expectOk(
            await client.call("code.analyze_repository", {
                revision: {
                    repository_id: "repo-efficacy",
                    vcs: "git",
                    commit_sha: "@cwd",
                    tree_sha: null,
                    dirty_policy: "snapshot",
                },
                parser_profile: "default",
                include_globs: [],
                exclude_globs: [],
                asynchronous: true,
            }, { idempotencyKey: "eff-analysis" }),
            "code.analyze_repository",
        );

        // Lexical fact: the symbol itself is findable by name.
        const symbolPage = expectOk(
            await client.call("code.find_symbols", {
                repository_id: "repo-efficacy",
                revision: "@cwd",
                query: "rotate_deploy_keys",
                kinds: [],
                path_glob: null,
                language: null,
                page: { cursor: null, limit: 10 },
            }),
            "code.find_symbols",
        );
        const symbol = (symbolPage.items || []).find(
            (item) => item.name === "rotate_deploy_keys",
        );
        assert.ok(symbol, "rotate_deploy_keys is found by symbol search");

        // Structural fact (unreachable for a grep agent): the direct caller.
        const oneHop = expectOk(
            await client.call("code.query_callers", {
                symbol_id: symbol.id,
                direction: "in",
                edge_kinds: [],
                max_depth: 1,
                max_nodes: 100,
                page: { cursor: null, limit: 10 },
            }),
            "code.query_callers (1 hop)",
        );
        const oneHopCallerId = (oneHop.items || []).map((item) => item.source)[0];
        assert.ok(oneHopCallerId, "the one-hop call edge is present");
        const oneHopSymbol = expectOk(
            await client.call("code.get_symbol", { symbol_id: oneHopCallerId }),
            "code.get_symbol (1 hop)",
        );
        assert.equal(oneHopSymbol.name, "nightly_deploy");

        // Two hops to the entry point: schedule_deploy -> nightly_deploy ->
        // rotate_deploy_keys, walked as two single-hop queries (the shape an
        // agent actually produces).
        const twoHop = expectOk(
            await client.call("code.query_callers", {
                symbol_id: oneHopCallerId,
                direction: "in",
                edge_kinds: [],
                max_depth: 1,
                max_nodes: 100,
                page: { cursor: null, limit: 10 },
            }),
            "code.query_callers (2 hops)",
        );
        const twoHopCallerId = (twoHop.items || []).map((item) => item.source)[0];
        assert.ok(twoHopCallerId, "the two-hop call edge is present");
        const twoHopSymbol = expectOk(
            await client.call("code.get_symbol", { symbol_id: twoHopCallerId }),
            "code.get_symbol (2 hops)",
        );
        assert.equal(twoHopSymbol.name, "schedule_deploy");
    } finally {
        child.kill();
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});

// ---------------------------------------------------------------------------
// 2. DOC — ingest + search through the same client, with a negative control
// ---------------------------------------------------------------------------

test("the extension's HTTP client retrieves document knowledge with a negative control", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    const workspace = retrievalWorkspace();
    const { child, base } = await spawnGateway(workspace);
    try {
        const client = extensionClient(base, ["document:index", "document:read"]);

        const runbookPath = path.join(workspace, "docs", "runbook.md");
        const runbook = fs.readFileSync(runbookPath, "utf8");
        const ingest = expectOk(
            await client.call("document.ingest", {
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
            }, { idempotencyKey: "eff-ingest-runbook" }),
            "document.ingest",
        );
        assert.equal(ingest.stage, "ready", "the runbook ingests");

        // The port fact is retrieved by the question an agent would ask.
        const docSearch = expectOk(
            await client.call("document.search", {
                tenant_id: "default",
                project_id: "default",
                query: "staging port",
                document_refs: [],
                languages: [],
                block_kinds: [],
                page: { cursor: null, limit: 10 },
            }),
            "document.search",
        );
        assert.ok(
            JSON.stringify(docSearch).includes("8081"),
            "the runbook's port fact is retrieved",
        );

        // Negative control: a query with no shared content words must not
        // smuggle the port fact in (guards against a fixture leak).
        const negSearch = expectOk(
            await client.call("document.search", {
                tenant_id: "default",
                project_id: "default",
                query: "quantum flux capacitor nonexistent",
                document_refs: [],
                languages: [],
                block_kinds: [],
                page: { cursor: null, limit: 10 },
            }),
            "document.search (negative control)",
        );
        assert.ok(
            !JSON.stringify(negSearch).includes("8081"),
            "the disjoint query retrieves nothing about the port",
        );
    } finally {
        child.kill();
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});

// ---------------------------------------------------------------------------
// 3. MEMORY — positive store→retrieval under a sandbox identity, the §26.4
//    cross-session boundary, and the retrieval→UI rendering pipeline
// ---------------------------------------------------------------------------

test("memory knowledge is stored, retrieved and rendered through the extension surfaces", async (t) => {
    const binary = ukmaBinary();
    if (!binary) {
        t.skip("no ukma binary reachable");
        return;
    }
    assert.ok(
        fs.existsSync(OUT_TREE) && fs.existsSync(OUT_PREVIEW),
        "run `npm run compile` first (out/memoryTree.js, out/contextPreview.js missing)",
    );
    const workspace = retrievalWorkspace();
    const { child, base } = await spawnGateway(workspace);
    try {
        const memoryScopes = ["memory:read", "memory:write"];
        const sessionId = "eff-session";
        const agentId = "eff-agent";

        // Two episodes under one sandbox identity — the identity a real agent
        // session carries in its envelope context scope.
        const episodes = [
            {
                summary: "The build passed after pinning the grammar versions.",
                key_facts: ["build passed", "grammar pinned"],
                idempotencyKey: "eff-episode-build",
            },
            {
                summary: "We migrated the postgres database without downtime.",
                key_facts: ["postgres migrated cleanly"],
                idempotencyKey: "eff-episode-postgres",
            },
        ];
        for (const episode of episodes) {
            const stored = await rawCall(
                base,
                "memory.store_episode",
                {
                    input: {
                        session_id: sessionId,
                        agent_id: agentId,
                        agent_depth: 0,
                        episode_type: "conversation_turn",
                        summary: episode.summary,
                        full_text_ref: null,
                        key_facts: episode.key_facts,
                        outcome: "success",
                        source_refs: [],
                        importance_score: 0.8,
                        language: "en",
                        evidence: [],
                    },
                },
                { scopes: memoryScopes, sessionId, agentId, idempotencyKey: episode.idempotencyKey },
            );
            assert.equal(stored.changed, true, `episode stores: ${episode.summary}`);
        }

        const searchQuery = (query) => rawCall(
            base,
            "memory.search",
            {
                query: {
                    query,
                    kinds: [],
                    max_results: 5,
                    detail: "summary",
                    max_tokens: 2000,
                    rerank: "off",
                    namespaces: [],
                    plan: false,
                },
            },
            { scopes: memoryScopes, sessionId, agentId },
        );

        // Positive retrieval, matching identity: the build question finds the
        // build episode.
        const buildPage = await searchQuery("did the build pass after the dependency change?");
        const buildText = JSON.stringify(buildPage);
        assert.ok(
            buildText.includes("grammar"),
            `the build episode is retrieved by the question (got ${buildText.slice(0, 400)})`,
        );

        // Positive retrieval with inflection: "migrated" bridges to
        // "migrate"/"migration" in the query (the stemmer the search uses).
        const migratePage = await searchQuery("was the database migrated?");
        const migrateText = JSON.stringify(migratePage);
        assert.ok(
            /postgres/i.test(migrateText),
            `the postgres episode is retrieved across inflection (got ${migrateText.slice(0, 400)})`,
        );

        // §26.4 boundary, positively controlled: a *different* session's
        // sandbox sees neither episode (the sibling stdio test covers the
        // sandbox-less dev session; this pins the session-vs-session wall).
        const foreignPage = await rawCall(
            base,
            "memory.search",
            {
                query: {
                    query: "build grammar postgres migrated",
                    kinds: [],
                    max_results: 5,
                    detail: "summary",
                    max_tokens: 2000,
                    rerank: "off",
                    namespaces: [],
                    plan: false,
                },
            },
            { scopes: memoryScopes, sessionId: "eff-session-foreign", agentId: agentId },
        );
        assert.equal(
            (foreignPage.items || []).length,
            0,
            "a foreign session cannot read this sandbox's episodes (§26.4)",
        );

        // Retrieval → agent-visible surface: the page the tree would show
        // groups by kind, and the context preview renders the gold facts into
        // the text an injection would carry.
        const { buildTree, childrenOf } = require(OUT_TREE);
        const { buildContextPreview } = require(OUT_PREVIEW);
        const tree = buildTree(buildPage);
        const groups = tree.filter((node) => node.type === "kind");
        assert.ok(
            groups.some((group) => /episod/i.test(group.label)),
            `the tree groups the retrieved episodes by kind (got ${JSON.stringify(tree.map((n) => n.label))})`,
        );
        const rows = childrenOf(tree, groups[0].id);
        assert.ok(rows.length >= 1, "the kind group expands to memory rows");

        const preview = buildContextPreview(migratePage);
        assert.ok(
            /postgres/i.test(preview.text),
            `the context preview renders the retrieved fact (got ${JSON.stringify(preview.text)})`,
        );
        assert.equal(preview.omitted.length, 0, "nothing is silently dropped within budget");
    } finally {
        child.kill();
        fs.rmSync(workspace, { recursive: true, force: true });
    }
});

// ---------------------------------------------------------------------------
// 4-6. PER-DOMAIN A/B SCOREBOARDS — one seeded corpus, three domains, each
// with its own bare-vs-extension recall@1 and context-chars measurement. The
// bare arm is the realistic no-extension agent: grep over files on disk for
// the question's words (it does not know the answers); a question counts as
// answered only when the answer token appears on a matched line — what flat
// text can actually hand an agent. The extension arm is the compiled
// `out/client.js` against the live gateway. One gateway serves all three
// tests: spawned once, seeded like a long agent session, torn down after.
// ---------------------------------------------------------------------------

/** The shared gateway + corpus, spawned lazily on first use. */
let sharedGatewayState = null;

async function sharedGateway() {
    if (sharedGatewayState) return sharedGatewayState;
    const binary = ukmaBinary();
    if (!binary) return null;
    const workspace = retrievalWorkspace();
    const { child, base } = await spawnGateway(workspace);
    const sessionId = "ab-session";
    const agentId = "ab-agent";
    try {
        // Seed the way a long agent session would: graph, document, memory.
        await rawCall(
            base,
            "code.analyze_repository",
            {
                revision: {
                    repository_id: "repo-ab",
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
            { scopes: ["code:index", "code:read"], idempotencyKey: "ab-analysis" },
        );
        for (const [name, key] of [["runbook.md", "ab-ingest-runbook"], ["policy.md", "ab-ingest-policy"]]) {
            const docPath = path.join(workspace, "docs", name);
            const content = fs.readFileSync(docPath, "utf8");
            const ingest = await rawCall(
                base,
                "document.ingest",
                {
                    source: {
                        source_uri: docPath,
                        media_type: "text/markdown",
                        content_hash: sha256Hex(content),
                        revision: "r1",
                        artifact_ref: docPath,
                    },
                    parser_profile: "plain-text/1",
                    include_images: false,
                    asynchronous: true,
                },
                { scopes: ["document:index", "document:read"], idempotencyKey: key },
            );
            assert.equal(ingest.stage, "ready", `seeding document ${name}`);
        }
        for (const [summary, facts, key] of [
            ["The build passed after pinning the grammar versions.", ["grammar pinned"], "ab-build"],
            ["We migrated the postgres database without downtime.", ["postgres migrated"], "ab-postgres"],
        ]) {
            const stored = await rawCall(
                base,
                "memory.store_episode",
                {
                    input: {
                        session_id: sessionId,
                        agent_id: agentId,
                        agent_depth: 0,
                        episode_type: "conversation_turn",
                        summary,
                        full_text_ref: null,
                        key_facts: facts,
                        outcome: "success",
                        source_refs: [],
                        importance_score: 0.8,
                        language: "en",
                        evidence: [],
                    },
                },
                { scopes: ["memory:read", "memory:write"], sessionId, agentId, idempotencyKey: key },
            );
            assert.equal(stored.changed, true, `seeding episode: ${summary}`);
        }
    } catch (error) {
        child.kill();
        fs.rmSync(workspace, { recursive: true, force: true });
        throw error;
    }
    sharedGatewayState = { workspace, child, base, sessionId, agentId };
    return sharedGatewayState;
}

after(async () => {
    if (sharedGatewayState) {
        sharedGatewayState.child.kill();
        fs.rmSync(sharedGatewayState.workspace, { recursive: true, force: true });
        sharedGatewayState = null;
    }
});

/**
 * The bare arm's grade for one question: grep the corpus for the question's
 * words; the question is answered only when the answer token appears on a
 * matched line. `chars` is what flat text actually hands the agent.
 */
function bareGrade(workspace, words, answer) {
    const matched = [];
    const walk = (dir) => {
        for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
            if (entry.isDirectory()) {
                walk(path.join(dir, entry.name));
            } else if (/\.(rs|md)$/.test(entry.name)) {
                for (const line of fs.readFileSync(path.join(dir, entry.name), "utf8").split("\n")) {
                    if (words.some((word) => line.toLowerCase().includes(word))) {
                        matched.push(line);
                    }
                }
            }
        }
    };
    walk(workspace);
    return {
        hit: matched.some((line) => line.toLowerCase().includes(answer.toLowerCase())),
        chars: matched.join("\n").length,
    };
}

/** Print one domain's A/B scoreboard and return its recall numbers. */
function scoreboard(t, domain, rows) {
    const bareRecall = rows.filter((row) => row.bareHit).length;
    const extRecall = rows.filter((row) => row.extHit).length;
    const lines = rows.map(
        (row) =>
            `  ${row.name}: bare ${row.bareHit ? "HIT " : "miss"} (${row.bareChars} chars)` +
            ` / ext ${row.extHit ? "HIT " : "miss"} (${row.extChars} chars)`,
    );
    t.diagnostic(
        `[A/B ${domain}] recall@1 bare ${bareRecall}/${rows.length} vs extension ${extRecall}/${rows.length}\n` +
        lines.join("\n"),
    );
    return { bareRecall, extRecall };
}

// --- 4. CODE: the extension resolves call knowledge grep cannot ------------

test("A/B code: the extension resolves call knowledge grep cannot", async (t) => {
    const gw = await sharedGateway();
    if (!gw) {
        t.skip("no ukma binary reachable");
        return;
    }
    assert.ok(
        fs.existsSync(OUT_CLIENT),
        "run `npm run compile` first (out/client.js missing)",
    );
    const client = extensionClient(gw.base, ["code:index", "code:read"]);

    // Q1 (lexical): does the symbol exist?
    const symbolPage = expectOk(
        await client.call("code.find_symbols", {
            repository_id: "repo-ab",
            revision: "@cwd",
            query: "rotate_deploy_keys",
            kinds: [],
            path_glob: null,
            language: null,
            page: { cursor: null, limit: 10 },
        }),
        "ab code.find_symbols",
    );
    const callee = (symbolPage.items || []).find((item) => item.name === "rotate_deploy_keys");
    assert.ok(callee, "ab: the callee resolves by name");

    // Q2 (1 hop): who calls it? The caller's name never sits on the callee's
    // lines — flat text can point at the file, never resolve the identity.
    const hop1 = expectOk(
        await client.call("code.query_callers", {
            symbol_id: callee.id,
            direction: "in",
            edge_kinds: [],
            max_depth: 1,
            max_nodes: 100,
            page: { cursor: null, limit: 10 },
        }),
        "ab code.query_callers (hop 1)",
    );
    const callerId = (hop1.items || []).map((item) => item.source)[0];
    assert.ok(callerId, "ab: the one-hop edge exists");
    const callerSymbol = expectOk(
        await client.call("code.get_symbol", { symbol_id: callerId }),
        "ab code.get_symbol (hop 1)",
    );

    // Q3 (2 hops): what entry point eventually triggers it?
    const hop2 = expectOk(
        await client.call("code.query_callers", {
            symbol_id: callerId,
            direction: "in",
            edge_kinds: [],
            max_depth: 1,
            max_nodes: 100,
            page: { cursor: null, limit: 10 },
        }),
        "ab code.query_callers (hop 2)",
    );
    const entryId = (hop2.items || []).map((item) => item.source)[0];
    const entrySymbol = entryId
        ? expectOk(
            await client.call("code.get_symbol", { symbol_id: entryId }),
            "ab code.get_symbol (hop 2)",
        )
        : null;

    const b1 = bareGrade(gw.workspace, ["rotate_deploy_keys"], "rotate_deploy_keys");
    const b2 = bareGrade(gw.workspace, ["rotate_deploy_keys"], "nightly_deploy");
    const b3 = bareGrade(
        gw.workspace,
        ["rotate_deploy_keys", "eventually", "triggers"],
        "schedule_deploy",
    );
    const { bareRecall, extRecall } = scoreboard(t, "code", [
        {
            name: "does rotate_deploy_keys exist?",
            bareHit: b1.hit,
            bareChars: b1.chars,
            extHit: true,
            extChars: JSON.stringify(symbolPage.items).length,
        },
        {
            name: "who calls rotate_deploy_keys?",
            bareHit: b2.hit,
            bareChars: b2.chars,
            extHit: callerSymbol.name === "nightly_deploy",
            extChars: JSON.stringify(hop1.items).length,
        },
        {
            name: "what entry point eventually triggers rotate_deploy_keys?",
            bareHit: b3.hit,
            bareChars: b3.chars,
            extHit: entrySymbol !== null && entrySymbol.name === "schedule_deploy",
            extChars: JSON.stringify(hop2.items).length,
        },
    ]);
    assert.equal(extRecall, 3, "code: the extension answers every gold question");
    assert.equal(bareRecall, 1, "code: bare answers only the lexical question (the graph gap is real)");
    assert.ok(extRecall > bareRecall, "code: the extension strictly beats the bare agent");
});

// --- 5. DOC: parity on lexical facts, no leakage on disjoint queries -------

test("A/B doc: the extension matches lexical grep without leaking", async (t) => {
    const gw = await sharedGateway();
    if (!gw) {
        t.skip("no ukma binary reachable");
        return;
    }
    const client = extensionClient(gw.base, ["document:read"]);

    // Q1 (lexical parity): the port fact — on disk, so grep reaches it too.
    const docSearch = expectOk(
        await client.call("document.search", {
            tenant_id: "default",
            project_id: "default",
            query: "staging port",
            document_refs: [],
            languages: [],
            block_kinds: [],
            page: { cursor: null, limit: 10 },
        }),
        "ab document.search",
    );
    const q1ExtHit = JSON.stringify(docSearch).includes("8081");
    const b1 = bareGrade(gw.workspace, ["staging"], "8081");

    // Q2 (positive, lexical): a second on-disk fact — grep reaches it too.
    const policySearch = expectOk(
        await client.call("document.search", {
            tenant_id: "default",
            project_id: "default",
            query: "key rotation schedule",
            document_refs: [],
            languages: [],
            block_kinds: [],
            page: { cursor: null, limit: 10 },
        }),
        "ab document.search (rotation)",
    );
    const q2ExtHit = JSON.stringify(policySearch).includes("Friday");
    // The honest lexical floor for this question: "rotate" IS a question word
    // and the policy line carries it — grep can find the line (and read the
    // answer); what it cannot do is rank it (the runbook also mentions
    // rotation, so flat text buries the policy under a less relevant line).
    const b2 = bareGrade(gw.workspace, ["rotation", "schedule", "rotate"], "Friday");

    // Q3 (negative control): a question whose answer is nowhere in the corpus
    // must be honestly unanswered by both arms — an empty item page, no
    // smuggling of unrelated facts.
    const negSearch = expectOk(
        await client.call("document.search", {
            tenant_id: "default",
            project_id: "default",
            query: "payment gateway auth timeout",
            document_refs: [],
            languages: [],
            block_kinds: [],
            page: { cursor: null, limit: 10 },
        }),
        "ab document.search (negative control)",
    );
    const negExtHit = JSON.stringify(negSearch).includes("8081");
    const b3 = bareGrade(gw.workspace, ["payment", "gateway", "timeout"], "8081");

    const { bareRecall, extRecall } = scoreboard(t, "doc", [
        {
            name: "what port does staging run on?",
            bareHit: b1.hit,
            bareChars: b1.chars,
            extHit: q1ExtHit,
            extChars: JSON.stringify(docSearch).length,
        },
        {
            name: "when do deploy keys rotate?",
            bareHit: b2.hit,
            bareChars: b2.chars,
            extHit: q2ExtHit,
            extChars: JSON.stringify(policySearch).length,
        },
        {
            name: "what is the payment gateway auth timeout? (negative control — must miss)",
            bareHit: b3.hit,
            bareChars: b3.chars,
            extHit: negExtHit,
            extChars: JSON.stringify(negSearch).length,
        },
    ]);
    assert.equal(q1ExtHit, true, "doc: the port fact is retrieved (parity with grep)");
    assert.equal(b1.hit, true, "doc: grep reaches the lexical fact (the floor is real)");
    assert.equal(q2ExtHit, true, "doc: the rotation fact is retrieved");
    assert.equal(b2.hit, true, "doc: grep can reach the rotation line (the floor is real)");
    assert.equal(
        extRecall >= bareRecall,
        true,
        "doc: the extension never regresses vs the lexical baseline",
    );
    assert.equal(
        negExtHit,
        false,
        "doc: the disjoint query does not smuggle the fact in",
    );
    assert.deepEqual(
        negSearch.items,
        [],
        "doc: the negative control answers with an empty item page, not a hallucinated hit",
    );
    assert.equal(b3.hit, false, "doc: the disjoint query matches nothing on disk either");
});

// --- 6. MEMORY: knowledge that never touches disk --------------------------

test("A/B memory: the extension retrieves knowledge that never touches disk", async (t) => {
    const gw = await sharedGateway();
    if (!gw) {
        t.skip("no ukma binary reachable");
        return;
    }
    const search = (query, sessionId) => rawCall(
        gw.base,
        "memory.search",
        {
            query: {
                query,
                kinds: [],
                max_results: 5,
                detail: "summary",
                max_tokens: 2000,
                rerank: "off",
                namespaces: [],
                plan: false,
            },
        },
        { scopes: ["memory:read"], sessionId, agentId: gw.agentId },
    );

    // Q1: the build question — "pass" bridges to "passed" via the stemmer.
    const q1Page = await search(
        "did the build pass after the dependency change?",
        gw.sessionId,
    );
    const q1Text = JSON.stringify(q1Page);

    // Q2: the migration question — "migrate" bridges to "migrated"; no other
    // content word is shared ("store" ≠ "database"), so only the stemmer can
    // carry the hit.
    const q2Page = await search("did we migrate the store?", gw.sessionId);
    const q2Text = JSON.stringify(q2Page);

    // The bare arm: the episodes live in the gateway only, never on disk —
    // however the question is worded, grep finds nothing to answer with.
    const b1 = bareGrade(gw.workspace, ["build", "pass", "dependency", "change"], "grammar");
    const b2 = bareGrade(gw.workspace, ["migrate", "store"], "postgres");

    const { bareRecall, extRecall } = scoreboard(t, "memory", [
        {
            name: "did the build pass after the dependency change?",
            bareHit: b1.hit,
            bareChars: b1.chars,
            extHit: q1Text.includes("grammar"),
            extChars: q1Text.length,
        },
        {
            name: "did we migrate the store?",
            bareHit: b2.hit,
            bareChars: b2.chars,
            extHit: q2Text.includes("postgres"),
            extChars: q2Text.length,
        },
    ]);
    assert.equal(extRecall, 2, "memory: the extension retrieves both episodes");
    assert.equal(bareRecall, 0, "memory: grep cannot see gateway-only knowledge");
    assert.ok(extRecall > bareRecall, "memory: the extension strictly beats the bare agent");

    // §26.4: a foreign session's sandbox sees none of this.
    const foreign = await search(
        "build pass grammar postgres migrate",
        "ab-session-foreign",
    );
    assert.equal(
        (foreign.items || []).length,
        0,
        "memory: the §26.4 session wall holds under the A/B workload",
    );
});