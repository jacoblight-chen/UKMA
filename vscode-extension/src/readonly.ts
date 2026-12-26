/**
 * The operation guard (readonly-query-plan, Phase 1 — lifted).
 *
 * History: this module once held an allow-list of read-only operations and
 * refused anything outside it *in the extension*. The read-only constraint was
 * a design decision of the early knowledge-asset surfaces; the user lifted it
 * (2026-12-26) so the extension can issue the full operation set.
 *
 * What remains is the part that was never about read-only:
 *   - `readonlyIdempotencyKey` — the deterministic, input-pure key the guard
 *     mints so an `Idempotency::Required` operation completes and a retry is a
 *     *replay* (the gateway returns the stored result), never a new effect.
 *     `database.connect` / `database.disconnect` need exactly this, and a
 *     stable key per (operation, input) is what makes a repeated command
 *     idempotent instead of a duplicate registration.
 *   - `callGuarded` — issue an operation with that key and no other
 *     precondition (a caller's attempt to pass etag or idempotency is dropped
 *     rather than forwarded). The gateway's own scope validation and
 *     authorization stay the real security boundary; the extension no longer
 *     adds a second, local one.
 *
 * `READONLY_OPS` is kept as the record of the ops the historical read-only
 * surfaces used (the fixture-tree drift gate still pins it); new surfaces do
 * not consult it.
 *
 * Ids are the canonical dot-form op ids: they keep the underscores *inside* an
 * op name (`memory.session_list`, `document.list_doc_sources`) and separate the
 * domain with a single dot. The authoritative source is the fixture tree at
 * `contracts/fixtures/v1/` (T1.3 pins this against drift).
 */

import type { CallResult, Client } from "./client";

/**
 * The historical read-only allow-list (30 ops). Verified against
 * `contracts/fixtures/v1/` on 2026-12-18; T1.3 keeps it honest. It no longer
 * gates anything — see the module header — but the drift gate still pins it,
 * and it documents which ops the knowledge-asset tree was built on.
 */
export const READONLY_OPS: ReadonlySet<string> = new Set([
    // namespace
    "namespace.read",
    "namespace.glob",
    "namespace.resolve",
    "namespace.get_attrs",
    "namespace.acl_get",
    // skill
    "skill.list",
    "skill.read",
    // memory
    "memory.list",
    "memory.search",
    "memory.retrieve",
    "memory.diff",
    "memory.stats",
    "memory.context",
    "memory.session_list",
    "memory.session_get",
    "memory.skill_list",
    "memory.skill_get",
    // document
    "document.list_doc_sources",
    "document.get_document",
    "document.search",
    "document.download",
    "document.layers",
    "document.describe_media",
    "document.get_source_span",
    "document.compare_revisions",
    "document.get_ingest_job",
    // kanban
    "kanban.board_list",
    "kanban.card_get",
    // database (the two registry-`read_only` ops the tree reads through)
    "database.connections",
    "database.profile",
]);

/**
 * The deterministic idempotency key the guard mints for a call.
 *
 * Operations that are `Idempotency::Required` on the gateway (`document.
 * describe_media`, `database.connect`, `database.disconnect`) cannot complete
 * without a key. This function takes no caller preconditions by design and
 * mints its own: a pure function of the operation and the input (FNV-1a 32
 * over the canonical JSON, the same hash family as `portForWorkspace`). A
 * retry of the same call is therefore a *replay* — the gateway returns the
 * stored result instead of re-running the operation — and never a new effect
 * (F2). No etag is ever minted.
 */
export function readonlyIdempotencyKey(operation: string, input: unknown): string {
    const canonical = JSON.stringify(input ?? null);
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(canonical)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return `readonly-${operation}-${hash.toString(16)}`;
}

/**
 * Issue an operation through the guard: the deterministic idempotency key and
 * no other precondition. Any caller-supplied etag or idempotency key is
 * dropped rather than forwarded — the guard mints its own, so two identical
 * commands are a replay, never a duplicate effect.
 */
export function callGuarded<T>(
    client: Client,
    operation: string,
    input: unknown,
): Promise<CallResult<T>> {
    return client.call<T>(operation, input, {
        idempotencyKey: readonlyIdempotencyKey(operation, input),
    });
}

/**
 * The historical entry point: issue an operation with the guard's key.
 *
 * Kept as an alias of [`callGuarded`] for the surfaces (and tests) written
 * against the old name; the allow-list refusal it used to perform is gone —
 * every operation now reaches the gateway, where scope validation and
 * authorization decide.
 */
export const callReadonly = callGuarded;
