// live-llm-verify.mjs — the UKMA vscode-extension REAL-LLM live matrix.
//
// The read-only surfaces were proven by live-verify.mjs. This matrix proves
// the LLM-wired path through the SAME `ukma --mcp --index-cwd` process the
// extension spawns:
//   Phase 0  spawn/reuse the embedded gateway on the derived port.
//   L0       system.capabilities → the LLM block must say `wired` with the
//            provider id (honest `unwired` + missing-var note otherwise —
//            then the LLM phases are skipped, the regression still runs).
//   L1       seed: an episodic record under a sandbox identity carrying the
//            fact "staging runs on port 8443" + the write→read check.
//   L2       memory.chat turn 1: ask the model the seeded fact. A real
//            provider answers with its own sentence (a NullLlm would return
//            a fixed template); the recall path must inject the memory.
//   L3       memory.chat turn 2: a follow-up that only the captured turn can
//            answer — turn capture is proven by the model repeating the fact.
//   L4       the extension's review surface end to end: memory.extract (two
//            proposals) → memory.review_extraction (accept one, reject one)
//            → the ReviewReceipt must show accepted=1, rejected=1, applied=1.
//   L5       memory.consolidate: a typed refusal is expected (no policy / no
//            episodes in this posture) — the point is a TYPED, named answer.
//   L6       regression: the full 28-op matrix (both postures) + the
//            cross-search — the LLM configuration must not change the
//            read-only surfaces.
//
// Classification: OK / TYPED (a typed, named refusal) / CHECK (investigate).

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

function portForWorkspace(p) {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(p)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}
const PORT = portForWorkspace(WORKSPACE);
const BASE = `http://127.0.0.1:${PORT}`;

let idCounter = 0;
function newId(prefix) {
    idCounter += 1;
    return `${prefix}-${Date.now().toString(36)}-${idCounter}`;
}

const SUMMARY = { ok: 0, typed: 0, check: 0, skipped: 0 };
const TYPED_CODES = [
    "FORBIDDEN",
    "NOT_FOUND",
    "JOB_NOT_FOUND",
    "SCOPE_DENIED",
    "INVALID_PRECONDITION",
    "ETAG_MISMATCH",
    "CAPABILITY_UNAVAILABLE",
    "MODEL_UNAVAILABLE",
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

async function gatewayHealthy() {
    try {
        const response = await fetch(`${BASE}/api/v1/health`);
        const body = await response.json();
        return body.status === "ok";
    } catch {
        return false;
    }
}

/** The raw call shape `client.ts` does not cover: sandbox identity + idempotency. */
async function rawCall(operation, input, { scopes, sessionId, agentId, idempotencyKey } = {}) {
    const scope = { tenant_id: "default", project_id: "default" };
    if (sessionId) scope.session_id = sessionId;
    if (agentId) scope.agent_id = agentId;
    const context = {
        request_id: newId("req"),
        trace_id: newId("trace"),
        scope,
        principal_id: "vscode-live-llm-verify",
        scopes: scopes ?? [],
        consistency: "read_your_writes",
    };
    if (idempotencyKey) context.idempotency_key = idempotencyKey;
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
        message: typeof error.safe_message === "string" ? error.safe_message : "operation failed",
    };
}

const SESSION_ID = "llm-verify-session";
const AGENT_ID = "llm-verify-agent";

// ---------------------------------------------------------------------------
// Phase 0 — the gateway (spawn or reuse, the extension's own spawn path)
// ---------------------------------------------------------------------------
async function phase0() {
    if (await gatewayHealthy()) {
        console.log(`[0] embedded gateway already healthy on derived port ${PORT} (reused)`);
        return;
    }
    console.log(`[0] spawning the gateway on derived port ${PORT}…`);
    const child = spawn(
        BIN,
        ["--mcp", "--index-cwd", WORKSPACE],
        { stdio: ["pipe", "pipe", "pipe"] },
    );
    child.stdin.pause(); // keep stdin open — the "stdin ignore" trap kills on EOF
    child.stderr.on("data", () => {});
    child.stdout.on("data", () => {});
    const deadline = Date.now() + 120_000;
    while (!(await gatewayHealthy())) {
        if (Date.now() > deadline) {
            child.kill();
            throw new Error("the gateway did not become healthy within 120 s");
        }
        await new Promise((r) => setTimeout(r, 2000));
    }
    console.log("[0] embedded gateway healthy on derived port");
}

// ---------------------------------------------------------------------------
// L0 — the LLM block: `wired` with a provider id, or an honest `unwired`
// ---------------------------------------------------------------------------
async function l0Capabilities() {
    // `system.capabilities` is a typed op: it requires the `system:read`
    // scope (a missing/empty scope list → FORBIDDEN, not a capabilities view).
    const result = await rawCall("system.capabilities", {}, { scopes: ["system:read"] });
    const block = shape(result.data, "llm") ?? result.data;
    const status = typeof block?.status === "string" ? block.status : "unknown";
    const provider = block?.provider ?? "—";
    if (!result.ok) {
        console.log(`L0 | system.capabilities | CHECK | ${result.code} ${result.message}`);
        SUMMARY.check += 1;
        return false;
    }
    if (status === "wired") {
        console.log(`L0 | system.capabilities llm block | OK | wired, provider=${provider}${block?.model ? `, model=${block.model}` : ""}`);
        SUMMARY.ok += 1;
        return true;
    }
    console.log(
        `L0 | system.capabilities llm block | CHECK | ${status} ${block?.note ? `(${block.note})` : ""} — run "ukma llm-setup" to configure a provider`,
    );
    SUMMARY.check += 1;
    return false;
}

// ---------------------------------------------------------------------------
// L1 — seed the fact the chat turn will be asked about
// ---------------------------------------------------------------------------
async function l1Seed() {
    // The wire schema requires `input` (the EpisodeInput, all eleven fields
    // mandatory) — the proven live-verify.mjs child uses the same shape.
    const episode = await rawCall(
        "memory.store_episode",
        {
            input: {
                session_id: SESSION_ID,
                agent_id: AGENT_ID,
                agent_depth: 0,
                episode_type: "conversation_turn",
                summary: "Ops turn: the staging environment runs on port 8443 (changed in the deploy pipeline update).",
                full_text_ref: null,
                key_facts: ["the staging environment runs on port 8443"],
                outcome: "success",
                source_refs: [],
                importance_score: 0.8,
                language: "en",
                evidence: [],
            },
        },
        {
            scopes: ["memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-episode"),
        },
    );
    const changed = shape(episode.data, "changed") === true;
    console.log(`L1 | memory.store_episode (seed, sandbox identity) | ${changed ? "OK" : "CHECK"} | ${episode.ok ? `changed=${changed}` : `${episode.code} ${episode.message}`}`);
    if (changed) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
    return changed;
}

// ---------------------------------------------------------------------------
// L2 — memory.chat turn 1: ask the real model the seeded fact
// ---------------------------------------------------------------------------
async function l2ChatTurn1() {
    const turn = await rawCall(
        "memory.chat",
        {
            session_id: SESSION_ID,
            message: "What port does the staging environment run on?",
        },
        {
            scopes: ["memory:read", "memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-chat1"),
        },
    );
    if (!turn.ok) {
        console.log(`L2 | memory.chat turn 1 | CHECK | ${turn.code} ${turn.message}`);
        SUMMARY.check += 1;
        return false;
    }
    const response = shape(turn.data, "response") ?? "";
    const toolCalls = shape(turn.data, "tool_calls") ?? 0;
    const injected = shape(turn.data, "injected_memories") ?? 0;
    const warnings = shape(turn.data, "warnings") ?? [];
    const answeredFact = typeof response === "string" && response.includes("8443");
    const isReal =
        typeof response === "string" &&
        response.trim().length > 10 &&
        !/^(ok|okay|ack|<empty>)$/i.test(response.trim());
    const pass = isReal && answeredFact;
    console.log(
        `L2 | memory.chat turn 1 | ${pass ? "OK" : "CHECK"} | response="${response.slice(0, 120)}" tool_calls=${toolCalls} injected_memories=${injected} warnings=${JSON.stringify(warnings)}`,
    );
    if (pass) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
    return pass;
}

// ---------------------------------------------------------------------------
// L3 — memory.chat turn 2: only the captured turn can answer
// ---------------------------------------------------------------------------
async function l3ChatTurn2() {
    const turn = await rawCall(
        "memory.chat",
        {
            session_id: SESSION_ID,
            message: "What did you just tell me about the staging port? Repeat the exact port number.",
        },
        {
            scopes: ["memory:read", "memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-chat2"),
        },
    );
    if (!turn.ok) {
        console.log(`L3 | memory.chat turn 2 (turn capture) | CHECK | ${turn.code} ${turn.message}`);
        SUMMARY.check += 1;
        return false;
    }
    const response = shape(turn.data, "response") ?? "";
    const pass = typeof response === "string" && response.includes("8443");
    console.log(
        `L3 | memory.chat turn 2 (turn capture) | ${pass ? "OK" : "CHECK"} | response="${response.slice(0, 120)}"`,
    );
    if (pass) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
    return pass;
}

// ---------------------------------------------------------------------------
// L4 — the extension's review surface: extract → review (accept 1, reject 1)
// ---------------------------------------------------------------------------
async function l4ReviewFlow() {
    const extract = await rawCall(
        "memory.extract",
        {
            source: "manual",
            session_id: SESSION_ID,
            proposals: [
                {
                    kind: "semantic",
                    key: "the staging environment runs on port 8443",
                    payload: { content: "The staging environment runs on port 8443." },
                    confidence: 0.9,
                },
                {
                    kind: "episodic",
                    key: "a draft note that the reviewer rejects",
                    payload: { content: "Draft: possibly wrong port note, do not keep." },
                    confidence: 0.4,
                },
            ],
        },
        {
            scopes: ["memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-extract"),
        },
    );
    if (!extract.ok) {
        console.log(`L4 | memory.extract | CHECK | ${extract.code} ${extract.message}`);
        SUMMARY.check += 1;
        return;
    }
    const extractionId = shape(extract.data, "extraction_id");
    const proposalIds = shape(extract.data, "proposal_ids") ?? [];
    const pending = shape(extract.data, "pending");
    console.log(
        `L4 | memory.extract | OK | extraction=${extractionId} proposals=${proposalIds.length} pending=${pending}`,
    );
    SUMMARY.ok += 1;
    if (!extractionId || proposalIds.length !== 2) {
        console.log(`L4 | memory.extract shape | CHECK | unexpected receipt ${JSON.stringify(extract.data).slice(0, 200)}`);
        SUMMARY.check += 1;
        return;
    }
    const review = await rawCall(
        "memory.review_extraction",
        {
            extraction_id: extractionId,
            decisions: [
                { proposal_id: proposalIds[0], accept: true },
                { proposal_id: proposalIds[1], accept: false, reason: "draft, rejected by the reviewer" },
            ],
        },
        {
            scopes: ["memory:write"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-review"),
        },
    );
    if (!review.ok) {
        console.log(`L4 | memory.review_extraction | CHECK | ${review.code} ${review.message}`);
        SUMMARY.check += 1;
        return;
    }
    const accepted = shape(review.data, "accepted");
    const rejected = shape(review.data, "rejected");
    const applied = (shape(review.data, "applied") ?? []).length;
    const pass = accepted === 1 && rejected === 1 && applied === 1;
    console.log(
        `L4 | memory.review_extraction (the extension's review surface) | ${pass ? "OK" : "CHECK"} | accepted=${accepted} rejected=${rejected} applied=${applied}`,
    );
    if (pass) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
}

// ---------------------------------------------------------------------------
// L5 — memory.consolidate: a TYPED, named refusal is the expectation
// ---------------------------------------------------------------------------
async function l5Consolidate() {
    const result = await rawCall(
        "memory.consolidate",
        { episode_refs: [], policy_id: "llm-verify-policy", asynchronous: true },
        {
            scopes: ["memory:consolidate"],
            sessionId: SESSION_ID,
            agentId: AGENT_ID,
            idempotencyKey: newId("idem-consolidate"),
        },
    );
    // The expectation is a NAMED refusal for the empty-refs posture; the
    // code (INVALID_SCHEMA) is the gateway's label for this handler rule.
    const expectedRefusal = !result.ok && /at least one episode/i.test(result.message);
    const cls = expectedRefusal ? "TYPED" : "CHECK";
    SUMMARY[cls === "TYPED" ? "typed" : "check"] += 1;
    console.log(
        `L5 | memory.consolidate (no episodes / unknown policy) | ${cls} | ${result.ok ? "answered" : `${result.code} ${result.message}`}${expectedRefusal ? " (the expected named refusal)" : ""}`,
    );
}

// ---------------------------------------------------------------------------
// L6 — regression: run the proven live-verify.mjs as a child. It reuses
// THIS gateway (the LLM-wired one), so its 28-op matrix + cross-search
// prove the LLM configuration must not change the read-only surfaces.
// (The first version of this script hand-copied that plan and drifted —
// the child run is the source of truth.)
// ---------------------------------------------------------------------------

async function phase6Regression() {
    console.log(
        "\n[6] running the proven live-verify.mjs as a child (it reuses THIS gateway — the LLM-wired one)…",
    );
    const child = spawn("node", [join(HERE, "live-verify.mjs")], {
        stdio: ["ignore", "pipe", "pipe"],
        env: { ...process.env, UKMA_BIN: BIN },
    });
    let output = "";
    const append = (chunk) => {
        output += chunk.toString();
        process.stdout.write(chunk);
    };
    child.stdout.on("data", append);
    child.stderr.on("data", append);
    const code = await new Promise((resolve) => child.on("close", resolve));
    if (code !== 0) {
        console.log(`[6] CHECK | live-verify.mjs exited with code ${code}`);
        SUMMARY.check += 1;
        return;
    }
    const summaryLine =
        [...output.split(/\r?\n/)].reverse().find((l) => l.startsWith("SUMMARY")) ?? "";
    const checkFree = /SUMMARY: \d+ OK \/ \d+ TYPED[^/]*\/ 0 CHECK/.test(summaryLine);
    console.log(`[6] ${checkFree ? "OK" : "CHECK"} | child verdict: ${summaryLine}`);
    if (checkFree) SUMMARY.ok += 1;
    else SUMMARY.check += 1;
}



// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------
console.log(`UKMA extension REAL-LLM matrix — workspace ${WORKSPACE}, derived port ${PORT}`);
console.log(`binary: ${BIN}\n`);
await phase0();
const wired = await l0Capabilities();
if (wired) {
    const seeded = await l1Seed();
    if (seeded) {
        await l2ChatTurn1();
        await l3ChatTurn2();
        await l4ReviewFlow();
    } else {
        console.log("L2-L4 | skipped | the seed did not land");
        SUMMARY.skipped += 3;
    }
    await l5Consolidate();
} else {
    console.log("L1-L5 | skipped | no LLM configured (the regression below still runs)");
    SUMMARY.skipped += 5;
}
await phase6Regression();
console.log(
    `\nSUMMARY: ${SUMMARY.ok} OK / ${SUMMARY.typed} TYPED (correct refusals) / ${SUMMARY.check} CHECK${SUMMARY.skipped ? ` / ${SUMMARY.skipped} skipped` : ""}`,
);
