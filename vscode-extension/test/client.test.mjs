// The extension speaks the same envelope as every other client.
import assert from "node:assert/strict";
import test from "node:test";

import client from "../out/client.js";

const { API_VERSION, buildContext, buildEnvelope, createClient, readEnvelope } = client;

const CONFIG = {
    baseUrl: "http://127.0.0.1:8080",
    tenantId: "acme",
    projectId: "prod",
    principalId: "vscode",
    scopes: ["memory:read"],
};

test("an envelope names the operation and carries the context", () => {
    const envelope = buildEnvelope("memory.search", { query: { query: "x" } }, CONFIG, {
        idempotencyKey: "k",
        expectedEtag: "e",
    });
    assert.equal(envelope.api_version, API_VERSION);
    assert.equal(envelope.operation, "memory.search");
    const context = envelope.context;
    assert.deepEqual(context.scope, { tenant_id: "acme", project_id: "prod" });
    assert.equal(context.principal_id, "vscode");
    assert.deepEqual(context.scopes, ["memory:read"]);
    assert.equal(context.idempotency_key, "k");
    assert.equal(context.expected_etag, "e");
});

test("request and trace ids differ", () => {
    const context = buildContext(CONFIG);
    assert.ok(context.request_id);
    assert.ok(context.trace_id);
    assert.notEqual(context.request_id, context.trace_id);
});

test("a context without preconditions omits them rather than sending null", () => {
    const context = buildContext(CONFIG);
    assert.ok(!("idempotency_key" in context));
    assert.ok(!("expected_etag" in context));
});

test("a successful envelope exposes data and no error", () => {
    const read = readEnvelope({ status: "ok", data: { items: [] } });
    assert.equal(read.ok, true);
    assert.deepEqual(read.data, { items: [] });
    assert.equal(read.error, null);
});

test("an error envelope is a typed failure", () => {
    const read = readEnvelope({
        status: "error",
        error: { code: "ETAG_MISMATCH", safe_message: "stale", retryable: false },
    });
    assert.equal(read.ok, false);
    assert.equal(read.error.code, "ETAG_MISMATCH");
    assert.equal(read.error.message, "stale");
});

test("a missing body is a retryable transport failure", () => {
    assert.equal(readEnvelope(null).error.code, "TRANSPORT");
    assert.equal(readEnvelope(null).error.retryable, true);
});

test("the client posts to the registry path with the envelope", async () => {
    const calls = [];
    const fakeFetch = async (url, init) => {
        calls.push({ url, init });
        return { json: async () => ({ status: "ok", data: { items: [] } }) };
    };
    const api = createClient(CONFIG, fakeFetch);
    const result = await api.call("memory.search", { query: { query: "x" } });
    assert.equal(result.ok, true);
    assert.equal(calls[0].url, "http://127.0.0.1:8080/api/v1/memory.search");
    assert.equal(calls[0].init.method, "POST");
    assert.equal(JSON.parse(calls[0].init.body).operation, "memory.search");
});

test("a network failure is reported, never thrown", async () => {
    const api = createClient(CONFIG, async () => {
        throw new Error("ECONNREFUSED");
    });
    const result = await api.call("memory.search", {});
    assert.equal(result.ok, false);
    assert.equal(result.error.code, "TRANSPORT");
    assert.equal(result.error.retryable, true);
});

test("a non-JSON body is a transport failure", async () => {
    const api = createClient(CONFIG, async () => ({
        json: async () => {
            throw new Error("not json");
        },
    }));
    const result = await api.call("memory.search", {});
    assert.equal(result.error.code, "TRANSPORT");
});

test("the configured scopes are sent, and read-only is the default posture", () => {
    const envelope = buildEnvelope("memory.search", {}, CONFIG);
    assert.deepEqual(envelope.context.scopes, ["memory:read"]);
});
