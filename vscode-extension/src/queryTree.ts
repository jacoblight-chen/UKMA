/**
 * The domain-parameterised tree model (readonly-query-plan, Phase 2).
 *
 * One template, five domains. A `DomainSpec` says which list op builds the tree
 * and which get/read op opens a node; everything else — grouping, stable node
 * ids, the `TreeNode` shape the provider consumes — is shared. The model stays
 * editor-free so it can be tested with an injected fake client.
 *
 * Node ids are stable across refreshes: `<domain>/<id>`. That is what keeps a
 * collapsed node from jumping between refreshes (the memoryTree lesson).
 */

/** One row of the tree — the same shape memoryTree.ts uses. */
export interface TreeNode {
    /** Stable id (`<domain>/<id>`). */
    id: string;
    /** Primary label. */
    label: string;
    /** Secondary label. */
    description: string;
    /** Group row or item row. */
    type: "group" | "item";
    /** The item's kind (for grouping), empty on group rows. */
    kind: string;
    /** The item's id (for opens), undefined on group rows. */
    itemId?: string;
    /** Any etag the list response carried, for a later read precondition. */
    etag?: string;
}

/**
 * A domain's read-only mapping. `listOp` and `getOp` are allow-listed ids;
 * `toItem` maps one item of the list response to a `TreeNode`.
 */
export interface DomainSpec {
    /** Domain name, used for node-id prefixes. */
    domain: string;
    /** The list op that builds the tree (`memory.list`, `skill.list`, ...). */
    listOp: string;
    /** The op that opens one item (`memory.retrieve`, `skill.read`, ...). */
    getOp: string;
    /** Map one list-response item to a tree row. */
    toItem(item: unknown, domain: string): TreeNode;
    /**
     * The array of items inside a list response, or null when the response has
     * no list. Kept as a function so each domain can read its own response shape.
     */
    itemsOf(result: unknown): unknown[] | null;
    /** The kind a group row carries (e.g. memory kind, document source id). */
    kindOf(item: unknown): string;
}

/** The five knowledge-asset domain specs. */
export const DOMAIN_SPECS: Record<string, DomainSpec> = {
    namespace: {
        domain: "namespace",
        listOp: "namespace.glob",
        getOp: "namespace.read",
        itemsOf: (result) => arrayField(result, ["items", "entries", "matches"]),
        kindOf: (item) =>
            stringField(asRecord(item), ["kind", "type", "directory"]) ?? "entry",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["uri", "path", "id"]) ?? "entry";
            return {
                id: `${domain}/${id}`,
                label: stringField(record, ["name", "basename", "path"]) ?? id,
                description: stringField(record, ["size", "modified"]) ?? "",
                type: "item",
                kind: stringField(record, ["kind", "type"]) ?? "entry",
                itemId: id,
                etag: stringField(record, ["etag", "revision"]),
            };
        },
    },
    skill: {
        domain: "skill",
        listOp: "skill.list",
        getOp: "skill.read",
        itemsOf: (result) => arrayField(result, ["items", "skills"]),
        kindOf: () => "skill",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["name", "id"]) ?? "skill";
            return {
                id: `${domain}/${id}`,
                label: stringField(record, ["name", "title"]) ?? id,
                description: stringField(record, ["description", "summary"]) ?? "",
                type: "item",
                kind: "skill",
                itemId: id,
                etag: stringField(record, ["etag", "revision"]),
            };
        },
    },
    memory: {
        domain: "memory",
        listOp: "memory.list",
        getOp: "memory.retrieve",
        itemsOf: (result) => arrayField(result, ["items"]),
        kindOf: (item) => stringField(asRecord(item), ["kind"]) ?? "unknown",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const reference = asRecord(record.reference);
            const id = stringField(reference, ["id"]) ?? "memory";
            return {
                id: `${domain}/${id}`,
                label:
                    stringField(record, ["summary", "abstract_line"]) ??
                    stringField(reference, ["id"]) ??
                    id,
                description: "",
                type: "item",
                kind: stringField(record, ["kind"]) ?? "unknown",
                itemId: id,
                etag: stringField(reference, ["revision"]),
            };
        },
    },
    document: {
        domain: "document",
        listOp: "document.list_doc_sources",
        getOp: "document.get_document",
        itemsOf: (result) => arrayField(result, ["items", "sources"]),
        kindOf: (item) => stringField(asRecord(item), ["source_id", "id"]) ?? "source",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["source_id", "document_id", "id"]) ?? "document";
            return {
                id: `${domain}/${id}`,
                label: stringField(record, ["title", "name", "path"]) ?? id,
                description: stringField(record, ["media_type", "kind"]) ?? "",
                type: "item",
                kind: stringField(record, ["source_id", "id"]) ?? "source",
                itemId: id,
                etag: stringField(record, ["etag", "revision"]),
            };
        },
    },
    kanban: {
        domain: "kanban",
        listOp: "kanban.board_list",
        getOp: "kanban.card_get",
        itemsOf: (result) => arrayField(result, ["boards", "items"]),
        kindOf: (item) => stringField(asRecord(item), ["id", "board_id"]) ?? "board",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["id", "board_id"]) ?? "board";
            return {
                id: `${domain}/${id}`,
                label: stringField(record, ["name", "title"]) ?? id,
                description: "",
                type: "item",
                kind: "board",
                itemId: id,
                etag: stringField(record, ["etag"]),
            };
        },
    },
};

/**
 * Group items by kind and build a stable tree. Group rows sort alphabetically
 * and carry their item count; item rows sort by label. Empty/absent input is an
 * empty tree, never an error.
 */
export function buildDomainTree(spec: DomainSpec, result: unknown): TreeNode[] {
    const items = spec.itemsOf(result);
    if (!Array.isArray(items) || items.length === 0) {
        return [];
    }
    const byKind = new Map<string, TreeNode[]>();
    for (const item of items) {
        const node = spec.toItem(item, spec.domain);
        const kind = node.kind || "unknown";
        const rows = byKind.get(kind) ?? [];
        rows.push(node);
        byKind.set(kind, rows);
    }
    const kinds = [...byKind.keys()].sort();
    const groups: TreeNode[] = kinds.map((kind) => ({
        id: `${spec.domain}/group/${kind}`,
        label: `${kind} (${byKind.get(kind)!.length})`,
        description: "",
        type: "group",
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

/** Children of a node: a group row shows its items, an item row has none. */
export function domainChildrenOf(nodes: TreeNode[], parentId: string | null): TreeNode[] {
    if (parentId === null) {
        return nodes.filter((node) => node.type === "group");
    }
    const group = nodes.find((node) => node.id === parentId);
    if (!group || group.type !== "group") {
        return [];
    }
    return nodes.filter((node) => node.type === "item" && node.kind === group.kind);
}

/** --- response-shape helpers (defensive: a malformed field is empty, never a throw) --- */

function asRecord(value: unknown): Record<string, unknown> {
    return value && typeof value === "object" && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : {};
}

function stringField(record: Record<string, unknown>, keys: string[]): string | undefined {
    for (const key of keys) {
        const value = record[key];
        if (typeof value === "string" && value.length > 0) return value;
    }
    return undefined;
}

function arrayField(result: unknown, keys: string[]): unknown[] | null {
    // The live `skill.list` handler answers a *bare* array (no wrapping key)
    // — a keyed read alone would render the skill tree empty with skills
    // present (F3).
    if (Array.isArray(result)) {
        return result;
    }
    const record = asRecord(result);
    for (const key of keys) {
        const value = record[key];
        if (Array.isArray(value)) return value;
    }
    return null;
}
