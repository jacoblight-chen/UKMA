// MC-UI-01: the context preview answers "what would the agent be handed?".
import assert from "node:assert/strict";
import test from "node:test";

import contextPreview from "../out/contextPreview.js";

const { buildContextPreview, estimateTokens } = contextPreview;

function item(id, kind, summary, facts = []) {
    return { reference: { id, kind }, kind, summary, key_facts: facts };
}

test("the preview renders one section per record, in order", () => {
    const preview = buildContextPreview(
        { items: [item("a", "episodic", "alpha"), item("b", "semantic", "beta")] },
        8000,
        10,
    );
    assert.equal(preview.sections.length, 2);
    assert.equal(preview.sections[0].heading, "## episodic a");
    assert.ok(preview.text.includes("alpha"));
    assert.ok(preview.text.includes("## semantic b"));
});

test("key facts are rendered as list items", () => {
    const preview = buildContextPreview({
        items: [item("a", "semantic", "the port is 8081", ["staging only", "not prod"])],
    });
    assert.deepEqual(preview.sections[0].lines, ["the port is 8081", "- staging only", "- not prod"]);
});

test("a record that does not fit the budget is reported, not silently dropped", () => {
    const big = "x".repeat(4000);
    const preview = buildContextPreview(
        { items: [item("a", "episodic", big), item("b", "episodic", big)] },
        100,
        10,
    );
    assert.equal(preview.sections.length, 0, "nothing fits a 100-token budget");
    assert.deepEqual(preview.omitted, ["a", "b"]);
    assert.ok(preview.tokens <= 100);
});

test("a partial fit keeps what fits and reports the rest", () => {
    const preview = buildContextPreview(
        { items: [item("a", "episodic", "small"), item("b", "episodic", "y".repeat(4000))] },
        200,
        10,
    );
    assert.equal(preview.sections.length, 1);
    assert.equal(preview.sections[0].id, "a");
    assert.deepEqual(preview.omitted, ["b"]);
});

test("the limit bounds how many records are considered", () => {
    const items = Array.from({ length: 30 }, (_, index) => item(`m${index}`, "episodic", "s"));
    const preview = buildContextPreview({ items }, 8000, 5);
    assert.equal(preview.sections.length, 5);
});

test("a record without an id is skipped rather than rendered blank", () => {
    const preview = buildContextPreview({
        items: [{ reference: {}, kind: "episodic", summary: "orphan" }, item("a", "episodic", "ok")],
    });
    assert.deepEqual(
        preview.sections.map((section) => section.id),
        ["a"],
    );
});

test("an empty page is an empty preview", () => {
    const preview = buildContextPreview(null);
    assert.deepEqual(preview.sections, []);
    assert.equal(preview.text, "");
    assert.equal(preview.tokens, 0);
});

test("the token estimate is deterministic", () => {
    assert.equal(estimateTokens("12345678"), 2);
    assert.equal(estimateTokens(""), 0);
    assert.equal(estimateTokens("12345678"), estimateTokens("12345678"));
});
