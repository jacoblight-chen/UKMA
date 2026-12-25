// The read-only guard refuses writes locally and forwards reads with the
// guard's own deterministic idempotency key and no other precondition
// (readonly-query-plan, T1.2; F2).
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

test("an allow-listed read reaches the client exactly once, with the guard's own idempotency key and no etag", async () => {
    const client = recordingClient();
    const result = await callReadonly(client, "memory.search", { query: { query: "x" } });
    assert.equal(result.ok, true);
    assert.equal(client.calls.length, 1);
    assert.equal(client.calls[0].operation, "memory.search");
    assert.deepEqual(client.calls[0].input, { query: { query: "x" } });
    // No caller preconditions are forwarded (the guard takes none). The only
    // extra it carries is its own deterministic idempotency key (F2): an
    // `Idempotency::Required` read (e.g. `document.describe_media`) needs a
    // key to complete through the guard, and a retry of the same read must
    // be a replay, never a new effect. No etag, ever.
    assert.ok(client.calls[0].extra.idempotencyKey, "the guard mints an idempotency key");
    assert.match(client.calls[0].extra.idempotencyKey, /^readonly-memory\.search-[0-9a-f]+$/);
    assert.equal(client.calls[0].extra.expectedEtag, undefined, "a read never carries an etag");
});

test("the minted idempotency key is a pure function of the op and input (replay-safe)", async () => {
    const client = recordingClient();
    await callReadonly(client, "memory.search", { query: { query: "x" } });
    await callReadonly(client, "memory.search", { query: { query: "x" } });
    await callReadonly(client, "memory.search", { query: { query: "y" } });
    const keys = client.calls.map((c) => c.extra.idempotencyKey);
    assert.equal(keys[0], keys[1], "the same op + input replays under the same key");
    assert.notEqual(keys[0], keys[2], "a different input gets a different key");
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
