import * as vscode from "vscode";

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
 * The workspace-root string the spawned CLI will hash for its port. It must
 * match the `--index-cwd` argument in `provideMcpServerDefinitions` exactly;
 * the CLI falls back to `"."` when `--index-cwd` is absent, so we do the same
 * when the window has no folder.
 */
function workspaceRootForPort(): string {
    return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ?? ".";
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
    const scopes = [...(configuration.get<string[]>("scopes") ?? ["memory:read"])];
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

/** The memory tree. */
class MemoryTreeProvider implements vscode.TreeDataProvider<TreeNode> {
    private nodes: TreeNode[] = [];
    private lastError: string | null = null;
    private readonly changed = new vscode.EventEmitter<TreeNode | undefined>();

    readonly onDidChangeTreeData = this.changed.event;

    /** Replace the tree from a search page. */
    setPage(page: SearchPage | null): void {
        this.nodes = buildTree(page);
        this.lastError = null;
        this.changed.fire(undefined);
    }

    /** Report a failure as a message rather than an empty tree. */
    setError(message: string): void {
        this.nodes = [];
        this.lastError = message;
        this.changed.fire(undefined);
    }

    /** The message the view shows when it has nothing to offer. */
    get errorMessage(): string | undefined {
        return this.lastError ?? undefined;
    }

    getTreeItem(node: TreeNode): vscode.TreeItem {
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

    getChildren(node?: TreeNode): TreeNode[] {
        if (this.lastError) {
            return [];
        }
        return childrenOf(this.nodes, node ? node.id : null);
    }
}

/**
 * A domain tree backed by one allow-listed read op (readonly-query-plan, T5.1).
 * The model comes from `buildDomainTree`; the provider only feeds it the tree
 * shape VS Code wants and opens items through the read-only guard.
 */
class DomainTreeProvider implements vscode.TreeDataProvider<QueryTreeNode> {
    private nodes: QueryTreeNode[] = [];
    private lastError: string | null = null;
    private readonly changed = new vscode.EventEmitter<QueryTreeNode | undefined>();
    readonly onDidChangeTreeData = this.changed.event;

    constructor(private readonly domain: string) {}

    setPage(result: unknown): void {
        const spec = DOMAIN_SPECS[this.domain];
        this.nodes = buildDomainTree(spec, result);
        this.lastError = null;
        this.changed.fire(undefined);
    }

    setError(message: string): void {
        this.nodes = [];
        this.lastError = message;
        this.changed.fire(undefined);
    }

    get errorMessage(): string | undefined {
        return this.lastError ?? undefined;
    }

    getTreeItem(node: QueryTreeNode): vscode.TreeItem {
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
                command: `ukma.${this.domain}.openItem`,
                title: "Open item",
                arguments: [node],
            };
        }
        return item;
    }

    getChildren(node?: QueryTreeNode): QueryTreeNode[] {
        if (this.lastError) {
            return [];
        }
        return domainChildrenOf(this.nodes, node ? node.id : null);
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

    const provider = vscode.lm.registerMcpServerDefinitionProvider("ukma", {
        onDidChangeMcpServerDefinitions: changed.event,
        provideMcpServerDefinitions: (_token: vscode.CancellationToken) => {
            const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
            const args: string[] = ["--mcp"];
            if (root) {
                args.push("--index-cwd", root);
            }
            return [new vscode.McpStdioServerDefinition("UKMA", binary(), args, undefined, "1.3.0")];
        },
    });
    context.subscriptions.push(provider);

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.indexWorkspace", () => {
            output.appendLine("Asking the editor to restart the UKMA server with a fresh index...");
            changed.fire();
        }),
    );

    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.showStatus", () => {
            output.show();
        }),
    );

    // -- memory surfaces (M9-S12) ------------------------------------------

    const tree = new MemoryTreeProvider();
    const treeView = vscode.window.createTreeView("ukmaMemory", {
        treeDataProvider: tree,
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
            tree.setError(`${result.error?.code}: ${result.error?.message}`);
            output.appendLine(
                `${source} failed: ${result.error?.code} ${result.error?.message}`,
            );
            status.text = "$(warning) UKMA";
            return;
        }
        lastPage = result.data;
        tree.setPage(result.data);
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

    /** Refresh one domain tree from its allow-listed list op. */
    const refreshDomain = async (
        domain: string,
        provider: DomainTreeProvider,
    ): Promise<void> => {
        const spec = DOMAIN_SPECS[domain];
        // Tenant-wide memory read (opt-in): only `memory.list` carries the
        // `tenant_wide` field — the other domains' list inputs do not, so the
        // flag is applied to the memory domain alone.
        const tenantWide =
            domain === "memory" &&
            (vscode.workspace.getConfiguration("ukma").get<boolean>("memoryTenantWide") ?? false);
        const input = tenantWide ? { tenant_wide: true } : {};
        const result = await callReadonly<unknown>(queryClient(), spec.listOp, input);
        if (!result.ok) {
            provider.setError(`${result.error?.code}: ${result.error?.message}`);
            output.appendLine(`${domain}.${spec.listOp} failed: ${result.error?.code} ${result.error?.message}`);
            return;
        }
        provider.setPage(result.data);
        output.appendLine(`${domain}.${spec.listOp}: ${result.data ? "ok" : "empty"}`);
    };

    /** Register one domain's tree view + refresh/open commands. */
    const registerDomain = (domain: string, viewId: string): void => {
        const provider = new DomainTreeProvider(domain);
        const view = vscode.window.createTreeView(viewId, {
            treeDataProvider: provider,
            showCollapseAll: true,
        });
        context.subscriptions.push(view);

        context.subscriptions.push(
            vscode.commands.registerCommand(`ukma.${domain}.refresh`, async () => {
                await refreshDomain(domain, provider);
            }),
        );

        context.subscriptions.push(
            vscode.commands.registerCommand(`ukma.${domain}.openItem`, async (node: QueryTreeNode) => {
                if (!node?.itemId) {
                    return;
                }
                const spec = DOMAIN_SPECS[domain];
                const result = await callReadonly<unknown>(queryClient(), spec.getOp, {
                    id: node.itemId,
                    uri: node.itemId,
                    name: node.itemId,
                });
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

    registerDomain("namespace", "ukmaNamespace");
    registerDomain("skill", "ukmaSkill");
    registerDomain("document", "ukmaDocument");
    registerDomain("kanban", "ukmaKanban");

    // The cross-domain read search: one box, five domains, aggregated.
    context.subscriptions.push(
        vscode.commands.registerCommand("ukma.querySearch", async () => {
            const input = await vscode.window.showInputBox({
                prompt: "Search all knowledge assets (read-only)",
                placeHolder: "query across memory, document, namespace, skill, kanban",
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
        "UKMA extension active: the editor will spawn `ukma --mcp --index-cwd <workspace>`.",
    );
}

export function deactivate(): void {
    // The spawned server is a child of the extension host process group and
    // exits with it; nothing else to dispose here.
}
