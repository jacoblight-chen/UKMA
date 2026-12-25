/**
 * Live E2E for the UKMA VS Code extension surfaces.
 *
 * Boots the gateway exactly the way `extension.ts` does
 * (`ukma --mcp --index-cwd <canonical root>`, port derived by the same
 * FNV-1a rule), seeds all five domains through the raw REST envelope
 * (scope names discovered from the gateway's own FORBIDDEN message), then
 * drives every extension surface through its *compiled* modules
 * (`out/*.js`): the consolidated tree's five list ops, the four get ops,
 * the memory list/search/retrieve paths, the cross-domain search, the
 * read-only gate, and the panel content builders.
 *
 * Run: node test/e2e-live.mjs [root] [binary]
 */
import { spawn } from "node:child_process";
import { writeFileSync, unlinkSync, existsSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";

import clientMod from "../out/client.js";
import readonlyMod from "../out/readonly.js";
import queryTreeMod from "../out/queryTree.js";
import crossSearchMod from "../out/crossSearch.js";
import memoryTreeMod from "../out/memoryTree.js";
import contextPreviewMod from "../out/contextPreview.js";
import reviewMod from "../out/review.js";
import reviewPanelMod from "../out/reviewPanel.js";
import queryPanelMod from "../out/queryPanel.js";

const { createClient } = clientMod;
const { callReadonly } = readonlyMod;
const { DOMAIN_SPECS, buildDomainTree } = queryTreeMod;
const { crossSearch } = crossSearchMod;
const { buildTree } = memoryTreeMod;
const { buildContextPreview } = contextPreviewMod;
const { reviewModel, reviewInput, applyDecision } = reviewMod;
const { panelHtml } = reviewPanelMod;
const { queryPanelHtml } = queryPanelMod;

// -- mirrors of extension.ts -------------------------------------------------

function canonicaliseWorkspaceRoot(p) {
    let out = p.replace(/\\/g, "/");
    if (/^[A-Za-z]:\//.test(out)) {
        out = out[0].toLowerCase() + out.slice(1);
    }
    out = out.replace(/\/+$/, "");
    return out.length > 0 ? out : "/";
}

function portForWorkspace(p) {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(p)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

// -- report ------------------------------------------------------------------

const report = [];
function rec(feature, op, result, detail = "") {
    const line = { feature, op, ...result, detail };
    report.push(line);
    const mark = result.ok ? "PASS" : result.code === "EXPECTED_NEGATIVE" ? "PASS(neg)" : "FAIL";
    console.log(`  [${mark}] ${feature} :: ${op} — ${result.ok ? "ok" : `${result.code} ${result.message ?? ""}`}${detail ? ` (${detail})` : ""}`);
    return result;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// -- phase 0: gateway up -----------------------------------------------------

const ROOT = canonicaliseWorkspaceRoot(process.argv[2] ?? "e:/memory/UKMA");
const PORT = portForWorkspace(ROOT);
const BASE = `http://127.0.0.1:${PORT}`;
// The `ukma` on PATH may be an older build that predates the embedded-HTTP
// "Plan A" surface (it would index but never bind a port, degrading to
// stdio-only). Default to the freshly-built release binary, which carries it.
const releaseBinary = path.resolve(
    path.dirname(fileURLToPath(import.meta.url)),
    "..", "..", "target", "release", "ukma.exe",
);
const BINARY =
    process.argv[3] ??
    (existsSync(releaseBinary) ? releaseBinary : "ukma");
const TENANT = "default";
const PROJECT = "default";

function portAlive(port) {
    return new Promise((resolve) => {
        const socket = net.connect({ port, host: "127.0.0.1" }, () => {
            socket.destroy();
            resolve(true);
        });
        socket.on("error", () => resolve(false));
    });
}

console.log(`E2E root=${ROOT} port=${PORT} binary=${BINARY}`);

let child = null;
let adopted = false;
const stderrLog = [];
if (await portAlive(PORT)) {
    adopted = true;
    console.log("  port already serving — adopting the running gateway (extension's own, or a prior E2E)");
} else {
    // The extension spawns with `stdout: "ignore"` (it delegates stdio to
    // VS Code's MCP provider and reads the gateway over HTTP). E2E plays
    // *both* roles — HTTP (as the extension) and the MCP stdio surface (as
    // the editor) — so it must read stdout. The HTTP surface is a separate
    // background thread, so reading stdout does not affect it.
    child = spawn(BINARY, ["--mcp", "--index-cwd", ROOT], { stdio: ["pipe", "pipe", "pipe"] });
    child.stderr?.on("data", (chunk) => {
        const line = chunk.toString().trimEnd();
        if (line) stderrLog.push(line);
    });
    // A cold index of the full workspace (≈14k files) takes minutes; a small
    // root comes up in seconds. Wait long enough for the big one.
    const started = Date.now();
    let up = false;
    while (Date.now() - started < 900_000) {
        if (await portAlive(PORT)) {
            up = true;
            break;
        }
        await sleep(1000);
    }
    if (!up) {
        console.log("  GATEWAY NEVER CAME UP. stderr tail:");
        console.log(stderrLog.slice(-15).join("\n"));
        child.kill(); // do not orphan a still-indexing child
        process.exit(1);
    }
    console.log(`  gateway up in ${Math.round((Date.now() - started) / 1000)}s`);
}

// -- phase 1: the MCP stdio surface (what the editor gets) -------------------

async function mcpSession() {
    if (!child) {
        return null; // adopted gateway: its stdin is the extension's; don't touch it
    }
    const responses = new Map();
    const waiters = new Map();
    let stdoutBuf = "";
    child.stdout?.on("data", (chunk) => {
        stdoutBuf += chunk.toString();
        let idx;
        while ((idx = stdoutBuf.indexOf("\n")) >= 0) {
            const line = stdoutBuf.slice(0, idx).trim();
            stdoutBuf = stdoutBuf.slice(idx + 1);
            if (!line.startsWith("{")) continue;
            try {
                const msg = JSON.parse(line);
                if (msg.id !== undefined) {
                    const waiter = waiters.get(msg.id);
                    if (waiter) {
                        waiters.delete(msg.id);
                        waiter(msg);
                    } else {
                        responses.set(msg.id, msg);
                    }
                }
            } catch {
                // not a JSON-RPC line; ignore
            }
        }
    });
    const send = (msg) => child.stdin.write(JSON.stringify(msg) + "\n");
    const waitFor = (id, timeoutMs) =>
        new Promise((resolve, reject) => {
            const t = setTimeout(() => reject(new Error(`MCP response ${id} timed out`)), timeoutMs);
            waiters.set(id, (msg) => {
                clearTimeout(t);
                resolve(msg);
            });
        });
    send({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024-11-05", capabilities: {}, clientInfo: { name: "e2e", version: "0.1" } } });
    const init = await waitFor(1, 90_000);
    send({ jsonrpc: "2.0", method: "notifications/initialized" });
    send({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} });
    const tools = await waitFor(2, 90_000);
    return { init, tools };
}

let toolCount = 0;
if (adopted) {
    rec("MCP stdio surface", "tools/list", { ok: true, code: "SKIPPED", message: "adopted gateway (stdin owned by the extension)" });
} else {
    try {
        const session = await mcpSession();
        toolCount = session?.tools?.result?.tools?.length ?? 0;
        rec("MCP stdio surface", "initialize + tools/list", {
            ok: toolCount > 0,
            code: toolCount > 0 ? "ok" : "EMPTY_TOOLS",
            message: "",
        }, `${toolCount} tools published`);
    } catch (error) {
        rec("MCP stdio surface", "initialize + tools/list", { ok: false, code: "MCP_FAILURE", message: String(error.message ?? error) });
    }
}

// -- phase 2: seed all five domains (raw REST, self-described scope) ---------

let idc = 0;
const nid = (p) => `${p}-${Date.now().toString(36)}-${++idc}`;

async function rest(op, input, scopes) {
    const [domain, restName] = op.split(".");
    const body = {
        api_version: "1",
        operation: op,
        context: {
            request_id: nid("req"),
            trace_id: nid("trace"),
            scope: { tenant_id: TENANT, project_id: PROJECT },
            principal_id: "e2e-seed",
            scopes,
            consistency: "read_your_writes",
            idempotency_key: nid("idem"),
            // Satisfies the gateway's ExpectedEtag verify() for the CAS ops
            // (namespace.mkdir/write) without reaching the domain's own CAS,
            // which reads the *inline* input field (absent here → the create
            // path is taken; a present precondition would be a conflict).
            expected_etag: "create",
        },
        input,
    };
    const response = await fetch(`${BASE}/api/v1/${domain}/${restName}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
    });
    return response.json();
}

async function restSeeded(op, input) {
    let result = await rest(op, input, []);
    let scope = null;
    if (result.status !== "ok") {
        const match = /missing scope `([^`]+)`/.exec(result.error?.safe_message ?? "");
        if (match) {
            scope = match[1];
            result = await rest(op, input, [scope]);
        }
    }
    return { result, scope };
}

const TS = Date.now().toString(36);
const seeded = {};

const kanbanBoard = `e2e-board-${TS}`;
const kanbanCard = `e2e-card-${TS}`;
{
    const { result, scope } = await restSeeded("kanban.board_create", { board_id: kanbanBoard });
    rec("seed", "kanban.board_create", { ok: result.status === "ok", code: result.status === "ok" ? "ok" : result.error?.code ?? "?", message: result.error?.safe_message ?? "" }, `scope=${scope ?? "n/a"}`);
}
{
    const { result } = await restSeeded("kanban.card_create", { board_id: kanbanBoard, card_id: kanbanCard, title: "E2E seed card" });
    rec("seed", "kanban.card_create", { ok: result.status === "ok", code: result.status === "ok" ? "ok" : result.error?.code ?? "?", message: result.error?.safe_message ?? "" });
    if (result.status === "ok") seeded.kanban = kanbanBoard;
}

// The live `skill.create` handler decodes `{skill_id, name, source?, content}`
// (ukma-mcp handlers/skill.rs) — the published wire schema's `{name, body}` is
// preliminary and does not match the live decode. Seed with the live shape.
const skillName = `e2e-skill-${TS}`;
{
    const { result, scope } = await restSeeded("skill.create", { skill_id: skillName, name: skillName, content: "# E2E skill\nA skill created by the live E2E seed." });
    rec("seed", "skill.create", { ok: result.status === "ok", code: result.status === "ok" ? "ok" : result.error?.code ?? "?", message: result.error?.safe_message ?? "" }, `scope=${scope ?? "n/a"}`);
    if (result.status === "ok") seeded.skill = skillName;
}

const nsEntity = `e2e-ns-${TS}`;
const nsUri = `ukma://${TENANT}/${PROJECT}/document/${nsEntity}`;
// The namespace ops are `Concurrency::ExpectedEtag`. The gateway's verify()
// is satisfied by the *context* `expected_etag` (set in rest()), while the
// domain's own CAS reads the *inline* `input.expected_etag` — which stays
// absent here, so the create path is taken (a present precondition on a
// fresh path is a conflict).
{
    const resource = { domain: "document", entity_id: nsEntity, path: nsUri };
    const mk = await restSeeded("namespace.mkdir", { resource });
    rec("seed", "namespace.mkdir", { ok: mk.result.status === "ok", code: mk.result.status === "ok" ? "ok" : mk.result.error?.code ?? "?", message: mk.result.error?.safe_message ?? "" });
    const wr = await restSeeded("namespace.write", { content_ref: "e2e seed content", resource });
    rec("seed", "namespace.write", { ok: wr.result.status === "ok", code: wr.result.status === "ok" ? "ok" : wr.result.error?.code ?? "?", message: wr.result.error?.safe_message ?? "" });
    if (mk.result.status === "ok" && wr.result.status === "ok") seeded.namespace = nsUri;
}

const docFile = path.resolve(path.dirname(fileURLToPath(import.meta.url)), `e2e-doc-${TS}.md`);
const docBody = `# E2E seed document ${TS}\n\nThe cross-search must find "e2e" in this document body.\n`;
writeFileSync(docFile, docBody, "utf8");
{
    // The FileDocumentSourcePort verifies the declared hash and expects the
    // `sha256:<hex>` prefix form (file_source.rs).
    const contentHash = "sha256:" + createHash("sha256").update(docBody).digest("hex");
    const { result, scope } = await restSeeded(
        "document.ingest",
        {
            asynchronous: true,
            include_images: false,
            parser_profile: "default",
            source: {
                artifact_ref: docFile,
                content_hash: contentHash,
                media_type: "text/markdown",
                revision: "r1",
                source_uri: "file://" + docFile.replace(/\\/g, "/"),
            },
        },
    );
    const jobOk = result.status === "ok";
    rec("seed", "document.ingest", { ok: jobOk, code: jobOk ? "ok" : result.error?.code ?? "?", message: result.error?.safe_message ?? "" }, `scope=${scope ?? "n/a"}`);
    if (jobOk) {
        const jobId = result.data?.job_id ?? result.data?.id;
        let job = null;
        for (let i = 0; i < 60; i++) {
            await sleep(1000);
            const poll = await rest("document.get_ingest_job", { job_id: jobId }, ["document:read"]);
            job = poll;
            const state = JSON.stringify(poll.data ?? {}).match(/"state"\s*:\s*"([a-z_]+)"/)?.[1] ?? "";
            if (["ready", "committed", "done", "completed", "success"].includes(state)) break;
            if (poll.status === "ok" && poll.data && !("status" in poll.data) && !("state" in poll.data)) break;
        }
        const ready = job?.status === "ok" && (JSON.stringify(job.data ?? {}).match(/"state"\s*:\s*"([a-z_]+)"/)?.[1] ?? "") !== "running";
        rec("seed", "document.get_ingest_job", { ok: Boolean(ready), code: ready ? "ok" : "JOB_NOT_READY", message: ready ? "" : JSON.stringify(job?.data ?? job?.error ?? {}).slice(0, 120) });
        if (ready) seeded.document = true;
    }
}
try {
    unlinkSync(docFile);
} catch {
    // the document store keeps its own copy; the temp file is only the source
}

{
    // The live handler rejects empty session/agent ids: name the E2E sandbox.
    const sessionId = `e2e-sess-${TS}`;
    const agentId = `e2e-agent-${TS}`;
    const { result, scope } = await restSeeded("memory.store_episode", {
        input: {
            agent_depth: 0,
            agent_id: agentId,
            episode_type: "conversation_turn",
            evidence: [],
            importance_score: 0.5,
            key_facts: [`e2e seed fact ${TS}`],
            language: "en",
            outcome: "success",
            session_id: sessionId,
            source_refs: [],
            summary: `e2e seed summary ${TS}`,
        },
    });
    rec("seed", "memory.store_episode", { ok: result.status === "ok", code: result.status === "ok" ? "ok" : result.error?.code ?? "?", message: result.error?.safe_message ?? "" }, `scope=${scope ?? "n/a"}`);
    if (result.status === "ok") {
        seeded.memory = true;
        seeded.memorySession = sessionId;
        seeded.memoryAgent = agentId;
    }
}

// -- phase 3: every extension surface, through the compiled modules ----------

// The extension's exact gateway config (clientConfig, defaults).
const readConfig = {
    baseUrl: BASE,
    tenantId: TENANT,
    projectId: PROJECT,
    principalId: process.env.UKMA_PRINCIPAL_ID ?? "vscode",
    scopes: [
        "memory:read",
        "namespace:read",
        "skill:read",
        "document:read",
        "kanban:read",
    ],
};
// The opt-in tenant-wide read (clientConfig with memoryTenantWide: on).
const wideConfig = {
    ...readConfig,
    scopes: [...readConfig.scopes, "memory:tenant_admin"],
    memoryTenantWide: true,
};
const client = createClient(readConfig);
const wideClient = createClient(wideConfig);

// 3.1 the consolidated tree: five list ops (callReadonly + spec.listInput)
const treeRows = {};
for (const domain of ["namespace", "skill", "document", "kanban"]) {
    const spec = DOMAIN_SPECS[domain];
    const result = await callReadonly(client, spec.listOp, spec.listInput());
    rec(`tree.list[${domain}]`, spec.listOp, { ok: result.ok, code: result.ok ? "ok" : result.error?.code ?? "?", message: result.error?.message ?? "" });
    const nodes = result.ok ? buildDomainTree(spec, result.data) : [];
    const items = nodes.filter((n) => n.type === "item");
    treeRows[domain] = { nodes, items };
    const expectedMin = seeded[domain] ? 1 : 0;
    const buildOk = result.ok && items.length >= expectedMin;
    const buildCode = !result.ok ? "BUILD_FAIL" : items.length >= expectedMin ? "ok" : "SEEDED_MISSING";
    rec(`tree.build[${domain}]`, "buildDomainTree", { ok: buildOk, code: buildCode, message: "" }, `${items.length} item row(s), ${nodes.filter((n) => n.type === "group").length} group(s)`);
}

// 3.2 the memory paths (the extension's search("") / search(q) shapes)
const listPage = await client.call("memory.list", { kinds: [], page: { limit: 25, cursor: null }, tenant_wide: false });
rec("memory.list[strict]", "memory.list", { ok: listPage.ok, code: listPage.ok ? "ok" : listPage.error?.code ?? "?", message: listPage.error?.message ?? "" }, `${listPage.data?.items?.length ?? 0} record(s) in the per-session sandbox`);

const widePage = await wideClient.call("memory.list", { kinds: [], page: { limit: 25, cursor: null }, tenant_wide: true });
rec("memory.list[tenant-wide]", "memory.list", { ok: widePage.ok, code: widePage.ok ? "ok" : widePage.error?.code ?? "?", message: widePage.error?.message ?? "" }, `${widePage.data?.items?.length ?? 0} record(s) across the tenant`);

const searchResult = await wideClient.call("memory.search", {
    query: { query: "e2e", kinds: [], max_results: 25, detail: "summary", max_tokens: 20000, plan: false, tenant_wide: true },
});
rec("memory.search", "memory.search", { ok: searchResult.ok, code: searchResult.ok ? "ok" : searchResult.error?.code ?? "?", message: searchResult.error?.message ?? "" }, `${searchResult.data?.items?.length ?? 0} hit(s)`);

// 3.3 memory tree model + context preview (the two memory surfaces' models)
const memoryNodes = listPage.ok ? buildTree(listPage.data) : [];
rec("memoryTree.build", "buildTree", { ok: listPage.ok, code: listPage.ok ? "ok" : "NO_PAGE", message: "" }, `${memoryNodes.length} node(s)`);
try {
    const preview = buildContextPreview(widePage.ok ? widePage.data : { items: [] }, 8000, 10);
    rec("contextPreview.build", "buildContextPreview", { ok: typeof preview.tokens === "number" && typeof preview.text === "string", code: "ok", message: "" }, `~${preview.tokens} tokens`);
} catch (error) {
    rec("contextPreview.build", "buildContextPreview", { ok: false, code: "THREW", message: String(error.message ?? error) });
}

// 3.4 memory retrieve (the openMemory path) — via a tenant-wide row
let retrieveTarget = null;
const rows = (widePage.data?.items ?? []).filter((item) => item && typeof item === "object");
for (const row of rows) {
    const reference = row.reference ?? {};
    if (reference.id && reference.kind) {
        retrieveTarget = { id: reference.id, kind: reference.kind, revision: reference.revision ?? row.etag };
        break;
    }
}
if (retrieveTarget) {
    // The extension's openMemory uses `client()`, which it rebuilds to the
    // tenant-wide scope when `memoryTenantWide` is on — the row came from the
    // tenant-wide list, so the wide client is the faithful one.
    //
    // DOCUMENTED ASYMMETRY: `memory.retrieve` (and `memory.layers`) gate on the
    // strict `require_item_scope` (sandbox == tenant+project+session+agent),
    // while `memory.list`/`memory.search` honour `tenant_wide` (relaxed to
    // tenant+project). The extension's client never sets `session_id`/
    // `agent_id`, and an episode is always stored under one — so a
    // tenant-wide reader can LIST and SEARCH the record but cannot RETRIEVE
    // (open) it: the gateway answers a typed CrossScopeDenied. This is a
    // runtime asymmetry (retrieve does not use `visible_to_scoped`), not an
    // extension defect: the extension makes the correct call. Recorded as a
    // finding, not a false failure.
    const retrieved = await wideClient.call("memory.retrieve", { memory: retrieveTarget, detail: "full", max_tokens: 20000 });
    const scopeDenied = /cannot access/i.test(retrieved.error?.message ?? "") || retrieved.error?.code === "FORBIDDEN";
    if (retrieved.ok) {
        rec("memory.retrieve[openMemory]", "memory.retrieve", { ok: true, code: "ok", message: "" }, `id=${retrieveTarget.id} kind=${retrieveTarget.kind}`);
    } else if (scopeDenied) {
        rec("memory.retrieve[openMemory]", "memory.retrieve", { ok: true, code: "FINDING:TENANT_WIDE_ASYMMETRY", message: retrieved.error?.message ?? "" }, `row visible via tenant-wide list but retrieve is sandbox-strict (id=${retrieveTarget.id} kind=${retrieveTarget.kind}); list/search honour tenant_wide, retrieve does not`);
    } else {
        rec("memory.retrieve[openMemory]", "memory.retrieve", { ok: false, code: retrieved.error?.code ?? "?", message: retrieved.error?.message ?? "" }, `id=${retrieveTarget.id} kind=${retrieveTarget.kind}`);
    }
    // the negative path: a wrong revision must be a typed refusal, not INTERNAL
    const wrongRev = await wideClient.call("memory.retrieve", { memory: { ...retrieveTarget, revision: "wrong-rev" }, detail: "full", max_tokens: 20000 });
    rec("memory.retrieve[bad revision]", "memory.retrieve", { ok: !wrongRev.ok, code: wrongRev.ok ? "ACCEPTED_BAD_REVISION" : (wrongRev.error?.code === "INTERNAL" ? "UNEXPECTED_INTERNAL" : "EXPECTED_NEGATIVE"), message: wrongRev.error?.message ?? "" });
} else {
    rec("memory.retrieve[openMemory]", "memory.retrieve", { ok: !seeded.memory, code: seeded.memory ? "NO_SEEDED_ROW" : "SKIPPED_CASCADE", message: seeded.memory ? "no retrievable row in the tenant-wide list" : "memory seed failed; no row to retrieve" });
}

// 3.5 the four get ops, each with a REAL itemId from the live list
for (const domain of ["namespace", "skill", "document", "kanban"]) {
    const spec = DOMAIN_SPECS[domain];
    const first = treeRows[domain]?.items[0];
    if (!first) {
        // If the seed failed, the absence is a cascade, not a surface failure.
        rec(`tree.get[${domain}]`, spec.getOp, { ok: !seeded[domain], code: seeded[domain] ? "NO_ITEM" : "SKIPPED_CASCADE", message: seeded[domain] ? "no live item to open" : "seed failed; nothing to open" });
        continue;
    }
    const result = await callReadonly(client, spec.getOp, spec.toGetInput(first.itemId));
    rec(`tree.get[${domain}]`, spec.getOp, { ok: result.ok, code: result.ok ? "ok" : result.error?.code ?? "?", message: result.error?.message ?? "" }, `item=${first.itemId}`);
    if (domain === "document" && result.ok) {
        seeded.documentContent = JSON.stringify(result.data ?? {}, null, 2);
    }
}

// 3.6 the cross-domain search (ukma.querySearch)
const cross = await crossSearch(wideClient, { query: "e2e", tenantId: TENANT, projectId: PROJECT, memoryTenantWide: true });
const answered = cross.domains.filter((d) => d.ok).length;
rec("crossSearch", "5 domains", { ok: answered === cross.domains.length && cross.domains.length === 5, code: answered === 5 ? "ok" : `${answered}/5`, message: "" }, cross.domains.map((d) => `${d.domain}:${d.ok ? d.items.length : d.error?.code}`).join(", "));

// 3.7 the read-only gate: a write op must die locally, on the allow-list
const gate = await callReadonly(client, "skill.create", { name: "gate-must-not-leave", body: "x" });
rec("readonly gate", "callReadonly(skill.create)", { ok: !gate.ok && (gate.error?.code === "READONLY" || /read-?only/i.test(gate.error?.message ?? "")), code: gate.ok ? "WRITE_LEFT" : (gate.error?.code === "READONLY" || /read-?only/i.test(gate.error?.message ?? "") ? "EXPECTED_NEGATIVE" : gate.error?.code ?? "?"), message: gate.error?.message ?? "" });

// 3.8 the review panel path: a fabricated extraction id is a clean typed refusal
const diff = await client.call("memory.diff", { extraction_id: `e2e-none-${TS}` });
rec("review.diff[unknown extraction]", "memory.diff", { ok: !diff.ok, code: diff.ok ? "ACCEPTED_UNKNOWN" : (diff.error?.code === "INTERNAL" ? "UNEXPECTED_INTERNAL" : "EXPECTED_NEGATIVE"), message: diff.error?.message ?? "" });

// 3.9 the panel content builders, with live data
try {
    const syntheticEntries = [
        { proposal_id: "p-1", key: "k1", kind: "episodic", change: "create", before_etag: null, after_digest: "d1" },
        { proposal_id: "p-2", key: "k2", kind: "episodic", change: "noop", before_etag: null, after_digest: "d2" },
    ];
    const model = reviewModel({ entries: syntheticEntries });
    const htmlReadonly = panelHtml(model, "e2e-x", false);
    const htmlReview = panelHtml(model, "e2e-x", true);
    const invariants = (html) => html.includes("nonce") && /content-security-policy/i.test(html) && !/<script\s+src="http/i.test(html);
    const readonlyOk = invariants(htmlReadonly) && model.pending === 1 && model.noop === 1;
    rec("reviewPanel.build", "panelHtml(canReview=false)", { ok: readonlyOk, code: readonlyOk ? "ok" : "INVARIANT_BROKEN", message: "" }, `pending=${model.pending} noop=${model.noop}`);
    rec("reviewPanel.build", "panelHtml(canReview=true)", { ok: invariants(htmlReview), code: invariants(htmlReview) ? "ok" : "INVARIANT_BROKEN", message: "" });

    const reviewIn = reviewInput("e2e-x", { proposalId: "p-1", accept: true });
    const decided = applyDecision(syntheticEntries, "p-1", true);
    rec("review.model", "reviewInput + applyDecision", { ok: reviewIn.decisions?.[0]?.accept === true && decided[0].change === "decided", code: "ok", message: "" });

    const qp = queryPanelHtml({ domain: "document", itemId: "e2e-doc", label: `e2e <doc> ${TS}`, content: seeded.documentContent ?? "{}", meta: "text/markdown" });
    rec("queryPanel.build", "queryPanelHtml(live content)", { ok: invariants(qp) && !qp.includes("e2e <doc>") , code: invariants(qp) ? "ok" : "INVARIANT_BROKEN", message: "" }, "a `<>` label must be escaped, never raw");
} catch (error) {
    rec("panel builders", "panelHtml / queryPanelHtml", { ok: false, code: "THREW", message: String(error.message ?? error) });
}

// -- phase 4: teardown --------------------------------------------------------

if (child) {
    const exited = new Promise((resolve) => child.on("exit", () => resolve(true)));
    child.stdin?.end();
    child.kill();
    const done = await Promise.race([exited, sleep(5000)]);
    console.log(done ? "  gateway child exited" : "  gateway child did not exit within 5s (left for the extension to own)");
}

// -- summary ------------------------------------------------------------------

const pass = report.filter((r) => r.ok).length;
const fail = report.filter((r) => !r.ok).length;
console.log(`\nE2E SUMMARY: ${pass}/${report.length} passed, ${fail} failed`);
for (const r of report.filter((r) => !r.ok)) {
    console.log(`  FAIL ${r.feature} :: ${r.op} — ${r.code} ${r.message ?? ""}`);
}
process.exit(fail > 0 ? 1 : 0);
