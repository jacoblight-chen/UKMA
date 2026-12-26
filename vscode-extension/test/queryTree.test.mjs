// The domain-parameterised tree model (readonly-query-plan, T2.3).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";

import queryTree from "../out/queryTree.js";

const { DOMAIN_SPECS, buildDomainTree, domainChildrenOf } = queryTree;

const WIRE_SCHEMA = path.resolve(import.meta.dirname, "../../contracts/schema/v1/wire.schema.json");

/**
 * The published wire schema, read as the source of truth for input shapes:
 * `x-operations` maps an op id to its request def name; `$defs` carries the
 * def's required set (one level of nesting, e.g. `page.limit`). The guard
 * asserts the spec's inputs against *this* file, so a schema evolution that
 * adds a required field turns red here, not on the live gateway.
 */
function inputProblems(opId, input) {
    const wire = JSON.parse(readFileSync(WIRE_SCHEMA, "utf8"));
    const mapping = wire["x-operations"][opId];
    if (!mapping) throw new Error(`op ${opId} is not in x-operations`);
    const def = wire["$defs"][mapping.request];
    const problems = [];
    for (const field of Array.isArray(def?.required) ? def.required : []) {
        if (input === null || typeof input !== "object" || !(field in input)) {
            problems.push(`missing required "${field}"`);
            continue;
        }
        const prop = def.properties?.[field];
        const refName = prop?.allOf?.[0]?.["$ref"]?.split("/").pop();
        const nestedDef = refName ? wire["$defs"][refName] : null;
        for (const sub of Array.isArray(nestedDef?.required) ? nestedDef.required : []) {
            const value = input[field];
            if (value === null || typeof value !== "object" || !(sub in value)) {
                problems.push(`missing required "${field}.${sub}"`);
            }
        }
    }
    return problems;
}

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
    // The published `DocSourceSummary` shape (no `source_id`, no `title`):
    // the id is the `document_id`, the label the `source_uri`'s last
    // segment, the group the `media_type`.
    const tree = buildDomainTree(DOMAIN_SPECS.document, {
        items: [
            {
                document_id: "runbook",
                source_uri: "file:///work/runbook.md",
                media_type: "text/markdown",
                block_count: 4,
                parser_id: "md",
                revision: "r1",
                stale: false,
            },
        ],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.id, "document/runbook");
    assert.equal(item.label, "runbook.md");
    assert.equal(item.kind, "text/markdown");
});

test("namespace: glob response maps match strings to rows", () => {
    // The published `NamespaceGlobResult` is `{count, matches: string[]}` —
    // plain `ukma://` path strings, not objects.
    const tree = buildDomainTree(DOMAIN_SPECS.namespace, {
        count: 2,
        matches: ["ukma://default/default/document/runbook.md", "ukma://default/default/skill/s1"],
    });
    const rows = tree.filter((n) => n.type === "item");
    assert.equal(rows.length, 2);
    assert.deepEqual(rows.map((n) => n.id).sort(), [
        "namespace/ukma://default/default/document/runbook.md",
        "namespace/ukma://default/default/skill/s1",
    ]);
    const runbook = tree.find((n) => n.id === "namespace/ukma://default/default/document/runbook.md");
    assert.equal(runbook.label, "runbook.md");
    assert.equal(runbook.kind, "document"); // the path's domain segment groups
});

test("skill: the published string[] list response maps to rows", () => {
    // The published `SkillListResult` is `{count, skills: string[]}`.
    const tree = buildDomainTree(DOMAIN_SPECS.skill, {
        count: 1,
        skills: ["ov-memory"],
    });
    const item = tree.find((n) => n.type === "item");
    assert.equal(item.id, "skill/ov-memory");
    assert.equal(item.label, "ov-memory");
    assert.equal(item.itemId, "ov-memory");
});

test("kanban: board_list response groups its embedded cards per board", () => {
    // The published `KanbanBoardEntry` is `{board_id, cards: [...]}` — a
    // board has no name field; the board row is the group, the cards the
    // rows (the read op `card_get` needs a card, not a board).
    const tree = buildDomainTree(DOMAIN_SPECS.kanban, {
        boards: [
            {
                board_id: "board-1",
                cards: [
                    { card_id: "c1", status: "todo", title: "Sprint", owner: null },
                    { card_id: "c2", status: "doing", title: "Follow-up", owner: "jacob" },
                ],
            },
        ],
    });
    const group = tree.find((n) => n.type === "group");
    assert.equal(group.kind, "board-1");
    assert.equal(group.label, "board-1 (2)");
    const card = tree.find((n) => n.id === "kanban/board-1/c2");
    assert.equal(card.label, "Follow-up");
    assert.equal(card.description, "doing · jacob");
    assert.equal(card.itemId, "board-1/c2");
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

test("every list input satisfies its published request schema", () => {
    // A bare `{}` is what the consolidated tree used to send; the
    // schema-gated ops refuse it with INVALID_SCHEMA on the live gateway.
    for (const domain of ["memory", "namespace", "skill", "document", "kanban", "database"]) {
        const spec = DOMAIN_SPECS[domain];
        assert.deepEqual(
            inputProblems(spec.listOp, spec.listInput()),
            [],
            `${spec.listOp} input fails the published schema`,
        );
    }
});

test("every get input satisfies its published request schema", () => {
    // `skill` is excluded: the published schema (`skill_ref`) has diverged
    // from the live handler (`skill_id`), so the published-schema check
    // would be wrong there. The live shape is pinned in its own cell
    // below; the other three domains' published schemas still match the
    // live decode and stay guarded here.
    for (const domain of ["namespace", "document", "kanban", "database"]) {
        const spec = DOMAIN_SPECS[domain];
        assert.ok(spec.toGetInput, `${domain} registers an open-item op without a get input`);
        assert.deepEqual(
            inputProblems(spec.getOp, spec.toGetInput("ref-1")),
            [],
            `${spec.getOp} input fails the published schema`,
        );
    }
});

test("skill.get pins the live handler shape (skill_id), not the schema's skill_ref", () => {
    // The published wire schema says `skill.read` needs `skill_ref`, but the
    // live `SkillReadRequest` decodes `skill_id` (a preliminary-schema
    // divergence, confirmed against ukma-mcp handlers/skill.rs). Pin the
    // shape the gateway actually accepts so a regression back to `skill_ref`
    // turns red here instead of surfacing as INVALID_SCHEMA on the live op.
    assert.deepEqual(DOMAIN_SPECS.skill.toGetInput("ref-1"), { skill_id: "ref-1" });
});

test("the list/get inputs carry the required fields, not a tolerated shape", () => {
    // The stub never schema-validates, so the published schema's required
    // set is the assertion: pin the fields the gateway demands (a drift that
    // drops one turns red here, not on the live gateway).
    const ns = DOMAIN_SPECS.namespace;
    assert.equal(ns.listInput().pattern, "*", "namespace.glob needs the whole-tree pattern");
    assert.deepEqual(ns.toGetInput("ukma://t/p/x/y"), { uris: ["ukma://t/p/x/y"] });
    const doc = DOMAIN_SPECS.document;
    assert.ok(doc.listInput().page.limit > 0, "list_doc_sources needs a page limit");
    const docGet = doc.toGetInput("doc-1");
    assert.equal(docGet.document_id, "doc-1");
    assert.equal(typeof docGet.include_blocks, "boolean");
    assert.ok(docGet.page.limit > 0);
    const kanban = DOMAIN_SPECS.kanban;
    const card = kanban.toGetInput("b-1/c-1");
    assert.deepEqual(card, { board_id: "b-1", card_id: "c-1" });
    // The live handler's shape (see the dedicated cell above).
    assert.deepEqual(DOMAIN_SPECS.skill.toGetInput("s-1"), { skill_id: "s-1" });
    const database = DOMAIN_SPECS.database;
    assert.deepEqual(database.toGetInput("main"), { connection_id: "main", refresh: false });
});

test("database: connections response maps to engine-grouped rows", () => {
    // The published `ConnectionListView` is `{connections: [...]}`; the tree
    // groups by engine and the open-item op takes the `connection_id`.
    const tree = buildDomainTree(DOMAIN_SPECS.database, {
        connections: [
            {
                connection_id: "main",
                engine: "sqlite",
                endpoint: "./data/app.db",
                database: "",
                profile_built: true,
                last_probe: "ok",
            },
            {
                connection_id: "prod",
                engine: "postgres",
                endpoint: "db.example.com:5432",
                database: "appdb",
                profile_built: false,
                last_probe: "unreachable",
            },
        ],
    });
    const groups = tree.filter((n) => n.type === "group");
    assert.deepEqual(groups.map((n) => n.kind).sort(), ["postgres", "sqlite"]);
    const main = tree.find((n) => n.id === "database/main");
    assert.equal(main.kind, "sqlite");
    assert.equal(main.itemId, "main");
    assert.ok(main.description.includes("./data/app.db"), main.description);
    const prod = tree.find((n) => n.id === "database/prod");
    assert.equal(prod.kind, "postgres");
    assert.ok(prod.description.includes("appdb"), prod.description);
});

test("namespace string paths map to distinct rows (no collapsed ids)", () => {
    // Regression: the object-shaped mapper collapsed every string match into
    // one `entry` row (duplicate node ids); the published `matches` are
    // strings, so each path must keep its own id.
    const tree = buildDomainTree(DOMAIN_SPECS.namespace, {
        count: 2,
        matches: ["ukma://t/p/memory/a-1", "ukma://t/p/memory/b-2"],
    });
    const ids = tree.filter((n) => n.type === "item").map((n) => n.id);
    assert.equal(new Set(ids).size, 2, "two distinct paths must not collapse to one id");
});
