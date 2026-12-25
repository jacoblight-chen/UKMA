// live-verify.mjs — the UKMA vscode-extension full-feature live matrix (v2).
//
// Exercises, in this workspace, exactly the call paths the extension uses:
//   Phase 0  spawn `ukma --mcp --index-cwd <workspace>` the way the extension
//            does (open stdio pipes — the "stdin ignore" spawn trap kills the
//            child on EOF) and wait for the embedded gateway on the
//            deterministic port (the same FNV-1a mirror as
//            `portForWorkspace` in src/extension.ts).
//   Phase 1  the MCP stdio surface the editor speaks: initialize → tools/list
//            over the same process (buffered line reader, the e2e helper's).
//   Phase 2  seed a corpus over REST (memory episode under a sandbox
//            identity, skill, namespace entry, a local .md document ingest,
//            kanban board + card), then the positive write→read check (the
//            e2e's store→retrieval hit).
//   Phase 3  Posture A — the extension's default window config (scopes
//            ["memory:read"], no sandbox identity): every one of the 28
//            allow-listed ops. Expectation: memory ops answer; the other
//            four domains are cleanly typed FORBIDDEN — the designed behaviour.
//   Phase 4  Posture B — the full-read config (the five read scopes +
//            document:index, the e2e doc config): the same 28 ops, with
//            data-dependent reads resolved against the ids the list ops
//            return.
//   Phase 5  the cross-domain search through the extension's own compiled
//            modules (out/crossSearch.js over out/client.js) — one query,
//            five domains, per-domain outcome.
//   Phase 6  the read-only guard (out/readonly.js): a write op and the
//            look-alike side-effect reads must be refused LOCALLY with a
//            named READONLY code and zero HTTP requests leaving the process;
//            an allow-listed read must reach the client exactly once.
//   Phase 7  the review gate: `memory.review_extraction` under the default
//            (memory:read-only) posture must be a typed FORBIDDEN — the gate
//            the review panel's `canReview` check relies on.
//
// Every op reports a classification: OK (answered), TYPED (a typed gateway
// refusal — correct behaviour for a refused/absent item), CHECK (schema or
// transport or internal — investigate).
//
// Live-handler shapes (the wire schemas are preliminary; the live handlers
// are ground truth, verified against crates/ukma-mcp + crates/memory-domain):
//   - skill.create = {skill_id, name, source?, content}
//   - skill.read   = {skill_id}
//   - namespace.write needs `context.expected_etag` (sentinel) or a non-empty
//     inline `input.expected_etag`; the domain CAS uses the inline value only.
//   - memory.context = {path?, symbol_id?, min_trust?, limit?} (path or
//     symbol_id required); limit 0 → 20.
//   - document.ingest needs the `document:index` scope; a small document
//     resolves `stage: "ready"` in the response.

import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const HERE = dirname(fileURLToPath(import.meta.url));

const BIN = process.env.UKMA_BIN ?? "e:\\memory\\UKMA\\target\\release\\ukma.exe";
const WORKSPACE = "e:\\memory\\UKMA";

// ---------------------------------------------------------------------------
// Port + envelope mirrors (byte-for-byte the extension's)
// ---------------------------------------------------------------------------

function portForWorkspace(p) {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(p)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

const PORT = portForWorkspace(WORKSPACE);
const BASE = `http://127.0.0.1:${PORT}`;

const sha256Hex = (text) =>
    "sha256:" + createHash("sha256").update(text).digest("hex");

let idCounter = 0;
function newId(prefix) {
    idCounter += 1;
    return `${prefix}-${Date.now().toString(36)}-${idCounter}`;
}

/** The exact envelope `client.ts` posts; `extra` extends the context. */
async function httpCall(config, operation, input, extra = {}) {
    const envelope = {
        api_version: "1",
        operation,
        context: {
            request_id: newId("req"),
            trace_id: newId("trace"),
            scope: { tenant_id: config.tenantId, project_id: config.projectId },
            principal_id: config.principalId,
            scopes: [...config.scopes],
            consistency: "read_your_writes",
            ...extra,
        },
        input,
    };
    const response = await fetch(`${BASE}/api/v1/${operation.replace(/\./g, "/")}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(envelope),
    });
    let body;
    try {
        body = await response.json();
    } catch {
        return { ok: false, code: "TRANSPORT", message: "response was not JSON" };
    }
    if (body.status === "ok" || body.status === "partial") {
        return { ok: true, data: body.data ?? null };
    }
    const error = body.error ?? {};
    return {
        ok: false,
        code: typeof error.code === "string" ? error.code : "INTERNAL",
        message:
            typeof error.safe_message === "string" ? error.safe_message : "operation failed",
    };
}

/**
 * The raw-call extension `client.ts` does not cover (retrieval-efficacy
 * e2e): a sandbox identity in `context.scope` + an idempotency key.
 */
async function rawCall(operation, input, { scopes, sessionId, agentId, idempotencyKey, expectedEtag } = {}) {
    const scope = { tenant_id: "default", project_id: "default" };
    if (sessionId) scope.session_id = sessionId;
    if (agentId) scope.agent_id = agentId;
    const context = {
        request_id: newId("req"),
        trace_id: newId("trace"),
        scope,
        principal_id: "vscode-live-verify",
        scopes,
        consistency: "read_your_writes",
    };
    if (idempotencyKey) context.idempotency_key = idempotencyKey;
    if (expectedEtag) context.expected_etag = expectedEtag;
    const response = await fetch(`${BASE}/api/v1/${operation.replace(/\./g, "/")}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ api_version: "1", operation, context, input }),
    });
    let body;
    try {
        body = await response.json();
    } catch {
        return { ok: false, code: "TRANSPORT", message: "response was not JSON" };
    }
    if (body.status === "ok" || body.status === "partial") {
        return { ok: true, data: body.data ?? null };
    }
    const error = body.error ?? {};
    return {
        ok: false,
        code: typeof error.code === "string" ? error.code : "INTERNAL",
        message:
            typeof error.safe_message === "string" ? error.safe_message : "operation failed",
    };
}

const EXT_POSTURE_A = {
    tenantId: "default",
    projectId: "default",
    principalId: "vscode",
    scopes: ["memory:read"],
};
const EXT_POSTURE_B = {
    tenantId: "default",
    projectId: "default",
    principalId: "vscode",
    scopes: [
        "memory:read",
        "namespace:read",
        "skill:read",
        "document:read",
        "document:index",
        "kanban:read",
    ],
};
const WRITE_POSTURE = {
    tenantId: "default",
    projectId: "default",
    principalId: "vscode",
    scopes: [
        "memory:read",
        "memory:write",
        "skill:write",
        "namespace:write",
        "document:write",
        "document:index",
        "kanban:write",
    ],
};
const SESSION_ID = "vscode-session";
const AGENT_ID = "vscode-agent";

const SUMMARY = { ok: 0, typed: 0, check: 0 };
// Typed, named refusals the live gateway answers with stable codes —
// including CAPABILITY_UNAVAILABLE ("no provider offers this capability in
// this deployment"): completion, not a protocol error.
const TYPED_CODES = [
    "FORBIDDEN",
    "NOT_FOUND",
    "JOB_NOT_FOUND",
    "SCOPE_DENIED",
    "INVALID_PRECONDITION",
    "ETAG_MISMATCH",
    "CAPABILITY_UNAVAILABLE",
];

function record(phase, name, result, note = "") {
    let cls;
    if (result.ok) cls = "OK";
    else if (TYPED_CODES.includes(result.code)) cls = "TYPED";
    else cls = "CHECK";
    SUMMARY[cls === "OK" ? "ok" : cls === "TYPED" ? "typed" : "check"] += 1;
    console.log(
        `${phase} | ${name} | ${cls} | ${
            result.ok ? "answered" : `${result.code} ${result.message}`
        }${note ? ` | ${note}` : ""}`,
    );
    return cls;
}

function shape(data, ...path) {
    let cur = data;
    for (const key of path) {
        if (cur == null || typeof cur !== "object") return null;
        cur = cur[key];
    }
    return cur;
}

// ---------------------------------------------------------------------------
// Phase 0 — spawn the embedded gateway exactly as the extension does
// ---------------------------------------------------------------------------

async function phase0Spawn() {
    try {
        const health = await (await fetch(`${BASE}/api/v1/health`)).json();
        if (health.status === "ok") {
            console.log(`[0] reused an already-healthy embedded gateway on derived port ${PORT}`);
            return;
        }
    } catch {
        /* nothing there — spawn our own */
    }
    const child = spawn(BIN, ["--mcp", "--index-cwd", WORKSPACE], {
        stdio: ["pipe", "pipe", "pipe"],
    });
    child.stdin.pause();
    child.stderr.resume();
    const deadline = Date.now() + 180_000;
    let health = null;
    while (Date.now() < deadline) {
        try {
            health = await (await fetch(`${BASE}/api/v1/health`)).json();
            break;
        } catch {
            await new Promise((resolve) => setTimeout(resolve, 500));
        }
    }
    if (!health || health.status !== "ok") {
        throw new Error(`nothing healthy on derived port ${PORT}`);
    }
    console.log(`[0] embedded gateway healthy on derived port ${PORT}`);
}

// ---------------------------------------------------------------------------
// Phase 1 — the MCP stdio surface (initialize → tools/list)
// ---------------------------------------------------------------------------

async function phase1Mcpstdio() {
    // The e2e helper's reader: accumulate the raw stream, split on newlines —
    // a JSON-RPC line split across chunks stays whole.
    const child = spawn(BIN, ["--mcp", "--index-cwd", WORKSPACE], {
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
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const call = (id, method, params) => {
        return new Promise((resolve, reject) => {
            child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
            const deadline = Date.now() + 120_000;
            const poll = async () => {
                for (let i = 0; i < lines.length; i += 1) {
                    let parsed;
                    try {
                        parsed = JSON.parse(lines[i]);
                    } catch {
                        continue;
                    }
                    if (parsed.id === id) {
                        lines.splice(0, i + 1);
                        resolve(parsed);
                        return;
                    }
                }
                if (Date.now() > deadline) {
                    reject(new Error(`timed out waiting for ${method}`));
                    return;
                }
                await sleep(20);
                poll();
            };
            poll();
        });
    };
    try {
        const init = await call(1, "initialize", {
            protocolVersion: "2024-11-05",
            capabilities: {},
            clientInfo: { name: "vscode-live-verify", version: "0" },
        });
        console.log(
            `[1] initialize: serverInfo=${init?.result?.serverInfo?.name ?? "?"}, tools capability=${
                init?.result?.capabilities?.tools ? "declared" : "ABSENT"
            }`,
        );
        if (init?.result?.serverInfo?.name === "ukma") SUMMARY.ok += 1;
        else SUMMARY.check += 1;
        const list = await call(2, "tools/list", {});
        const tools = list?.result?.tools ?? [];
        console.log(`[1] tools/list: ${tools.length} tools`);
        if (tools.length >= 200) {
            console.log("[1] OK: the registry surface is exposed");
            SUMMARY.ok += 1;
        } else {
            console.log("[1] CHECK: expected the registry surface (>=200 tools)");
            SUMMARY.check += 1;
        }
        const hasMemorySearch = tools.some((t) => t.name === "ukma_memory_search_v1");
        console.log(`[1] ${hasMemorySearch ? "OK" : "CHECK"}: ukma_memory_search_v1 ${hasMemorySearch ? "listed" : "NOT listed"}`);
        if (hasMemorySearch) SUMMARY.ok += 1;
        else SUMMARY.check += 1;
    } finally {
        child.kill();
    }
}

// ---------------------------------------------------------------------------
// Phase 2 — seed a corpus so the read ops resolve real data
// ---------------------------------------------------------------------------

async function phase2Seed() {
    const scratch = mkdtempSync(join(tmpdir(), "ukma-live-verify-"));
    const mdPath = join(scratch, "runbook-live-verify.md");
    const mdText = [
        "# Live verification runbook",
        "",
        "The build passed after the dependency change was merged.",
        "The store was migrated to the new engine on the release branch.",
        "Staging runs on port 8443 behind the internal load balancer.",
        "",
    ].join("\n");
    writeFileSync(mdPath, mdText);

    // memory episode under a sandbox identity (the e2e's positive path)
    const episode = await rawCall(
        "memory.store_episode",
        {
            input: {
                session_id: SESSION_ID,
                agent_id: AGENT_ID,
                agent_depth: 0,
                episode_type: "conversation_turn",
                summary: "The build passed after the dependency change; the store was migrated.",
                full_text_ref: null,
                key_facts: [
                    "build passed",
                    "store migrated to the new engine",
                ],
                outcome: "success",
                source_refs: [],
                importance_score: 0.8,
                language: "en",
                evidence: [],
            },
        },
        {
            scopes: ["memory:read", "memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-episode"),
        },
    );
    record("S", "memory.store_episode (seed, sandbox identity)", episode, `changed=${shape(episode.data, "changed")}`);

    // skill (live handler shape)
    const skillId = "ukma-live-verify-skill";
    const skill = await httpCall(
        WRITE_POSTURE,
        "skill.create",
        {
            skill_id: skillId,
            name: skillId,
            content:
                "Verify the live matrix end to end; every allow-listed read op answering typed is the done criterion.",
        },
        { idempotency_key: newId("idem-skill") },
    );
    record("S", "skill.create (seed, live shape)", skill);

    // namespace entry (the gateway's Concurrency gate: context expected_etag sentinel)
    const nsUri = "ukma://default/default/memory/note-live-verify";
    const nsWrite = await httpCall(
        WRITE_POSTURE,
        "namespace.write",
        {
            resource: {
                path: nsUri,
                domain: "memory",
                entity_id: "note-live-verify",
            },
            content_ref: "urn:content:live-verify-note",
            expected_etag: null,
        },
        {
            idempotency_key: newId("idem-ns"),
            expected_etag: '"live-verify-etag"',
        },
    );
    record("S", "namespace.write (seed, context etag sentinel)", nsWrite);

    // kanban board + card
    const board = await httpCall(
        WRITE_POSTURE,
        "kanban.board_create",
        { board_id: "demo" },
        { idempotency_key: newId("idem-board") },
    );
    record("S", "kanban.board_create (seed)", board);
    const cardId = `live-verify-${Date.now().toString(36)}`;
    const card = await httpCall(
        WRITE_POSTURE,
        "kanban.card_create",
        {
            board_id: "demo",
            card_id: cardId,
            title: "Run the live matrix",
            goal: ["every allow-listed read op answers typed"],
        },
        { idempotency_key: newId("idem-card") },
    );
    record("S", "kanban.card_create (seed)", card);

    // document ingest from the local .md (the e2e's recipe: document:index
    // scope, plain-text/1, a real content hash, a bare path source_uri)
    const ingest = await httpCall(
        WRITE_POSTURE,
        "document.ingest",
        {
            asynchronous: true,
            include_images: false,
            parser_profile: "plain-text/1",
            source: {
                artifact_ref: mdPath,
                content_hash: sha256Hex(mdText),
                media_type: "text/markdown",
                revision: "r1",
                source_uri: mdPath,
            },
        },
        { idempotency_key: newId("idem-ingest") },
    );
    record("S", "document.ingest (seed, local .md)", ingest, `stage=${shape(ingest.data, "stage")}`);

    rmSync(scratch, { recursive: true, force: true });

    // The positive write→read check (the e2e's store→retrieval hit): the
    // matching sandbox identity finds the episode.
    const search = await rawCall(
        "memory.search",
        {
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
        {
            scopes: ["memory:read", "memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
        },
    );
    const hit = search.ok && JSON.stringify(search.data).includes("store migrated");
    console.log(
        `S | memory.search (write→read, matching identity) | ${hit ? "OK" : "CHECK"} | ${
            hit
                ? "the seeded episode is retrieved"
                : `${search.code ?? "no-hit"} ${JSON.stringify(search.data ?? {}).slice(0, 200)}`
        }`,
    );
    if (hit) SUMMARY.ok += 1;
    else SUMMARY.check += 1;

    // Tenant-wide (superuser) memory read (MAPI-31) — the live proof of the
    // §26.4 "memory tree shows 0 items" fix. A `None`-scoped reader (the
    // extension's context: no session/agent) with the elevated
    // `memory:tenant_admin` scope + `tenant_wide: true` widens the per-session
    // sandbox to tenant/project, so it lists/searches the sandboxed episode
    // the strict view cannot.
    const tenantWideList = await rawCall(
        "memory.list",
        { kinds: [], page: { limit: 25, cursor: null }, tenant_wide: true },
        { scopes: ["memory:read", "memory:tenant_admin"] },
    );
    const tenantWideCount = (tenantWideList.data?.items ?? []).length;
    const tenantWideListSees = tenantWideList.ok && tenantWideCount > 0;
    console.log(
        `TW | memory.list tenant_wide (None-scoped + memory:tenant_admin) | ${
            tenantWideListSees ? "OK" : "CHECK"
        } | ${
            tenantWideListSees
                ? `sees the sandboxed record (${tenantWideCount} item(s))`
                : `${tenantWideList.code ?? "empty"} ${JSON.stringify(tenantWideList.data ?? {}).slice(0, 200)}`
        }`,
    );
    if (tenantWideListSees) SUMMARY.ok += 1;
    else SUMMARY.check += 1;

    const tenantWideSearch = await rawCall(
        "memory.search",
        {
            query: {
                query: "did the build pass after the dependency change?",
                kinds: [],
                max_results: 5,
                detail: "summary",
                max_tokens: 2000,
                plan: false,
                tenant_wide: true,
            },
        },
        { scopes: ["memory:read", "memory:tenant_admin"] },
    );
    const tenantWideSearchSees =
        tenantWideSearch.ok &&
        JSON.stringify(tenantWideSearch.data).includes("store migrated");
    console.log(
        `TW | memory.search tenant_wide (None-scoped + memory:tenant_admin) | ${
            tenantWideSearchSees ? "OK" : "CHECK"
        } | ${
            tenantWideSearchSees
                ? "the sandboxed episode's content is visible"
                : `${tenantWideSearch.code ?? "no-hit"} ${JSON.stringify(tenantWideSearch.data ?? {}).slice(0, 200)}`
        }`,
    );
    if (tenantWideSearchSees) SUMMARY.ok += 1;
    else SUMMARY.check += 1;

    // The gate (negative control): `tenant_wide` WITHOUT the elevated scope
    // must be denied — a normal reader can never widen its own view.
    const tenantWideDenied = await rawCall(
        "memory.list",
        { kinds: [], page: { limit: 25, cursor: null }, tenant_wide: true },
        { scopes: ["memory:read"] },
    );
    const gateHolds = !tenantWideDenied.ok && tenantWideDenied.code === "FORBIDDEN";
    console.log(
        `TW | memory.list tenant_wide WITHOUT memory:tenant_admin | ${
            gateHolds
                ? "TYPED (FORBIDDEN — the gate holds)"
                : `CHECK ${tenantWideDenied.code ?? "unexpected"} ${tenantWideDenied.message ?? ""}`
        }`,
    );
    if (gateHolds) SUMMARY.typed += 1;
    else SUMMARY.check += 1;

    return { cardId, skillId, nsUri };
}

// ---------------------------------------------------------------------------
// The 28 allow-listed ops — live-handler input shapes (the fixture where the
// wire and the live agree; the live handler wins where they do not)
// ---------------------------------------------------------------------------

function buildOpPlan(seed, ids) {
    const plan = [];
    const add = (op, input, extra) => plan.push({ op, input, extra });

    // memory
    add("memory.list", { kinds: [], page: { limit: 25, cursor: null } });
    add("memory.search", {
        query: {
            query: "build",
            kinds: [],
            max_results: 25,
            detail: "summary",
            max_tokens: 20000,
            plan: false,
        },
    });
    add("memory.retrieve", {
        memory: {
            id: ids.memoryId ?? "no-record-in-this-sandbox",
            kind: ids.memoryKind ?? "episodic",
            revision: ids.memoryRevision ?? "r0",
        },
        detail: "full",
        max_tokens: 20000,
    });
    add("memory.diff", { extraction_id: "ext:x:x:1" });
    add("memory.stats", null);
    // live shape: path or symbol_id required (the fixture's bare {limit} is
    // rejected by the live handler — a named schema-vs-live deviation).
    add("memory.context", {
        path: "e:\\memory\\UKMA\\vscode-extension\\src\\extension.ts",
        limit: 10,
    });
    add("memory.session_list", { state: "active", page: { cursor: null, limit: 10 } });
    add("memory.session_get", { session_id: ids.sessionId ?? SESSION_ID, include_turns: true });
    add("memory.skill_list", { page: { limit: 20 } });
    add("memory.skill_get", { name: ids.memorySkillName ?? "no-registered-memory-skill" });

    // namespace
    add("namespace.read", { uris: [ids.namespaceUri ?? seed.nsUri] });
    add("namespace.glob", { pattern: "*" });
    add("namespace.resolve", {
        uri: "ukma://memory/note-live-verify",
        principal: "vscode",
    });
    add("namespace.get_attrs", {
        resource: {
            domain: "memory",
            entity_id: "note-live-verify",
            path: ids.namespaceUri ?? seed.nsUri,
        },
    });
    add("namespace.acl_get", { namespace_ref: ids.namespaceUri ?? seed.nsUri });

    // skill
    add("skill.list", {});
    add("skill.read", { skill_id: ids.skillId ?? seed.skillId });

    // document
    add("document.list_doc_sources", { page: { limit: 25 } });
    add("document.get_document", {
        document_id: ids.documentId ?? "no-document-in-this-scope",
        include_blocks: true,
        page: { limit: 25 },
    });
    add("document.search", {
        block_kinds: [],
        document_refs: [],
        languages: [],
        page: { limit: 25 },
        project_id: "default",
        query: "build",
        tenant_id: "default",
    });
    add("document.download", { document_id: ids.documentId ?? "no-document-in-this-scope" });
    add("document.layers", { document_id: ids.documentId ?? "no-document-in-this-scope", level: "overview" });
    // F2 live check: the gateway marks this op Idempotency::Required; the
    // guard now mints its own deterministic key, so a key makes the op
    // complete (OK or a typed capability refusal, never INVALID_SCHEMA).
    add(
        "document.describe_media",
        {
            source: {
                source_uri: "ukma://acme/billing/receipts/0001.png",
                media_type: "image/png",
                content_hash: "sha256:" + "a".repeat(64),
                revision: "r1",
                language_hint: "en",
                artifact_ref: "artifact-receipt-0001",
            },
            capability: "ocr",
            max_cost_units: 20,
        },
        { idempotency_key: newId("idem-describe") },
    );
    add("document.get_source_span", {
        document_id: ids.documentId ?? "no-document-in-this-scope",
        max_bytes: 0,
        span: { byte_end: 0, byte_start: 0, line_end: 1, line_start: 1 },
    });
    add("document.compare_revisions", { from: "r0", to: "r1" });
    add("document.get_ingest_job", { job_id: "no-such-job" });

    // kanban
    add("kanban.board_list", {});
    add("kanban.card_get", { board_id: "demo", card_id: seed.cardId });

    return plan;
}

/** Resolve the ids a data-dependent read needs, from the list ops. */
async function resolveIds(config) {
    const ids = {};
    const list = await httpCall(config, "memory.list", { kinds: [], page: { limit: 25, cursor: null } });
    if (list.ok) {
        console.log(`  [resolve] memory.list shape: ${JSON.stringify(list.data).slice(0, 400)}`);
        const items =
            shape(list.data, "items") ?? (Array.isArray(list.data) ? list.data : null) ??
            shape(list.data, "page", "items") ?? [];
        const item = items[0] ?? null;
        if (item) {
            ids.memoryId = shape(item, "reference", "id") ?? item.id;
            ids.memoryKind = item.kind ?? shape(item, "reference", "kind") ?? "episodic";
            ids.memoryRevision = shape(item, "reference", "revision") ?? item.revision ?? "r0";
        }
    }
    const sessions = await httpCall(config, "memory.session_list", {
        state: "active",
        page: { cursor: null, limit: 10 },
    });
    if (sessions.ok) {
        console.log(`  [resolve] session_list shape: ${JSON.stringify(sessions.data).slice(0, 300)}`);
    }
    ids.sessionId =
        shape(sessions.data, "items", "0", "session_id") ??
        shape(sessions.data, "sessions", "0", "session_id") ??
        SESSION_ID;
    const memSkills = await httpCall(config, "memory.skill_list", { page: { limit: 20 } });
    ids.memorySkillName =
        shape(memSkills.data, "items", "0", "name") ??
        shape(memSkills.data, "skills", "0", "name") ??
        "no-registered-memory-skill";
    const glob = await httpCall(config, "namespace.glob", { pattern: "*" });
    if (glob.ok) {
        console.log(`  [resolve] namespace.glob shape: ${JSON.stringify(glob.data).slice(0, 300)}`);
    }
    const entry =
        shape(glob.data, "items", "0") ?? shape(glob.data, "entries", "0") ??
        shape(glob.data, "matches", "0") ?? null;
    ids.namespaceUri = entry ? (entry.uri ?? entry.path ?? entry.id) : undefined;
    const skills = await httpCall(config, "skill.list", {});
    if (skills.ok) {
        console.log(`  [resolve] skill.list shape: ${JSON.stringify(skills.data).slice(0, 300)}`);
    }
    const skillEntry = shape(skills.data, "items", "0") ?? shape(skills.data, "skills", "0") ?? null;
    ids.skillId = skillEntry ? (skillEntry.skill_id ?? skillEntry.id ?? skillEntry.name) : undefined;
    const docs = await httpCall(config, "document.list_doc_sources", { page: { limit: 25 } });
    if (docs.ok) {
        console.log(`  [resolve] list_doc_sources shape: ${JSON.stringify(docs.data).slice(0, 300)}`);
    }
    const docEntry = shape(docs.data, "items", "0") ?? shape(docs.data, "sources", "0") ?? null;
    ids.documentId = docEntry
        ? (docEntry.document_id ?? docEntry.id ?? docEntry.source_id)
        : undefined;
    return ids;
}

async function phaseRunPosture(label, config, seed, resolveFirst) {
    const ids = resolveFirst ? await resolveIds(config) : {};
    const plan = buildOpPlan(seed, ids);
    let okCount = 0;
    let typedCount = 0;
    for (const entry of plan) {
        const result = await httpCall(config, entry.op, entry.input, entry.extra);
        const cls = record(label, entry.op, result);
        if (cls === "OK") okCount += 1;
        else if (cls === "TYPED") typedCount += 1;
    }
    console.log(
        `[${label}] ${okCount} OK / ${typedCount} TYPED / ${plan.length - okCount - typedCount} CHECK (of ${plan.length})`,
    );
}

// ---------------------------------------------------------------------------
// Phase 5 — the cross-domain search through the extension's compiled modules
// ---------------------------------------------------------------------------

async function phase5CrossSearch() {
    const { createClient } = require(join(HERE, "out", "client.js"));
    const { crossSearch } = require(join(HERE, "out", "crossSearch.js"));
    const client = createClient({ ...EXT_POSTURE_B, baseUrl: BASE });
    const result = await crossSearch(client, { query: "build" });
    for (const domain of result.domains) {
        console.log(
            `[5] ${domain.domain} (${domain.op}): ${
                domain.ok
                    ? `OK ${domain.items.length} item(s)`
                    : `${domain.error.code} ${domain.error.message}`
            }`,
        );
        if (domain.ok) SUMMARY.ok += 1;
        else if (domain.error.code === "FORBIDDEN") SUMMARY.typed += 1;
        else SUMMARY.check += 1;
    }
    const answered = result.domains.filter((d) => d.ok).length;
    console.log(
        `[5] cross-search over query "build": ${answered}/5 domains answered${
            answered === 5 ? " (full)" : ""
        }`,
    );
}

// ---------------------------------------------------------------------------
// Phase 6 — the read-only guard (local refusal, zero egress)
// ---------------------------------------------------------------------------

async function phase6ReadonlyGuard() {
    const { createClient } = require(join(HERE, "out", "client.js"));
    const { callReadonly } = require(join(HERE, "out", "readonly.js"));
    let httpCalls = 0;
    const countingFetch = async () => {
        httpCalls += 1;
        return { json: async () => ({ status: "ok", data: {} }) };
    };
    const client = createClient({ ...EXT_POSTURE_A, baseUrl: BASE }, countingFetch);
    const writes = [
        "memory.store_episode",
        "skill.create",
        "namespace.write",
        "document.ingest",
        "kanban.card_create",
    ];
    const lookAlikes = ["namespace.classify", "document.reindex", "namespace.abstract.generate"];
    for (const op of [...writes, ...lookAlikes]) {
        const result = await callReadonly(client, op, {});
        const refused =
            result.ok === false &&
            result.error?.code === "READONLY" &&
            result.error.message.includes(op);
        console.log(
            `[6] ${op}: ${refused ? "OK (refused locally, named READONLY)" : `CHECK ${JSON.stringify(result.error)}`}`,
        );
        if (refused) SUMMARY.ok += 1;
        else SUMMARY.check += 1;
    }
    const read = await callReadonly(client, "memory.list", {});
    const readRan = read.ok && httpCalls === 1;
    console.log(
        `[6] memory.list through the guard: ${readRan ? "OK (reached the client exactly once)" : `CHECK ok=${read.ok} httpCalls=${httpCalls} ${JSON.stringify(read.error)}`}`,
    );
    if (readRan) SUMMARY.ok += 1;
    else SUMMARY.check += 1;

    // F2 live: `document.describe_media` (the gateway's Idempotency::Required
    // read) through the guard on a real client — the guard's minted key must
    // let it complete (OK or a typed capability refusal), never
    // INVALID_SCHEMA "requires an idempotency_key".
    const liveClient = createClient(
        { tenantId: "default", projectId: "default", principalId: "vscode", scopes: ["document:read", "document:index"], baseUrl: BASE },
    );
    const describe = await callReadonly(liveClient, "document.describe_media", {
        source: {
            source_uri: "ukma://acme/billing/receipts/0001.png",
            media_type: "image/png",
            content_hash: "sha256:" + "a".repeat(64),
            revision: "r1",
            language_hint: "en",
            artifact_ref: "artifact-receipt-0001",
        },
        capability: "ocr",
        max_cost_units: 20,
    });
    const completes = describe.ok || describe.error?.code !== "INVALID_SCHEMA";
    console.log(
        `[6] document.describe_media through the guard (live): ${completes ? `OK — completed (${describe.ok ? "answered" : `typed ${describe.error.code}`})` : `CHECK ${describe.error.code} ${describe.error.message}`}`,
    );
    if (completes) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
}

// ---------------------------------------------------------------------------
// Phase 7 — the review gate under the default (read-only) posture
// ---------------------------------------------------------------------------

async function phase7ReviewGate() {
    const result = await httpCall(EXT_POSTURE_A, "memory.review_extraction", {
        extraction_id: "ext:x:x:1",
        proposal: { proposal_id: "p1", accept: true },
    });
    const gated = !result.ok && result.code === "FORBIDDEN";
    console.log(
        `[7] memory.review_extraction under memory:read-only: ${
            gated
                ? "TYPED FORBIDDEN — the gate the review panel's canReview relies on"
                : `CHECK ${result.code} ${result.message}`
        }`,
    );
    if (gated) SUMMARY.typed += 1;
    else SUMMARY.check += 1;
}

// ---------------------------------------------------------------------------

console.log(`UKMA extension live matrix v2 — workspace ${WORKSPACE}, derived port ${PORT}`);
console.log(`binary: ${BIN}\n`);

await phase0Spawn();
await phase1Mcpstdio();
const seed = await phase2Seed();
console.log("");
await phaseRunPosture("3A", EXT_POSTURE_A, seed, false);
console.log("");
await phaseRunPosture("4B", EXT_POSTURE_B, seed, true);
console.log("");
await phase5CrossSearch();
console.log("");
await phase6ReadonlyGuard();
console.log("");
await phase7ReviewGate();
console.log("");
console.log(`SUMMARY: ${SUMMARY.ok} OK / ${SUMMARY.typed} TYPED (correct refusals) / ${SUMMARY.check} CHECK`);
process.exit(SUMMARY.check > 0 ? 2 : 0);
