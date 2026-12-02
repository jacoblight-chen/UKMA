/**
 * The review panel's markup (MC-UI-04, MC-UI-06).
 *
 * The only module in this extension that produces HTML. Every value is escaped
 * with `escapeHtml`, and the webview's policy forbids inline script, so a memory
 * whose key contains markup renders as text.
 */

import { attributeValue, escapeHtml } from "./escape";
import { describeProposal, isDecidable, type DiffEntry, type ReviewModel } from "./review";

/** The panel's nonce, so the one inline `style` block is allowed. */
export function panelHtml(model: ReviewModel, extractionId: string, canReview: boolean): string {
    const rows = model.proposals
        .map((entry: DiffEntry) => {
            const decidable = canReview && isDecidable(entry);
            const id = attributeValue(entry.proposal_id);
            return `
<li class="proposal">
  <p><span class="badge badge--${attributeValue(entry.change)}">${escapeHtml(
      entry.change,
  )}</span> ${escapeHtml(describeProposal(entry))}</p>
  <p class="muted">digest <code>${escapeHtml(entry.after_digest)}</code>${
      entry.before_etag ? ` · was <code>${escapeHtml(entry.before_etag)}</code>` : ""
  }</p>
  ${
      decidable
          ? `<p class="actions">
        <button data-accept="true" data-proposal="${id}">Accept</button>
        <button data-accept="false" data-proposal="${id}">Reject</button>
      </p>`
          : ""
  }
</li>`;
        })
        .join("");
    // A read-only panel has no decision to send, so it ships no message channel
    // at all: a listener that can only ever be refused is surface area for nothing.
    const script = canReview
        ? `<script nonce="ukma">
    const vscode = acquireVsCodeApi();
    document.addEventListener('click', (event) => {
      const button = event.target.closest('[data-accept]');
      if (!button) return;
      vscode.postMessage({
        type: 'decide',
        proposalId: button.dataset.proposal,
        accept: button.dataset.accept === 'true',
      });
    });
  </script>`
        : "";
    return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy"
      content="default-src 'none'; style-src 'nonce-ukma'; script-src 'nonce-ukma';" />
<title>UKMA review</title>
<style nonce="ukma">
  body { font: 13px/1.5 var(--vscode-font-family); color: var(--vscode-foreground); padding: .5rem 1rem; }
  .muted { opacity: .7; }
  .badge { padding: .05rem .4rem; border-radius: 999px; border: 1px solid currentColor; font-size: .75rem; }
  .proposal { border-top: 1px solid var(--vscode-panel-border); padding: .5rem 0; list-style: none; }
  ul { padding: 0; margin: 0; }
  button { margin-right: .4rem; }
</style>
</head>
<body>
  <h2>Review <code>${escapeHtml(extractionId)}</code></h2>
  <p class="muted">${escapeHtml(model.pending)} pending · ${escapeHtml(model.decided)} decided${
      model.noop ? ` · ${escapeHtml(model.noop)} no-op` : ""
  }</p>
  <ul>${rows || '<li class="muted">Nothing to review.</li>'}</ul>
  ${script}
</body>
</html>`;
}
