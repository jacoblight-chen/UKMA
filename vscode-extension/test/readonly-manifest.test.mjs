// The allow-list must stay in sync with the registry's fixture tree
// (readonly-query-plan, T1.3). Fixture dirs are the authoritative op-id source.
import assert from "node:assert/strict";
import { readdirSync, existsSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";

import readonly from "../out/readonly.js";

const { READONLY_OPS } = readonly;

const FIXTURE_ROOT = path.resolve(import.meta.dirname, "../../contracts/fixtures/v1");

/**
 * The fixture tree names each op with underscores in the *whole* op id
 * (`document.get_document`); the extension's dot-form keeps the domain separator
 * (`document.get_document` -> domain `document`, op `get_document`). Accept both
 * shapes so a directory named either way still counts as evidence of existence.
 */
function fixtureDirFor(opId) {
    const underscored = opId.replace(/\./g, "_");
    const candidates = [opId, underscored];
    for (const candidate of candidates) {
        if (existsSync(path.join(FIXTURE_ROOT, candidate))) return candidate;
    }
    return null;
}

test("every allow-listed op has a fixture directory (the registry knows it)", () => {
    const missing = [];
    for (const opId of READONLY_OPS) {
        if (!fixtureDirFor(opId)) missing.push(opId);
    }
    assert.deepEqual(missing, [], `allow-list ops with no fixture dir: ${missing.join(", ")}`);
});

test("every allow-listed op sits in one of the five knowledge-asset domains", () => {
    const domains = new Set(["namespace", "skill", "memory", "document", "kanban"]);
    const strays = [];
    for (const opId of READONLY_OPS) {
        const domain = opId.split(".")[0];
        if (!domains.has(domain)) strays.push(opId);
    }
    assert.deepEqual(strays, [], `allow-list ops outside the five domains: ${strays.join(", ")}`);
});

test("the default scope set covers every domain the consolidated tree queries", () => {
    const manifest = JSON.parse(
        readFileSync(path.join(import.meta.dirname, "../package.json"), "utf8"),
    );
    const scopes =
        manifest.contributes.configuration.properties["ukma.scopes"].default;
    // The gateway gates each domain's list op on its read scope; a default set
    // missing one of them makes the consolidated tree's row for that domain
    // refuse with FORBIDDEN instead of listing.
    const required = [
        "memory:read",
        "namespace:read",
        "skill:read",
        "document:read",
        "kanban:read",
    ];
    for (const scope of required) {
        assert.ok(
            scopes.includes(scope),
            `default ukma.scopes lacks ${scope}; the ${scope.split(":")[0]} tree row would refuse with FORBIDDEN`,
        );
    }
});

test("the five-domain fixture tree is present and non-trivial", () => {
    assert.ok(existsSync(FIXTURE_ROOT), `fixture root missing: ${FIXTURE_ROOT}`);
    const dirs = readdirSync(FIXTURE_ROOT, { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => entry.name);
    // The registry ships 324 fixture dirs; the five knowledge-asset domains are
    // ~118 of them. A drop below that means the tree was pruned or renamed.
    assert.ok(dirs.length >= 100, `expected >= 100 fixture dirs, saw ${dirs.length}`);
});
