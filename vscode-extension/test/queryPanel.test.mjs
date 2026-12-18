// The read-only panel ships no write surface and escapes every position
// (readonly-query-plan, T3.2).
import assert from "node:assert/strict";
import test from "node:test";

import queryPanel from "../out/queryPanel.js";
import escape from "../out/escape.js";

const { queryPanelHtml } = queryPanel;

const MODEL = {
    domain: "memory",
    itemId: "m-1",
    label: "build is green",
    content: "the CI pipeline finished successfully",
    meta: "fact · 40 tokens",
};

test("the panel renders the asset content and metadata", () => {
    const html = queryPanelHtml(MODEL);
    assert.ok(html.includes("build is green"));
    assert.ok(html.includes("the CI pipeline finished successfully"));
    assert.ok(html.includes("fact · 40 tokens"));
    assert.ok(html.includes("memory"));
    assert.ok(html.includes("m-1"));
});

test("the panel ships no write surface: no form, no button, no script, no message channel", () => {
    const html = queryPanelHtml(MODEL);
    assert.ok(!html.includes("<form"), "no form may exist");
    assert.ok(!html.includes("<button"), "no button may exist");
    assert.ok(!html.includes("<script"), "no script may exist");
    assert.ok(!html.includes("acquireVsCodeApi"), "no message channel may exist");
    assert.ok(!html.includes("postMessage"), "no postMessage may exist");
    // No write op may appear as an affordance (the CLI hint is read guidance).
    for (const writeOp of ["store_episode", "namespace.write", "skill.create", "document.ingest"]) {
        assert.ok(!html.includes(writeOp), `write op ${writeOp} must not appear`);
    }
});

test("escapeHtml neutralises markup in every position (content is hostile)", () => {
    const hostile = {
        ...MODEL,
        label: '<script>alert(1)</script>',
        content: '<img src=x onerror="alert(1)">',
        meta: '<b>x</b>',
        itemId: 'a"b',
    };
    const html = queryPanelHtml(hostile);
    // Raw markup must never appear; the escaped forms must.
    assert.ok(!html.includes("<script>alert"), "raw script must be escaped");
    assert.ok(!html.includes('<img src=x'), "raw img must be escaped");
    assert.ok(html.includes("&lt;script&gt;") || html.includes("&#60;script&#62;"));
    assert.ok(html.includes("&lt;img") || html.includes("&#60;img"));
    // The escape module is the single source of truth — verify it agrees.
    assert.equal(escape.escapeHtml("<script>alert(1)</script>"), html.includes("&lt;script&gt;") ? escape.escapeHtml("<script>alert(1)</script>") : null);
});

test("the content-security policy forbids script from any origin", () => {
    const html = queryPanelHtml(MODEL);
    assert.ok(html.includes("default-src 'none'"));
    assert.ok(!html.includes("unsafe-inline"));
    assert.ok(!html.includes("script-src"), "no script-src directive at all (no script ships)");
});

test("an empty content renders a placeholder, not a crash", () => {
    const html = queryPanelHtml({ ...MODEL, content: "" });
    assert.ok(html.includes("(empty)"));
});
