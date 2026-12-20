/**
 * The cross-domain read search (readonly-query-plan, Phase 4).
 *
 * One query box, five domains, one aggregated result. Each domain issues its own
 * allow-listed read op; a domain that fails does not sink the others — the result
 * carries per-domain success plus the error of any domain that refused. The
 * search is read-only by construction: every op it issues is on the
 * `READONLY_OPS` allow-list, enforced again by `callReadonly`.
 */

import type { CallResult, Client } from "./client";
import { callReadonly } from "./readonly";

/** The query text, trimmed; an empty query is refused, never fanned out. */
export interface SearchRequest {
    query: string;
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

/** The five domains' read-search mapping (op + how to pull items out of a result). */
const DOMAIN_SEARCH: Array<{
    domain: string;
    op: string;
    input: (query: string) => unknown;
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
        input: (query) => ({
            query: {
                query,
                kinds: [],
                max_results: 25,
                detail: "summary",
                max_tokens: 20000,
                plan: false,
            },
        }),
        itemsOf: (result) => arrayField(result, ["items"]),
    },
    {
        domain: "document",
        op: "document.search",
        input: (query) => ({ query }),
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
];

/**
 * Fan a query out to all five domains in parallel. Partial failure is expected:
 * a domain without read scope, or a transport error, yields that domain's error
 * and empty items — never a throw that would blank the other four.
 */
export async function crossSearch(
    client: Client,
    request: SearchRequest,
): Promise<CrossSearchResult> {
    const query = request.query.trim();
    if (query.length === 0) {
        return { query, domains: [] };
    }
    const settled = await Promise.all(
        DOMAIN_SEARCH.map(async (entry) => {
            const outcome: CallResult<unknown> = await callReadonly<unknown>(
                client,
                entry.op,
                entry.input(query),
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
    const record = result && typeof result === "object" && !Array.isArray(result)
        ? (result as Record<string, unknown>)
        : {};
    for (const key of keys) {
        const value = record[key];
        if (Array.isArray(value)) return value;
    }
    return [];
}
