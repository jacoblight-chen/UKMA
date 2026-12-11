/**
 * The memory tree model (MC-UI-01, MC-UI-05).
 *
 * VS Code's tree provider receives opaque `TreeItem`s, so the model is built
 * separately and tested without an editor: a node carries exactly what the
 * provider needs, and nothing only the editor can supply.
 */

/** One row of the tree. */
export interface TreeNode {
    /** Stable id (`kind/<kind>` or `<kind>/<memoryId>`). */
    id: string;
    /** Primary label. */
    label: string;
    /** Secondary label. */
    description: string;
    /** Group row or memory row. */
    type: "kind" | "memory";
    /** Memory kind, for both row types. */
    kind: string;
    /** Memory id, on memory rows only. */
    memoryId?: string;
    /** Etag read with the record; the precondition a later write must present. */
    etag?: string;
}

/** The subset of a `memory.search` item the tree reads. */
export interface SearchItem {
    reference?: { id?: unknown; revision?: unknown };
    kind?: unknown;
    summary?: unknown;
    abstract_line?: unknown;
    trust?: unknown;
    token_count?: unknown;
}

/** The subset of a `memory.search` response the tree reads. */
export interface SearchPage {
    items?: SearchItem[];
}

/**
 * Format trust for a tree description. A non-number is `—`, never `NaN`.
 */
export function formatTrust(value: unknown): string {
    return typeof value === "number" && Number.isFinite(value) ? value.toFixed(2) : "—";
}

/**
 * Group a search page by memory kind, alphabetically.
 *
 * Grouping by kind is what makes the tree navigable once a scope holds hundreds
 * of records; sorting is what keeps the shape stable between refreshes, so a
 * collapsed node does not jump.
 */
export function buildTree(page: SearchPage | null | undefined): TreeNode[] {
    const items = Array.isArray(page?.items) ? page!.items : [];
    const byKind = new Map<string, TreeNode[]>();
    for (const item of items) {
        const reference = item?.reference;
        if (!reference || typeof reference.id !== "string" || reference.id.length === 0) {
            continue;
        }
        const kind = String(item.kind ?? "unknown");
        const rows = byKind.get(kind) ?? [];
        rows.push({
            id: `${kind}/${reference.id}`,
            label: String(item.summary ?? item.abstract_line ?? reference.id),
            description: `trust ${formatTrust(item.trust)} · ${
                typeof item.token_count === "number" ? item.token_count : 0
            } tokens`,
            type: "memory",
            kind,
            memoryId: reference.id,
            etag: typeof reference.revision === "string" ? reference.revision : "",
        });
        byKind.set(kind, rows);
    }
    const kinds = [...byKind.keys()].sort();
    const groups: TreeNode[] = kinds.map((kind) => ({
        id: `kind/${kind}`,
        label: `${kind} (${byKind.get(kind)!.length})`,
        description: "",
        type: "kind",
        kind,
    }));
    const rows: TreeNode[] = kinds.flatMap((kind) =>
        byKind
            .get(kind)!
            .slice()
            .sort((left, right) => left.label.localeCompare(right.label)),
    );
    return groups.concat(rows);
}

/**
 * Children of a node: a kind row shows its memories, a memory row has none.
 */
export function childrenOf(nodes: TreeNode[], parentId: string | null): TreeNode[] {
    if (parentId === null) {
        return nodes.filter((node) => node.type === "kind");
    }
    const kind = nodes.find((node) => node.id === parentId);
    if (!kind || kind.type !== "kind") {
        return [];
    }
    return nodes.filter((node) => node.type === "memory" && node.kind === kind.kind);
}

/** The memory ids a page contributed, for a "recently seen" list. */
export function memoryIds(nodes: TreeNode[]): string[] {
    return nodes
        .filter((node) => node.type === "memory")
        .map((node) => node.memoryId!)
        .filter((id) => typeof id === "string" && id.length > 0);
}
