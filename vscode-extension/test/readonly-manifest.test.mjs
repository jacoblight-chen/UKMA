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

test("every allow-listed op sits in one of the six knowledge-asset domains", () => {
    const domains = new Set(["namespace", "skill", "memory", "document", "kanban", "database"]);
    const strays = [];
    for (const opId of READONLY_OPS) {
        const domain = opId.split(".")[0];
        if (!domains.has(domain)) strays.push(opId);
    }
    assert.deepEqual(strays, [], `allow-list ops outside the six domains: ${strays.join(", ")}`);
});

test("the default scope set covers every domain the consolidated tree queries", () => {
    const manifest = JSON.parse(
        readFileSync(path.join(import.meta.dirname, "../package.json"), "utf8"),
    );
    const scopes =
        manifest.contributes.configuration.properties["ukma.scopes"].default;
    // The gateway gates each domain's list op on its read scope; a default set
    // missing one of them makes the consolidated tree's row for that domain
    // refuse with FORBIDDEN instead of listing. The database domain's full
    // surface (read-only lifted) additionally needs the connect/query scopes
    // for its mutating and query commands.
    const required = [
        "memory:read",
        "namespace:read",
        "skill:read",
        "document:read",
        "kanban:read",
        "database:read",
        "database:connect",
        "database:query",
    ];
    for (const scope of required) {
        assert.ok(
            scopes.includes(scope),
            `default ukma.scopes lacks ${scope}; the ${scope.split(":")[0]} surface would refuse with FORBIDDEN`,
        );
    }
});

test("the full database commands are contributed and wired into the tree menu", () => {
    const manifest = JSON.parse(
        readFileSync(path.join(import.meta.dirname, "../package.json"), "utf8"),
    );
    const commands = manifest.contributes.commands.map((entry) => entry.command);
    for (const command of [
        "ukma.database.connect",
        "ukma.database.disconnect",
        "ukma.database.refreshProfile",
        "ukma.database.query",
        "ukma.database.generate",
    ]) {
        assert.ok(commands.includes(command), `command ${command} is not contributed`);
    }
    const menus = manifest.contributes.menus["view/item/context"];
    for (const command of [
        "ukma.database.connect",
        "ukma.database.disconnect",
        "ukma.database.refreshProfile",
        "ukma.database.query",
        "ukma.database.generate",
    ]) {
        assert.ok(
            menus.some((entry) => entry.command === command),
            `menu entry for ${command} is missing`,
        );
    }
});

test("the knowledge-asset fixture tree is present and non-trivial", () => {
    assert.ok(existsSync(FIXTURE_ROOT), `fixture root missing: ${FIXTURE_ROOT}`);
    const dirs = readdirSync(FIXTURE_ROOT, { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => entry.name);
    // The registry ships 334 fixture dirs; the knowledge-asset domains are
    // ~130 of them. A drop below that means the tree was pruned or renamed.
    assert.ok(dirs.length >= 100, `expected >= 100 fixture dirs, saw ${dirs.length}`);
});
