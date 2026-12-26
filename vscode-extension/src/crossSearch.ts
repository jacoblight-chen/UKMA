/**
 * The cross-domain search (readonly-query-plan, Phase 4 — read-only lifted).
 *
 * One query box, six domains, one aggregated result. Each domain issues its own
 * read op; a domain that fails does not sink the others — the result carries
 * per-domain success plus the error of any domain that refused. The search
 * itself stays read-shaped by design (it fans out *list/search* ops only —
 * never a mutating one); the historical allow-list enforcement is gone, so the
 * gateway's scope validation decides what this window may read.
 */

import type { CallResult, Client } from "./client";
import { callReadonly } from "./readonly";

/** The query text, trimmed; an empty query is refused, never fanned out. */
export interface SearchRequest {
    query: string;
    /** The tenant the document domain searches (defaults to "default"). */
    tenantId?: string;
    /** The project the document domain searches (defaults to "default"). */
    projectId?: string;
    /**
     * Tenant-wide (superuser) memory read (MAPI-31): when true, the memory
     * domain's `memory.search` sets `tenant_wide`, widening the per-session
     * sandbox to tenant/project. Gated on `memory:tenant_admin` (added by
     * `clientConfig` when on). The other domains' inputs do not carry it.
     */
    memoryTenantWide?: boolean;
}

/** The scope the document domain's search reads (its wire shape carries tenant/project explicitly). */
interface SearchScope {
    tenantId: string;
    projectId: string;
}

/** One domain's outcome. */
export interface DomainResult {
    /** The domain that was searched. */
    domain: string;
    /** The allow-listed op this domain issued. */
    op: string;
    /** Whether the domain answered ok. */
    ok: boolean;
    /** The items the domain returned (empty on failure). */
    items: unknown[];
    /** The failure, when the domain refused. */
    error: { code: string; message: string; retryable: boolean } | null;
}

/** The aggregated result: every domain, in a fixed order, each with its outcome. */
export interface CrossSearchResult {
    query: string;
    domains: DomainResult[];
}

/** The six domains' read-search mapping (op + how to pull items out of a result). */
const DOMAIN_SEARCH: Array<{
    domain: string;
    op: string;
    input: (query: string, scope: SearchScope, tenantWide: boolean) => unknown;
    itemsOf: (result: unknown) => unknown[];
}> = [
    {
        domain: "memory",
        op: "memory.search",
        // The wire schema's `MemoryQuery` requires `detail`/`kinds`/
        // `max_results`/`max_tokens`/`query` — a bare `{ query }` is
        // `INVALID_SCHEMA` on the live gateway. The defaults mirror the
        // memory tree's search (max_results 25 = the default
        // `ukma.searchLimit`).
        input: (query, _scope, tenantWide) => ({
            query: {
                query,
                kinds: [],
                max_results: 25,
                detail: "summary",
                max_tokens: 20000,
                plan: false,
                tenant_wide: tenantWide,
            },
        }),
        itemsOf: (result) => arrayField(result, ["items"]),
    },
    {
        domain: "document",
        op: "document.search",
        // The wire schema's `DocumentSearch` (and the live gateway) require
        // all seven fields; `tenant_id`/`project_id` are cross-checked
        // against the context scope (`CrossScopeDenied`), so they come from
        // the request — the client's configured scope — not a constant.
        input: (query, scope) => ({
            query,
            tenant_id: scope.tenantId,
            project_id: scope.projectId,
            block_kinds: [],
            document_refs: [],
            languages: [],
            page: { limit: 25 },
        }),
        itemsOf: (result) => arrayField(result, ["items", "results", "documents"]),
    },
    {
        domain: "namespace",
        op: "namespace.glob",
        input: (query) => ({ pattern: query }),
        itemsOf: (result) => arrayField(result, ["entries", "items", "matches"]),
    },
    {
        domain: "skill",
        op: "skill.list",
        input: () => ({}),
        itemsOf: (result) => arrayField(result, ["items", "skills"]),
    },
    {
        domain: "kanban",
        op: "kanban.board_list",
        input: () => ({}),
        itemsOf: (result) => arrayField(result, ["boards", "items"]),
    },
    {
        domain: "database",
        op: "database.connections",
        // `DatabaseConnections` requires nothing (both fields optional), but
        // the explicit `include_profiles: false` keeps the fan-out free of
        // profile-building side effects. The query text is not a parameter of
        // this op — the domain answers with its connection rows, and the
        // search summary counts them per domain like every other list-style
        // domain here (skill/kanban behave the same way).
        input: () => ({ include_profiles: false }),
        itemsOf: (result) => arrayField(result, ["connections", "items"]),
    },
];

/**
 * Fan a query out to all six domains in parallel. Partial failure is expected:
 * a domain without read scope, or a transport error, yields that domain's error
 * and empty items — never a throw that would blank the others.
 */
export async function crossSearch(
    client: Client,
    request: SearchRequest,
): Promise<CrossSearchResult> {
    const query = request.query.trim();
    if (query.length === 0) {
        return { query, domains: [] };
    }
    const scope: SearchScope = {
        tenantId: request.tenantId ?? "default",
        projectId: request.projectId ?? "default",
    };
    const settled = await Promise.all(
        DOMAIN_SEARCH.map(async (entry) => {
            const outcome: CallResult<unknown> = await callReadonly<unknown>(
                client,
                entry.op,
                entry.input(query, scope, request.memoryTenantWide ?? false),
            );
            const result: DomainResult = {
                domain: entry.domain,
                op: entry.op,
                ok: outcome.ok,
                items: outcome.ok ? entry.itemsOf(outcome.data) : [],
                error: outcome.error,
            };
            return result;
        }),
    );
    return { query, domains: settled };
}

/** Aggregate: how many domains answered ok (for a banner or a count). */
export function okCount(result: CrossSearchResult): number {
    return result.domains.filter((domain) => domain.ok).length;
}

/** The domains that failed, for an error banner. */
export function failedDomains(result: CrossSearchResult): DomainResult[] {
    return result.domains.filter((domain) => !domain.ok);
}

function arrayField(result: unknown, keys: string[]): unknown[] {
    // The live `skill.list` handler answers a *bare* array (no wrapping key)
    // — a keyed read alone would report 0 items with skills present (F3).
    if (Array.isArray(result)) {
        return result;
    }
    const record = result && typeof result === "object"
        ? (result as Record<string, unknown>)
        : {};
    for (const key of keys) {
        const value = record[key];
        if (Array.isArray(value)) return value;
    }
    return [];
}
