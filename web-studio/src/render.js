// Markup builders. This is the only module allowed to produce HTML strings.
//
// Every interpolated value passes through `escapeHtml`, and the DOM layer only
// ever sets this module's output as markup — never a value it did not build. A
// single funnel is what makes "no XSS" a property of the code rather than a
// promise (MC-UI-06).

import { attributeValue, escapeHtml, namespaceSegment } from './escape.js';
import { diffStats } from './diff.js';
import { describeProposal, isDecidable } from './review.js';
import { isDirty, stateCapabilities } from './state.js';

/**
 * @param {unknown} value
 * @returns {string}
 */
function text(value) {
  return escapeHtml(value);
}

/**
 * Format a number for display without throwing on a non-number.
 *
 * @param {unknown} value
 * @param {number} [digits]
 * @returns {string}
 */
function num(value, digits = 2) {
  return typeof value === 'number' && Number.isFinite(value) ? value.toFixed(digits) : '—';
}

/**
 * The `ukma://` address of a record (ADR-067).
 *
 * @param {string} tenantId
 * @param {string} projectId
 * @param {object} reference
 * @returns {string}
 */
export function memoryUri(tenantId, projectId, reference) {
  const kind = namespaceSegment(String(reference?.kind ?? 'memory').toLowerCase());
  const id = namespaceSegment(reference?.id ?? '');
  return `ukma://${namespaceSegment(tenantId)}/${namespaceSegment(projectId)}/memory/${kind}/${id}`;
}

/**
 * The dashboard: who is signed in, what they may do, and what the store holds.
 *
 * @param {object} state
 * @param {object} health
 * @param {{tenantId: string, projectId: string, principalId: string}} who
 * @returns {string}
 */
export function renderDashboard(state, health, who) {
  const caps = stateCapabilities(state);
  const rows = [
    ['Records', health?.records],
    ['Folded', health?.folds],
    ['Tombstoned', health?.tombstoned],
    ['Sessions', health?.sessions],
    ['Facts', health?.facts],
    ['Summaries', health?.summaries],
    ['Indexed', health?.indexed],
    ['Pending extractions', health?.pending_extractions],
  ]
    .map(
      ([label, value]) =>
        `<tr><th scope="row">${text(label)}</th><td>${text(value ?? '—')}</td></tr>`,
    )
    .join('');
  const actions = [
    caps.canEdit ? 'edit' : null,
    caps.canReview ? 'review' : null,
    caps.canDelete ? 'delete' : null,
    caps.canExport ? 'export a pack' : null,
  ].filter(Boolean);
  return `
<section class="card">
  <h2>${text(who.principalId)}</h2>
  <p class="muted">${text(who.tenantId)} / ${text(who.projectId)}</p>
  <p>Permissions: ${
    actions.length === 0
      ? '<span class="badge badge--warn">read-only</span>'
      : actions.map((action) => `<span class="badge">${text(action)}</span>`).join(' ')
  }</p>
</section>
<section class="card">
  <h2>Memory health</h2>
  <table class="kv">${rows}</table>
</section>`;
}

/**
 * The search form plus the result list.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string}} who
 * @returns {string}
 */
export function renderBrowser(state, who) {
  const caps = stateCapabilities(state);
  const items = state.items
    .map((item) => {
      const id = attributeValue(item.reference.id);
      const selected = item.reference.id === state.selectedId ? ' is-selected' : '';
      const uri = memoryUri(who.tenantId, who.projectId, item.reference);
      const facts = Array.isArray(item.key_facts) ? item.key_facts.slice(0, 3) : [];
      return `
<li class="row${selected}" data-id="${id}">
  <button class="row__main" data-action="select" data-id="${id}">
    <span class="row__kind">${text(item.kind)}</span>
    <span class="row__summary">${text(item.summary ?? item.abstract_line ?? '(no summary)')}</span>
    <span class="row__meta">trust ${text(num(item.trust))} · ${text(
      item.token_count,
    )} tokens</span>
  </button>
  <code class="row__uri">${text(uri)}</code>
  ${
    facts.length
      ? `<ul class="facts">${facts.map((fact) => `<li>${text(fact)}</li>`).join('')}</ul>`
      : ''
  }
</li>`;
    })
    .join('');
  return `
<section class="card">
  <form class="search" data-form="search">
    <label for="q">Search</label>
    <input id="q" name="q" value="${attributeValue(state.query)}" autocomplete="off"
           placeholder="what are you looking for?" />
    <label class="inline"><input type="checkbox" name="plan" ${
      state.plan ? 'checked' : ''
    } /> plan</label>
    <button type="submit">Search</button>
  </form>
  ${
    caps.canBrowse
      ? `<p class="muted">${text(state.items.length)} result(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${items || '<li class="muted">No records.</li>'}</ul>
</section>`;
}

/**
 * The detail/editor panel for the selected record.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string}} who
 * @returns {string}
 */
export function renderEditor(state, who) {
  if (!state.selected) {
    return '<section class="card"><p class="muted">Select a record to inspect it.</p></section>';
  }
  const caps = stateCapabilities(state);
  const view = state.selected;
  const uri = memoryUri(who.tenantId, who.projectId, view.reference);
  const etag = view.reference.etag ?? '';
  const conflict = state.conflict
    ? `<div class="alert alert--warn" role="alert">
         <p>${text(state.conflict.message)}</p>
         <button data-action="conflict-reload">Reload and discard my edit</button>
         <button data-action="conflict-keep">Keep my text, re-base on the new revision</button>
       </div>`
    : '';
  const error = state.error
    ? `<div class="alert alert--error" role="alert">${text(state.error.code)}: ${text(
        state.error.message,
      )}</div>`
    : '';
  const facts = (view.key_facts ?? []).map((fact) => `<li>${text(fact)}</li>`).join('');
  const body = caps.canEdit
    ? `<label for="summary">Summary</label>
       <input id="summary" name="summary" value="${attributeValue(state.draft?.summary ?? '')}" />
       <label for="content">Content</label>
       <textarea id="content" name="content" rows="10">${text(
         state.draft?.content ?? '',
       )}</textarea>
       <div class="actions">
         <button data-action="save" ${isDirty(state) ? '' : 'disabled'}>Save</button>
         <button data-action="diff" ${isDirty(state) ? '' : 'disabled'}>Show changes</button>
         <button data-action="revert" ${isDirty(state) ? '' : 'disabled'}>Revert</button>
       </div>`
    : `<pre class="body">${text(view.content ?? '(body not shown)')}</pre>
       <p class="muted">Editing needs <code>memory:write</code>.</p>`;
  return `
<section class="card">
  <h2>${text(view.summary ?? view.reference.id)}</h2>
  <p class="muted"><code>${text(uri)}</code></p>
  <p class="muted">etag <code>${text(etag)}</code> · revision ${text(
    state.lastSavedRevision ?? '—',
  )} · ${text(view.state)}</p>
  ${conflict}
  ${error}
  ${facts ? `<h3>Key facts</h3><ul class="facts">${facts}</ul>` : ''}
  ${body}
</section>`;
}

/**
 * The diff panel between two revisions.
 *
 * @param {{field: string, rows: {type: string, text: string}[]}[]} sections
 * @param {{before: string, after: string}} labels
 * @returns {string}
 */
export function renderDiff(sections, labels) {
  if (!sections.length) {
    return '<section class="card"><p class="muted">No change between these revisions.</p></section>';
  }
  const blocks = sections
    .map((section) => {
      const stats = diffStats(section.rows);
      const lines = section.rows
        .map((row) => {
          const marker = row.type === 'add' ? '+' : row.type === 'del' ? '-' : ' ';
          return `<div class="diff__line diff__line--${attributeValue(
            row.type,
          )}"><span class="diff__marker">${text(marker)}</span>${text(row.text)}</div>`;
        })
        .join('');
      return `
<section class="diff">
  <h3>${text(section.field)} <span class="muted">+${text(stats.added)} −${text(
        stats.removed,
      )}</span></h3>
  <div class="diff__body">${lines}</div>
</section>`;
    })
    .join('');
  return `<section class="card"><h2>Changes</h2>
    <p class="muted">${text(labels.before)} → ${text(labels.after)}</p>${blocks}</section>`;
}

/**
 * The extraction review panel.
 *
 * @param {object} state
 * @param {{proposals: object[], pending: number, decided: number}} model
 * @param {string} extractionId
 * @returns {string}
 */
export function renderReview(state, model, extractionId) {
  const caps = stateCapabilities(state);
  if (!extractionId) {
    return '<section class="card"><p class="muted">No extraction is open.</p></section>';
  }
  const rows = model.proposals
    .map((entry) => {
      const decidable = caps.canReview && isDecidable(entry);
      const id = attributeValue(entry.proposal_id);
      return `
<li class="proposal">
  <div class="proposal__head">
    <span class="badge badge--${attributeValue(entry.change)}">${text(entry.change)}</span>
    <span>${text(describeProposal(entry))}</span>
  </div>
  <p class="muted">digest <code>${text(entry.after_digest)}</code>${
    entry.before_etag ? ` · was <code>${text(entry.before_etag)}</code>` : ''
  }</p>
  ${
    decidable
      ? `<div class="actions">
           <button data-action="review" data-accept="true" data-proposal="${id}"
                   data-extraction="${attributeValue(extractionId)}">Accept</button>
           <button data-action="review" data-accept="false" data-proposal="${id}"
                   data-extraction="${attributeValue(extractionId)}">Reject</button>
         </div>`
      : ''
  }
</li>`;
    })
    .join('');
  return `
<section class="card">
  <h2>Review <code>${text(extractionId)}</code></h2>
  <p class="muted">${text(model.pending)} pending · ${text(model.decided)} decided${
    model.noop ? ` · ${text(model.noop)} no-op` : ''
  }</p>
  <ul class="proposals">${rows || '<li class="muted">Nothing to review.</li>'}</ul>
</section>`;
}

/**
 * The tree view with live paging (M9-S12-T6): a cursor-paged listing of all
 * records, ordered by id. "Load more" passes `treeCursor` back to
 * `memory.list`; when the cursor is null the listing is exhausted.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string}} who
 * @returns {string}
 */
export function renderTree(state, who) {
  const caps = stateCapabilities(state);
  const rows = (state.treeItems ?? [])
    .map((item) => {
      const id = attributeValue(item.reference?.id ?? '');
      const kind = namespaceSegment(String(item.kind ?? 'memory').toLowerCase());
      return `
<li class="row">
  <button class="row__main" data-action="select" data-id="${id}">
    <span class="row__kind">${text(kind)}</span>
    <span class="row__summary">${text(item.summary ?? '(no summary)')}</span>
    <span class="row__meta">trust ${text(num(item.trust))} · v${text(item.version)}</span>
  </button>
</li>`;
    })
    .join('');
  const more = state.treeCursor
    ? `<button data-action="load-more-tree" data-cursor="${attributeValue(state.treeCursor)}">Load more</button>`
    : '';
  // M9-S12-T7: write-from-tree form. Shown when the caller can write and a
  // record is selected in the tree (or always, to create a new one).
  const writeForm = caps.canEdit
    ? `
<form data-form="tree-write" class="tree-write">
  <input name="kind" placeholder="kind (episodic, fact, …)" required />
  <input name="summary" placeholder="summary" required />
  <textarea name="content" placeholder="content" rows="3"></textarea>
  <button type="submit" data-action="write-from-tree">Write</button>
</form>`
    : '';
  return `
<section class="card">
  <h2>All records</h2>
  ${
    caps.canBrowse
      ? `<p class="muted">${text((state.treeItems ?? []).length)} of ${text(state.treeTotal ?? 0)} shown</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No records yet. Use search or load the first page.</li>'}</ul>
  ${more}
  ${writeForm}
</section>`;
}

/**
 * The session browser (M9-S12-T9): a list of sessions and the turns of the one
 * that is selected. Read-only — a session's turns are an audit trail, not a
 * document to edit.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string}} who
 * @returns {string}
 */
export function renderSessions(state, who) {
  const caps = stateCapabilities(state);
  const rows = (state.sessions ?? [])
    .map((session) => {
      const id = attributeValue(session.session_id);
      const selected = session.session_id === state.selectedSessionId ? ' is-selected' : '';
      return `
<li class="row${selected}">
  <button class="row__main" data-action="select-session" data-id="${id}">
    <span class="row__kind">${text(session.state)}</span>
    <span class="row__summary">${text(session.session_id)}</span>
    <span class="row__meta">${text(session.turn_count)} turns · ${text(session.updated_at)}</span>
  </button>
</li>`;
    })
    .join('');
  const detail = state.selectedSession
    ? (() => {
        const turns = (state.selectedSession.turns ?? [])
          .map((turn) => {
            const body = turn.text ?? '(redacted)';
            return `<li class="turn"><span class="badge badge--${attributeValue(
              turn.role,
            )}">${text(turn.role)}</span> <code>${text(turn.created_at)}</code><pre class="body">${text(body)}</pre></li>`;
          })
          .join('');
        return `
<h3>${text(state.selectedSession.session_id)}</h3>
<p class="muted">${text(state.selectedSession.state)} · ${text(
          state.selectedSession.turn_count,
        )} turns · etag <code>${text(state.selectedSession.etag)}</code></p>
<ul class="turns">${turns || '<li class="muted">No turns.</li>'}</ul>`;
      })()
    : '<p class="muted">Select a session to see its turns.</p>';
  return `
<section class="card">
  <h2>Sessions</h2>
  ${
    caps.canBrowse
      ? `<p class="muted">${text((state.sessions ?? []).length)} session(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No sessions.</li>'}</ul>
  ${detail}
</section>`;
}

/**
 * The whole page body for the current state.
 *
 * @param {object} state
 * @param {{who: object, health: object, extraction?: object, diff?: object}} options
 * @returns {string}
 */
export function renderStudio(state, options) {
  const { who, health, extraction, diff } = options;
  const parts = [
    renderDashboard(state, health, who),
    renderBrowser(state, who),
    renderTree(state, who),
    renderSessions(state, who),
    renderEditor(state, who),
  ];
  if (diff) parts.push(renderDiff(diff.sections, diff.labels));
  if (extraction) {
    parts.push(renderReview(state, extraction.model, extraction.id));
  }
  return parts.join('\n');
}
