import * as vscode from "vscode";
import { spawn, type ChildProcess } from "node:child_process";

import { createClient, type CallResult, type ClientConfig } from "./client";
import { buildContextPreview } from "./contextPreview";
import { buildTree, childrenOf, type SearchPage, type TreeNode } from "./memoryTree";
import { applyDecision, reviewInput, reviewModel, type DiffEntry } from "./review";
import { panelHtml } from "./reviewPanel";
import { callReadonly } from "./readonly";
import { buildDomainTree, domainChildrenOf, DOMAIN_SPECS, type TreeNode as QueryTreeNode } from "./queryTree";
import { queryPanelHtml } from "./queryPanel";
import { crossSearch } from "./crossSearch";

/**
 * UKMA extension (Tier 3, CodeGraph-style).
 *
 * Publishes the `ukma` binary as an MCP stdio server to the editor:
 * `ukma --mcp --index-cwd <workspace root>`. VS Code spawns the process,
 * speaks MCP over its stdin/stdout, and exposes every UKMA tool to Copilot — no
 * hand-rolled JSON-RPC client in this extension.
 *
 * M9-S12 adds the memory surfaces on top: a tree of records, a context preview
 * that shows what an agent would actually be handed, and a review panel for
 * extraction proposals. Those go through the HTTP gateway (the same envelope as
 * every other client) because they need typed results, not tool calls.
 */

const PREVIEW_SCHEME = "ukma-memory-preview";

/**
 * Deterministic port for this workspace's embedded `ukma --mcp` HTTP surface.
 *
 * Byte-for-byte mirror of `ukma_mcp::port_for_workspace`: FNV-1a 32 over the
 * UTF-8 bytes of the same path string the CLI receives as `--index-cwd`
 * (offset 2166136261, prime 16777619), then `20000 + hash % 10000`.
 * `Math.imul` wraps the multiply mod 2^32 (signed) and `>>> 0` makes it
 * unsigned — bitwise-identical to Rust's `u32` `wrapping_mul`. Verified
 * against the Rust test vectors ("", "a") in Node and Python.
 */
function portForWorkspace(path: string): number {
    let hash = 2166136261;
    for (const byte of new TextEncoder().encode(path)) {
        hash = Math.imul(hash ^ byte, 16777619) >>> 0;
    }
    return 20000 + (hash % 10000);
}

/**
 * Canonicalise a workspace-root path string before hashing it for the port.
 *
 * The CLI hashes the raw bytes of the `--index-cwd` argument, so the client and
 * the server only agree on the port when both hash the *same string*. On
 * Windows that string is not stable: `uri.fsPath` can hand back `e:\memory\UKMA`
 * or `E:\memory\UKMA`, and a project `.vscode/mcp.json` may pass `.` or a
 * forward-slash variant. A casing or separator drift splits the derivation into
 * two ports — the server binds one, the client knocks on the other, and every
 * tree load fails with a TRANSPORT error.
 *
 * The canonical form folds the drive letter to lower case, converts backslashes
 * to forward slashes, and strips a trailing separator. A relative root (`.`) has
 * no drive letter and passes through untouched — both sides must agree on the
 * *same* string, and the CLI's own fallback is also `"."`.
 */
function canonicaliseWorkspaceRoot(p: string): string {
    let out = p.replace(/\\/g, "/");
    // Fold the drive letter: `E:/x` and `e:/x` are the same directory on
    // Windows, so they must hash to the same port.
    if (/^[A-Za-z]:\//.test(out)) {
        out = out[0].toLowerCase() + out.slice(1);
    }
    // A trailing separator is cosmetic; strip it (but keep a bare "/" root).
    out = out.replace(/\/+$/, "");
    return out.length > 0 ? out : "/";
}

/**
 * The workspace-root string the spawned CLI will hash for its port. It must
 * match the `--index-cwd` argument in `provideMcpServerDefinitions` exactly —
 * both go through `canonicaliseWorkspaceRoot` so casing/separator drift cannot
 * split the derivation. The CLI falls back to `"."` when `--index-cwd` is
 * absent, so we do the same when the window has no folder.
 */
function workspaceRootForPort(): string {
    const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    return root === undefined ? "." : canonicaliseWorkspaceRoot(root);
}

/**
 * The `--index-cwd` argument for the server definition. Canonicalised through
 * the same rule as the port derivation, so the string the CLI hashes and the
 * string the client hashed are byte-identical.
 */
function indexCwdArg(): string | undefined {
    const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    return root === undefined ? undefined : canonicaliseWorkspaceRoot(root);
}

/** The gateway configuration this window acts with. */
function clientConfig(): ClientConfig {
    const configuration = vscode.workspace.getConfiguration("ukma");
    // Plan A: default to the embedded HTTP surface of the spawned
    // `ukma --mcp` process (port derived from the workspace root), so no
    // separate `ukma-server` is required. An explicit non-empty `ukma.baseUrl`
    // still overrides (e.g. to reach a standalone `ukma-server` on :8080).
    const explicit = configuration.get<string>("baseUrl") ?? "";
    const baseUrl =
        explicit.length > 0
            ? explicit
            : `http://127.0.0.1:${portForWorkspace(workspaceRootForPort())}`;
    // Tenant-wide (superuser) memory read: an opt-in that widens the
    // per-session sandbox to tenant/project so a `None`-scoped reader (this
    // window) lists/searches every sandbox in the tenant. Gated on the
    // elevated `memory:tenant_admin` scope (MAPI-31) — a normal reader can
    // never widen its own view. Default off: the strict per-session view is
    // the safe default.
    const memoryTenantWide = configuration.get<boolean>("memoryTenantWide") ?? false;
    // The consolidated tree queries all six domains, so the default scope set
    // grants every domain's read scope (each list op is gated by it); an
    // explicit `ukma.scopes` still overrides.
    const scopes = [
        ...(
            configuration.get<string[]>("scopes") ?? [
                "memory:read",
                "namespace:read",
                "skill:read",
                "document:read",
                "kanban:read",
                "database:read",
                "database:connect",
                "database:query",
            ]
        ),
    ];
    if (memoryTenantWide && !scopes.includes("memory:tenant_admin")) {
        scopes.push("memory:tenant_admin");
    }
    return {
        baseUrl,
        tenantId: configuration.get<string>("tenantId") ?? "default",
        projectId: configuration.get<string>("projectId") ?? "default",
        principalId: process.env.UKMA_PRINCIPAL_ID ?? "vscode",
        scopes,
        memoryTenantWide,
    };
}

/** The six knowledge-asset domains the consolidated tree groups by. */
type DomainName = "memory" | "namespace" | "skill" | "document" | "kanban" | "database";

/** Sidebar order and labels of the domain rows. */
const DOMAIN_ROWS: ReadonlyArray<{ domain: DomainName; label: string }> = [
    { domain: "memory", label: "Memory" },
    { domain: "namespace", label: "Namespace" },
    { domain: "skill", label: "Skills" },
    { domain: "document", label: "Documents" },
    { domain: "kanban", label: "Kanban" },
    { domain: "database", label: "Databases" },
];

/**
 * One row of the consolidated tree: a domain group row, a memory row (the
 * memoryTree model) or an asset row of one of the four query domains (the
 * queryTree model). Keeping the two models separate avoids a lossy union —
 * each domain's children come from its own `childrenOf` helper.
 */
type AssetRow =
    | { kind: "domain"; domain: DomainName }
    | { kind: "memory"; node: TreeNode }
    | { kind: "asset"; domain: DomainName; node: QueryTreeNode };

/**
 * The single consolidated assets tree (one sidebar view instead of five).
 *
 * The six domains are top-level rows that lazy-load on first expand through
 * the `loader` wired in `activate`; each domain keeps its own node list and
 * error message, so one domain's failure never blanks the others. Item rows
 * carry the same commands the per-domain views had (`ukma.memory.openMemory`,
 * `ukma.<domain>.openItem`), and domain rows carry `ukmaDomain-<name>`
 * context values so the manifest's per-domain context menus still resolve.
 */
class AssetsTreeProvider implements vscode.TreeDataProvider<AssetRow> {
    private memoryNodes: TreeNode[] = [];
    private memoryError: string | null = null;
    private readonly domainNodes = new Map<string, QueryTreeNode[]>();
    private readonly domainErrors = new Map<string, string>();
    private readonly loaded = new Set<string>();
    private readonly loading = new Set<string>();
    private loader: ((domain: DomainName) => Promise<void>) | null = null;
    private readonly changed = new vscode.EventEmitter<AssetRow | undefined>();

    readonly onDidChangeTreeData = this.changed.event;

    /** Set the lazy loader invoked when a domain row is first expanded. */
    setLoader(loader: (domain: DomainName) => Promise<void>): void {
        this.loader = loader;
    }

    /** Replace the memory rows from a search page's built tree. */
    setMemoryNodes(nodes: TreeNode[]): void {
        this.memoryNodes = nodes;
        this.memoryError = null;
        this.loaded.add("memory");
        this.changed.fire(undefined);
    }

    /** Report a memory failure on the Memory row rather than blanking it. */
    setMemoryError(message: string): void {
        this.memoryNodes = [];
        this.memoryError = message;
        this.loaded.add("memory");
        this.changed.fire(undefined);
    }

    /** Replace one query domain's rows from its built tree. */
    setDomainNodes(domain: string, nodes: QueryTreeNode[]): void {
        this.domainNodes.set(domain, nodes);
        this.domainErrors.delete(domain);
        this.loaded.add(domain);
        this.changed.fire(undefined);
    }

    /** Report one domain's failure on its row only. */
    setDomainError(domain: string, message: string): void {
        this.domainNodes.set(domain, []);
        this.domainErrors.set(domain, message);
        this.loaded.add(domain);
        this.changed.fire(undefined);
    }

    /** Kick the lazy load for a domain once (guarded against re-entry). */
    private ensureLoaded(domain: DomainName): void {
        const state = this.loaded.has(domain) || this.loading.has(domain);
        if (state || !this.loader) {
            return;
        }
        this.loading.add(domain);
        this.loader(domain)
            .catch((error: unknown) => {
                const message = error instanceof Error ? error.message : String(error);
                if (domain === "memory") {
                    this.setMemoryError(message);
                } else {
                    this.setDomainError(domain, message);
                }
            })
            .finally(() => {
                this.loading.delete(domain);
                this.changed.fire(undefined);
            });
    }

    private countOf(domain: DomainName): number {
        if (domain === "memory") {
            return this.memoryNodes.filter((node) => node.type === "memory").length;
        }
        return (this.domainNodes.get(domain) ?? []).filter((node) => node.type === "item").length;
    }

    private errorOf(domain: DomainName): string | undefined {
        return domain === "memory" ? (this.memoryError ?? undefined) : this.domainErrors.get(domain);
    }

    getTreeItem(row: AssetRow): vscode.TreeItem {
        if (row.kind === "domain") {
            const label = DOMAIN_ROWS.find((entry) => entry.domain === row.domain)?.label ?? row.domain;
            const item = new vscode.TreeItem(label, vscode.TreeItemCollapsibleState.Collapsed);
            item.id = `domain/${row.domain}`;
            item.contextValue = `ukmaDomain-${row.domain}`;
            const error = this.errorOf(row.domain);
            if (this.loading.has(row.domain)) {
                item.description = "loading…";
            } else if (error) {
                item.description = error;
            } else if (this.loaded.has(row.domain)) {
                item.description = `${this.countOf(row.domain)} item(s)`;
            } else {
                item.description = "expand to load";
            }
            return item;
        }
        if (row.kind === "memory") {
            const node = row.node;
            const item = new vscode.TreeItem(
                node.label,
                node.type === "kind"
                    ? vscode.TreeItemCollapsibleState.Expanded
                    : vscode.TreeItemCollapsibleState.None,
            );
            item.id = node.id;
            item.description = node.description;
            item.contextValue = node.type;
            if (node.type === "memory") {
                item.command = {
                    command: "ukma.memory.openMemory",
                    title: "Open memory",
                    arguments: [node],
                };
                item.tooltip = `${node.kind} ${node.memoryId}\netag ${node.etag}`;
            }
            return item;
        }
        const node = row.node;
        const item = new vscode.TreeItem(
            node.label,
            node.type === "group"
                ? vscode.TreeItemCollapsibleState.Expanded
                : vscode.TreeItemCollapsibleState.None,
        );
        item.id = node.id;
        item.description = node.description;
        item.contextValue = node.type;
        if (node.type === "item") {
            item.command = {
                command: `ukma.${row.domain}.openItem`,
                title: "Open item",
                arguments: [node],
            };
        }
        return item;
    }

    getChildren(element?: AssetRow): AssetRow[] {
        if (element === undefined) {
            return DOMAIN_ROWS.map((entry) => ({ kind: "domain", domain: entry.domain }));
        }
        if (element.kind === "domain") {
            this.ensureLoaded(element.domain);
            if (element.domain === "memory") {
                if (this.memoryError) {
                    return [];
                }
                return childrenOf(this.memoryNodes, null).map((node) => ({ kind: "memory", node }));
            }
            if (this.domainErrors.has(element.domain)) {
                return [];
            }
            return domainChildrenOf(this.domainNodes.get(element.domain) ?? [], null).map((node) => ({
                kind: "asset" as const,
                domain: element.domain,
                node,
            }));
        }
        if (element.kind === "memory") {
            if (element.node.type !== "kind") {
                return [];
            }
            return childrenOf(this.memoryNodes, element.node.id).map((node) => ({
                kind: "memory" as const,
                node,
            }));
        }
        if (element.node.type !== "group") {
            return [];
        }
        return domainChildrenOf(this.domainNodes.get(element.domain) ?? [], element.node.id).map(
            (node) => ({ kind: "asset" as const, domain: element.domain, node }),
        );
    }
}

export function activate(context: vscode.ExtensionContext): void {
    const output = vscode.window.createOutputChannel("UKMA");
    context.subscriptions.push(output);

    const status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
    context.subscriptions.push(status);
    status.text = "$(check) UKMA";
    status.tooltip = "UKMA code-intelligence MCP server (stdio)";
    status.show();

    const binary = (): string => {
        const setting =
            vscode.workspace.getConfiguration("ukma").get<string>("serverPath") ?? "";
        return setting.length > 0 ? setting : "ukma";
    };

    // Firing the event asks the editor to re-provide the server definitions,
    // which restarts the child with a fresh index of the workspace.
    const changed = new vscode.EventEmitter<void>();
    context.subscriptions.push(changed);

    // Auto-follow: the CLI's `--watch` re-indexes the tree on change and
    // hot-swaps the snapshot into the live session, so the index tracks the
    // workspace without a restart. Opt-out via `ukma.autoFollow`.
    const autoFollow = (): boolean =>
        vscode.workspace.getConfiguration("ukma").get<boolean>("autoFollow") ?? true;

    const provider = vscode.lm.registerMcpServerDefinitionProvider("ukma", {
        onDidChangeMcpServerDefinitions: changed.event,
        provideMcpServerDefinitions: (_token: vscode.CancellationToken) => {
            // Canonicalised through the same rule as the port derivation, so
            // the string the CLI hashes and the string the client hashed are
            // byte-identical (a casing drift splits the port in two).
            const root = indexCwdArg();
            const args: string[] = ["--mcp"];
            if (root !== undefined) {
                args.push("--index-cwd", root);
            }
            if (autoFollow()) {
                args.push("--watch");
            }
            return [new vscode.McpStdioServerDefinition("UKMA", binary(), args, undefined, "1.3.0")];
        },
    });
    context.subscriptions.push(provider);

    // -- owning the gateway's lifecycle -------------------------------------
    // The tree surfaces read the embedded HTTP gateway, but VS Code only
    // spawns the stdio MCP server lazily (when chat uses it) — and until
    // something spawns `ukma --mcp`, nothing listens on the derived port and
    // every fetch fails with TRANSPORT "fetch failed". The extension
    // therefore spawns the server itself on activation (`ukma.autoStart`, on
    // by default) and owns it for the window's lifetime. When chat later
    // spawns its own instance it degrades to stdio-only (the port is already
    // bound by this one) — both processes stay honest: this one serves the
    // HTTP surfaces, that one serves the chat tools.
    let serverChild: ChildProcess | null = null;

    const startServer = (): void => {
        const root = indexCwdArg();
        if (root === undefined) {
            output.appendLine("No workspace folder; UKMA gateway not started.");
            return;
        }
        // stdin MUST stay a live pipe: the CLI's stdio session exits on EOF,
        // so an `"ignore"`/closed stdin would kill the gateway the moment it
        // started (the process the tree reads through). We never write to it;
        // we only keep it open, and kill the child on dispose.
        const args = ["--mcp", "--index-cwd", root];
        if (autoFollow()) {
            args.push("--watch");
        }
        const child = spawn(binary(), args, {
            stdio: ["pipe", "ignore", "pipe"],
        });
        serverChild = child;
        // The CLI logs its HTTP-surface state (bound port, or the
        // degrade-to-stdio-only reason) to stderr; keep it in the channel.
        child.stderr?.on("data", (chunk: Buffer) =>
            output.appendLine(chunk.toString().trimEnd()),
        );
        child.on("error", (error: Error) => {
            output.appendLine(`UKMA server failed to start: ${error.message}`);
            serverChild = null;
        });
        child.on("exit", (code: number | null) => {
            output.appendLine(`UKMA server exited (code ${code ?? "null"}).`);
            serverChild = null;
        });
        output.appendLine(
            `Starting UKMA gateway: ${binary()} --mcp --index-cwd ${root} (port ${portForWorkspace(root)}).`,
        );
    };

    const stopServer = (): void => {
        if (serverChild) {
            // Close the stdin pipe first, then kill: the CLI exits on stdin
            // EOF, so either order ends the child — closing first is the
            // graceful path, the kill is the guarantee.
            serverChild.stdin?.end();
            serverChild.kill();
            serverChild = null;
        }
    };

    // Killed with the window so the child never outlives the extension host.
    context.subscriptions.push({ dispose: stopServer });

    if (vscode.workspace.getConfiguration("ukma").get<boolean>("autoStart") ?? true) {
        startServer();
    }

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.indexWorkspace", () => {
            output.appendLine("Restarting the UKMA server with a fresh index...");
            // Restart the owned gateway too — the tree reads through it, and
            // it is the process whose index must be refreshed.
            stopServer();
            startServer();
            // Firing the event asks the editor to re-provide the server
            // definitions, restarting the chat's stdio instance as well.
            changed.fire();
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.showStatus", () => {
            output.show();
        }),
    );

    // A workspace-folder change re-points the index: the port derivation and
    // the `--index-cwd` arg both come from `workspaceFolders[0]`, so the
    // owned child must be restarted against the new root (the in-process
    // watch loop follows file changes, not root changes).
    context.subscriptions.push(
        vscode.workspace.onDidChangeWorkspaceFolders(() => {
            if (!(vscode.workspace.getConfiguration("ukma").get<boolean>("autoStart") ?? true)) {
                return;
            }
            output.appendLine("Workspace folders changed; restarting the UKMA gateway...");
            stopServer();
            startServer();
            changed.fire();
        }),
    );

    // -- consolidated assets tree (one view for all six domains) ----------

    const assets = new AssetsTreeProvider();
    const treeView = vscode.window.createTreeView("ukmaAssets", {
        treeDataProvider: assets,
        showCollapseAll: true,
    });
    context.subscriptions.push(treeView);

    const previews = new Map<string, string>();
    context.subscriptions.push(
        vscode.workspace.registerTextDocumentContentProvider(PREVIEW_SCHEME, {
            provideTextDocumentContent: (uri: vscode.Uri) => previews.get(uri.path) ?? "",
        }),
    );

    /** The gateway client, rebuilt per call so a settings change takes effect. */
    const client = () => createClient(clientConfig());

    let lastPage: SearchPage | null = null;

    const clampLimit = (limit: number): number => Math.max(1, Math.min(200, limit));

    const showPage = (
        source: string,
        label: string,
        result: CallResult<SearchPage>,
    ): void => {
        if (!result.ok) {
            assets.setMemoryError(`${result.error?.code}: ${result.error?.message}`);
            output.appendLine(
                `${source} failed: ${result.error?.code} ${result.error?.message}`,
            );
            status.text = "$(warning) UKMA";
            return;
        }
        lastPage = result.data;
        assets.setMemoryNodes(buildTree(result.data));
        status.text = "$(check) UKMA";
        output.appendLine(
            `${source} ${label}: ${result.data?.items?.length ?? 0} record(s)`,
        );
    };

    const search = async (query: string): Promise<void> => {
        const configuration = vscode.workspace.getConfiguration("ukma");
        const limit = clampLimit(configuration.get<number>("searchLimit") ?? 25);
        // Tenant-wide (superuser) memory read: opt-in, gated on
        // `memory:tenant_admin` (added by `clientConfig`); widens the
        // per-session sandbox to tenant/project (MAPI-31). Default off.
        const tenantWide = configuration.get<boolean>("memoryTenantWide") ?? false;
        if (query.trim().length === 0) {
            // `memory.search` requires a non-empty query; listing the live
            // records is `memory.list` (cursor-paged). Both pages share the
            // `items` shape the tree reads, so the same `SearchPage` applies.
            const result = await client().call<SearchPage>("memory.list", {
                kinds: [],
                page: { limit, cursor: null },
                tenant_wide: tenantWide,
            });
            showPage("memory.list", "(list)", result);
            return;
        }
        const result = await client().call<SearchPage>("memory.search", {
            query: {
                query,
                kinds: [],
                max_results: limit,
                detail: "summary",
                max_tokens: 20000,
                plan: false,
                tenant_wide: tenantWide,
            },
        });
        showPage("memory.search", `"${query}"`, result);
    };

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.memory.refresh", async () => {
            const input = await vscode.window.showInputBox({
                prompt: "Search memory",
                placeHolder: "leave empty to list the live records",
            });
            if (input === undefined) {
                return;
            }
            await search(input);
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.memory.search", async () => {
            const input = await vscode.window.showInputBox({ prompt: "Search memory" });
            if (input === undefined) {
                return;
            }
            await search(input);
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.memory.openMemory", async (node: TreeNode) => {
            if (!node?.memoryId) {
                return;
            }
            const result = await client().call<Record<string, unknown>>("memory.retrieve", {
                memory: { id: node.memoryId, kind: node.kind, revision: node.etag },
                detail: "full",
                max_tokens: 20000,
            });
            if (!result.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${result.error?.code} ${result.error?.message}`,
                );
                return;
            }
            const view = result.data ?? {};
            const facts = Array.isArray(view.key_facts)
                ? (view.key_facts as string[]).map((fact) => `- ${fact}`)
                : ["(none)"];
            const document = await vscode.workspace.openTextDocument({
                language: "markdown",
                content: [
                    `# ${String(view.summary ?? node.memoryId)}`,
                    "",
                    `- id: \`${node.memoryId}\``,
                    `- kind: \`${node.kind}\``,
                    `- etag: \`${node.etag ?? ""}\``,
                    `- trust: ${String(view.trust ?? "—")}`,
                    `- state: ${String(view.state ?? "—")}`,
                    "",
                    "## Content",
                    "",
                    String(view.content ?? "(body withheld)"),
                    "",
                    "## Key facts",
                    "",
                    ...facts,
                ].join("\n"),
            });
            await vscode.window.showTextDocument(document, { preview: true });
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.memory.previewContext", async () => {
            const preview = buildContextPreview(lastPage, 8000, 10);
            const path = `/${Date.now().toString(36)}.md`;
            previews.set(
                path,
                [
                    "# Memory context preview",
                    "",
                    `Approximate tokens: **${preview.tokens}**`,
                    preview.omitted.length
                        ? `Dropped for budget: ${preview.omitted.map((id) => `\`${id}\``).join(", ")}`
                        : "Nothing was dropped for budget.",
                    "",
                    preview.text || "_No records._",
                ].join("\n"),
            );
            const document = await vscode.workspace.openTextDocument(
                vscode.Uri.parse(`${PREVIEW_SCHEME}:${path}`),
            );
            await vscode.window.showTextDocument(document, { preview: true });
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.memory.reviewExtraction", async () => {
            const extractionId = await vscode.window.showInputBox({
                prompt: "Extraction id to review",
            });
            if (!extractionId) {
                return;
            }
            const configuration = clientConfig();
            const canReview =
                configuration.scopes.includes("memory:review") &&
                configuration.scopes.includes("memory:read");
            const diff = await client().call<{ entries: DiffEntry[] }>("memory.diff", {
                extraction_id: extractionId,
            });
            if (!diff.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${diff.error?.code} ${diff.error?.message}`,
                );
                return;
            }
            let entries: DiffEntry[] = reviewModel(diff.data ?? { entries: [] }).proposals;

            const panel = vscode.window.createWebviewPanel(
                "ukmaMemoryReview",
                `UKMA review ${extractionId}`,
                vscode.ViewColumn.Active,
                { enableScripts: true, retainContextWhenHidden: true },
            );
            const render = (): void => {
                panel.webview.html = panelHtml(reviewModel({ entries }), extractionId, canReview);
            };
            render();

            panel.webview.onDidReceiveMessage(async (message: unknown) => {
                const payload = message as {
                    type?: string;
                    proposalId?: string;
                    accept?: boolean;
                };
                if (payload?.type !== "decide" || !payload.proposalId) {
                    return;
                }
                const accept = payload.accept === true;
                const result = await client().call(
                    "memory.review_extraction",
                    reviewInput(extractionId, { proposalId: payload.proposalId, accept }),
                    {
                        idempotencyKey: `vscode-review-${extractionId}-${payload.proposalId}-${accept}`,
                    },
                );
                if (!result.ok) {
                    vscode.window.showWarningMessage(
                        `UKMA: ${result.error?.code} ${result.error?.message}`,
                    );
                    return;
                }
                entries = applyDecision(entries, payload.proposalId, accept);
                render();
                output.appendLine(
                    `review ${extractionId}: ${payload.proposalId} ${
                        accept ? "accepted" : "rejected"
                    }`,
                );
            });
        }),
    );

    // -- read-only knowledge-asset query surfaces (readonly-query-plan) -----

    // The gateway client for the query surfaces: read-only scopes by default,
    // and a banner rather than a silent blank when a domain has no read scope.
    const queryClient = () => createClient(clientConfig());

    /**
     * Load one domain's rows into the consolidated tree. Memory goes through
     * the search path (empty query = `memory.list`, which honours the opt-in
     * `tenant_wide` flag — only `memory.list` carries that field); the other
     * four domains load through their allow-listed list op.
     */
    const loadDomain = async (domain: DomainName): Promise<void> => {
        if (domain === "memory") {
            await search("");
            return;
        }
        const spec = DOMAIN_SPECS[domain];
        // The list input is schema-pinned per spec: a bare `{}` is refused
        // with INVALID_SCHEMA by the schema-gated ops (`namespace.glob`
        // requires `pattern`; `document.list_doc_sources` requires
        // `page.limit`).
        const result = await callReadonly<unknown>(queryClient(), spec.listOp, spec.listInput());
        if (!result.ok) {
            assets.setDomainError(domain, `${result.error?.code}: ${result.error?.message}`);
            output.appendLine(`${domain}.${spec.listOp} failed: ${result.error?.code} ${result.error?.message}`);
            return;
        }
        assets.setDomainNodes(domain, buildDomainTree(spec, result.data));
        output.appendLine(`${domain}.${spec.listOp}: ${result.data ? "ok" : "empty"}`);
    };

    // The lazy loader the tree calls when a domain row is first expanded.
    assets.setLoader(loadDomain);

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.assets.refreshAll", async () => {
            await Promise.all(DOMAIN_ROWS.map((entry) => loadDomain(entry.domain)));
        }),
    );

    /** Register one domain's refresh/open commands (the rows live in the
     *  consolidated tree; the manifest's context menus target them through
     *  the `ukmaDomain-<name>` context values). */
    const registerDomain = (domain: string): void => {
        context.subscriptions.push(
            vscode.commands.registerCommand(`ukma.${domain}.refresh`, async () => {
                await loadDomain(domain as DomainName);
            }),
        );

        context.subscriptions.push(
            vscode.commands.registerCommand(`ukma.${domain}.openItem`, async (node: QueryTreeNode) => {
                if (!node?.itemId) {
                    return;
                }
                const spec = DOMAIN_SPECS[domain];
                if (!spec.toGetInput) {
                    vscode.window.showWarningMessage(
                        `UKMA: ${domain} exposes no open-item op in the consolidated tree`,
                    );
                    return;
                }
                // The get input is schema-pinned per spec (`namespace.read`
                // takes `uris`; `skill.read` takes `skill_ref`; …) — a
                // catch-all `{id, uri, name}` blob matches none of them.
                const result = await callReadonly<unknown>(
                    queryClient(),
                    spec.getOp,
                    spec.toGetInput(node.itemId ?? ""),
                );
                if (!result.ok) {
                    vscode.window.showWarningMessage(
                        `UKMA: ${result.error?.code} ${result.error?.message}`,
                    );
                    return;
                }
                const model = {
                    domain,
                    itemId: node.itemId,
                    label: node.label,
                    content: JSON.stringify(result.data ?? {}, null, 2),
                    meta: node.kind,
                };
                const panel = vscode.window.createWebviewPanel(
                    `ukma.${domain}.preview`,
                    `UKMA ${domain}: ${node.label}`,
                    vscode.ViewColumn.Active,
                    { retainContextWhenHidden: true },
                );
                panel.webview.html = queryPanelHtml(model);
            }),
        );
    };

    registerDomain("namespace");
    registerDomain("skill");
    registerDomain("document");
    registerDomain("kanban");
    registerDomain("database");

    // -- the full database surface (read-only lifted 2026-12-26) -----------
    // The six Database Intelligence operations (DBAPI-01..06). The gateway's
    // scope validation and authorization are the security boundary; the guard
    // only mints the deterministic idempotency key the mutating ops require
    // (so a repeated command is a replay, never a duplicate registration).
    // `database.connect`/`disconnect` are idempotency-required: the guard's
    // key is a pure function of (operation, input), so re-running the same
    // connect is a replay of the stored result.

    /** Render one connection's profile in the query panel. */
    const showConnectionProfile = async (connectionId: string, refresh: boolean): Promise<void> => {
        const result = await callReadonly<Record<string, unknown>>(
            queryClient(),
            "database.profile",
            { connection_id: connectionId, refresh },
        );
        if (!result.ok) {
            vscode.window.showWarningMessage(
                `UKMA: ${result.error?.code} ${result.error?.message}`,
            );
            return;
        }
        const panel = vscode.window.createWebviewPanel(
            "ukma.database.preview",
            `UKMA database: ${connectionId}`,
            vscode.ViewColumn.Active,
            { retainContextWhenHidden: true },
        );
        panel.webview.html = queryPanelHtml({
            domain: "database",
            itemId: connectionId,
            label: connectionId,
            content: JSON.stringify(result.data ?? {}, null, 2),
            meta: refresh ? "profile (rebuilt)" : "profile",
        });
    };

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.database.refreshProfile", async () => {
            const connectionId = await vscode.window.showInputBox({
                prompt: "Connection id whose profile to rebuild",
            });
            if (!connectionId) {
                return;
            }
            await showConnectionProfile(connectionId, true);
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.database.connect", async () => {
            const engine = await vscode.window.showInputBox({
                prompt: "Engine (sqlite / postgres / mysql)",
                placeHolder: "sqlite",
            });
            if (!engine) {
                return;
            }
            const endpoint = await vscode.window.showInputBox({
                prompt: "Endpoint (a SQLite file path or :memory: / host:port)",
            });
            if (!endpoint) {
                return;
            }
            const connectionId = await vscode.window.showInputBox({
                prompt: "Connection id (empty derives one from engine + endpoint)",
            });
            const database = await vscode.window.showInputBox({
                prompt: "Database / schema name (empty when unused)",
            });
            // The credential never travels through a wire field the extension
            // owns beyond the request itself; when the deployment needs one it
            // goes through the CLI (`ukma db-setup`) or the wire's `credential`
            // field — the extension's connect carries no credential field.
            const result = await callReadonly<Record<string, unknown>>(
                queryClient(),
                "database.connect",
                {
                    connection_id: connectionId && connectionId.length > 0 ? connectionId : undefined,
                    engine,
                    endpoint,
                    database: database ?? "",
                },
            );
            if (!result.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${result.error?.code} ${result.error?.message}`,
                );
                return;
            }
            output.appendLine(
                `database.connect ${connectionId ?? "(derived)"}: ${JSON.stringify(result.data ?? {})}`,
            );
            await loadDomain("database");
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.database.disconnect", async () => {
            const connectionId = await vscode.window.showInputBox({
                prompt: "Connection id to remove",
            });
            if (!connectionId) {
                return;
            }
            const result = await callReadonly<Record<string, unknown>>(
                queryClient(),
                "database.disconnect",
                { connection_id: connectionId },
            );
            if (!result.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${result.error?.code} ${result.error?.message}`,
                );
                return;
            }
            output.appendLine(`database.disconnect ${connectionId}: ok`);
            await loadDomain("database");
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.database.query", async () => {
            const connectionId = await vscode.window.showInputBox({
                prompt: "Connection id (must have a built profile)",
            });
            if (!connectionId) {
                return;
            }
            const question = await vscode.window.showInputBox({
                prompt: "Question or SQL (planned against the connection's profile)",
            });
            if (!question) {
                return;
            }
            const result = await callReadonly<Record<string, unknown>>(
                queryClient(),
                "database.query",
                { connection_id: connectionId, query: question },
            );
            if (!result.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${result.error?.code} ${result.error?.message}`,
                );
                return;
            }
            const panel = vscode.window.createWebviewPanel(
                "ukma.database.query",
                `UKMA query: ${connectionId}`,
                vscode.ViewColumn.Active,
                { retainContextWhenHidden: true },
            );
            panel.webview.html = queryPanelHtml({
                domain: "database",
                itemId: connectionId,
                label: `${connectionId} — query result`,
                content: JSON.stringify(result.data ?? {}, null, 2),
                meta: "query execution (plan + rows)",
            });
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.database.generate", async () => {
            const connectionId = await vscode.window.showInputBox({
                prompt: "Connection id (must have a built profile)",
            });
            if (!connectionId) {
                return;
            }
            const question = await vscode.window.showInputBox({
                prompt: "Question to answer from the database",
            });
            if (!question) {
                return;
            }
            const result = await callReadonly<Record<string, unknown>>(
                queryClient(),
                "database.generate",
                { connection_id: connectionId, query: question },
            );
            if (!result.ok) {
                vscode.window.showWarningMessage(
                    `UKMA: ${result.error?.code} ${result.error?.message}`,
                );
                return;
            }
            const panel = vscode.window.createWebviewPanel(
                "ukma.database.generate",
                `UKMA generated: ${connectionId}`,
                vscode.ViewColumn.Active,
                { retainContextWhenHidden: true },
            );
            panel.webview.html = queryPanelHtml({
                domain: "database",
                itemId: connectionId,
                label: `${connectionId} — generated content`,
                content: JSON.stringify(result.data ?? {}, null, 2),
                meta: "grounded content (generator + evidence)",
            });
        }),
    );

    // The cross-domain read search: one box, six domains, aggregated.
    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.querySearch", async () => {
            const input = await vscode.window.showInputBox({
                prompt: "Search all knowledge assets (read-only)",
                placeHolder: "query across memory, document, namespace, skill, kanban, database",
            });
            if (input === undefined) {
                return;
            }
            const configuration = clientConfig();
        const result = await crossSearch(queryClient(), {
            query: input,
            tenantId: configuration.tenantId,
            projectId: configuration.projectId,
            memoryTenantWide: configuration.memoryTenantWide,
        });
            if (result.domains.length === 0) {
                vscode.window.showInformationMessage("UKMA: empty query, nothing to search.");
                return;
            }
            const lines = result.domains.map((domain) => {
                const count = domain.ok ? `${domain.items.length} item(s)` : `${domain.error?.code}`;
                return `- ${domain.domain}: ${count}`;
            });
            const failed = result.domains.filter((domain) => !domain.ok).length;
            const summary = `UKMA query "${input}": ${result.domains.length - failed}/${result.domains.length} domains answered`;
            output.appendLine(summary);
            output.appendLine(lines.join("\n"));
            vscode.window.showInformationMessage(summary);
        }),
    );

    output.appendLine(
        "UKMA extension active: the extension owns the `ukma --mcp --index-cwd <workspace>` process; the editor spawns a second stdio-only instance for chat.",
    );
}

export function deactivate(): void {
    // The owned gateway child is killed by the `context.subscriptions`
    // disposable registered in `activate`; nothing else to dispose here.
}
