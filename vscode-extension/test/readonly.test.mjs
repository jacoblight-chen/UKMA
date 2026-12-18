// The read-only guard refuses writes locally and forwards reads with no
// preconditions (readonly-query-plan, T1.2).
import assert from "node:assert/strict";
import test from "node:test";

import readonly from "../out/readonly.js";

const { READONLY_OPS, callReadonly } = readonly;

/** A client that records every call it receives and answers ok. */
function recordingClient() {
    const calls = [];
    return {
        calls,
        call(operation, input, extra) {
            calls.push({ operation, input, extra });
            return Promise.resolve({ ok: true, data: { items: [] }, error: null });
        },
    };
}

test("a write operation is refused locally and never reaches the client", async () => {
    const client = recordingClient();
    for (const writeOp of ["memory.store_episode", "namespace.write", "skill.create", "document.ingest"]) {
        const result = await callReadonly(client, writeOp, {});
        assert.equal(result.ok, false, `${writeOp} must be refused`);
        assert.equal(result.error.code, "READONLY");
        assert.equal(result.error.retryable, false);
        assert.match(result.error.message, new RegExp(writeOp));
    }
    assert.equal(client.calls.length, 0, "a refused op must not reach client.call");
});

test("the look-alike reads with side effects are refused", async () => {
    const client = recordingClient();
    for (const sneakyOp of ["namespace.classify", "namespace.abstract.generate", "document.reindex"]) {
        assert.ok(!READONLY_OPS.has(sneakyOp), `${sneakyOp} must not be allow-listed`);
        const result = await callReadonly(client, sneakyOp, {});
        assert.equal(result.ok, false, `${sneakyOp} must be refused`);
    }
    assert.equal(client.calls.length, 0);
});

test("an allow-listed read reaches the client exactly once with an empty extra", async () => {
    const client = recordingClient();
    const result = await callReadonly(client, "memory.search", { query: { query: "x" } });
    assert.equal(result.ok, true);
    assert.equal(client.calls.length, 1);
    assert.equal(client.calls[0].operation, "memory.search");
    assert.deepEqual(client.calls[0].input, { query: { query: "x" } });
    // Read-only paths never carry preconditions: extra is an empty object, and
    // the envelope builder turns that into no idempotency/etag keys.
    assert.deepEqual(client.calls[0].extra, {});
});

test("the refusal names the refused operation", async () => {
    const client = recordingClient();
    const result = await callReadonly(client, "kanban.card_transition", {});
    assert.equal(result.ok, false);
    assert.ok(result.error.message.includes("kanban.card_transition"));
    assert.equal(result.data, null);
});

test("the allow-list is exactly 28 canonical dot-form ids", () => {
    assert.equal(READONLY_OPS.size, 28);
    // Spot-check the canonical ids (underscores inside op names, one dot per domain).
    assert.ok(READONLY_OPS.has("document.list_doc_sources"));
    assert.ok(READONLY_OPS.has("memory.session_list"));
    assert.ok(READONLY_OPS.has("kanban.board_list"));
    assert.ok(READONLY_OPS.has("namespace.acl_get"));
});
