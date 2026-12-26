/**
 * The domain-parameterised tree model (readonly-query-plan, Phase 2).
 *
 * One template, six domains. A `DomainSpec` says which list op builds the tree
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
 * The page size the asset list/get calls use: mirrors the sibling surface
 * (web-studio's `ASSET_PAGE_SIZE`).
 */
export const PAGE_LIMIT = 50;

/**
 * A domain's read-only mapping. `listOp` and `getOp` are allow-listed ids;
 * `listInput`/`toGetInput` build the input the *published request schema*
 * demands (a `{}` is refused with INVALID_SCHEMA by the schema-gated ops);
 * `toItem` maps one item of the list response to a `TreeNode`.
 */
export interface DomainSpec {
    /** Domain name, used for node-id prefixes. */
    domain: string;
    /** The list op that builds the tree (`memory.list`, `skill.list`, ...). */
    listOp: string;
    /** The op that opens one item (`memory.retrieve`, `skill.read`, ...). */
    getOp: string;
    /**
     * The list-op input the published request schema requires. `namespace.glob`
     * requires `pattern`; `document.list_doc_sources` requires `page.limit`.
     */
    listInput(): Record<string, unknown>;
    /**
     * The get-op input for one item (schema-pinned per domain). Absent when
     * the consolidated tree exposes no open-item command for the domain —
     * the command then refuses by name instead of minting a broken wire
     * shape.
     */
    toGetInput?(itemId: string): Record<string, unknown>;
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

/** The six knowledge-asset domain specs. */
export const DOMAIN_SPECS: Record<string, DomainSpec> = {
    namespace: {
        domain: "namespace",
        listOp: "namespace.glob",
        getOp: "namespace.read",
        // `namespace.glob` requires `pattern` (a `{}` is refused with
        // INVALID_SCHEMA); `*` matches any run of characters, so it lists
        // the whole own-scope tree.
        listInput: () => ({ pattern: "*" }),
        // The glob's `matches` are already `ukma://` URIs (matched against
        // `resource.path`), so the read takes them as-is.
        toGetInput: (itemId) => ({ uris: [itemId] }),
        itemsOf: (result) => arrayField(result, ["matches", "items", "entries"]),
        kindOf: (item) => namespaceKind(item),
        // The published `NamespaceGlobResult` is `{count, matches: string[]}`
        // — plain `ukma://` path strings, not objects. The path is both the
        // id and the label (its last segment); the group is the path's
        // domain segment.
        toItem: (item, domain) => {
            const path =
                typeof item === "string" && item.length > 0
                    ? item
                    : (stringField(asRecord(item), ["path", "uri", "id"]) ?? "entry");
            const segments = path.split("/").filter((part) => part.length > 0);
            return {
                id: `${domain}/${path}`,
                label: segments.length > 0 ? segments[segments.length - 1] : path,
                description: path,
                type: "item",
                kind: segments.length > 3 ? segments[3] : "node",
                itemId: path,
            };
        },
    },
    skill: {
        domain: "skill",
        listOp: "skill.list",
        getOp: "skill.read",
        listInput: () => ({}),
        // The live `skill.read` handler decodes `SkillReadRequest { skill_id }`
        // (ukma-mcp handlers/skill.rs) — the published wire schema's
        // `skill_ref` is preliminary and does not match the live decode, so
        // `skill_id` is the shape the gateway actually accepts (the same
        // divergence as `skill.create`: schema `{name, body}` vs live
        // `{skill_id, name, content}`).
        toGetInput: (itemId) => ({ skill_id: itemId }),
        itemsOf: (result) => arrayField(result, ["skills", "items"]),
        kindOf: () => "skill",
        // The published `SkillListResult` is `{count, skills: string[]}` —
        // plain skill-reference strings; the live handler has also been
        // observed answering object rows. Both shapes map to the reference.
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id =
                typeof item === "string" && item.length > 0
                    ? item
                    : (stringField(record, ["name", "skill_id", "id"]) ?? "skill");
            return {
                id: `${domain}/${id}`,
                label: id,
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
        // Schema-valid `memory.list` input. The consolidated tree
        // special-cases memory through the search path (which additionally
        // honours `tenant_wide`), so this keeps the spec honest for a direct
        // use. No `toGetInput`: the tree registers no `ukma.memory.openItem`
        // (memory opens through `ukma.memory.openMemory`).
        listInput: () => ({ kinds: [], page: { cursor: null, limit: 25 } }),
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
        // Mirrors the sibling surface (web-studio's `docListInput` /
        // `openDocument`): `ListDocSources` requires `page` (whose `limit`
        // is required); `GetDocument` requires `document_id` +
        // `include_blocks` + `page`.
        listInput: () => ({ page: { cursor: null, limit: PAGE_LIMIT } }),
        toGetInput: (itemId) => ({
            document_id: itemId,
            include_blocks: true,
            page: { cursor: null, limit: PAGE_LIMIT },
        }),
        itemsOf: (result) => arrayField(result, ["items", "sources"]),
        // The published `DocSourceSummary` has no title/name: the label is
        // the `source_uri`'s last segment (or the `document_id`), and the
        // group is the `media_type`.
        kindOf: (item) => stringField(asRecord(item), ["media_type"]) ?? "source",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["document_id", "source_id", "id"]) ?? "document";
            const sourceUri = stringField(record, ["source_uri"]);
            return {
                id: `${domain}/${id}`,
                label: sourceUri ? basenameOf(sourceUri) : id,
                description: stringField(record, ["media_type"]) ?? "",
                type: "item",
                kind: stringField(record, ["media_type"]) ?? "source",
                itemId: id,
                etag: stringField(record, ["etag", "revision"]),
            };
        },
    },
    kanban: {
        domain: "kanban",
        listOp: "kanban.board_list",
        getOp: "kanban.card_get",
        listInput: () => ({}),
        toGetInput: (itemId) => {
            // A card row's id is `<board_id>/<card_id>`; `card_get` takes the
            // two halves separately (both required).
            const separator = itemId.indexOf("/");
            return {
                board_id: separator > 0 ? itemId.slice(0, separator) : itemId,
                card_id: separator > 0 ? itemId.slice(separator + 1) : "",
            };
        },
        // `board_list` answers `{boards: [{board_id, cards: [...] }]}`; the
        // tree flattens each board into its card rows (grouped per board),
        // because `card_get` — the read op — needs a card, not a board.
        itemsOf: (result) => {
            const boards = arrayField(result, ["boards", "items"]) ?? [];
            const cards: unknown[] = [];
            for (const board of boards) {
                const boardRecord = asRecord(board);
                const boardId = stringField(boardRecord, ["board_id", "id"]) ?? "board";
                const cardList = boardRecord.cards;
                for (const card of Array.isArray(cardList) ? cardList : []) {
                    cards.push({ ...asRecord(card), board_id: boardId });
                }
            }
            return cards;
        },
        kindOf: (item) => stringField(asRecord(item), ["board_id"]) ?? "board",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const boardId = stringField(record, ["board_id"]) ?? "board";
            const cardId = stringField(record, ["card_id", "id"]) ?? "card";
            return {
                id: `${domain}/${boardId}/${cardId}`,
                label: stringField(record, ["title"]) ?? cardId,
                description: [
                    stringField(record, ["status"]),
                    stringField(record, ["owner"]),
                ]
                    .filter((part) => part !== undefined)
                    .join(" · "),
                type: "item",
                kind: boardId,
                itemId: `${boardId}/${cardId}`,
            };
        },
    },
    database: {
        domain: "database",
        listOp: "database.connections",
        getOp: "database.profile",
        // `DatabaseConnections` takes an optional `include_profiles`; `{}` is
        // schema-valid (the guard's own input for the list).
        listInput: () => ({ include_profiles: false }),
        // `DatabaseProfileQuery` requires `connection_id`; `refresh` is
        // optional and the tree opens the *cached* profile — a rebuild is a
        // deliberate act (the `ukma.database.refreshProfile` command), not a
        // tree-open side effect.
        toGetInput: (itemId) => ({ connection_id: itemId, refresh: false }),
        itemsOf: (result) => arrayField(result, ["connections", "items"]),
        // Group by engine: the engine is the kind a connection is typed by.
        kindOf: (item) => stringField(asRecord(item), ["engine"]) ?? "unknown",
        toItem: (item, domain) => {
            const record = asRecord(item);
            const id = stringField(record, ["connection_id", "id"]) ?? "connection";
            const probe = stringField(record, ["last_probe"]);
            return {
                id: `${domain}/${id}`,
                label: id,
                description: [
                    stringField(record, ["endpoint"]),
                    stringField(record, ["database"]),
                    probe ? `probe: ${probe}` : undefined,
                ]
                    .filter((part) => part !== undefined && part.length > 0)
                    .join(" · "),
                type: "item",
                kind: stringField(record, ["engine"]) ?? "unknown",
                itemId: id,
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

/**
 * The group a namespace path falls in: the `ukma://t/p/<domain>/…` domain
 * segment (memory / session / skill / rule / document / live), or `node`
 * when the path is too short to carry one.
 */
function namespaceKind(item: unknown): string {
    const path =
        typeof item === "string" ? item : stringField(asRecord(item), ["path", "uri"]);
    if (!path) {
        return "node";
    }
    const segments = path.split("/").filter((part) => part.length > 0);
    return segments.length > 3 ? segments[3] : "node";
}

/** The last path segment of a URI-like string (`…/runbook.md` → `runbook.md`), or the string itself. */
function basenameOf(value: string): string {
    const segments = value.split("/").filter((part) => part.length > 0);
    return segments.length > 0 ? segments[segments.length - 1] : value;
}
