// The domain-parameterised tree model (readonly-query-plan, T2.3).
import assert from "node:assert/strict";
import test from "node:test";

import queryTree from "../out/queryTree.js";

const { DOMAIN_SPECS, buildDomainTree, domainChildrenOf } = queryTree;

test("memory: a list response groups by kind with stable ids", () => {
    const spec = DOMAIN_SPECS.memory;
    const tree = buildDomainTree(spec, {
        items: [
            { kind: "fact", reference: { id: "m-1", revision: "e1" }, summary: "build is green" },
            { kind: "episode", reference: { id: "m-2" }, summary: "ran the suite" },
        ],
    });
    // Two groups (episode, fact), each with one item row.
    assert.equal(tree.filter((n) => n.type === "group").length, 2);
    assert.equal(tree.filter((n) => n.type === "item").length, 2);
    const item = tree.find((n) => n.id === "memory/m-1");
    assert.equal(item.kind, "fact");
    assert.equal(item.itemId, "m-1");
    assert.equal(item.etag, "e1");
});

test("skill: a list response maps name/description to rows", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.skill, {
        items: [{ name: "ov-memory", description: "memory skill", revision: "r2" }],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.id, "skill/ov-memory");
    assert.equal(item.label, "ov-memory");
    assert.equal(item.kind, "skill");
    assert.equal(item.etag, "r2");
});

test("skill: the live bare-array list response maps to rows (F3)", () => {
    // The live `skill.list` handler answers a *bare* array of
    // `{skill_id, name, source, source_kind, content}` (no wrapping key);
    // a keyed read alone would render the skill tree empty with skills
    // present.
    const tree = buildDomainTree(DOMAIN_SPECS.skill, [
        {
            skill_id: "ukma-live-verify-skill",
            name: "ukma-live-verify-skill",
            source: "",
            source_kind: "data",
            content: "Verify the live matrix end to end.",
        },
    ]);
    const item = tree.find((n) => n.type === "item");
    assert.ok(item, "a bare-array response must not render an empty tree");
    assert.equal(item.id, "skill/ukma-live-verify-skill");
    assert.equal(item.label, "ukma-live-verify-skill");
    assert.equal(item.kind, "skill");
});

test("document: list_doc_sources response maps to rows under 'items'", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.document, {
        items: [{ source_id: "runbook", title: "Runbook", media_type: "text" }],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.id, "document/runbook");
    assert.equal(item.kind, "runbook");
});

test("namespace: glob response maps uri/path to rows", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.namespace, {
        entries: [{ uri: "ukma://default/default/runbook.md", name: "runbook.md", size: 120 }],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.label, "runbook.md");
});

test("kanban: board_list response maps to rows", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.kanban, {
        boards: [{ id: "board-1", name: "Sprint" }],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.id, "kanban/board-1");
    assert.equal(item.kind, "board");
});

test("an empty page is an empty tree, never a throw", () => {
    assert.deepEqual(buildDomainTree(DOMAIN_SPECS.memory, { items: [] }), []);
    assert.deepEqual(buildDomainTree(DOMAIN_SPECS.skill, {}), []);
    assert.deepEqual(buildDomainTree(DOMAIN_SPECS.document, null), []);
});

test("node ids are stable across a refresh (no jump)", () => {
    const page = { items: [{ kind: "fact", reference: { id: "m-1" }, summary: "x" }] };
    const first = buildDomainTree(DOMAIN_SPECS.memory, page);
    const second = buildDomainTree(DOMAIN_SPECS.memory, page);
    assert.deepEqual(first.map((n) => n.id), second.map((n) => n.id));
});

test("childrenOf: a group shows its items, an item shows none", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.memory, {
        items: [
            { kind: "fact", reference: { id: "m-1" }, summary: "a" },
            { kind: "fact", reference: { id: "m-2" }, summary: "b" },
            { kind: "episode", reference: { id: "m-3" }, summary: "c" },
        ],
    });
    const roots = domainChildrenOf(tree, null);
    assert.equal(roots.length, 2); // two groups
    const factGroup = roots.find((n) => n.kind === "fact");
    assert.equal(domainChildrenOf(tree, factGroup.id).length, 2);
    const item = tree.find((n) => n.type === "item");
    assert.equal(domainChildrenOf(tree, item.id).length, 0);
});

test("a malformed item field is empty, never a throw", () => {
    const tree = buildDomainTree(DOMAIN_SPECS.memory, {
        items: [{ kind: null, reference: null, summary: null }],
    });
    assert.equal(tree.filter((n) => n.type === "item").length, 1);
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.kind, "unknown");
    assert.equal(item.itemId, "memory"); // falls back to the domain prefix
});
