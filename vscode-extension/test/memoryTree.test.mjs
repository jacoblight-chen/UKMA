// MC-UI-01 / MC-UI-05: the memory tree groups by kind and filters through scopes.
import assert from "node:assert/strict";
import test from "node:test";

import memoryTree from "../out/memoryTree.js";

const { buildTree, childrenOf, formatTrust, memoryIds } = memoryTree;

function item(id, kind, summary, extra = {}) {
    return {
        reference: { id, kind, revision: `etag-${id}` },
        kind,
        summary,
        trust: 0.5,
        token_count: 4,
        ...extra,
    };
}

test("a page is grouped by kind, groups first, memories second", () => {
    const nodes = buildTree({
        items: [
            item("b", "semantic", "beta"),
            item("a", "episodic", "alpha"),
            item("c", "semantic", "gamma"),
        ],
    });
    assert.deepEqual(
        nodes.filter((node) => node.type === "kind").map((node) => node.label),
        ["episodic (1)", "semantic (2)"],
    );
    assert.deepEqual(memoryIds(nodes).sort(), ["a", "b", "c"]);
});

test("a group row resolves to exactly its own memories", () => {
    const nodes = buildTree({
        items: [item("a", "episodic", "alpha"), item("b", "semantic", "beta")],
    });
    const semantic = nodes.find((node) => node.id === "kind/semantic");
    const children = childrenOf(nodes, semantic.id);
    assert.equal(children.length, 1);
    assert.equal(children[0].memoryId, "b");
    assert.deepEqual(childrenOf(nodes, "semantic/b"), [], "a memory row has no children");
});

test("the root shows only groups", () => {
    const nodes = buildTree({ items: [item("a", "episodic", "alpha")] });
    const roots = childrenOf(nodes, null);
    assert.equal(roots.length, 1);
    assert.equal(roots[0].type, "kind");
});

test("a row without a usable id is dropped rather than rendered broken", () => {
    const nodes = buildTree({
        items: [
            item("a", "episodic", "alpha"),
            { reference: {} },
            { reference: { id: "" }, kind: "episodic" },
            { kind: "episodic" },
            null,
        ],
    });
    assert.deepEqual(memoryIds(nodes), ["a"]);
});

test("an empty page is an empty tree, not an error", () => {
    assert.deepEqual(buildTree(null), []);
    assert.deepEqual(buildTree({ items: [] }), []);
    assert.deepEqual(buildTree({}), []);
});

test("the etag travels with the row, because it is the write precondition", () => {
    const nodes = buildTree({ items: [item("a", "episodic", "alpha")] });
    const row = nodes.find((node) => node.type === "memory");
    assert.equal(row.etag, "etag-a");
});

test("a missing trust is a dash, never NaN", () => {
    assert.equal(formatTrust(undefined), "—");
    assert.equal(formatTrust(Number.NaN), "—");
    assert.equal(formatTrust(0.5), "0.50");
    const nodes = buildTree({ items: [item("a", "episodic", "alpha", { trust: undefined })] });
    const row = nodes.find((node) => node.type === "memory");
    assert.ok(row.description.includes("trust —"));
});

test("the tree is stable between refreshes with different insertion order", () => {
    const forward = buildTree({
        items: [item("a", "episodic", "alpha"), item("b", "episodic", "beta")],
    });
    const reverse = buildTree({
        items: [item("b", "episodic", "beta"), item("a", "episodic", "alpha")],
    });
    assert.deepEqual(
        forward.map((node) => node.id),
        reverse.map((node) => node.id),
    );
});
