/**
 * The read-only guard (readonly-query-plan, Phase 1).
 *
 * Read-only is a design constraint of the extension's knowledge-asset surfaces,
 * not a configuration option: this module holds the allow-list of operations the
 * surfaces may issue, and refuses anything outside it *in the extension*, before
 * the request reaches the gateway. The allow-list makes read-only structural —
 * a caller cannot accidentally (or by configuration drift) issue a write op —
 * while the gateway's own scope validation stays the real security boundary.
 *
 * Ids are the canonical dot-form op ids: they keep the underscores *inside* an
 * op name (`memory.session_list`, `document.list_doc_sources`) and separate the
 * domain with a single dot. The authoritative source is the fixture tree at
 * `contracts/fixtures/v1/` (T1.3 pins this against drift).
 */

import type { CallResult, Client } from "./client";

/**
 * The allow-list of read-only operations (28). Every id here was verified
 * against `contracts/fixtures/v1/` on 2026-12-18; T1.3 keeps it honest.
 *
 * Deliberately excluded — these *look* like reads but mutate state:
 *   - `namespace.classify` / `namespace.abstract.generate` (write attributes)
 *   - `document.reindex` (rebuilds the index)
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
]);

/** The refusal a non-allow-listed operation gets. */
const READONLY_REFUSAL = {
    code: "READONLY",
    message: "operation is not on the read-only allow-list",
    retryable: false,
} as const;

/**
 * Issue an operation *only if* it is on the read-only allow-list.
 *
 * The refusal is local: a refused operation never reaches `client.call`, so no
 * envelope is built and no request leaves the extension. An allowed operation is
 * issued with an *empty* extra envelope — read-only paths never carry etag or
 * idempotency preconditions, and a caller's attempt to pass them is dropped
 * rather than forwarded.
 */
export function callReadonly<T>(
    client: Client,
    operation: string,
    input: unknown,
): Promise<CallResult<T>> {
    if (!READONLY_OPS.has(operation)) {
        return Promise.resolve({
            ok: false,
            data: null,
            error: { ...READONLY_REFUSAL, message: `${READONLY_REFUSAL.message}: ${operation}` },
        });
    }
    return client.call<T>(operation, input, {});
}
