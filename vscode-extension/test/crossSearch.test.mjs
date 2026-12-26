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
        "database.connections": { data: { connections: [{ connection_id: "main" }] } },
    });
    const result = await search(client, { query: "runbook" });
    assert.equal(result.domains.length, 6);
    assert.equal(okCount(result), 6);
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
        "database.connections": { data: { connections: [] } },
        // kanban.board_list absent -> FORBIDDEN
    });
    const result = await search(client, { query: "x" });
    assert.equal(okCount(result), 5);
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
    assert.equal(failedDomains(result).length, 6);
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
        "database.connections",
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

test("the document domain input carries every wire-schema-required field, scoped to the request", async () => {
    // `wire.schema.json` `DocumentSearch` (and the live gateway) require all
    // seven fields, and cross-check `tenant_id`/`project_id` against the
    // context scope (`CrossScopeDenied`). The stub client does not
    // schema-validate, so the conformance guard lives here (F1).
    const client = tableClient({});
    await search(client, { query: "x", tenantId: "t-1", projectId: "p-1" });
    const documentCall = client.calls.find((c) => c.operation === "document.search");
    assert.ok(documentCall, "the document domain issues document.search");
    const input = documentCall.input;
    for (const field of ["query", "tenant_id", "project_id", "block_kinds", "document_refs", "languages", "page"]) {
        assert.ok(field in input, `document.search input is missing required field '${field}'`);
    }
    assert.equal(input.query, "x");
    assert.equal(input.tenant_id, "t-1", "the input tenant follows the request scope");
    assert.equal(input.project_id, "p-1", "the input project follows the request scope");
    assert.ok(input.page.limit > 0, "a limit-0 page is empty — the search must page with a real limit");
});

test("the document domain input defaults to the default scope when the request omits it", async () => {
    const client = tableClient({});
    await search(client, { query: "x" });
    const documentCall = client.calls.find((c) => c.operation === "document.search");
    assert.equal(documentCall.input.tenant_id, "default");
    assert.equal(documentCall.input.project_id, "default");
});

test("a bare-array skill list response resolves to items (the live shape)", async () => {
    // The live `skill.list` handler answers a *bare* array (no wrapping key)
    // — a keyed read alone would report 0 items with skills present (F3).
    const client = tableClient({
        "skill.list": { data: [{ name: "s-1" }, { name: "s-2" }] },
    });
    const result = await search(client, { query: "x" });
    const skill = result.domains.find((d) => d.domain === "skill");
    assert.equal(skill.ok, true);
    assert.equal(skill.items.length, 2);
});

test("the memory domain input sets tenant_wide when the request is tenant-wide (MAPI-31)", async () => {
    // Opt-in tenant-wide (superuser) memory read: the memory domain's
    // `memory.search` must set `tenant_wide: true` so the gateway (which
    // gates it on the elevated `memory:tenant_admin` scope) widens the
    // per-session sandbox to tenant/project.
    const client = tableClient({});
    await search(client, { query: "x", memoryTenantWide: true });
    const memoryCall = client.calls.find((c) => c.operation === "memory.search");
    assert.equal(memoryCall.input.query.tenant_wide, true);
});

test("the memory domain input defaults tenant_wide to false (the safe default)", async () => {
    const client = tableClient({});
    await search(client, { query: "x" });
    const memoryCall = client.calls.find((c) => c.operation === "memory.search");
    assert.equal(memoryCall.input.query.tenant_wide, false);
});

test("tenant_wide is applied to the memory domain alone, not the other domains", async () => {
    // `tenant_wide` is memory-specific (MAPI-31): only `memory.list` /
    // `memory.search` carry the field. The other domains' inputs must not
    // gain it.
    const client = tableClient({});
    await search(client, { query: "x", memoryTenantWide: true });
    for (const op of ["document.search", "namespace.glob", "skill.list", "kanban.board_list"]) {
        const call = client.calls.find((c) => c.operation === op);
        assert.ok(call, `${op} was issued`);
        assert.ok(!("tenant_wide" in call.input), `${op} input must not carry tenant_wide`);
    }
});
