/**
 * The read-only query panel's markup (readonly-query-plan, Phase 3).
 *
 * The only difference from the review panel is what it refuses to contain: no
 * write forms, no action buttons, no message channel. It renders one knowledge
 * asset's read-only content and points at the CLI for anything beyond reading —
 * so a read-only window ships zero surface for a mutation it cannot issue.
 *
 * Every value is escaped; the content-security policy forbids inline script, and
 * this panel ships none.
 */

import { attributeValue, escapeHtml } from "./escape";

/** The read-only content of one knowledge asset. */
export interface QueryModel {
    /** The domain the asset belongs to (namespace, skill, memory, ...). */
    domain: string;
    /** The asset's id (uri, name, memory id, source id, board id). */
    itemId: string;
    /** A human label for the header. */
    label: string;
    /** The asset's body/content, rendered as escaped text. */
    content: string;
    /** A short secondary line (kind, media type, token count, ...). */
    meta: string;
}

/**
 * Build the read-only panel's HTML for one asset.
 *
 * The content is escaped in every position, so an asset whose body contains
 * markup renders as text, never as markup. There is no script block and no
 * `acquireVsCodeApi()` call: a panel that can only ever display has no message
 * channel to protect.
 */
export function queryPanelHtml(model: QueryModel): string {
    return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'nonce-ukma';" />
<title>UKMA ${escapeHtml(model.domain)}</title>
<style nonce="ukma">
  body { font: 13px/1.5 var(--vscode-font-family); color: var(--vscode-foreground); padding: .5rem 1rem; }
  .muted { opacity: .7; }
  pre { white-space: pre-wrap; word-break: break-word; border-top: 1px solid var(--vscode-panel-border); padding: .5rem 0; }
  .cli { margin-top: 1rem; }
  code { font-family: var(--vscode-editor-font-family); }
</style>
</head>
<body>
  <h2>${escapeHtml(model.label)}</h2>
  <p class="muted"><code>${escapeHtml(attributeValue(model.domain))}</code> · <code>${escapeHtml(
      attributeValue(model.itemId),
  )}</code>${model.meta ? ` · ${escapeHtml(model.meta)}` : ""}</p>
  <pre>${escapeHtml(model.content) || '<span class="muted">(empty)</span>'}</pre>
  <p class="muted cli">Read-only view. For writes, use the CLI or web-studio:
    <code>ukma call ${escapeHtml(attributeValue(`${model.domain}.${model.itemId}`))}</code></p>
</body>
</html>`;
}
