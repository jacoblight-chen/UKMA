// The cross-domain read search fans out and tolerates partial failure
// (readonly-query-plan, T4.2).
import assert from "node:assert/strict";
import test from "node:test";

import crossSearch from "../out/crossSearch.js";

const { crossSearch: search, okCount, failedDomains } = crossSearch;

/** A client that answers per-op from a table, or fails. */
function tableClient(table) {
    const calls = [];
    return {
        calls,
        call(operation, input) {
            calls.push({ operation, input });
            const answer = table[operation];
            if (!answer) {
                return Promise.resolve({ ok: false, data: null, error: { code: "FORBIDDEN", message: "no scope", retryable: false } });
            }
            return Promise.resolve({ ok: true, data: answer.data, error: null });
        },
    };
}

test("all-success: every domain returns its items", async () => {
    const client = tableClient({
        "memory.search": { data: { items: [{ id: "m-1" }] } },
        "document.search": { data: { items: [{ id: "d-1" }] } },
        "namespace.glob": { data: { entries: [{ uri: "ukma://a" }] } },
        "skill.list": { data: { items: [{ name: "s-1" }] } },
        "kanban.board_list": { data: { boards: [{ id: "b-1" }] } },
    });
    const result = await search(client, { query: "runbook" });
    assert.equal(result.domains.length, 5);
    assert.equal(okCount(result), 5);
    assert.equal(failedDomains(result).length, 0);
    const memory = result.domains.find((d) => d.domain === "memory");
    assert.equal(memory.ok, true);
    assert.equal(memory.items.length, 1);
});

test("partial failure: one domain refuses, the other four still answer", async () => {
    const client = tableClient({
        "memory.search": { data: { items: [{ id: "m-1" }] } },
        "document.search": { data: { items: [] } },
        "namespace.glob": { data: { entries: [] } },
        "skill.list": { data: { items: [] } },
        // kanban.board_list absent -> FORBIDDEN
    });
    const result = await search(client, { query: "x" });
    assert.equal(okCount(result), 4);
    const failed = failedDomains(result);
    assert.equal(failed.length, 1);
    assert.equal(failed[0].domain, "kanban");
    assert.equal(failed[0].error.code, "FORBIDDEN");
    // The failed domain's items are empty, not a throw.
    assert.deepEqual(failed[0].items, []);
});

test("all-transport-failure: every domain errors, none throws", async () => {
    const client = tableClient({}); // nothing answers
    const result = await search(client, { query: "x" });
    assert.equal(okCount(result), 0);
    assert.equal(failedDomains(result).length, 5);
    for (const domain of result.domains) {
        assert.equal(domain.ok, false);
        assert.ok(domain.error);
    }
});

test("an empty query fans out to nothing", async () => {
    const client = tableClient({});
    const result = await search(client, { query: "   " });
    assert.equal(result.domains.length, 0);
    assert.equal(client.calls.length, 0);
});

test("only allow-listed read ops are issued", async () => {
    const client = tableClient({});
    await search(client, { query: "x" });
    const issued = client.calls.map((c) => c.operation).sort();
    const expected = [
        "document.search",
        "kanban.board_list",
        "memory.search",
        "namespace.glob",
        "skill.list",
    ];
    assert.deepEqual(issued, expected);
});

test("the memory domain input carries every wire-schema-required field", async () => {
    // `wire.schema.json` `MemoryQuery` (and the live gateway) require
    // `detail`/`kinds`/`max_results`/`max_tokens`/`query`; the stub client
    // does not schema-validate, so the conformance guard lives here.
    const client = tableClient({});
    await search(client, { query: "x" });
    const memoryCall = client.calls.find((c) => c.operation === "memory.search");
    assert.ok(memoryCall, "the memory domain issues memory.search");
    const q = memoryCall.input.query;
    for (const field of ["query", "detail", "kinds", "max_results", "max_tokens"]) {
        assert.ok(field in q, `memory.search input.query is missing required field '${field}'`);
    }
    assert.equal(q.query, "x");
});
