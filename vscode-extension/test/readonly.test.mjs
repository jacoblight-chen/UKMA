// The operation guard (read-only lifted 2026-12-26): every operation reaches
// the gateway with the guard's own deterministic idempotency key and no other
// precondition — the gateway's scope validation is the security boundary, the
// extension no longer adds a local allow-list refusal (F2 replay semantics
// kept for the idempotency-required ops).
import assert from "node:assert/strict";
import test from "node:test";

import readonly from "../out/readonly.js";

const { READONLY_OPS, callReadonly, callGuarded, readonlyIdempotencyKey } = readonly;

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

test("a mutating operation reaches the client (the local refusal is lifted)", async () => {
    const client = recordingClient();
    for (const writeOp of [
        "memory.store_episode",
        "namespace.write",
        "skill.create",
        "document.ingest",
        "database.connect",
        "database.disconnect",
    ]) {
        const result = await callReadonly(client, writeOp, {});
        assert.equal(result.ok, true, `${writeOp} must reach the gateway`);
    }
    assert.equal(
        client.calls.length,
        6,
        "every op must reach client.call — no local refusal remains",
    );
});

test("an idempotency-required op carries the guard's deterministic key", async () => {
    const client = recordingClient();
    await callReadonly(client, "database.connect", {
        connection_id: "main",
        engine: "sqlite",
        endpoint: ":memory:",
    });
    assert.equal(client.calls.length, 1);
    assert.ok(client.calls[0].extra.idempotencyKey, "the guard mints an idempotency key");
    assert.match(
        client.calls[0].extra.idempotencyKey,
        /^readonly-database\.connect-[0-9a-f]+$/,
    );
    assert.equal(client.calls[0].extra.expectedEtag, undefined, "no etag is ever minted");
});

test("the minted idempotency key is a pure function of the op and input (replay-safe)", async () => {
    const client = recordingClient();
    await callReadonly(client, "database.connect", { connection_id: "a", engine: "sqlite" });
    await callReadonly(client, "database.connect", { connection_id: "a", engine: "sqlite" });
    await callReadonly(client, "database.connect", { connection_id: "b", engine: "sqlite" });
    const keys = client.calls.map((c) => c.extra.idempotencyKey);
    assert.equal(keys[0], keys[1], "the same op + input replays under the same key");
    assert.notEqual(keys[0], keys[2], "a different input gets a different key");
    // The key function is exported and stable on its own.
    assert.equal(
        readonlyIdempotencyKey("x", { a: 1 }),
        readonlyIdempotencyKey("x", { a: 1 }),
    );
});

test("callGuarded is the guard entry point and callReadonly aliases it", async () => {
    const client = recordingClient();
    await callGuarded(client, "database.query", { connection_id: "main", query: "users" });
    assert.equal(client.calls.length, 1);
    assert.ok(client.calls[0].extra.idempotencyKey);
    assert.equal(callReadonly, callGuarded, "callReadonly is the historical alias");
});

test("the historical allow-list is still pinned at 30 ids (the drift gate)", () => {
    assert.equal(READONLY_OPS.size, 30);
    assert.ok(READONLY_OPS.has("database.connections"));
    assert.ok(READONLY_OPS.has("database.profile"));
    // The gate records what the tree reads through; it no longer gates.
    assert.ok(!READONLY_OPS.has("database.connect"));
});