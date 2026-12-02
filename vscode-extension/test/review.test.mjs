// MC-UI-04 / MC-UI-06: review decisions are explicit, and the panel escapes text.
import assert from "node:assert/strict";
import test from "node:test";

import review from "../out/review.js";
import reviewPanel from "../out/reviewPanel.js";
import escapeModule from "../out/escape.js";

const { reviewModel, isDecidable, reviewInput, applyDecision, describeProposal } = review;
const { panelHtml } = reviewPanel;
const { escapeHtml, attributeValue } = escapeModule;

function entry(overrides = {}) {
    return {
        proposal_id: "p-1",
        key: "deploy-key-rotation",
        kind: "semantic",
        change: "create",
        after_digest: "sha256:abc",
        before_etag: null,
        ...overrides,
    };
}

test("the model counts what still needs a human", () => {
    const model = reviewModel({
        entries: [
            entry({ proposal_id: "a", change: "create" }),
            entry({ proposal_id: "b", change: "update" }),
            entry({ proposal_id: "c", change: "noop" }),
            entry({ proposal_id: "d", change: "decided" }),
        ],
    });
    assert.equal(model.pending, 2);
    assert.equal(model.decided, 1);
    assert.equal(model.noop, 1);
});

test("only a create or update still needs a decision", () => {
    assert.equal(isDecidable(entry({ change: "create" })), true);
    assert.equal(isDecidable(entry({ change: "update" })), true);
    assert.equal(isDecidable(entry({ change: "noop" })), false);
    assert.equal(isDecidable(entry({ change: "decided" })), false);
    assert.equal(isDecidable(null), false);
});

test("a decision is an explicit boolean", () => {
    assert.deepEqual(reviewInput("ext-1", { proposalId: "p-1", accept: true }), {
        extraction_id: "ext-1",
        decisions: [{ proposal_id: "p-1", accept: true }],
    });
});

test("an ambiguous decision is refused rather than guessed", () => {
    assert.throws(() => reviewInput("ext", { proposalId: "p", accept: "yes" }), /boolean/);
    assert.throws(() => reviewInput("ext", { proposalId: "p" }), /boolean/);
    assert.throws(() => reviewInput("ext", { accept: true }), /proposal id/);
});

test("a rejection reason travels with the decision", () => {
    const input = reviewInput("ext", { proposalId: "p", accept: false, reason: "duplicate" });
    assert.equal(input.decisions[0].reason, "duplicate");
});

test("a local decision stops the panel asking again", () => {
    const entries = [entry({ proposal_id: "a" }), entry({ proposal_id: "b" })];
    const next = applyDecision(entries, "a", true);
    assert.equal(next[0].change, "decided");
    assert.equal(next[1].change, "create");
});

test("a proposal is described in words a reviewer can read", () => {
    assert.equal(
        describeProposal(entry({ change: "create", kind: "semantic" })),
        "create semantic `deploy-key-rotation`",
    );
    assert.equal(
        describeProposal(entry({ change: "noop" })),
        "no change to semantic `deploy-key-rotation`",
    );
});

test("escapeHtml neutralises markup in every position", () => {
    assert.equal(escapeHtml("<script>alert(1)</script>"), "&lt;script&gt;alert(1)&lt;/script&gt;");
    assert.equal(escapeHtml('" onload="x'), "&quot; onload=&quot;x");
    assert.equal(escapeHtml("a & b"), "a &amp; b");
    assert.equal(escapeHtml(null), "");
    assert.equal(attributeValue("x\u0000y"), "xy");
});

test("a hostile proposal key cannot become markup in the panel", () => {
    const model = reviewModel({
        entries: [entry({ key: '<script>alert(1)</script>' })],
    });
    const html = panelHtml(model, "ext-1", true);
    assert.ok(!html.includes("<script>alert"), "the raw script tag must not survive");
    assert.ok(html.includes("&lt;script&gt;alert(1)&lt;/script&gt;"));
});

test("the panel forbids script from any origin but its own nonce", () => {
    const html = panelHtml(reviewModel({ entries: [] }), "ext-1", false);
    assert.ok(html.includes("Content-Security-Policy"));
    assert.ok(html.includes("script-src 'nonce-ukma'"));
    assert.ok(!html.includes("script-src 'unsafe-inline'"));
});

test("a read-only window sees no decision buttons", () => {
    const html = panelHtml(reviewModel({ entries: [entry()] }), "ext-1", false);
    assert.ok(!html.includes("data-accept"));
    assert.ok(html.includes("create semantic"));
});

test("a reviewer sees one accept and one reject per decidable entry", () => {
    const html = panelHtml(reviewModel({ entries: [entry(), entry({ change: "noop" })] }), "ext-1", true);
    assert.equal(html.match(/data-accept="true"/g).length, 1);
    assert.equal(html.match(/data-accept="false"/g).length, 1);
});
