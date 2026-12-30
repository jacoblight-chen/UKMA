// Markup builders. This is the only module allowed to produce HTML strings.
//
// Every interpolated value passes through `escapeHtml`, and the DOM layer only
// ever sets this module's output as markup — never a value it did not build. A
// single funnel is what makes "no XSS" a property of the code rather than a
// promise (MC-UI-06).

import { attributeValue, escapeHtml, namespaceSegment } from './escape.js';
import { diffStats } from './diff.js';
import { describeProposal, isDecidable } from './review.js';
import { isDirty, memoryEtag, stateCapabilities } from './state.js';
import { NAV, findPage } from './nav.js';
import {
  CONSOLIDATION_HONESTY_NOTE,
  DOC_MEDIA_TYPES,
  DOC_REMOVE_TOMBSTONE_NOTE,
  EPISODE_OUTCOMES,
  EPISODE_TYPES,
  MEMORY_FORGET_TOMBSTONE_NOTE,
  MEMORY_FACT_REVIEW_NOTE,
  MEMORY_KINDS,
  NORMATIVE_STRENGTHS,
  PRIVACY_CATEGORIES,
  PRIVACY_HONESTY_NOTE,
  PROCEDURE_DECISIONS,
  PROCEDURE_HONESTY_NOTE,
  PROCEDURE_LIFECYCLE_HINT,
  RECALL_MODES,
  REINDEX_MODES,
  REQUIREMENT_DECISIONS,
  REQUIREMENT_STATUSES,
  REQUIREMENTS_EXTRACTOR_PROFILE,
  REQUIREMENTS_HONESTY_NOTE,
  RULE_EXPRESSION_HINT,
  RULE_FIELDS,
  RULE_HONESTY_NOTE,
  RULE_OPS,
  SESSION_DELETE_TOMBSTONE_NOTE,
  SESSION_TURN_ROLES,
  SKILL_DIRECT_STORE_NOTE,
  SKILL_FIND_MAX,
  SKILL_IMMUTABLE_NOTE,
  SKILL_REGISTER_PIPELINE_NOTE,
  SNAPSHOT_HONESTY_NOTE,
  TEMPLATES_HONESTY_NOTE,
  TEMPLATE_KINDS,
  VERIFICATION_STATES,
  WINDOW_STATES,
  WORKING_BUDGET_NOTE,
  WORKING_BLOCK_TYPES,
} from './assets.js';
import { JOB_KINDS } from './domains.js';
import { COMPILE_KINDS, LOG_OUTCOMES, logPageBounds } from './workbench.js';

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
  const etag = memoryEtag(view) ?? '';
  const conflict = state.conflict
    ? `<div class="alert alert--warn" role="alert">
         <p>${text(state.conflict.message)}</p>
         <button data-action="conflict-reload">Reload and discard my edit</button>
         <button data-action="conflict-keep">Keep my text, re-base on the new revision</button>
       </div>`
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
  // record is selected in the tree (or always, to create a new one). The
  // `episodeType` select offers only valid `EpisodeType` wire values (the
  // wire has no free-text `kind`), and `keyFacts` is the user's content —
  // one fact per line, carried into the wire's `key_facts`.
  const writeTypes = EPISODE_TYPES.map(
    (type) => `<option value="${attributeValue(type)}">${text(type)}</option>`,
  ).join('');
  const writeForm = caps.canEdit
    ? `
<form data-form="tree-write" class="tree-write">
  <select name="episodeType" required><option value="" disabled selected>episode type</option>${writeTypes}</select>
  <input name="summary" placeholder="summary" required />
  <textarea name="keyFacts" placeholder="key facts (one per line)" rows="3"></textarea>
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
  // The sessions console (admin surface): append and commit need
  // `memory:write`; delete is a separate scope (`memory:session_manage`) and
  // is not rendered for a principal who cannot delete (I-4: no button that
  // always fails). All actions operate on the selected session.
  const audit = state.assets?.sessionLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.sessionLastAction.op)}</code> — ${text(
        state.assets.sessionLastAction.message,
      )}</p>`
    : '';
  const consoleZone = state.selectedSession
    ? `
${
    caps.canManageSessions
      ? `
<form data-form="session-append" class="asset-form">
  <h3>Append a turn</h3>
  <label for="turn-role">Role</label>
  <select id="turn-role" name="role">
    ${SESSION_TURN_ROLES.map((role) => `<option value="${attributeValue(role)}">${text(role)}</option>`).join('')}
  </select>
  <label for="turn-content">Turn body</label>
  <textarea id="turn-content" name="content" rows="3" required></textarea>
  <button type="submit">Append</button>
</form>
<form data-form="session-commit" class="asset-form">
  <h3>Commit (archive) the session</h3>
  <label for="commit-retain">Retain recent turns (optional — archives every turn when empty)</label>
  <input id="commit-retain" name="retainRecentTurns" type="number" min="0" step="1" autocomplete="off" />
  <label><input type="checkbox" name="extract" /> request memory extraction for the archived range</label>
  <button type="submit">Commit</button>
</form>`
      : caps.canBrowse
        ? '<p class="badge badge--warn">You do not have <code>memory:write</code>, so appending and committing are unavailable.</p>'
        : ''
  }
${
    caps.canDeleteSessions
      ? `
<form data-form="session-delete" class="asset-form${state.assets?.sessionDeleteArmed ? ' armed' : ''}" data-armed="${state.assets?.sessionDeleteArmed ? 'true' : 'false'}">
  <h3>Delete the session</h3>
  <p class="muted">${text(SESSION_DELETE_TOMBSTONE_NOTE)}</p>
  <label for="delete-reason">Reason (recorded in the deletion ledger)</label>
  <input id="delete-reason" name="reason" autocomplete="off" required />
  ${
    state.assets?.sessionDeleteArmed
      ? `<label for="delete-confirm">Type the session id to confirm: <code>${text(state.selectedSession.session_id)}</code></label>
  <input id="delete-confirm" name="confirmId" autocomplete="off" />`
      : ''
  }
  <button type="submit">${state.assets?.sessionDeleteArmed ? 'Confirm deletion' : 'Delete (the first click arms)'}</button>
</form>`
      : ''
  }`
    : '';
  return `
<section class="card">
  <h2>Sessions</h2>
  ${
    caps.canBrowse
      ? `<form data-form="session-open" class="form">
          <label for="session-open-id">Open a session by id</label>
          <input
            id="session-open-id"
            name="session_id"
            type="text"
            value="${text(who?.studioSessionId)}"
            placeholder="studio"
          />
          <button type="submit">Open</button>
          <span class="muted">
            A not-yet-created session can be opened; its first appended turn
            creates it, then <code>commit</code> finalises it.
          </span>
        </form>`
      : ''
  }
  ${
    caps.canBrowse
      ? `<p class="muted">${text((state.sessions ?? []).length)} session(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No sessions.</li>'}</ul>
  ${detail}
  ${
    state.selectedSession
      ? `<button data-action="share-session" data-id="${attributeValue(
          state.selectedSession.session_id,
        )}">Copy session link</button>`
      : ''
  }
  ${audit}
  ${consoleZone}
</section>`;
}

/**
 * The working blocks console (admin surface, design §5.5): a per
 * (session, agent) listing of working-memory blocks, with put / remove /
 * eviction-plan. Putting and removing need `memory:write` (+ `memory:read`);
 * planning an eviction needs `memory:manage`. Working memory is protected by
 * the Context Budget (spec §23), so a removal should follow an eviction plan;
 * that note is rendered with the console (I-4 honesty). A control that would
 * always fail is not rendered.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderWorkingConsole(state) {
  const caps = stateCapabilities(state);
  const items = state.assets?.workingBlocks?.items ?? [];
  const rows = items
    .map((block) => {
      const id = block?.reference?.id ?? '';
      const etag = block?.reference?.revision ?? block?.reference?.etag ?? '';
      const selected = state.selectedWorkingBlockId === id ? ' is-selected' : '';
      return `
<li class="row${selected}">
  <button class="row__main" data-action="select-working" data-id="${attributeValue(id)}">
    <span class="row__kind">${text(block?.kind)}</span>
    <span class="row__summary">${text(block?.summary ?? id)}</span>
    <span class="row__meta">${text(block?.token_count)} tokens · etag <code>${text(etag)}</code></span>
  </button>
</li>`;
    })
    .join('');
  const listForm = caps.canBrowse
    ? `
<form data-form="working-list" class="asset-form">
  <h3>List working blocks</h3>
  <label for="wl-session">Session id</label>
  <input id="wl-session" name="sessionId" autocomplete="off" required />
  <label for="wl-agent">Agent id</label>
  <input id="wl-agent" name="agentId" autocomplete="off" required />
  <button type="submit">List</button>
</form>`
    : '';
  const putForm = caps.canManageWorking
    ? `
<form data-form="working-put" class="asset-form">
  <h3>Write a working block</h3>
  <p class="muted">${text(WORKING_BUDGET_NOTE)}</p>
  <label for="wp-session">Session id</label>
  <input id="wp-session" name="sessionId" autocomplete="off" required />
  <label for="wp-agent">Agent id</label>
  <input id="wp-agent" name="agentId" autocomplete="off" required />
  <label for="wp-type">Block kind</label>
  <select id="wp-type" name="blockType">
    ${WORKING_BLOCK_TYPES.map((kind) => `<option value="${attributeValue(kind)}">${text(kind)}</option>`).join('')}
  </select>
  <label for="wp-content">Content</label>
  <textarea id="wp-content" name="content" rows="3" required></textarea>
  <label for="wp-language">Language (BCP-47)</label>
  <input id="wp-language" name="language" value="en" autocomplete="off" required />
  <label for="wp-priority">Priority (0–1)</label>
  <input id="wp-priority" name="priority" type="number" min="0" max="1" step="0.05" value="0.5" />
  <label><input type="checkbox" name="protected" /> protected (never an eviction candidate)</label>
  <label for="wp-ttl">Turns until expiry (optional)</label>
  <input id="wp-ttl" name="ttl" type="number" min="0" step="1" autocomplete="off" />
  <button type="submit">Write (budget-checked)</button>
</form>`
    : '';
  const selected = state.selectedWorkingBlock ?? null;
  const removeForm = caps.canManageWorking && selected
    ? `
<form data-form="working-remove" class="asset-form${state.assets?.workingRemoveArmed ? ' armed' : ''}" data-armed="${state.assets?.workingRemoveArmed ? 'true' : 'false'}">
  <h3>Remove the selected working block</h3>
  <p class="muted">${text(WORKING_BUDGET_NOTE)}</p>
  <label>Target: <code>${text(state.selectedWorkingBlockId)}</code></label>
  ${
    state.assets?.workingRemoveArmed
      ? `<label for="wr-confirm">Type the block id to confirm: <code>${text(state.selectedWorkingBlockId)}</code></label>
  <input id="wr-confirm" name="confirmId" autocomplete="off" />`
      : ''
  }
  <button type="submit">${state.assets?.workingRemoveArmed ? 'Confirm removal' : 'Remove (the first click arms)'}</button>
</form>`
    : '';
  const evictForm = caps.canEvaluateEviction
    ? `
<form data-form="working-evict" class="asset-form">
  <h3>Plan an eviction (dry run by default)</h3>
  <label for="we-session">Session id</label>
  <input id="we-session" name="sessionId" autocomplete="off" required />
  <label for="we-agent">Agent id</label>
  <input id="we-agent" name="agentId" autocomplete="off" required />
  <label for="we-tokens">Required tokens</label>
  <input id="we-tokens" name="requiredTokens" type="number" min="0" step="1" autocomplete="off" required />
  <label><input type="checkbox" name="dryRun" checked /> dry run (plan only, apply nothing)</label>
  <button type="submit">Plan eviction</button>
</form>
${state.assets?.workingEviction
      ? `
<h3>Eviction plan</h3>
<p class="muted">${text(state.assets.workingEviction.decision_reason ?? '')} · policy <code>${text(
        state.assets.workingEviction.policy_id ?? 'deterministic-v1',
      )}</code></p>
<ul class="rows">
  ${(state.assets.workingEviction.candidates ?? [])
    .map(
      (candidate) =>
        `<li class="row"><span class="row__kind">${text(candidate.kind)}</span> <span class="row__summary">${text(
          candidate.id,
        )}</span></li>`,
    )
    .join('') || '<li class="muted">No candidates (nothing would be evicted).</li>'}
</ul>`
      : ''}`
    : '';
  const audit = state.assets?.workingLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.workingLastAction.op)}</code> — ${text(
        state.assets.workingLastAction.message,
      )}</p>`
    : '';
  return `
<section class="card">
  <h2>Working blocks</h2>
  ${
    caps.canBrowse
      ? `<p class="muted">${text(items.length)} block(s) · protected by the Context Budget (spec §23)</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No working blocks listed. List by session and agent id.</li>'}</ul>
  ${listForm}
  ${putForm}
  ${removeForm}
  ${evictForm}
  ${audit}
</section>`;
}

/**
 * The privacy rules console (admin surface, design §5.6). Reading an entry or
 * scanning text needs `memory:read`; upserting a value or toggling masking
 * needs `memory:write` alone. The registry has no bulk list and no delete, so
 * the console never renders a delete control (I-4 honesty).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderPrivacyConsole(state) {
  const caps = stateCapabilities(state);
  const a = state.assets ?? {};
  const getForm = caps.canReadPrivacy
    ? `
<form data-form="privacy-get" class="asset-form">
  <h3>Read a catalog entry</h3>
  <label for="pg-key">Catalog key</label>
  <input id="pg-key" name="key" autocomplete="off" required />
  <label><input type="checkbox" name="raw" /> return the raw value (audited)</label>
  <button type="submit">Read entry</button>
</form>`
    : '';
  const scanForm = caps.canReadPrivacy
    ? `
<form data-form="privacy-scan" class="asset-form">
  <h3>Scan text for sensitive values</h3>
  <label for="ps-text">Text</label>
  <textarea id="ps-text" name="text" rows="3" required></textarea>
  <button type="submit">Scan</button>
</form>`
    : '';
  const upsertForm = caps.canWritePrivacy
    ? `
<form data-form="privacy-upsert" class="asset-form">
  <h3>Catalogue a value</h3>
  <label for="pu-category">Category</label>
  <select id="pu-category" name="category">
    ${PRIVACY_CATEGORIES.map((c) => `<option value="${attributeValue(c)}">${text(c)}</option>`).join('')}
  </select>
  <label for="pu-field">Field</label>
  <input id="pu-field" name="field" autocomplete="off" required />
  <label for="pu-value">Value</label>
  <input id="pu-value" name="value" autocomplete="off" required />
  <button type="submit">Catalogue</button>
</form>`
    : '';
  const activateForm = caps.canWritePrivacy
    ? `
<form data-form="privacy-activate" class="asset-form">
  <h3>Toggle masking</h3>
  <label><input type="checkbox" name="enabled" /> masking enabled</label>
  <button type="submit">Apply</button>
</form>`
    : '';
  const entry = a.privacyEntry;
  const entryDetail = entry
    ? `
<h3>Entry</h3>
<p>key <code>${text(entry.key)}</code> · category <code>${text(entry.category)}</code> · version ${text(entry.version)}</p>
${entry.value != null ? `<p>value <code>${text(entry.value)}</code></p>` : '<p class="muted">raw value not requested</p>'}
${Array.isArray(entry.fields) && entry.fields.length ? `<p>fields: ${entry.fields.map((f) => `<code>${text(f)}</code>`).join(' ')}</p>` : ''}`
    : '';
  const scanCount = a.privacyScanCount;
  const detections = a.privacyScan;
  const scanDetail =
    scanCount != null || (Array.isArray(detections) && detections.length)
      ? `
<h3>Scan result</h3>
<p>${text(scanCount ?? 0)} value(s) would be masked</p>
${
    Array.isArray(detections) && detections.length
      ? `<ul class="rows">
${detections
        .map(
          (d) =>
            `<li class="row"><span class="row__kind">${text(d.category)}</span> <span class="row__meta">offset ${text(d.offset)} · length ${text(d.length)}</span></li>`,
        )
        .join('')}
</ul>`
      : '<p class="muted">no detections</p>'
  }`
      : '';
  const upsertDetail = a.privacyUpsert
    ? `
<h3>Catalogued</h3>
<p>key <code>${text(a.privacyUpsert.key)}</code> · category <code>${text(a.privacyUpsert.category)}</code> · version ${text(a.privacyUpsert.version)} · catalog ${text(a.privacyUpsert.catalog_version)}</p>
<p>placeholder <code>${text(a.privacyUpsert.placeholder)}</code></p>`
    : '';
  const stateDetail = a.privacyState
    ? `
<h3>Masking state</h3>
<p>enabled: ${a.privacyState.enabled ? 'yes' : 'no'} · catalog version ${text(a.privacyState.catalog_version)} · entries ${text(a.privacyState.entries)}</p>`
    : '';
  const audit = a.privacyLastAction
    ? `<p class="muted">Last action: <code>${text(a.privacyLastAction.op)}</code> — ${text(a.privacyLastAction.message)}</p>`
    : '';
  return `
<section class="card">
  <h2>Privacy rules</h2>
  <p class="muted">${text(PRIVACY_HONESTY_NOTE)}</p>
  ${
    caps.canReadPrivacy
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so the read zone is hidden.</p>'
  }
  ${
    caps.canWritePrivacy
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:write</code>, so the write zone is hidden.</p>'
  }
  ${getForm}
  ${scanForm}
  ${upsertForm}
  ${activateForm}
  ${entryDetail}
  ${scanDetail}
  ${upsertDetail}
  ${stateDetail}
  ${audit}
</section>`;
}

/**
 * The rules & recall policy console (admin surface, design §5.7). Searching
 * compiled rules needs `memory:read`; compiling a rule or setting the recall
 * policy needs `memory:manage` alone (a manage-only principal may do both
 * without read). The registry has no bulk list and no delete — the console
 * never renders a delete control (I-4 honesty).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderRulesConsole(state) {
  const caps = stateCapabilities(state);
  const a = state.assets ?? {};
  const searchForm = caps.canSearchRules
    ? `
<form data-form="rule-search" class="asset-form">
  <h3>Search compiled rules</h3>
  <label for="rs-kind">kind</label>
  <input id="rs-kind" name="kind" autocomplete="off" />
  <label for="rs-summary">summary</label>
  <input id="rs-summary" name="summary" autocomplete="off" />
  <label for="rs-content">content</label>
  <input id="rs-content" name="content" autocomplete="off" />
  <label for="rs-text">text (fuzzy arm)</label>
  <input id="rs-text" name="text" autocomplete="off" />
  <label for="rs-max">max results</label>
  <input id="rs-max" name="max_results" type="number" min="1" value="10" />
  <label for="rs-threshold">threshold</label>
  <input id="rs-threshold" name="threshold" type="number" step="0.01" min="0" max="1" value="0.65" />
  <button type="submit">Search</button>
</form>`
    : '';
  const compileForm = caps.canManageRules
    ? `
<form data-form="rule-compile" class="asset-form">
  <h3>Compile a rule</h3>
  <label for="rc-name">name</label>
  <input id="rc-name" name="name" autocomplete="off" required />
  <label for="rc-expression">expression</label>
  <input id="rc-expression" name="expression" autocomplete="off" required />
  <label for="rc-action">action</label>
  <input id="rc-action" name="action" autocomplete="off" required />
  <label for="rc-skill-ref">skill ref (optional)</label>
  <input id="rc-skill-ref" name="skill_ref" autocomplete="off" />
  <p class="muted">${text(RULE_EXPRESSION_HINT)}</p>
  <button type="submit">Compile</button>
</form>`
    : '';
  const recallForm = caps.canManageRules
    ? `
<form data-form="recall-policy-set" class="asset-form">
  <h3>Set the recall policy</h3>
  <label for="rp-mode">mode</label>
  <select id="rp-mode" name="mode">
    ${RECALL_MODES.map((m) => `<option value="${attributeValue(m)}">${text(m)}</option>`).join('')}
  </select>
  <label><input type="checkbox" name="fallback_allowed" /> allow fallback (absent defaults to false)</label>
  <label for="rp-etag">observed etag (optional — a lost-update guard; the service refuses a stale one)</label>
  <input id="rp-etag" name="etag" autocomplete="off" />
  <button type="submit">Apply</button>
</form>`
    : '';
  const searchResult = a.ruleSearch;
  const searchDetail = searchResult
    ? `
<h3>Search result</h3>
<p>mode <code>${text(searchResult.mode)}</code></p>
${
    Array.isArray(searchResult.hits) && searchResult.hits.length
      ? `<ul class="rows">
${searchResult.hits
        .map(
          (h) =>
            `<li class="row"><span class="row__kind">rule</span> <span class="row__meta"><code>${text(h.rule_id)}</code> v${text(h.version)} · score ${text(h.score)}</span></li>`,
        )
        .join('')}
</ul>`
      : '<p class="muted">no hits</p>'
  }`
    : '';
  const compiled = a.ruleCompiled;
  const compiledDetail = compiled
    ? `
<h3>Compiled rule</h3>
<p><code>${text(compiled.rule_id)}</code> · v${text(compiled.version)} · action <code>${text(compiled.action)}</code></p>
<p>expression <code>${text(compiled.expression)}</code></p>
${
    Array.isArray(compiled.clauses) && compiled.clauses.length
      ? `<p>clauses: ${compiled.clauses
          .map((c) => `<code>${text(c.field)} ${text(c.op)} ${text(c.value)}</code>`)
          .join(' ')}</p>`
      : ''
  }
${compiled.skill_ref ? `<p>skill ref <code>${text(compiled.skill_ref)}</code></p>` : ''}`
    : '';
  const recall = a.recallPolicy;
  const recallDetail = recall
    ? `
<h3>Recall policy</h3>
<p>mode <code>${text(recall.mode)}</code> · version ${text(recall.version)}</p>`
    : '';
  const audit = a.ruleLastAction
    ? `<p class="muted">Last action: <code>${text(a.ruleLastAction.op)}</code> — ${text(a.ruleLastAction.message)}</p>`
    : '';
  return `
<section class="card">
  <h2>Rules & recall policy</h2>
  <p class="muted">${text(RULE_HONESTY_NOTE)}</p>
  ${
    caps.canSearchRules
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so the search zone is hidden.</p>'
  }
  ${
    caps.canManageRules
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:manage</code>, so the write zone is hidden.</p>'
  }
  ${searchForm}
  ${compileForm}
  ${recallForm}
  ${searchDetail}
  ${compiledDetail}
  ${recallDetail}
  ${audit}
</section>`;
}

/**
 * The procedures console (design §5.8): the procedure lifecycle is write-only
 * (register a candidate, review it, record its runs). The registry has no list
 * and no delete, so the state is observed from the responses and no delete
 * control is rendered (I-4). register + outcome need `memory:procedure_write`
 * alone; review needs `memory:procedure_review` alone.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderProceduresConsole(state) {
  const caps = stateCapabilities(state);
  const a = state.assets ?? {};
  const registerForm = caps.canManageProcedures
    ? `
<form data-form="procedure-register" class="asset-form">
  <h3>Register a candidate procedure</h3>
  <label for="pr-name">name</label>
  <input id="pr-name" name="name" autocomplete="off" required />
  <label for="pr-language">language (BCP-47)</label>
  <input id="pr-language" name="language" autocomplete="off" required />
  <label for="pr-steps">steps (one per line)</label>
  <textarea id="pr-steps" name="steps" rows="3"></textarea>
  <label for="pr-preconditions">preconditions (one per line)</label>
  <textarea id="pr-preconditions" name="preconditions" rows="2"></textarea>
  <label for="pr-permissions">permissions (comma-separated)</label>
  <input id="pr-permissions" name="permissions" autocomplete="off" />
  <label for="pr-evidence-id">evidence id</label>
  <input id="pr-evidence-id" name="evidence_id" autocomplete="off" required />
  <label for="pr-evidence-ref">evidence source ref</label>
  <input id="pr-evidence-ref" name="evidence_source_ref" autocomplete="off" required />
  <label for="pr-evidence-confidence">evidence confidence (0–1)</label>
  <input id="pr-evidence-confidence" name="evidence_confidence" type="number" step="0.01" min="0" max="1" value="0.5" />
  <label for="pr-evidence-group">evidence source group (optional)</label>
  <input id="pr-evidence-group" name="evidence_source_group" autocomplete="off" />
  <label for="pr-source-episodes">source episodes (comma-separated ids; each may carry its observed revision as <code>id@revision</code> — the wire ref is kind episodic and the revision defaults to 1, which the service currently reads only its id)</label>
  <input id="pr-source-episodes" name="source_episodes" autocomplete="off" required />
  <button type="submit">Register</button>
</form>`
    : '';
  const reviewForm = caps.canReviewProcedures
    ? `
<form data-form="procedure-review" class="asset-form">
  <h3>Review a candidate</h3>
  <label for="pv-id">procedure id</label>
  <input id="pv-id" name="procedure_id" autocomplete="off" required />
  <label for="pv-decision">decision</label>
  <select id="pv-decision" name="decision">
    ${PROCEDURE_DECISIONS.map((d) => `<option value="${attributeValue(d)}">${text(d)}</option>`).join('')}
  </select>
  <label for="pv-evidence-ids">evidence ids (comma-separated, optional)</label>
  <input id="pv-evidence-ids" name="evidence_ids" autocomplete="off" />
  <label for="pv-etag">observed etag</label>
  <input id="pv-etag" name="etag" autocomplete="off" required />
  <button type="submit">Apply decision</button>
</form>`
    : '';
  const outcomeForm = caps.canManageProcedures
    ? `
<form data-form="procedure-outcome" class="asset-form">
  <h3>Record a run</h3>
  <label for="po-id">procedure id</label>
  <input id="po-id" name="procedure_id" autocomplete="off" required />
  <label><input type="checkbox" name="success" /> the run succeeded</label>
  <label for="po-etag">observed etag</label>
  <input id="po-etag" name="etag" autocomplete="off" required />
  <button type="submit">Record outcome</button>
</form>`
    : '';
  const registered = a.procedureRegistered;
  const registeredDetail = registered
    ? `
<h3>Registered candidate</h3>
<p><code>${text(registered.reference?.id)}</code> · state <code>${text(registered.state)}</code> · success ${text(registered.success_rate)} · runs ${text(registered.run_count)}</p>
${
    Array.isArray(registered.evidence) && registered.evidence.length
      ? `<p>evidence: ${registered.evidence.map((e) => `<code>${text(e.evidence_id)}</code>`).join(' ')}</p>`
      : ''
  }`
    : '';
  const reviewed = a.procedureReviewed;
  const reviewedDetail = reviewed
    ? `
<h3>Reviewed candidate</h3>
<p><code>${text(reviewed.reference?.id)}</code> · state <code>${text(reviewed.state)}</code> · success ${text(reviewed.success_rate)} · runs ${text(reviewed.run_count)}</p>`
    : '';
  const outcome = a.procedureOutcome;
  const outcomeDetail = outcome
    ? `
<h3>Recorded run</h3>
<p>resource <code>${text(outcome.resource_id)}</code> · etag <code>${text(outcome.etag)}</code> · changed ${text(outcome.changed)}</p>`
    : '';
  const audit = a.procedureLastAction
    ? `<p class="muted">Last action: <code>${text(a.procedureLastAction.op)}</code> — ${text(a.procedureLastAction.message)}</p>`
    : '';
  return `
<section class="card">
  <h2>Procedures</h2>
  <p class="muted">${text(PROCEDURE_HONESTY_NOTE)}</p>
  <p class="muted">${text(PROCEDURE_LIFECYCLE_HINT)}</p>
  ${
    caps.canManageProcedures
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:procedure_write</code>, so the register and record-run zones are hidden.</p>'
  }
  ${
    caps.canReviewProcedures
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:procedure_review</code>, so the review zone is hidden.</p>'
  }
  ${registerForm}
  ${reviewForm}
  ${outcomeForm}
  ${registeredDetail}
  ${reviewedDetail}
  ${outcomeDetail}
  ${audit}
</section>`;
}

/**
 * The consolidation / budget console (admin surface, design §5.9). Three scope
 * gates: `memory:read` (check a job, read the budget), `memory:consolidate`
 * (trigger a job), `memory:write` (open / commit a reconsolidation window).
 * The console never polls a job — the operator re-checks by id. Verification /
 * Promotion Gates are enforced server-side and cannot be skipped.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderConsolidationConsole(state) {
  const caps = stateCapabilities(state);
  const a = state.assets ?? {};

  // Read zone: the explicit "check again" job read and the budget read.
  const jobForm = caps.canReadConsolidation
    ? `
<form data-form="get-consolidation-job" class="asset-form">
  <h3>Check a consolidation job</h3>
  <label for="cj-id">job id</label>
  <input id="cj-id" name="job_id" autocomplete="off" required />
  <button type="submit">Check job</button>
</form>`
    : '';
  const budgetForm = caps.canReadConsolidation
    ? `
<form data-form="get-budget" class="asset-form">
  <h3>Read the budget</h3>
  <label for="bg-agent">agent id</label>
  <input id="bg-agent" name="agent_id" autocomplete="off" required />
  <label for="bg-session">session id</label>
  <input id="bg-session" name="session_id" autocomplete="off" required />
  <button type="submit">Read budget</button>
</form>`
    : '';

  // Trigger zone: start an asynchronous background consolidation Job.
  const triggerForm = caps.canTriggerConsolidation
    ? `
<form data-form="consolidate" class="asset-form">
  <h3>Trigger a consolidation</h3>
  <label for="cs-episodes">episode ids (comma-separated)</label>
  <input id="cs-episodes" name="episode_ids" autocomplete="off" required />
  <label for="cs-policy">policy id</label>
  <input id="cs-policy" name="policy_id" autocomplete="off" value="policy:default" required />
  <button type="submit">Submit job</button>
</form>`
    : '';

  // Reconsolidation window zone: begin + commit (RevisionCas).
  const beginForm = caps.canReconsolidate
    ? `
<form data-form="begin-reconsolidation" class="asset-form">
  <h3>Open a reconsolidation window</h3>
  <label for="rw-fact">fact id</label>
  <input id="rw-fact" name="fact_id" autocomplete="off" required />
  <label for="rw-etag">observed etag</label>
  <input id="rw-etag" name="etag" autocomplete="off" required />
  <label for="rw-hours">window hours (1–12, optional)</label>
  <input id="rw-hours" name="window_hours" type="number" min="1" max="12" step="1" />
  <button type="submit">Open window</button>
</form>`
    : '';
  const commitForm = caps.canReconsolidate
    ? `
<form data-form="commit-reconsolidation" class="asset-form">
  <h3>Commit a reconsolidation</h3>
  <label for="rw-commit-id">window id</label>
  <input id="rw-commit-id" name="window_id" autocomplete="off" required />
  <label for="rw-commit-etag">observed etag</label>
  <input id="rw-commit-etag" name="etag" autocomplete="off" required />
  <label for="rw-commit-summary">patch summary (optional)</label>
  <input id="rw-commit-summary" name="summary" autocomplete="off" />
  <label for="rw-commit-content">patch content (optional)</label>
  <textarea id="rw-commit-content" name="content" rows="2"></textarea>
  <button type="submit">Commit patch</button>
</form>`
    : '';

  // Result details.
  const trigger = a.consolidationTrigger;
  const triggerDetail = trigger
    ? `<h3>Submitted job</h3>
<p>job <code>${text(trigger.job_id)}</code> · kind <code>${text(trigger.kind)}</code> · stage <code>${text(trigger.stage)}</code></p>`
    : '';
  const job = a.consolidationJob;
  const jobDetail = job
    ? `<h3>Job view</h3>
<p>job <code>${text(job.job_id)}</code> · kind <code>${text(job.kind)}</code> · stage <code>${text(job.stage)}</code> · canonical committed ${text(job.canonical_committed)}</p>
${
    Array.isArray(job.diagnostics) && job.diagnostics.length
      ? `<p>diagnostics: ${job.diagnostics.map((d) => `<code>${text(d)}</code>`).join(' ')}</p>`
      : ''
  }`
    : '';
  const budget = a.budget;
  const budgetDetail = budget
    ? `<h3>Budget</h3>
<p>model context ${num(budget.model_context)} · available ${num(budget.available)}</p>
<p>agent budget ${num(budget.agent_budget)} · wm ${num(budget.wm)} · core ${num(budget.core)} · ring ${num(budget.ring)} · used ${num(budget.used)}</p>`
    : '';
  const window = a.reconsolidationWindow;
  const windowDetail = window
    ? `<h3>Reconsolidation window</h3>
<p>window <code>${text(window.window_id)}</code> · state <code>${text(window.state)}</code> · expires ${text(window.expires_at)}</p>
<p>fact <code>${text(window.fact?.id)}</code></p>
<p class="muted">window states: ${WINDOW_STATES.map((s) => `<code>${text(s)}</code>`).join(' ')}</p>`
    : '';
  const receipt = a.reconsolidationReceipt;
  const receiptDetail = receipt
    ? `<h3>Committed window</h3>
<p>resource <code>${text(receipt.resource_id)}</code> · etag <code>${text(receipt.etag)}</code> · changed ${text(receipt.changed)}</p>`
    : '';
  const audit = a.consolidationLastAction
    ? `<p class="muted">Last action: <code>${text(a.consolidationLastAction.op)}</code> — ${text(a.consolidationLastAction.message)}</p>`
    : '';

  return `
<section class="card">
  <h2>Consolidation</h2>
  <p class="muted">${text(CONSOLIDATION_HONESTY_NOTE)}</p>
  ${
    caps.canReadConsolidation
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so the job-check and budget zones are hidden.</p>'
  }
  ${
    caps.canTriggerConsolidation
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:consolidate</code>, so the trigger zone is hidden.</p>'
  }
  ${
    caps.canReconsolidate
      ? ''
      : '<p class="badge badge--warn">You do not have <code>memory:write</code>, so the window zones are hidden.</p>'
  }
  ${triggerForm}
  ${jobForm}
  ${budgetForm}
  ${beginForm}
  ${commitForm}
  ${triggerDetail}
  ${jobDetail}
  ${budgetDetail}
  ${windowDetail}
  ${receiptDetail}
  ${audit}
</section>`;
}

/**
 * The requirements console (design §5.11): list a document's requirement
 * candidates, extract candidates from the index, and review (approve / reject)
 * a candidate (an optimistic-concurrency RevisionCas).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderRequirementsConsole(state) {
  const caps = stateCapabilities(state);
  const req = state.assets?.requirements ?? { items: [], cursor: null };
  const items = Array.isArray(req.items) ? req.items : [];

  // List zone: list a document's requirement candidates (a read).
  const listForm = caps.canListRequirements
    ? `
<form data-form="requirements-list" class="asset-form">
  <h3>List a document's requirements</h3>
  <label for="rq-doc">document id</label>
  <input id="rq-doc" name="document_id" autocomplete="off" required />
  <label for="rq-statuses">statuses (comma-separated, empty = all)</label>
  <input id="rq-statuses" name="statuses" autocomplete="off" value="candidate" />
  <label for="rq-cursor">cursor (for the next page)</label>
  <input id="rq-cursor" name="cursor" autocomplete="off" />
  <button type="submit">List requirements</button>
</form>`
    : '';

  // Extract zone: extract candidate requirements from the index (a read).
  const extractForm = caps.canExtractRequirements
    ? `
<form data-form="requirements-extract" class="asset-form">
  <h3>Extract candidate requirements</h3>
  <label for="rx-doc">document id</label>
  <input id="rx-doc" name="document_id" autocomplete="off" required />
  <label for="rx-sections">section refs (comma-separated, optional)</label>
  <input id="rx-sections" name="section_refs" autocomplete="off" />
  <label for="rx-profile">extractor profile</label>
  <input id="rx-profile" name="extractor_profile" autocomplete="off" value="${text(REQUIREMENTS_EXTRACTOR_PROFILE)}" required />
  <button type="submit">Extract candidates</button>
</form>`
    : '';

  // Review zone: approve / reject a candidate (RevisionCas).
  const selected =
    items.find((entry) => entry.id === req.selectedRequirementId) ??
    items[0] ??
    null;
  const reviewForm = caps.canReviewRequirements
    ? `
<form data-form="requirement-review" class="asset-form">
  <h3>Review a candidate requirement</h3>
  <label for="rv-candidate">candidate id</label>
  <input id="rv-candidate" name="candidate_id" autocomplete="off" value="${text(selected?.id ?? '')}" required />
  <label for="rv-decision">decision</label>
  <select id="rv-decision" name="decision" required>
    ${REQUIREMENT_DECISIONS.map((decision) => `<option value="${text(decision)}">${text(decision)}</option>`).join('')}
  </select>
  <label for="rv-rationale">rationale (required)</label>
  <textarea id="rv-rationale" name="rationale" rows="2" required></textarea>
  <label for="rv-evidence">evidence ids (comma-separated, ≥1)</label>
  <input id="rv-evidence" name="evidence_ids" autocomplete="off" required />
  <label for="rv-etag">observed etag</label>
  <input id="rv-etag" name="etag" autocomplete="off" value="${text(selected?.etag ?? '')}" required />
  <button type="submit">Review</button>
</form>`
    : '';

  // The candidate list.
  const listDetail =
    items.length > 0
      ? `<h3>Candidates (${items.length})</h3>
<table class="asset-table">
  <thead><tr><th>id</th><th>text</th><th>strength</th><th>confidence</th><th>verification</th><th>status</th><th>revision</th><th>etag</th></tr></thead>
  <tbody>
    ${items
      .map(
        (entry) => `<tr>
  <td><code>${text(entry.id)}</code></td>
  <td>${text(String(entry.text ?? '').slice(0, 80))}</td>
  <td><code>${text(entry.normative_strength)}</code></td>
  <td>${num(entry.confidence)}</td>
  <td><code>${text(entry.verification)}</code></td>
  <td><code>${text(entry.status)}</code></td>
  <td><code>${text(entry.revision)}</code></td>
  <td><code>${text(entry.etag)}</code></td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';

  // The selected candidate detail.
  const selectedDetail = selected
    ? `<h3>Selected candidate</h3>
<p>id <code>${text(selected.id)}</code>${selected.requirement_id ? ` · requirement <code>${text(selected.requirement_id)}</code>` : ''}</p>
<p>text ${text(selected.text)}</p>
<p>strength <code>${text(selected.normative_strength)}</code> · confidence ${num(selected.confidence)} · verification <code>${text(selected.verification)}</code> · status <code>${text(selected.status)}</code></p>
${
    Array.isArray(selected.extracted_from) && selected.extracted_from.length
      ? `<p>extracted from: ${selected.extracted_from.map((ref) => `<code>${text(ref)}</code>`).join(' ')}</p>`
      : ''
  }
<p>revision <code>${text(selected.revision)}</code> · etag <code>${text(selected.etag)}</code></p>
<p class="muted">strengths: ${NORMATIVE_STRENGTHS.map((s) => `<code>${text(s)}</code>`).join(' ')} · verification: ${VERIFICATION_STATES.map((s) => `<code>${text(s)}</code>`).join(' ')} · statuses: ${REQUIREMENT_STATUSES.map((s) => `<code>${text(s)}</code>`).join(' ')}</p>`
    : '';

  // The review receipt.
  const receipt = req.reviewReceipt;
  const receiptDetail = receipt
    ? `<h3>Review receipt</h3>
<p>resource <code>${text(receipt.resource_id)}</code> · etag <code>${text(receipt.etag)}</code> · changed ${text(receipt.changed)}</p>`
    : '';

  // The audit line.
  const audit = state.assets?.requirementsLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.requirementsLastAction.op)}</code> — ${text(state.assets.requirementsLastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-requirements">
  <h2>Requirements</h2>
  <p class="muted">${text(REQUIREMENTS_HONESTY_NOTE)}</p>
  ${
    caps.canListRequirements
      ? ''
      : '<p class="badge badge--warn">You do not have <code>document:read</code>, so the list zone is hidden.</p>'
  }
  ${
    caps.canExtractRequirements
      ? ''
      : '<p class="badge badge--warn">You do not have <code>document:analyze</code>, so the extract zone is hidden.</p>'
  }
  ${
    caps.canReviewRequirements
      ? ''
      : '<p class="badge badge--warn">You do not have <code>document:review</code>, so the review zone is hidden.</p>'
  }
  ${listForm}
  ${extractForm}
  ${reviewForm}
  ${listDetail}
  ${selectedDetail}
  ${receiptDetail}
  ${audit}
</section>`;
}

/**
 * The templates console (admin surface, §5.14): list a tenant's per-kind
 * templates (read), read one kind's default/effective (read), publish an
 * account override (write, idempotent), and delete an override to restore the
 * deployment default (write, idempotent). All four share `system:key_admin`
 * (section-level); a principal without it sees a "not offered" placeholder
 * (I-4). No bulk create or bulk list — one kind at a time.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderTemplatesConsole(state) {
  const caps = stateCapabilities(state);
  const tpl =
    state.assets?.templates ??
    { items: [], selectedTemplateId: null, detail: null, receipt: null };
  const items = Array.isArray(tpl.items) ? tpl.items : [];
  const selectedKind = tpl.selectedTemplateId ?? TEMPLATE_KINDS[0];

  // Render a Template object (default_trust 0-100, ttl_hours null = no expiry,
  // consolidate bool) compactly.
  const tplText = (entry) =>
    entry
      ? `trust ${num(entry.default_trust)} · ttl ${
          entry.ttl_hours == null ? '∞' : `${num(entry.ttl_hours)}h`
        } · consolidate ${entry.consolidate ? 'yes' : 'no'}`
      : '—';

  // The kind <select> options, preselecting the selected kind when it is one
  // of the shipped kinds.
  const kindOptions = () =>
    TEMPLATE_KINDS.map(
      (kind) =>
        `<option value="${text(kind)}" ${selectedKind === kind ? 'selected' : ''}>${text(kind)}</option>`,
    ).join('');

  if (!caps.canManageTemplates) {
    return `
<section class="card" id="asset-templates">
  <h2>Templates</h2>
  <p class="badge badge--warn">You do not have <code>system:key_admin</code>, so the templates console is not offered.</p>
</section>`;
  }

  // List zone: list a tenant's per-kind templates (a read).
  const listForm = `
<form data-form="template-list" class="asset-form">
  <h3>List a tenant's templates</h3>
  <label for="tpl-list-account">account id</label>
  <input id="tpl-list-account" name="account_id" autocomplete="off" required />
  <button type="submit">List templates</button>
</form>`;

  // Get zone: read one kind's default/effective (a read).
  const getForm = `
<form data-form="template-get" class="asset-form">
  <h3>Read a kind's template</h3>
  <label for="tpl-get-account">account id</label>
  <input id="tpl-get-account" name="account_id" autocomplete="off" required />
  <label for="tpl-get-kind">kind</label>
  <select id="tpl-get-kind" name="kind" required>${kindOptions()}</select>
  <button type="submit">Read template</button>
</form>`;

  // Publish zone: publish an account override (a write, idempotent).
  const publishForm = `
<form data-form="template-publish" class="asset-form">
  <h3>Publish an account override</h3>
  <label for="tpl-pub-account">account id</label>
  <input id="tpl-pub-account" name="account_id" autocomplete="off" required />
  <label for="tpl-pub-kind">kind</label>
  <select id="tpl-pub-kind" name="kind" required>${kindOptions()}</select>
  <label for="tpl-pub-trust">default trust (0-100)</label>
  <input id="tpl-pub-trust" name="default_trust" type="number" min="0" max="100" autocomplete="off" required />
  <label for="tpl-pub-ttl">ttl hours (empty = no expiry)</label>
  <input id="tpl-pub-ttl" name="ttl_hours" type="number" min="0" autocomplete="off" />
  <label for="tpl-pub-consolidate">consolidate</label>
  <input id="tpl-pub-consolidate" name="consolidate" type="checkbox" value="true" />
  <button type="submit">Publish override</button>
</form>`;

  // Delete zone: delete an override, restoring the default (a write, idempotent).
  const deleteForm = `
<form data-form="template-delete" class="asset-form">
  <h3>Delete an override (restore the default)</h3>
  <label for="tpl-del-account">account id</label>
  <input id="tpl-del-account" name="account_id" autocomplete="off" required />
  <label for="tpl-del-kind">kind</label>
  <select id="tpl-del-kind" name="kind" required>${kindOptions()}</select>
  <button type="submit">Delete override</button>
</form>`;

  // The per-kind listing.
  const listDetail =
    items.length > 0
      ? `<h3>Templates (${items.length})</h3>
<table class="asset-table">
  <thead><tr><th>kind</th><th>default</th><th>effective</th><th>source</th></tr></thead>
  <tbody>
    ${items
      .map(
        (entry) => `<tr>
  <td><code>${text(entry.kind)}</code></td>
  <td>${tplText(entry.default)}</td>
  <td>${tplText(entry.effective)}</td>
  <td><code>${text(entry.source)}</code></td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';

  // The single-kind detail (from template_get).
  const detail = tpl.detail
    ? `<h3>Kind detail</h3>
<p>kind <code>${text(tpl.detail.kind)}</code> · source <code>${text(tpl.detail.source)}</code></p>
<p>default ${tplText(tpl.detail.default)}</p>
<p>effective ${tplText(tpl.detail.effective)}</p>`
    : '';

  // The last publish/delete receipt.
  const receipt = tpl.receipt;
  const receiptDetail = receipt
    ? `<h3>Last mutation receipt</h3>
<p>account <code>${text(receipt.account_id)}</code> · kind <code>${text(receipt.kind)}</code> · source <code>${text(receipt.source)}</code></p>`
    : '';

  // The audit line.
  const audit = state.assets?.templatesLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.templatesLastAction.op)}</code> — ${text(state.assets.templatesLastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-templates">
  <h2>Templates</h2>
  <p class="muted">${text(TEMPLATES_HONESTY_NOTE)}</p>
  ${listForm}
  ${getForm}
  ${publishForm}
  ${deleteForm}
  ${listDetail}
  ${detail}
  ${receiptDetail}
  ${audit}
</section>`;
}

export function renderSnapshotsConsole(state) {
  const caps = stateCapabilities(state);
  const snap = state.assets?.snapshots ?? {
    chain: [],
    chainTotal: 0,
    chainHasMore: false,
    versions: [],
    versionsUri: null,
    versionsTotal: 0,
    versionsHasMore: false,
    show: null,
    diff: null,
    diffPaths: null,
    commit: null,
    restore: null,
    ignoreRules: null,
  };
  const chain = Array.isArray(snap.chain) ? snap.chain : [];
  const versions = Array.isArray(snap.versions) ? snap.versions : [];

  if (!caps.canManageSnapshots) {
    return `
<section class="card" id="asset-snapshots">
  <h2>Snapshots</h2>
  <p class="badge badge--warn">You do not have <code>system:snapshot</code>, so the snapshots console is unavailable.</p>
</section>`;
  }

  // The manifest chain (newest first) — a reference table of ids.
  const chainTable =
    chain.length > 0
      ? `<h3>Manifest chain (${chain.length}${snap.chainHasMore ? '…' : ''} of ${snap.chainTotal})</h3>
<table class="asset-table">
  <thead><tr><th>id</th><th>created</th><th>parent</th><th>entities</th><th>ignore v</th></tr></thead>
  <tbody>
    ${chain
      .map(
        (entry) => `<tr>
  <td><code>${text(entry.id)}</code></td>
  <td>${text(entry.created_at)}</td>
  <td><code>${text(entry.parent_id ?? '—')}</code></td>
  <td>${entry.entity_count}</td>
  <td>${entry.ignore_rules_version}</td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';

  // Log zone: list the manifest chain (a read).
  const logForm = `
<form data-form="snapshot-log" class="asset-form">
  <h3>List the manifest chain</h3>
  <label for="snap-log-limit">limit (1-500, empty = 50)</label>
  <input id="snap-log-limit" name="limit" type="number" min="1" max="500" autocomplete="off" />
  <button type="submit">List chain</button>
</form>`;

  // Versions zone: per-URI revision history (a read).
  const versionsForm = `
<form data-form="snapshot-versions" class="asset-form">
  <h3>Per-URI revision history</h3>
  <label for="snap-versions-uri">uri</label>
  <input id="snap-versions-uri" name="uri" autocomplete="off" required />
  <label for="snap-versions-limit">limit (1-500, empty = 50)</label>
  <input id="snap-versions-limit" name="limit" type="number" min="1" max="500" autocomplete="off" />
  <button type="submit">List history</button>
</form>`;

  // Show zone: inspect a manifest (a read; optional single uri).
  const showForm = `
<form data-form="snapshot-show" class="asset-form">
  <h3>Inspect a manifest</h3>
  <label for="snap-show-id">manifest id</label>
  <input id="snap-show-id" name="snapshot_id" autocomplete="off" required />
  <label for="snap-show-uri">uri (optional)</label>
  <input id="snap-show-uri" name="uri" autocomplete="off" />
  <button type="submit">Inspect</button>
</form>`;

  // Diff zone: diff two manifests (a read).
  const diffForm = `
<form data-form="snapshot-diff" class="asset-form">
  <h3>Diff two manifests</h3>
  <label for="snap-diff-base">base manifest id (older)</label>
  <input id="snap-diff-base" name="base_manifest" autocomplete="off" required />
  <label for="snap-diff-target">target manifest id (newer)</label>
  <input id="snap-diff-target" name="target_manifest" autocomplete="off" required />
  <button type="submit">Compute diff</button>
</form>`;

  // Diff-paths zone: paged changed URIs of a diff (a read).
  const diffPathsForm = `
<form data-form="snapshot-diff-paths" class="asset-form">
  <h3>Paged changed URIs of a diff</h3>
  <label for="snap-dp-base">base manifest id</label>
  <input id="snap-dp-base" name="base_manifest" autocomplete="off" required />
  <label for="snap-dp-target">target manifest id</label>
  <input id="snap-dp-target" name="target_manifest" autocomplete="off" required />
  <label for="snap-dp-offset">offset (0)</label>
  <input id="snap-dp-offset" name="offset" type="number" min="0" autocomplete="off" />
  <label for="snap-dp-limit">limit (1-500, empty = 50)</label>
  <input id="snap-dp-limit" name="limit" type="number" min="1" max="500" autocomplete="off" />
  <button type="submit">List changed URIs</button>
</form>`;

  // Commit zone: apply entity changes, then capture (a write, idempotent).
  const commitForm = `
<form data-form="snapshot-commit" class="asset-form">
  <h3>Commit a snapshot (apply changes, then capture)</h3>
  <label for="snap-commit-changes">changes (one "<code>uri::content</code>" per line; "<code>uri::</code>" tombstones; empty = pure capture)</label>
  <textarea id="snap-commit-changes" name="changes" rows="3"></textarea>
  <label for="snap-commit-compact">compact (one revision id per line)</label>
  <textarea id="snap-commit-compact" name="compact" rows="2"></textarea>
  <button type="submit">Commit</button>
</form>`;

  // Restore zone: a cross-version write-back (armed, typed manifest id).
  const restoreArmed = state.assets?.snapshotRestoreArmed;
  const restoreForm = `
<form data-form="snapshot-restore" class="asset-form">
  <h3>Restore a snapshot (cross-version write-back — armed, typed id)</h3>
  <label for="snap-restore-id">manifest id to restore</label>
  <input id="snap-restore-id" name="snapshot_id" autocomplete="off" required />
  <label for="snap-restore-confirm">type the manifest id to confirm</label>
  <input id="snap-restore-confirm" name="confirmId" autocomplete="off" ${restoreArmed ? 'required' : ''} />
  <button type="submit">${restoreArmed ? 'Confirm restore (armed)' : 'Arm restore'}</button>
</form>`;

  // Ignore-rules zone: read / set / clear anchored globs (a write, idempotent).
  const ignoreForm = `
<form data-form="snapshot-ignore-rules" class="asset-form">
  <h3>Snapshot ignore rules (anchored globs)</h3>
  <label for="snap-ignore-action">action</label>
  <select id="snap-ignore-action" name="action" required>
    <option value="get">get (read)</option>
    <option value="set">set (full replace)</option>
    <option value="clear">clear</option>
  </select>
  <label for="snap-ignore-patterns">patterns (one per line, for "set")</label>
  <textarea id="snap-ignore-patterns" name="patterns" rows="3"></textarea>
  <button type="submit">Apply</button>
</form>`;

  // Per-URI revision history.
  const versionsDetail =
    versions.length > 0
      ? `<h3>Revision history for <code>${text(snap.versionsUri)}</code> (${versions.length}${snap.versionsHasMore ? '…' : ''} of ${snap.versionsTotal})</h3>
<table class="asset-table">
  <thead><tr><th>manifest</th><th>created</th><th>revision</th><th>present</th></tr></thead>
  <tbody>
    ${versions
      .map(
        (entry) => `<tr>
  <td><code>${text(entry.manifest_id)}</code></td>
  <td>${text(entry.created_at)}</td>
  <td><code>${text(entry.revision_id)}</code></td>
  <td>${entry.present ? 'yes' : 'tombstone'}</td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';

  // Show detail.
  const show = snap.show;
  const showDetail =
    show && show.manifest
      ? `<h3>Manifest <code>${text(show.manifest.id)}</code></h3>
<p>created ${text(show.manifest.created_at)} · parent <code>${text(show.manifest.parent_id ?? '—')}</code> · entities ${show.manifest.entity_count} · ignore v${show.manifest.ignore_rules_version}</p>
${show.manifest.restored_from ? `<p>restored from <code>${text(show.manifest.restored_from)}</code></p>` : ''}
${show.uri_status ? `<p>uri <code>${text(show.uri_status.uri)}</code> · in manifest ${show.uri_status.in_manifest ? 'yes' : 'no'} · pinned <code>${text(show.uri_status.pinned_revision ?? '—')}</code> · live ${show.uri_status.current_live ? 'yes' : 'no'}</p>` : ''}`
      : '';

  // Diff detail (counts only — the per-URI entries are paged via diff_paths).
  const diff = snap.diff;
  const diffDetail = diff
    ? `<h3>Diff report</h3>
<p>added ${(diff.added?.length ?? 0)} · changed ${(diff.changed?.length ?? 0)} · removed ${(diff.removed?.length ?? 0)}</p>`
    : '';

  // Diff-paths detail.
  const dp = snap.diffPaths;
  const diffPathsDetail = dp
    ? `<h3>Changed URIs (paged)</h3>
<p>total ${dp.total} · offset ${dp.offset} · limit ${dp.limit} · has_more ${dp.has_more ? 'yes' : 'no'}</p>
${Array.isArray(dp.entries) && dp.entries.length > 0
      ? `<table class="asset-table"><thead><tr><th>uri</th><th>kind</th></tr></thead><tbody>${dp.entries.map((e) => `<tr><td><code>${text(e.uri)}</code></td><td>${text(e.kind)}</td></tr>`).join('')}</tbody></table>`
      : ''}`
    : '';

  // Commit detail.
  const commit = snap.commit;
  const commitDetail = commit
    ? `<h3>Last commit receipt</h3>
<p>created ${commit.created ? 'yes' : 'no'} · applied ${commit.applied} · manifest <code>${text(commit.manifest?.id ?? '—')}</code></p>`
    : '';

  // Restore detail (the outcome).
  const restore = snap.restore;
  const restoreOutcome = restore?.outcome;
  const restoreDetail = restoreOutcome
    ? `<h3>Last restore outcome</h3>
<p>rolled back ${(restoreOutcome.rolled_back?.length ?? 0)} · re-applied ${(restoreOutcome.reapplied?.length ?? 0)} · tombstoned ${(restoreOutcome.tombstoned?.length ?? 0)} · no_op ${restoreOutcome.no_op ? 'yes' : 'no'}</p>`
    : '';

  // Ignore-rules detail.
  const ignore = snap.ignoreRules;
  const ignoreDetail = ignore
    ? `<h3>Ignore rules</h3>
<p>version ${ignore.version} · bumped ${ignore.bumped ? 'yes' : 'no'} · patterns ${ignore.patterns?.length ?? 0}</p>`
    : '';

  // The audit line.
  const audit = state.assets?.snapshotsLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.snapshotsLastAction.op)}</code> — ${text(state.assets.snapshotsLastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-snapshots">
  <h2>Snapshots</h2>
  <p class="muted">${text(SNAPSHOT_HONESTY_NOTE)}</p>
  ${chainTable}
  ${logForm}
  ${versionsForm}
  ${showForm}
  ${diffForm}
  ${diffPathsForm}
  ${commitForm}
  ${restoreForm}
  ${ignoreForm}
  ${versionsDetail}
  ${showDetail}
  ${diffDetail}
  ${diffPathsDetail}
  ${commitDetail}
  ${restoreDetail}
  ${ignoreDetail}
  ${audit}
</section>`;
}

/**
 * The kanban console (Track F, §5.17): boards/cards list (read), board-create
 * and card-create (idempotent writes), card-get (read), and card-transition
 * (idempotent write, etag-gated). The transition target is free-text — the
 * state machine is validated server-side (Q4). There is no delete control:
 * the registry exposes no kanban-delete op (I-4, honesty).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderKanbanConsole(state) {
  const caps = stateCapabilities(state);
  const kanban = state.assets?.kanban ?? {
    boards: [],
    selectedBoardId: null,
    cards: [],
    selectedCard: null,
  };
  const boards = Array.isArray(kanban.boards) ? kanban.boards : [];

  if (!caps.canManageKanban) {
    return `
<section class="card" id="asset-kanban">
  <h2>Kanban</h2>
  <p class="badge badge--warn">You do not have <code>kanban:read</code> + <code>kanban:write</code>, so the kanban console is unavailable.</p>
</section>`;
  }

  // Boards table (each board lists its cards, nested).
  const boardRows = boards.map((board) => {
    const cards = Array.isArray(board.cards) ? board.cards : [];
    const selected = kanban.selectedBoardId === board.board_id;
    const cardsTable = cards.length > 0
      ? `<table class="asset-table asset-table--nested">
  <thead><tr><th>card</th><th>title</th><th>status</th><th>owner</th></tr></thead>
  <tbody>
    ${cards
      .map(
        (card) => `<tr>
  <td><code>${text(card.card_id)}</code></td>
  <td>${text(card.title)}</td>
  <td>${text(card.status)}</td>
  <td>${text(card.owner ?? '—')}</td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';
    return `<tr>
  <td>
    <button type="button" class="row__main" data-action="select-kanban-board" data-id="${attributeValue(board.board_id)}">
      <code>${text(board.board_id)}</code>${selected ? ' <span class="badge">selected</span>' : ''}
    </button>
  </td>
  <td>${cards.length}</td>
</tr>
${cardsTable}`;
  });

  const boardsTable = boards.length > 0
    ? `<h3>Boards (${boards.length})</h3>
<table class="asset-table">
  <thead><tr><th>board</th><th>cards</th></tr></thead>
  <tbody>
    ${boardRows.join('')}
  </tbody>
</table>`
    : '';

  // Board list (a read; no input).
  const boardListForm = `
<form data-form="kanban-board-list" class="asset-form">
  <h3>List boards</h3>
  <button type="submit">List boards</button>
</form>`;

  // Board create (a write, idempotent; no input).
  const boardCreateForm = `
<form data-form="kanban-board-create" class="asset-form">
  <h3>Create a board</h3>
  <label for="kanban-bc-board">board id</label>
  <input id="kanban-bc-board" name="board_id" autocomplete="off" required />
  <button type="submit">Create board</button>
</form>`;

  // Card create (a write, idempotent).
  const cardCreateForm = `
<form data-form="kanban-card-create" class="asset-form">
  <h3>Create a card</h3>
  <label for="kanban-cc-board">board id</label>
  <input id="kanban-cc-board" name="board_id" autocomplete="off" required />
  <label for="kanban-cc-card">card id</label>
  <input id="kanban-cc-card" name="card_id" autocomplete="off" required />
  <label for="kanban-cc-title">title</label>
  <input id="kanban-cc-title" name="title" autocomplete="off" required />
  <label for="kanban-cc-status">status (optional)</label>
  <input id="kanban-cc-status" name="status" autocomplete="off" />
  <label for="kanban-cc-goal">goal (one item per line)</label>
  <textarea id="kanban-cc-goal" name="goal" rows="2"></textarea>
  <button type="submit">Create card</button>
</form>`;

  // Card get (a read).
  const cardGetForm = `
<form data-form="kanban-card-get" class="asset-form">
  <h3>Read a card</h3>
  <label for="kanban-cg-board">board id</label>
  <input id="kanban-cg-board" name="board_id" autocomplete="off" required />
  <label for="kanban-cg-card">card id</label>
  <input id="kanban-cg-card" name="card_id" autocomplete="off" required />
  <button type="submit">Read card</button>
</form>`;

  // Card transition (a write, idempotent, etag-gated). The target is free-text.
  const cardTransitionForm = `
<form data-form="kanban-card-transition" class="asset-form">
  <h3>Transition a card</h3>
  <p class="muted">The transition target is free-text — the state machine is validated by the server (Q4). The write is etag-gated: read the card first (<code>kanban.card_get</code>) — its etag is submitted as <code>expected_etag</code>.</p>
  <label for="kanban-ct-board">board id</label>
  <input id="kanban-ct-board" name="board_id" autocomplete="off" required />
  <label for="kanban-ct-card">card id</label>
  <input id="kanban-ct-card" name="card_id" autocomplete="off" required />
  <label for="kanban-ct-transition">transition (free-text; e.g. claim / handoff / needs_user / blocked / done / cancelled)</label>
  <input id="kanban-ct-transition" name="transition" autocomplete="off" required />
  <label for="kanban-ct-agent">agent id (optional)</label>
  <input id="kanban-ct-agent" name="agent_id" autocomplete="off" />
  <label for="kanban-ct-note">note (optional)</label>
  <textarea id="kanban-ct-note" name="note" rows="2"></textarea>
  <button type="submit">Transition</button>
</form>`;

  // Selected card detail (from card_get), including the etag — the guard
  // value the next `card_transition` submits. A write bumps the etag and the
  // response carries no new tag, so after a transition the stored etag is
  // shown stale (re-read the card to re-arm the guard).
  const selectedCard = kanban.selectedCard;
  const etagLine =
    selectedCard && selectedCard.card
      ? selectedCard.etag
        ? `<p>etag <code>${text(selectedCard.etag)}</code> <span class="muted">— the guard for the next transition (read via <code>kanban.card_get</code>)</span></p>`
        : `<p>etag <span class="muted">— stale: the card was just transitioned; read it again (<code>kanban.card_get</code>) before the next transition</span></p>`
      : '';
  const cardDetail =
    selectedCard && selectedCard.card
      ? `<h3>Card <code>${text(selectedCard.card_id ?? '—')}</code></h3>
<p>board <code>${text(selectedCard.board_id ?? '—')}</code> · status ${text(selectedCard.card.frontmatter?.status ?? '—')} · owner ${text(selectedCard.card.frontmatter?.owner ?? '—')}</p>
<p>archived ${selectedCard.card.archived ? 'yes' : 'no'}</p>
${etagLine}
${selectedCard.card.sections && Array.isArray(selectedCard.card.sections.sections) ? `<p>sections ${selectedCard.card.sections.sections.length}</p>` : ''}`
      : '';

  // The audit line.
  const audit = state.assets?.kanbanLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.kanbanLastAction.op)}</code> — ${text(state.assets.kanbanLastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-kanban">
  <h2>Kanban</h2>
  <p class="muted">Boards and cards. The card-transition target is free-text — the state machine is validated by the server (Q4). There is no delete control: the registry exposes no kanban-delete op (I-4).</p>
  ${boardsTable}
  ${boardListForm}
  ${boardCreateForm}
  ${cardCreateForm}
  ${cardGetForm}
  ${cardTransitionForm}
  ${cardDetail}
  ${audit}
</section>`;
}

/**
 * The connection console (Track C): the signed-in identity, the gateway's API
 * keys, and the OAuth client registrations. Reads need `gateway:read`;
 * issuing and revoking keys need `gateway:write`; registering OAuth clients
 * needs `system:manage`.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string, principalId: string, baseUrl: string}} who
 * @returns {string}
 */
export function renderConnection(state, who) {
  const caps = stateCapabilities(state);
  const rows = [
    ['Tenant', who.tenantId],
    ['Project', who.projectId],
    ['Principal', who.principalId],
    ['Gateway', who.baseUrl],
  ]
    .map(
      ([label, value]) =>
        `<tr><th scope="row">${text(label)}</th><td>${text(value || '—')}</td></tr>`,
    )
    .join('');
  const keys = (state.connection?.keys ?? [])
    .map((key) => {
      const id = attributeValue(key.key_id);
      return `
<li class="row">
  <span class="row__main">
    <span class="row__kind">key</span>
    <span class="row__summary">${text(key.label || key.key_id)}</span>
    <span class="row__meta"><code>${text(key.key_id)}</code>${key.status ? ` · ${text(key.status)}` : ''}</span>
  </span>
  ${caps.canGatewayWrite ? `<button data-action="revoke-gateway-key" data-id="${id}">revoke</button>` : ''}
</li>`;
    })
    .join('');
  const issued = state.connection?.issuedSecret
    ? `
<div class="notice">
  <p>The key was issued. It is shown <strong>once</strong> — save it now:</p>
  <pre class="body">${text(state.connection.issuedSecret.key_id)}  ${text(state.connection.issuedSecret.secret)}</pre>
  <button data-action="forget-gateway-key">I have saved it</button>
</div>`
    : '';
  const clients = (state.oauth?.clients ?? [])
    .map((client) => `
<li class="row">
  <span class="row__main">
    <span class="row__kind">oauth client</span>
    <span class="row__summary">${text(client.name)}</span>
    <span class="row__meta"><code>${text(client.client_id)}</code> · ${text(client.redirect_uri)}</span>
  </span>
</li>`)
    .join('');
  return `
<section class="card">
  <h2>Connection</h2>
  <table class="kv">${rows}</table>
  <h3>Gateway keys</h3>
  <ul class="rows">${keys || '<li class="muted">No gateway keys.</li>'}</ul>
  ${issued}
  ${
    caps.canGatewayWrite
      ? `
<form class="search" data-form="gateway-key-issue">
  <label for="gw-key-label">Label</label>
  <input id="gw-key-label" name="label" placeholder="who/what uses this key" autocomplete="off" />
  <button type="submit">Issue key</button>
</form>`
      : '<p class="badge badge--warn">Issuing or revoking keys needs <code>gateway:write</code>.</p>'
  }
  <h3>OAuth clients</h3>
  <ul class="rows">${clients || '<li class="muted">No OAuth clients.</li>'}</ul>
  ${
    caps.canExport
      ? `
<form class="search" data-form="oauth-client-register">
  <label for="oauth-name">Client name</label>
  <input id="oauth-name" name="name" autocomplete="off" />
  <label for="oauth-redirect">Redirect URI (https://)</label>
  <input id="oauth-redirect" name="redirect_uri" autocomplete="off" />
  <button type="submit">Register client</button>
</form>`
      : '<p class="badge badge--warn">Registering clients needs <code>system:manage</code>.</p>'
  }
  ${
    // The key issue/revoke handlers record their outcome in `state.lastAction`
    // (the shared admin audit line, also shown on the identity page). Without
    // this line a refused `gateway.key_issue` was invisible on this page.
    state.lastAction
      ? `<p class="muted">Last action: <code>${text(state.lastAction.op)}</code> — ${text(
          state.lastAction.message,
        )}</p>`
      : ''
  }
</section>`;
}

/**
 * The gateway-resources console (P4): the overview, the three resource lists
 * (keys, upstreams, profiles), and the `data_purge` danger zone. Independent
 * of the connection console, which is kept as-is. The read area needs
 * `gateway:read`; the actions need `gateway:write ∧ gateway:read`; the purge
 * needs the separate `gateway:admin`.
 *
 * @param {object} state
 * @param {object} who the caller context (tenant_id, ...)
 * @returns {string}
 */
export function renderGatewayResources(state, who) {
  const caps = stateCapabilities(state);
  if (!caps.canSeeLogs) {
    return `
<section class="card">
  <h2>Gateway resources</h2>
  <p class="badge badge--warn">Reading gateway resources needs <code>gateway:read</code>.</p>
</section>`;
  }
  const gr = state.gatewayResources ?? {
    overview: null, upstreams: [], profiles: [], keys: [],
    issuedSecret: null, upstreamTest: null, upstreamDeleteArmed: null,
    profileDeleteArmed: null, keyRevokeArmed: null, purgeArmed: null,
  };
  const overview = gr.overview;
  const permissions = (overview?.caller_permissions ?? [])
    .map((p) => `<code>${text(p)}</code>`)
    .join(' ');
  const warnings = (overview?.deployment_warnings ?? []).length
    ? `<ul class="list">${(overview.deployment_warnings).map((w) => `<li>${text(w)}</li>`).join('')}</ul>`
    : '<p class="muted">No deployment warnings.</p>';
  const sections = [];
  sections.push(
    `<h3>Overview</h3><p class="muted">Caller permissions: ${permissions || '—'}</p>${warnings}`,
  );
  // Upstreams (list + create form).
  const upstreamRows = (gr.upstreams ?? [])
    .map((up) => {
      const id = attributeValue(up.identifier);
      const aliases = (up.model_aliases ?? []).map(text).join(', ');
      const tags = (up.capability_tags ?? []).map(text).join(', ');
      const armed = gr.upstreamDeleteArmed?.id === up.identifier;
      const actions = caps.canManageGateway
        ? `<button data-action="test-gateway-upstream" data-id="${id}">probe</button><button class="${armed ? 'danger' : ''}" data-action="delete-gateway-upstream" data-id="${id}">${armed ? 'confirm delete' : 'delete'}</button>`
        : '';
      return `<li class="row"><span class="row__main"><span class="row__kind">upstream</span><span class="row__summary">${text(up.base_url)}</span><span class="row__meta"><code>${id}</code> key=${up.has_api_key ? 'yes' : 'no'} · aliases ${aliases} · ${tags}</span></span>${actions}</li>`;
    })
    .join('');
  const createForm = caps.canManageGateway
    ? `<form class="search" data-form="gateway-upstream-create"><label for="gw-up-identifier">Identifier</label><input id="gw-up-identifier" name="identifier" autocomplete="off" /><label for="gw-up-base">Base URL</label><input id="gw-up-base" name="base_url" autocomplete="off" /><label for="gw-up-key">API key (optional, sealed)</label><input id="gw-up-key" name="api_key" autocomplete="off" /><label for="gw-up-aliases">Model aliases (comma)</label><input id="gw-up-aliases" name="model_aliases" autocomplete="off" /><label for="gw-up-tags">Capability tags (comma)</label><input id="gw-up-tags" name="capability_tags" autocomplete="off" /><button type="submit">Create upstream</button></form>`
    : '';
  const testNote = gr.upstreamTest
    ? `<p class="badge">probe ${text(gr.upstreamTest.identifier)}: ${text(gr.upstreamTest.outcome)}</p>`
    : '';
  const updateForm = caps.canManageGateway
    ? `<form class="search" data-form="gateway-upstream-update"><label for="gw-upd-identifier">Identifier</label><input id="gw-upd-identifier" name="identifier" autocomplete="off" /><label for="gw-upd-aliases">Model aliases (comma)</label><input id="gw-upd-aliases" name="model_aliases" autocomplete="off" /><label for="gw-upd-tags">Capability tags (comma)</label><input id="gw-upd-tags" name="capability_tags" autocomplete="off" /><button type="submit">Update upstream</button></form>`
    : '';
  sections.push(`<h3>Upstreams</h3>${createForm}${updateForm}<ul class="rows">${upstreamRows || '<li class="muted">No upstreams.</li>'}</ul>${testNote}`);
  // Profiles (list + upsert form).
  const profileRows = (gr.profiles ?? [])
    .map((p) => {
      const id = attributeValue(p.identifier);
      const fallback = (p.fallback_chain ?? []).join(', ');
      const armed = gr.profileDeleteArmed?.id === p.identifier;
      const action = caps.canManageGateway
        ? `<button class="${armed ? 'danger' : ''}" data-action="delete-gateway-profile" data-id="${id}">${armed ? 'confirm delete' : 'delete'}</button>`
        : '';
      return `<li class="row"><span class="row__main"><span class="row__kind">profile</span><span class="row__summary">${text(p.primary_upstream || '—')}</span><span class="row__meta"><code>${id}</code> budget ${text(p.token_budget ?? '—')} · timeout ${text(p.timeout_seconds ?? '—')}s · fallback ${fallback}</span></span>${action}</li>`;
    })
    .join('');
  const upsertForm = caps.canManageGateway
    ? `<form class="search" data-form="gateway-profile-upsert"><label for="gw-pf-identifier">Identifier</label><input id="gw-pf-identifier" name="identifier" autocomplete="off" /><label for="gw-pf-primary">Primary upstream</label><input id="gw-pf-primary" name="primary_upstream" autocomplete="off" /><label for="gw-pf-fallback">Fallback chain (comma)</label><input id="gw-pf-fallback" name="fallback_chain" autocomplete="off" /><label for="gw-pf-tags">Capability tags (comma)</label><input id="gw-pf-tags" name="capability_tags" autocomplete="off" /><label for="gw-pf-budget">Token budget</label><input id="gw-pf-budget" name="token_budget" type="number" /><label for="gw-pf-timeout">Timeout seconds</label><input id="gw-pf-timeout" name="timeout_seconds" type="number" /><button type="submit">Upsert profile</button></form>`
    : '';
  sections.push(`<h3>Profiles</h3>${upsertForm}<ul class="rows">${profileRows || '<li class="muted">No profiles.</li>'}</ul>`);
  // Keys (list + issue form + one-time secret).
  const issued = gr.issuedSecret
    ? `<div class="notice"><p>The key was issued. It is shown <strong>once</strong> — save it now:</p><pre class="body">${text(gr.issuedSecret.key_id)}  ${text(gr.issuedSecret.secret)}</pre><button data-action="forget-gateway-resource-secret">I have saved it</button></div>`
    : '';
  const keyRows = (gr.keys ?? [])
    .map((key) => {
      const id = attributeValue(key.key_id);
      const action = caps.canManageGateway
        ? `<button data-action="revoke-gateway-resource-key" data-id="${id}">revoke</button>`
        : '';
      return `<li class="row"><span class="row__main"><span class="row__kind">key</span><span class="row__summary">${text(key.label || key.key_id)}</span><span class="row__meta"><code>${id}</code> · ${text(key.status || 'active')}</span></span>${action}</li>`;
    })
    .join('');
  const issueForm = caps.canManageGateway
    ? `<form class="search" data-form="gateway-resource-key-issue"><label for="gw-res-key-label">Label</label><input id="gw-res-key-label" name="label" placeholder="who/what uses this key" autocomplete="off" /><button type="submit">Issue key</button></form>`
    : '';
  sections.push(`<h3>Keys</h3>${issued}${issueForm}<ul class="rows">${keyRows || '<li class="muted">No keys.</li>'}</ul>`);
  // data_purge danger zone (separate, `gateway:admin`).
  const purgeArmed = gr.purgeArmed ? Date.now() < gr.purgeArmed.until : false;
  const purgeZone = caps.canPurgeGateway
    ? `<div class="card card--danger"><h3>data_purge (irreversible)</h3><p class="muted">Purges every captured record for the chosen key. This cannot be undone.</p><button data-action="arm-gateway-purge" class="${purgeArmed ? 'danger' : ''}">${purgeArmed ? 'armed' : 'arm purge'}</button><form class="search" data-form="gateway-purge"><label for="gw-purge-key">Key</label><select id="gw-purge-key" name="key_id">${(gr.keys ?? []).map((key) => `<option value="${attributeValue(key.key_id)}">${text(key.label || key.key_id)}</option>`).join('')}</select><label for="gw-purge-confirm">Type <code>PURGE ${text(who.tenantId)}</code> to confirm</label><input id="gw-purge-confirm" name="confirm" autocomplete="off" /><button type="submit">Purge</button></form></div>`
    : '<p class="badge badge--warn">Purging captured data needs <code>gateway:admin</code>.</p>';
  sections.push(`<h3>data_purge</h3>${purgeZone}`);
  return `<section class="card"><h2>Gateway resources</h2>${sections.join('')}</section>`;
}

/**
 * The chat console (ADR-093): one turn against the scope's memory. The turn
 * is read-only with respect to the corpus (a chat is an additive port); the
 * honest failure mode is a missing model, which is shown as such.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderChat(state) {
  const caps = stateCapabilities(state);
  if (!caps.canBrowse) {
    return `
<section class="card">
  <h2>Chat</h2>
  <p class="badge badge--warn">Chat needs <code>memory:read</code>.</p>
</section>`;
  }
  const sessions = (state.sessions ?? [])
    .map((session) => {
      const id = attributeValue(session.session_id);
      const selected = state.selectedSessionId === session.session_id ? ' selected' : '';
      return `<option value="${id}"${selected}>${text(session.session_id)}</option>`;
    })
    .join('');
  const turn = state.chat?.lastTurn;
  const error = state.chat?.lastError;
  const result = turn
    ? `
<div class="notice">
  <pre class="body">${text(turn.response)}</pre>
  ${
    (turn.tool_calls ?? []).length
      ? `<p class="muted">tools: ${(turn.tool_calls ?? [])
          .map((call) => `<code>${text(call.name ?? call.tool)}</code>`)
          .join(' ')}</p>`
      : ''
  }
  ${
    (turn.injected_memories ?? []).length
      ? `<p class="muted">injected: ${(turn.injected_memories ?? [])
          .map((id) => `<code>${text(id)}</code>`)
          .join(' ')}</p>`
      : ''
  }
  ${
    (turn.warnings ?? []).length
      ? `<p class="muted">${(turn.warnings ?? []).map((w) => `<span class="badge badge--warn">${text(w)}</span>`).join(' ')}</p>`
      : ''
  }
</div>`
    : '';
  const failure = error
    ? `<p class="badge badge--warn">${text(error.code)}: ${text(error.message)}${
        error.code === 'MODEL_UNAVAILABLE' ? ' — no model is wired; configure an LLM to enable chat.' : ''
      }</p>`
    : '';
  return `
<section class="card">
  <h2>Chat</h2>
  <p class="muted">A chat turn reads the scope's memory and appends to the session; it never edits a record.</p>
  <form class="search" data-form="chat-turn" ${state.chat?.busy ? 'data-busy="1"' : ''}>
    <label for="chat-session">Session</label>
    <select id="chat-session" name="session_id">${sessions || '<option value="">(no sessions)</option>'}</select>
    <label for="chat-message">Message</label>
    <textarea id="chat-message" name="message" rows="2" ${state.chat?.busy ? 'disabled' : ''}></textarea>
    <button type="submit" ${state.chat?.busy ? 'disabled' : ''}>${state.chat?.busy ? 'Thinking…' : 'Send'}</button>
  </form>
  ${result}
  ${failure}
</section>`;
}

/**
 * The OAuth console (ADR-094): the consent page, the token exchange, and the
 * token check — the three registered ops, with the console acting as the
 * resource owner (it holds the PKCE verifier between the two forms).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderOauth(state) {
  const caps = stateCapabilities(state);
  const issued = state.oauth?.issuedSecret
    ? `
<div class="notice">
  <p>The ${text(state.oauth.issuedSecret.kind === 'token' ? 'access token' : 'client secret')} was issued. It is shown <strong>once</strong> — save it now:</p>
  <pre class="body">${text(state.oauth.issuedSecret.id)}  ${text(state.oauth.issuedSecret.secret)}</pre>
  <button data-action="forget-oauth-secret">I have saved it</button>
</div>`
    : '';
  const pending = state.oauth?.pendingCode;
  return `
<section class="card">
  <h2>OAuth</h2>
  <p class="muted">Authorization code + PKCE (S256). Codes live 60s and are single-use; tokens live 3600s. State is in-process and lost on restart.</p>
  ${issued}
  <h3>Consent</h3>
  ${
    caps.canBrowse
      ? `
<form class="search" data-form="oauth-consent">
  <label for="consent-client">Client id</label>
  <input id="consent-client" name="client_id" autocomplete="off" />
  <label for="consent-redirect">Redirect URI</label>
  <input id="consent-redirect" name="redirect_uri" autocomplete="off" />
  <button type="submit">Approve (issue code)</button>
</form>
<p class="muted">Approving grants the scope <code>memory:read</code> to the client for one exchange.</p>
${
  pending
    ? `<div class="notice">
      <p>Code issued for <code>${text(pending.clientId)}</code>:</p>
      <pre class="body">${text(pending.code)}</pre>
      <p class="muted">The console holds the matching verifier; it is filled into the exchange below.</p>
    </div>`
    : ''
}`
      : '<p class="badge badge--warn">Consent needs <code>memory:read</code>.</p>'
  }
  <h3>Token exchange</h3>
  ${
    caps.canReadSystem
      ? `
<form class="search" data-form="oauth-token">
  <label for="token-client">Client id</label>
  <input id="token-client" name="client_id" autocomplete="off" />
  <label for="token-code">Code</label>
  <input id="token-code" name="code" autocomplete="off" />
  <label for="token-verifier">Code verifier</label>
  <input id="token-verifier" name="verifier" autocomplete="off" value="" />
  <label for="token-redirect">Redirect URI</label>
  <input id="token-redirect" name="redirect_uri" autocomplete="off" />
  <button type="submit">Exchange</button>
</form>`
      : '<p class="badge badge--warn">The exchange needs <code>system:read</code>.</p>'
  }
  <h3>Verify token</h3>
  ${
    caps.canSeeLogs
      ? `
<form class="search" data-form="oauth-verify">
  <label for="verify-token">Access token</label>
  <input id="verify-token" name="token" autocomplete="off" />
  <button type="submit">Verify</button>
</form>`
      : '<p class="badge badge--warn">Verifying needs <code>gateway:read</code>.</p>'
  }
</section>`;
}

/**
 * The ingested document sources (S12-A).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderDocuments(state) {
  const caps = stateCapabilities(state);
  const rows = (state.documents ?? [])
    .map((doc) => {
      const id = attributeValue(doc.document_id);
      return `
<li class="row">
  <button class="row__main" data-action="select-document" data-id="${id}">
    <span class="row__kind">${text(doc.media_type ?? 'document')}</span>
    <span class="row__summary">${text(doc.source_uri)}</span>
    <span class="row__meta">${text(doc.block_count)} blocks · rev ${text(
      doc.revision,
    )}${doc.stale ? ' · stale' : ''}</span>
  </button>
</li>`;
    })
    .join('');
  const detail = state.selectedDocument
    ? (() => {
        const doc = state.selectedDocument;
        const blocks = (doc.blocks?.items ?? []).slice(0, 50);
        const list = blocks
          .map((block) => {
            const body = block.text ?? '';
            return `<li class="block"><span class="badge badge--warn">${text(
              block.kind,
            )}</span>${body ? `<pre class="body">${text(body)}</pre>` : ''}</li>`;
          })
          .join('');
        return `
<h3>${text(doc.document_id)}</h3>
<p class="muted">completeness ${text(doc.completeness)} · etag <code>${text(
          doc.etag,
        )}</code></p>
<ul class="blocks">${list || '<li class="muted">No blocks.</li>'}</ul>`;
      })()
    : '<p class="muted">Select a document to see its blocks.</p>';
  const selectedDocId = attributeValue(state.selectedDocument?.document_id ?? '');
  const mediaOptions = DOC_MEDIA_TYPES.map(
    (type) => `<option value="${attributeValue(type)}">${text(type)}</option>`,
  ).join('');
  // ingest (document:index). The job check is an explicit "check again"
  // button — R3: the studio never polls a job.
  const ingestJob = state.assets?.docIngestJob;
  const ingest = caps.canIngestDocuments
    ? `
<form data-form="doc-ingest" class="asset-form">
  <h3>Ingest a source</h3>
  <p class="muted">The source is parsed asynchronously; use the check button for the job state.</p>
  <label for="ingest-url">Url</label>
  <input id="ingest-url" name="url" autocomplete="off" />
  <label for="ingest-ref">Source ref</label>
  <input id="ingest-ref" name="sourceRef" autocomplete="off" />
  <label for="ingest-media">Media type</label>
  <select id="ingest-media" name="mediaType"><option value="" disabled selected>choose</option>${mediaOptions}</select>
  <label for="ingest-profile">Parser profile</label>
  <input id="ingest-profile" name="parserProfile" autocomplete="off" required />
  <label for="ingest-revision">Revision label</label>
  <input id="ingest-revision" name="revision" autocomplete="off" placeholder="v1" />
  <label for="ingest-lang">Language hint</label>
  <input id="ingest-lang" name="languageHint" autocomplete="off" />
  <label for="ingest-schedule">Schedule (seconds, optional — a document watch)</label>
  <input id="ingest-schedule" name="schedule" type="number" min="1" step="1" />
  <button type="submit">Ingest</button>
</form>
${
    ingestJob
      ? `<p class="muted">Job <code>${text(ingestJob.jobId)}</code> — ${text(
          ingestJob.stage ?? 'unknown stage',
        )}${ingestJob.canonicalCommitted ? ' · committed' : ''}</p>
<button data-action="doc-ingest-job" data-id="${attributeValue(ingestJob.jobId)}">check again</button>`
      : ''
  }`
    : '<p class="badge badge--warn">You do not have <code>document:index</code>, so ingesting is unavailable.</p>';
  // Maintenance forms (all document:index).
  const modeOptions = REINDEX_MODES.map(
    (mode) => `<option value="${attributeValue(mode)}">${text(mode)}</option>`,
  ).join('');
  const maintenance = caps.canIngestDocuments
    ? `
<form data-form="doc-reindex" class="asset-form">
  <h3>Reindex</h3>
  <label for="reindex-id">Document id</label>
  <input id="reindex-id" name="documentId" value="${selectedDocId}" autocomplete="off" required />
  <label for="reindex-mode">Mode</label>
  <select id="reindex-mode" name="mode"><option value="" disabled selected>choose</option>${modeOptions}</select>
  <button type="submit">Reindex</button>
</form>
<form data-form="doc-tags" class="asset-form">
  <h3>Set tags (replace)</h3>
  <label for="tags-id">Document id</label>
  <input id="tags-id" name="documentId" value="${selectedDocId}" autocomplete="off" required />
  <label for="tags-list">Tags (comma separated)</label>
  <input id="tags-list" name="tags" autocomplete="off" required />
  <button type="submit">Set tags</button>
</form>
<form data-form="doc-tags-batch" class="asset-form">
  <h3>Set tags (batch)</h3>
  <p class="muted">One line per document: <code>document_id=tag1,tag2</code></p>
  <label for="tags-batch-lines">Entries</label>
  <textarea id="tags-batch-lines" name="lines" rows="4" required></textarea>
  <button type="submit">Apply batch</button>
</form>
<form data-form="doc-attrs" class="asset-form">
  <h3>Set attributes (replace)</h3>
  <p class="muted">One line per pair: <code>key=value</code></p>
  <label for="attrs-id">Document id</label>
  <input id="attrs-id" name="documentId" value="${selectedDocId}" autocomplete="off" required />
  <label for="attrs-lines">Pairs</label>
  <textarea id="attrs-lines" name="attrs" rows="4"></textarea>
  <button type="submit">Set attributes</button>
</form>`
    : '';
  // Remove (document:index_admin — action-level, independent of document:index).
  const removeArmed = state.assets?.docRemoveArmed;
  const remove = caps.canRemoveSources
    ? `
<form data-form="doc-remove" class="asset-form">
  <h3>Remove a source</h3>
  <p class="muted">${text(DOC_REMOVE_TOMBSTONE_NOTE)}</p>
  <label for="remove-id">Document id</label>
  <input id="remove-id" name="documentId" value="${selectedDocId}" autocomplete="off" required />
  <label for="remove-confirm">Type the document id to confirm</label>
  <input id="remove-confirm" name="confirmId" autocomplete="off" required />
  ${
    removeArmed
      ? `<button type="submit" data-armed="true">confirm? ${text(removeArmed.id)}</button>`
      : '<button type="submit" data-armed="false">Remove</button>'
  }
</form>`
    : caps.canIngestDocuments
      ? '<p class="badge badge--warn">You do not have <code>document:index_admin</code>, so removing a source is unavailable.</p>'
      : '';
  // Analysis (document:analyze).
  const preview = caps.canAnalyzeDocuments
    ? `
<form data-form="doc-parse-preview" class="asset-form">
  <h3>Parse preview</h3>
  <p class="muted">Parsed without persisting anything.</p>
  <label for="preview-url">Url</label>
  <input id="preview-url" name="url" autocomplete="off" />
  <label for="preview-ref">Source ref</label>
  <input id="preview-ref" name="sourceRef" autocomplete="off" />
  <label for="preview-media">Media type</label>
  <select id="preview-media" name="mediaType"><option value="" disabled selected>choose</option>${mediaOptions}</select>
  <label for="preview-profile">Parser profile</label>
  <input id="preview-profile" name="parserProfile" autocomplete="off" required />
  <label for="preview-bytes">Max bytes (optional)</label>
  <input id="preview-bytes" name="maxBytes" type="number" min="1" step="1" />
  <button type="submit">Preview</button>
</form>
${
    state.assets?.docPreview
      ? `<h3>Preview</h3>
<p class="muted">parser <code>${text(state.assets.docPreview.parser_id ?? '')}</code> · completeness ${text(
        state.assets.docPreview.completeness ?? '',
      )}</p>
<ul class="blocks">${(state.assets.docPreview.blocks ?? [])
      .slice(0, 20)
      .map((block) => `<li class="block"><span class="badge">${text(block.kind)}</span>${
        block.text ? `<pre class="body">${text(block.text)}</pre>` : ''
      }</li>`)
      .join('') || '<li class="muted">No blocks.</li>'}</ul>`
      : ''
  }`
    : '<p class="badge badge--warn">You do not have <code>document:analyze</code>, so a parse preview is unavailable.</p>';
  // Search (document:read — the scope of the list itself).
  const search = caps.canBrowseDocuments
    ? `
<form data-form="doc-search" class="asset-form">
  <h3>Search blocks</h3>
  <label for="search-query">Query</label>
  <input id="search-query" name="query" autocomplete="off" required />
  <label for="search-refs">Document refs (comma separated, optional)</label>
  <input id="search-refs" name="documentRefs" autocomplete="off" />
  <label for="search-langs">Languages (comma separated, optional)</label>
  <input id="search-langs" name="languages" autocomplete="off" />
  <button type="submit">Search</button>
</form>
${
    state.assets?.docSearch
      ? `<h3>Search results</h3>
<ul class="rows">${(state.assets.docSearch.items ?? [])
        .slice(0, 20)
        .map((hit) => `<li class="row">
<span class="row__kind">${text(hit.kind)}</span>
<span class="row__summary">${text(hit.snippet ?? '')}</span>
<span class="row__meta">${text(hit.document_id)} · ${text(hit.block_id)}</span>
</li>`)
        .join('') || '<li class="muted">No hits.</li>'}</ul>`
      : ''
  }`
    : '';
  const audit = state.assets?.docLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.docLastAction.op)}</code> — ${text(
        state.assets.docLastAction.message,
      )}</p>`
    : '';
  // The full `document.*` operation surface beyond the forms above, each panel
  // gated by its registry `required_scopes` (I-4). Results land in the shared
  // `docOps` slot.
  const docOps = `
<h3>Document Intelligence operations</h3>
${
    caps.canBrowseDocuments
      ? `${renderGenericOpPanel('doc-compare-revisions', 'document.compare_revisions', 'Compare revisions', '{"from": "...", "to": "..."}', 'docOps')}
${renderGenericOpPanel('doc-download', 'document.download', 'Download', '{"document_id": "..."}', 'docOps')}
${renderGenericOpPanel('doc-source-span', 'document.get_source_span', 'Get source span', '{"document_id": "...", "span": {"line_start": 1, "line_end": 40, "byte_start": 0, "byte_end": 10000}, "max_bytes": 10000}', 'docOps')}
${renderGenericOpPanel('doc-layers', 'document.layers', 'Layers', '{"document_id": "..."}', 'docOps')}`
      : ''
  }
${
    caps.canIngestDocuments
      ? `${renderGenericOpPanel('doc-cancel-ingest-job', 'document.cancel_ingest_job', 'Cancel ingest job', '{"job_id": "...", "reason": "..."}', 'docOps')}
${renderGenericOpPanel('doc-describe-media', 'document.describe_media', 'Describe media', '{"capability": "...", "source": {"source_uri": "https://example.com/file.pdf", "artifact_ref": "...", "content_hash": "sha256:...", "media_type": "application/pdf", "revision": "1"}}', 'docOps')}`
      : ''
  }
${
    caps.canRemoveSources
      ? renderGenericOpPanel('doc-invalidate-revision', 'document.invalidate_revision', 'Invalidate revision', '{"document_id": "...", "expected_etag": "...", "reason": "..."}', 'docOps')
      : ''
  }
${
    caps.canAnalyzeDocuments
      ? `${renderGenericOpPanel('doc-design-gaps', 'document.design_gaps', 'Design gaps', '{"design_ref": "...", "repository_id": "default", "revision": "@cwd"}', 'docOps')}
${renderGenericOpPanel('doc-verify-design', 'document.verify_design', 'Verify design', '{"design_ref": "...", "repository_id": "default", "revision": "@cwd"}', 'docOps')}
${renderGenericOpPanel('doc-verify-consistency', 'document.verify_consistency', 'Verify consistency', '{"document_refs": [], "max_findings": 50, "compare_code": true}', 'docOps')}
${renderGenericOpPanel('doc-extract-relations', 'document.extract_relations', 'Extract relations', '{"document_id": "...", "extractor_profile": "...", "relation_kinds": [], "page": {"limit": 20}, "target_tenant_id": "...", "target_project_id": "..."}', 'docOps')}
${renderGenericOpPanel('doc-architecture-doc', 'document.generate_architecture_doc', 'Generate architecture doc', '{"repository_id": "default", "revision": "@cwd"}', 'docOps')}`
      : ''
  }`;
  // The shared `docOps` slot: the result of the last invoked document
  // operation (the generic panels land here, like the code/trace pages).
  const docOpsHtml = state.docOps
    ? `<h3>Operation result</h3><pre class="result">${text(
        JSON.stringify(state.docOps, null, 2),
      )}</pre>`
    : '';
  return `
<section class="card">
  <h2>Documents</h2>
  ${
    caps.canBrowseDocuments
      ? `<p class="muted">${text((state.documents ?? []).length)} source(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>document:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No documents.</li>'}</ul>
  ${detail}
  ${ingest}
  ${maintenance}
  ${remove}
  ${preview}
  ${search}
  ${docOps}
  ${docOpsHtml}
  ${audit}
</section>`;
}

/**
 * The registered skills and one skill's SKILL.md (S12-A).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderSkills(state) {
  const caps = stateCapabilities(state);
  const directSkills = state.directSkills ?? [];
  const rows = (state.skills ?? [])
    .map((skill) => {
      const name = attributeValue(skill.name);
      return `
<li class="row">
  <button class="row__main" data-action="select-skill" data-name="${name}">
    <span class="row__kind">skill</span>
    <span class="row__summary">${text(skill.description ?? skill.name)}</span>
    <span class="row__meta">v${text(skill.version)}</span>
  </button>
  <code class="row__uri">${text(skill.uri)}</code>
</li>`;
    })
    .join('');
  const directRows = directSkills
    .map((skill) => `
<li class="row">
  <button class="row__main" data-action="select-direct-skill" data-id="${attributeValue(skill.skill_id)}">
    <span class="row__kind">direct</span>
    <span class="row__summary">${text(skill.name)}</span>
    <span class="row__meta">${text(skill.source_kind)}</span>
  </button>
</li>`)
    .join('');
  const detail = state.selectedSkill
    ? `
<h3>${text(state.selectedSkill.name)}</h3>
<p class="muted">v${text(state.selectedSkill.version)} · digest <code>${text(
      state.selectedSkill.digest,
    )}</code></p>
${
  Array.isArray(state.selectedSkill.requires) && state.selectedSkill.requires.length
    ? `<p>Requires: ${state.selectedSkill.requires
        .map((token) => `<span class="badge">${text(token)}</span>`)
        .join(' ')}</p>`
    : ''
}
<pre class="body">${text(state.selectedSkill.body ?? '')}</pre>`
    : '<p class="muted">Select a skill to read its SKILL.md.</p>';
  const directDetail = state.selectedDirectSkill
    ? `<h3>${text(state.selectedDirectSkill.name)}</h3>
<p class="muted">Direct store · ${text(state.selectedDirectSkill.source_kind)}</p>
<pre class="body">${text(state.selectedDirectSkill.content ?? '')}</pre>`
    : '';
  // The two create surfaces, side by side, each with its honest note (Q1).
  // No update or remove controls: they are refused by the W-4.5
  // sole-mutation-entry policy (I-4: no button that always fails).
  const create = caps.canManageSkills
    ? `
<form data-form="skill-create" class="asset-form">
  <h3>Create a skill (direct)</h3>
  <p class="muted">${text(SKILL_DIRECT_STORE_NOTE)}</p>
  <label for="skill-id">Skill id (optional — generated when empty)</label>
  <input id="skill-id" name="skillId" autocomplete="off" />
  <label for="skill-name">Name</label>
  <input id="skill-name" name="name" autocomplete="off" required />
  <label for="skill-source">Source (optional)</label>
  <input id="skill-source" name="source" autocomplete="off" />
  <label for="skill-content">SKILL.md body</label>
  <textarea id="skill-content" name="content" rows="4" required></textarea>
  <button type="submit">Create</button>
</form>`
    : caps.canRegisterSkill || caps.canBrowse
      ? '<p class="badge badge--warn">You do not have <code>skill:write</code>, so the direct create is unavailable.</p>'
      : '';
  const register = caps.canRegisterSkill
    ? `
<form data-form="skill-register" class="asset-form">
  <h3>Register a skill (procedure pipeline)</h3>
  <p class="muted">${text(SKILL_REGISTER_PIPELINE_NOTE)}</p>
  <label for="reg-name">Name</label>
  <input id="reg-name" name="name" autocomplete="off" required />
  <label for="reg-desc">One-line description</label>
  <input id="reg-desc" name="description" autocomplete="off" required />
  <label for="reg-requires">Requires (capability tokens, comma separated, optional)</label>
  <input id="reg-requires" name="requires" autocomplete="off" />
  <label for="reg-body">SKILL.md body</label>
  <textarea id="reg-body" name="body" rows="4" required></textarea>
  <button type="submit">Register</button>
</form>`
    : caps.canManageSkills || caps.canBrowse
      ? '<p class="badge badge--warn">You do not have <code>memory:procedure_write</code>, so the pipeline register is unavailable.</p>'
      : '';
  const directFindHtml = caps.canReadSkills && state.assets?.skillFindDirect != null
    ? `<h3>Direct-store matches</h3>
<ul class="rows">${(state.assets.skillFindDirect ?? []).map((skill) => `<li class="row"><button class="row__main" data-action="select-direct-skill" data-id="${attributeValue(skill.skill_id)}"><span class="row__kind">direct</span><span class="row__summary">${text(skill.name)}</span><span class="row__meta">${text(skill.source_kind)}</span></button></li>`).join('') || '<li class="muted">No direct-store matches.</li>'}</ul>`
    : '';
  // Read-side ops (memory:read): validate / audit / find.
  const readOps = caps.canBrowse
    ? `
<form data-form="skill-validate" class="asset-form">
  <h3>Validate a SKILL.md body</h3>
  <label for="validate-body">Body</label>
  <textarea id="validate-body" name="body" rows="3" required></textarea>
  <button type="submit">Validate</button>
</form>
${
    state.assets?.skillValidate
      ? `<p class="muted">Result: ${text(state.assets.skillValidate.valid ? 'valid' : 'invalid')}</p>
<ul class="blocks">${(state.assets.skillValidate.violations ?? [])
        .map((violation) => `<li class="muted">${text(violation.code)} — ${text(
          violation.field,
        )}: ${text(violation.message)}</li>`)
        .join('')}</ul>`
      : ''
  }
<form data-form="skill-audit" class="asset-form">
  <h3>Audit a skill</h3>
  <label for="audit-name">Skill name</label>
  <input id="audit-name" name="name" value="${attributeValue(
    state.selectedSkill?.name ?? '',
  )}" autocomplete="off" required />
  <button type="submit">Audit</button>
</form>
${
    state.assets?.skillAudit
      ? `<p class="muted">Audit of <code>${text(state.assets.skillAudit.name ?? '')}</code>${
          state.assets.skillAudit.owner
            ? ` · owner <code>${text(state.assets.skillAudit.owner)}</code>`
            : ''
        }</p>
<ul class="blocks">${(state.assets.skillAudit.entries ?? [])
        .map((entry) => `<li class="muted">v${text(entry.version)} ${text(entry.action)} by ${text(
          entry.writer,
        )} at ${text(entry.at)}</li>`)
        .join('') || '<li class="muted">No entries.</li>'}</ul>`
      : ''
  }
<form data-form="skill-find" class="asset-form">
  <h3>Find skills</h3>
  <label for="find-query">Query</label>
  <input id="find-query" name="query" autocomplete="off" required />
  <label for="find-max">Max results (1–${text(SKILL_FIND_MAX)}, optional)</label>
  <input id="find-max" name="maxResults" type="number" min="1" max="${text(SKILL_FIND_MAX)}" step="1" />
  <button type="submit">Find</button>
</form>
${
    state.assets?.skillFind
      ? `<h3>Find results</h3>
<ul class="rows">${(state.assets.skillFind ?? [])
        .slice(0, 20)
        .map((hit) => `<li class="row">
<span class="row__kind">skill</span>
<span class="row__summary">${text(hit.name)}</span>
<span class="row__meta">v${text(hit.version)} · ${text(hit.abstract_line ?? '')}</span>
</li>`)
        .join('') || '<li class="muted">No hits.</li>'}</ul>`
      : ''
  }
${directFindHtml}`
    : '';
  const immutability =
    caps.canManageSkills || caps.canRegisterSkill || caps.canBrowse
      ? `<p class="muted">${text(SKILL_IMMUTABLE_NOTE)}</p>`
      : '';
  const audit = state.assets?.skillLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.skillLastAction.op)}</code> — ${text(
        state.assets.skillLastAction.message,
      )}</p>`
    : '';
  return `
<section class="card">
  <h2>Skills</h2>
  ${
    caps.canBrowse
      ? `<p class="muted">${text((state.skills ?? []).length)} skill(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No skills.</li>'}</ul>
  ${detail}
  ${caps.canReadSkills ? `<h3>Direct store (${directSkills.length})</h3><ul class="rows">${directRows || '<li class="muted">No direct-store skills.</li>'}</ul>${directDetail}` : ''}
  ${create}
  ${register}
  ${readOps}
  ${immutability}
  ${audit}
</section>`;
}

/**
 * The job index (S12-A).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderJobs(state) {
  const caps = stateCapabilities(state);
  const rows = (state.jobs ?? [])
    .map((job) => {
      const id = attributeValue(job.job_id);
      const selected = state.selectedJob === job ? ' is-selected' : '';
      return `
<li class="row${selected}">
  <button class="row__main" data-action="select-job" data-id="${id}">
    <span class="row__kind">${text(job.kind)}</span>
    <span class="row__summary">${text(job.stage)}</span>
    <span class="row__meta">${text(job.canonical_committed ? 'committed' : 'not committed')}</span>
  </button>
</li>`;
    })
    .join('');
  const detail = state.selectedJob
    ? `
<h3>${text(state.selectedJob.job_id)}</h3>
<p class="muted">${text(state.selectedJob.kind)} · ${text(state.selectedJob.stage)}</p>
${
  Array.isArray(state.selectedJob.diagnostics)
    ? `<ul class="facts">${state.selectedJob.diagnostics
        .map((line) => `<li>${text(line)}</li>`)
        .join('')}</ul>`
    : ''
}`
    : '';
  const kindOptions = JOB_KINDS.map(
    (kind) => `<option value="${text(kind)}">${text(kind)}</option>`,
  ).join('');
  const runForm = caps.canManageJobs
    ? `
<form data-form="job-run" class="asset-form">
  <h3>Run a maintenance job</h3>
  <p class="muted">Runs synchronously; a kind this build cannot run is reported as <code>CAPABILITY_UNAVAILABLE</code>, never a silent success.</p>
  <label>Job kind
    <select name="kind">${kindOptions}</select>
  </label>
  <button type="submit">Run job</button>
</form>`
    : '';
  const runResult = state.jobRunResult;
  const runReceipt = runResult
    ? `
<h3>Last run</h3>
<p class="muted"><code>${text(runResult.job_id ?? '—')}</code> · ${text(runResult.kind ?? '—')} · ${text(runResult.status ?? '—')}</p>
${runResult.summary ? `<p>${text(runResult.summary)}</p>` : ''}
<p class="muted">touched: ${text(runResult.touched ?? '—')} · checkpoint: ${text(runResult.checkpoint ?? '—')}</p>`
    : '';
  const selectedJobId = state.selectedJob?.job_id ?? '';
  const cancelArmed = state.assets?.jobCancelArmed;
  const cancelForm = caps.canManageJobs && state.selectedJob
    ? `
<form data-form="job-cancel" class="asset-form${cancelArmed ? ' armed' : ''}" data-armed="${cancelArmed ? 'true' : 'false'}">
  <h3>Cancel the selected job</h3>
  <label>Target: <code>${text(selectedJobId)}</code></label>
  ${
    cancelArmed
      ? `<label for="job-cancel-confirm">Type the job id to confirm: <code>${text(selectedJobId)}</code></label>
  <input id="job-cancel-confirm" name="confirmId" autocomplete="off" />`
      : ''
  }
  <button type="submit">${cancelArmed ? 'Confirm cancellation' : 'Cancel (the first click arms)'}</button>
</form>`
    : '';
  const audit = state.assets?.jobsLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.jobsLastAction.op)}</code> — ${text(state.assets.jobsLastAction.message)}</p>`
    : '';
  return `
<section class="card">
  <h2>Jobs</h2>
  ${
    caps.canReadSystem
      ? `<p class="muted">${text((state.jobs ?? []).length)} job(s)</p>`
      : '<p class="badge badge--warn">You do not have <code>system:read</code>, so nothing is shown.</p>'
  }
  <ul class="rows">${rows || '<li class="muted">No jobs.</li>'}</ul>
  ${detail}
  ${runReceipt}
  ${runForm}
  ${cancelForm}
  ${audit}
</section>`;
}

/**
 * The `ukma://` namespace console (S12-A): ls, tree and grep over the
 * caller's own scope.
 *
 * @param {object} state
 * @param {{tenantId: string, projectId: string}} who
 * @returns {string}
 */
export function renderNamespace(state, who) {
  const caps = stateCapabilities(state);
  const ns = state.namespace ?? {};
  const defaultUri = `ukma://${who.tenantId}/${who.projectId}`;
  const childRows = (ns.children ?? [])
    .map((child) => `<li><code>${text(child.uri)}</code> <span class="badge">${text(child.kind)}</span></li>`)
    .join('');
  const treeRows = (ns.treeEntries ?? [])
    .map(
      (entry) =>
        `<li>${'&nbsp;'.repeat(entry.depth ?? 0)}<code>${text(entry.uri)}</code></li>`,
    )
    .join('');
  const matchRows = (ns.matches ?? [])
    .map(
      (match) =>
        `<li><code>${text(match.uri ?? match.path)}</code>${
          match.text ? `<pre class="body">${text(match.text)}</pre>` : ''
        }</li>`,
    )
    .join('');
  // T3.4: the seven write forms (gated by namespace:write ∧ namespace:read).
  const defaultRes = `ukma://${who.tenantId}/${who.projectId}/memory/entity-1`;
  const writeForms = `
<form class="search" data-form="ns-write">
  <label for="nsw-uri">Resource</label>
  <input id="nsw-uri" name="uri" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsw-cf">content_ref</label>
  <input id="nsw-cf" name="content_ref" autocomplete="off" />
  <label for="nsw-et">etag</label>
  <input id="nsw-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-write">write</button>
</form>
<form class="search" data-form="ns-edit">
  <label for="nse-uri">Resource</label>
  <input id="nse-uri" name="uri" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nse-old">old</label>
  <input id="nse-old" name="old_string" autocomplete="off" />
  <label for="nse-new">new</label>
  <input id="nse-new" name="new_string" autocomplete="off" />
  <label for="nse-ra"><input id="nse-ra" name="replace_all" type="checkbox" /> replace all</label>
  <label for="nse-et">etag</label>
  <input id="nse-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-edit">edit</button>
</form>
<form class="search" data-form="ns-mkdir">
  <label for="nsm-uri">Directory</label>
  <input id="nsm-uri" name="uri" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsm-et">etag</label>
  <input id="nsm-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-mkdir">mkdir</button>
</form>
<form class="search" data-form="ns-attrs">
  <label for="nsa-uri">Resource</label>
  <input id="nsa-uri" name="uri" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsa-attrs">attrs (key=value per line)</label>
  <textarea id="nsa-attrs" name="attrs" rows="2" autocomplete="off"></textarea>
  <label for="nsa-et">etag</label>
  <input id="nsa-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-attrs">set attrs</button>
</form>
<form class="search" data-form="ns-move">
  <label for="nsmv-src">source</label>
  <input id="nsmv-src" name="source" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsmv-tgt">target</label>
  <input id="nsmv-tgt" name="target" autocomplete="off" />
  <label for="nsmv-et">etag</label>
  <input id="nsmv-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-move">move</button>
</form>
<form class="search" data-form="ns-copy">
  <label for="nsc-src">source</label>
  <input id="nsc-src" name="source" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsc-tgt">target</label>
  <input id="nsc-tgt" name="target" autocomplete="off" />
  <label for="nsc-et">etag</label>
  <input id="nsc-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-copy">copy</button>
</form>
<form class="search" data-form="ns-remove">
  <label for="nsr-uri">Resource</label>
  <input id="nsr-uri" name="uri" value="${attributeValue(defaultRes)}" autocomplete="off" />
  <label for="nsr-cf">confirm URI</label>
  <input id="nsr-cf" name="confirm_uri" autocomplete="off" />
  <label for="nsr-et">etag</label>
  <input id="nsr-et" name="expected_etag" autocomplete="off" />
  <button type="submit" data-action="ns-remove">remove</button>
</form>`;
  const writeSection = caps.canManageNamespaceWrites
    ? `<h3>Write ops <span class="badge">namespace:write ∧ namespace:read</span></h3>
${writeForms}
${ns.lastWrite ? `<p class="muted">Last write: <code>${text(ns.lastWrite.op)}</code></p>` : ''}`
    : '<p class="badge badge--warn">You do not have <code>namespace:write</code> and <code>namespace:read</code>, so the write forms are hidden.</p>';
  return `
<section class="card">
  <h2>Namespace</h2>
  ${
    caps.canReadSystem
      ? `
<form class="search" data-form="namespace-ns">
  <label for="ns-uri">URI</label>
  <input id="ns-uri" name="uri" value="${attributeValue(defaultUri)}" autocomplete="off" />
  <label for="ns-depth">Depth</label>
  <input id="ns-depth" name="depth" value="2" />
  <button type="submit" data-action="ns-ls">ls</button>
  <button type="button" data-action="ns-tree">tree</button>
</form>
<form class="search" data-form="namespace-grep">
  <label for="ns-pattern">Grep</label>
  <input id="ns-pattern" name="pattern" placeholder="a pattern" autocomplete="off" />
  <button type="submit" data-action="ns-grep">grep</button>
</form>
<p class="muted">${text(ns.lastOp ?? 'no operation yet')}</p>
<ul class="ns-results">${childRows}${treeRows}${matchRows}</ul>`
      : '<p class="badge badge--warn">You do not have <code>system:read</code>, so nothing is shown.</p>'
  }
  ${writeSection}
</section>`;
}

/**
 * The monitoring console: the storage profile and the metrics snapshot
 * (S12-A). Offered to a `system:read` principal.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderMonitoring(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadSystem) {
    return `
<section class="card">
  <h2>Monitoring</h2>
  <p class="badge badge--warn">You do not have <code>system:read</code>, so nothing is shown.</p>
</section>`;
  }
  const storage = state.storage;
  const metrics = state.metrics;
  const classRows = (metrics?.classes ?? [])
    .map(
      (row) =>
        `<tr><th scope="row">${text(row.class)}</th><td>${text(row.success)}</td><td>${text(row.failure)}</td></tr>`,
    )
    .join('');
  return `
<section class="card">
  <h2>Monitoring</h2>
  ${
    storage
      ? `
<table class="kv">
  <tr><th scope="row">Profile</th><td>${text(storage.profile)}</td></tr>
  <tr><th scope="row">Durable</th><td>${text(storage.durable ? 'yes' : 'no')}</td></tr>
  <tr><th scope="row">Encryption</th><td>${text(storage.encryption)}</td></tr>
  <tr><th scope="row">Adapters</th><td>${storage.adapters.map((a) => `<code>${text(a)}</code>`).join(' ') || '—'}</td></tr>
</table>
${
  storage.warnings.length
    ? `<ul class="facts">${storage.warnings.map((w) => `<li>${text(w)}</li>`).join('')}</ul>`
    : ''
}`
      : '<p class="muted">No storage status yet.</p>'
  }
  ${
    metrics
      ? `
<p class="muted">${text(metrics.totalSuccess)} success · ${text(metrics.totalFailure)} failure</p>
${classRows ? `<table class="kv">${classRows}</table>` : ''}`
      : ''
  }
</section>`;
}

/**
 * The gateway request-log console (S12-A). Offered to a `gateway:read`
 * principal; the body is the privacy-redacted text the gateway stored.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderLogs(state) {
  const caps = stateCapabilities(state);
  if (!caps.canSeeLogs) {
    return `
<section class="card">
  <h2>Request logs</h2>
  <p class="badge badge--warn">You do not have <code>gateway:read</code>, so nothing is shown.</p>
</section>`;
  }
  const logs = state.logs ?? {};
  const bounds = logPageBounds(logs);
  const rows = (logs.rows ?? [])
    .map((log) => {
      const latency =
        typeof log.latency_ms === 'number' ? `${text(log.latency_ms)}ms` : '—';
      return `
<tr>
  <td>${text(log.at)}</td>
  <td><code>${text(log.key_id)}</code></td>
  <td><span class="badge">${text(log.outcome)}</span></td>
  <td>${text(log.model ?? '—')}</td>
  <td>${text(latency)}</td>
</tr>`;
    })
    .join('');
  return `
<section class="card">
  <h2>Request logs</h2>
  <form class="search" data-form="logs">
    <label for="log-key">Key</label>
    <input id="log-key" name="key_id" autocomplete="off" />
    <label for="log-outcome">Outcome</label>
    <select id="log-outcome" name="outcome">
      <option value="">any</option>
      ${LOG_OUTCOMES.map((outcome) => `<option value="${text(outcome)}">${text(outcome)}</option>`).join('')}
    </select>
    <label for="log-from">From</label>
    <input id="log-from" name="from" autocomplete="off" />
    <label for="log-to">To</label>
    <input id="log-to" name="to" autocomplete="off" />
    <button type="submit">Filter</button>
    <button type="button" data-action="logs-prev" ${bounds.prev === null ? 'disabled' : ''}>prev</button>
    <button type="button" data-action="logs-next" ${bounds.next === null ? 'disabled' : ''}>next</button>
  </form>
  <p class="muted">${text(logs.rows.length)} of ${text(logs.total)} record(s)</p>
  <table class="kv">
    <thead><tr><th>At</th><th>Key</th><th>Outcome</th><th>Model</th><th>Latency</th></tr></thead>
    ${rows || '<tr><td colspan="5" class="muted">No records.</td></tr>'}
  </table>
</section>`;
}

/**
 * The resource-watch console (S12-A): registered watches, and a
 * registration form offered only to a `document:index` principal.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderWatches(state) {
  const caps = stateCapabilities(state);
  const canManage = caps.canManageWatches;
  const rows = (state.watches ?? [])
    .map((watch) => {
      const id = attributeValue(watch.watch_id);
      return `
<li class="row">
  <span class="row__main">
    <span class="row__kind">watch</span>
    <span class="row__summary">${text(watch.url)}</span>
    <span class="row__meta">every ${text(watch.schedule_seconds)}s${watch.stale ? ' · stale' : ''}</span>
  </span>
  ${canManage ? `<button data-action="unwatch" data-id="${id}">unwatch</button>` : ''}
</li>`;
    })
    .join('');
  return `
<section class="card" id="asset-watches">
  <h2>Watches</h2>
  <p class="muted">${text((state.watches ?? []).length)} registered</p>
  <ul class="rows">${rows || '<li class="muted">No watches.</li>'}</ul>
  ${
    canManage
      ? `
<form class="search" data-form="watch">
  <label for="watch-url">URL</label>
  <input id="watch-url" name="url" autocomplete="off" />
  <label for="watch-ref">Source ref</label>
  <input id="watch-ref" name="source_ref" autocomplete="off" />
  <label for="watch-schedule">Schedule (s, &ge;300)</label>
  <input id="watch-schedule" name="schedule" value="3600" />
  <button type="submit">Watch</button>
</form>`
      : '<p class="badge badge--warn">Registration needs <code>document:index</code>.</p>'
  }
</section>`;
}

/**
 * The context-compilation console (S12-A): compile the scope's memory into
 * a `wiki`, `knowledge_graph` or `daily_report` artifact and show it.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderCompile(state) {
  const caps = stateCapabilities(state);
  if (!caps.canBrowse) {
    return `
<section class="card">
  <h2>Compile</h2>
  <p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>
</section>`;
  }
  const compiled = state.compile;
  return `
<section class="card">
  <h2>Compile</h2>
  <form class="search" data-form="compile">
    <label for="compile-kind">Kind</label>
    <select id="compile-kind" name="kind">
      ${COMPILE_KINDS.map((kind) => `<option value="${text(kind)}">${text(kind)}</option>`).join('')}
    </select>
    <label for="compile-since">Since</label>
    <input id="compile-since" name="since" autocomplete="off" placeholder="RFC3339, optional" />
    <button type="submit">Compile</button>
  </form>
  ${
    compiled
      ? `
<p class="muted">${text(compiled.kind)} · <code>${text(compiled.uri)}</code></p>
<p><strong>${text(compiled.title)}</strong></p>
<pre class="body">${text(compiled.markdown)}</pre>`
      : '<p class="muted">Nothing compiled yet.</p>'
  }
</section>`;
}

/**
 * The ACL console (S12-A): groups, memberships and grants. Offered only to
 * a `system:key_admin` principal. The server has no grant-list operation,
 * so the grant table shows what this console issued, labelled as such.
 *
 * @param {object} state
 * @param {{tenantId: string}} who
 * @returns {string}
 */
export function renderAcl(state, who) {
  const caps = stateCapabilities(state);
  if (!caps.canKeyAdmin) {
    return `
<section class="card">
  <h2>ACL</h2>
  <p class="badge badge--warn">You do not have <code>system:key_admin</code>, so the ACL console is not offered.</p>
</section>`;
  }
  const acl = state.acl ?? {};
  const groupRows = (acl.groups ?? [])
    .map((group) => {
      const id = attributeValue(group.group_id);
      const selected = group.group_id === acl.selectedGroupId ? ' is-selected' : '';
      return `
<li class="row${selected}">
  <button class="row__main" data-action="select-group" data-id="${id}">
    <span class="row__kind">group</span>
    <span class="row__summary">${text(group.name)}</span>
    <span class="row__meta">${text(group.member_count)} member(s)</span>
  </button>
  <button data-action="delete-group" data-id="${id}">delete</button>
</li>`;
    })
    .join('');
  const memberRows = (acl.members ?? [])
    .map(
      (member) => `
<li class="row">
  <span class="row__summary">${text(member)}</span>
  <button data-action="remove-member" data-id="${attributeValue(member)}">remove</button>
</li>`,
    )
    .join('');
  const grantRows = (acl.grants ?? [])
    .map((grant) => {
      const id = attributeValue(grant.grantId);
      return `
<li class="row${grant.revoked ? ' is-muted' : ''}">
  <span class="row__main">
    <span class="row__kind">${grant.revoked ? 'revoked' : 'active'}</span>
    <span class="row__summary"><code>${text(grant.prefix)}</code></span>
    <span class="row__meta">${(grant.actions ?? []).map(text).join(' · ')}${grant.group ? ` · group ${text(grant.group)}` : ''}</span>
  </span>
  ${grant.revoked ? '' : `<button data-action="revoke-grant" data-id="${id}">revoke</button>`}
</li>`;
    })
    .join('');
  return `
<section class="card">
  <h2>ACL</h2>
  <form class="search" data-form="acl-select">
    <label for="acl-account">Account</label>
    <input id="acl-account" name="account_id" autocomplete="off" />
    <button type="submit">List groups</button>
  </form>
  <form class="search" data-form="acl-group">
    <label for="acl-group-id">Group id</label>
    <input id="acl-group-id" name="group_id" autocomplete="off" />
    <label for="acl-group-name">Name</label>
    <input id="acl-group-name" name="name" autocomplete="off" />
    <button type="submit">Create group</button>
  </form>
  <ul class="rows">${groupRows || '<li class="muted">No groups yet.</li>'}</ul>
  ${
    acl.selectedGroupId
      ? `
<h3>Members of ${text(acl.selectedGroupId)}</h3>
<ul class="rows">${memberRows || '<li class="muted">No members.</li>'}</ul>
<form class="search" data-form="acl-member">
  <label for="acl-member-action">Action</label>
  <select id="acl-member-action" name="action">
    <option value="add">add</option>
    <option value="remove">remove</option>
  </select>
  <label for="acl-member-user">User id</label>
  <input id="acl-member-user" name="user_id" autocomplete="off" />
  <button type="submit">Apply</button>
</form>`
      : ''
  }
  <form class="search" data-form="acl-grant">
    <label for="acl-grant-account">Account</label>
    <input id="acl-grant-account" name="account_id" autocomplete="off" />
    <label for="acl-grant-id">Grant id</label>
    <input id="acl-grant-id" name="grant_id" autocomplete="off" />
    <label for="acl-grant-prefix">Prefix</label>
    <input id="acl-grant-prefix" name="prefix" value="ukma://${attributeValue(who.tenantId)}/" autocomplete="off" />
    <label class="inline"><input type="checkbox" name="actions" value="read" checked /> read</label>
    <label class="inline"><input type="checkbox" name="actions" value="write" /> write</label>
    <label class="inline"><input type="checkbox" name="actions" value="admin" /> admin</label>
    <label for="acl-grant-group">Group (optional)</label>
    <input id="acl-grant-group" name="group" autocomplete="off" />
    <button type="submit">Grant</button>
  </form>
  <p class="muted">Grants issued from this console (the server has no grant-list operation):</p>
  <ul class="rows">${grantRows || '<li class="muted">No grants issued yet.</li>'}</ul>
</section>`;
}

/**
 * The identity console: accounts, the users of the selected account and the
 * directory mutations (S12-A). Offered only to a principal with
 * `system:key_admin`.
 *
 * @param {object} state
 * @param {{tenantId: string}} who
 * @returns {string}
 */
export function renderAdmin(state, who) {
  const caps = stateCapabilities(state);
  if (!caps.canKeyAdmin) {
    return `
<section class="card">
  <h2>Identity</h2>
  <p class="badge badge--warn">You do not have <code>system:key_admin</code>, so the identity console is not offered.</p>
</section>`;
  }
  const accounts = (state.admin?.accounts ?? [])
    .map((account) => {
      const id = attributeValue(account.account_id);
      const selected = account.account_id === state.admin?.selectedAccountId ? ' is-selected' : '';
      return `
<li class="row${selected}">
  <button class="row__main" data-action="select-account" data-id="${id}">
    <span class="row__kind">${text(account.tenant_id)}</span>
    <span class="row__summary">${text(account.name)}</span>
    <span class="row__meta">${text(account.created_at)}</span>
  </button>
</li>`;
    })
    .join('');
  const users = (state.admin?.users ?? [])
    .map((user) => {
      const id = attributeValue(user.user_id);
      const account = attributeValue(state.admin?.selectedAccountId ?? user.account_id);
      return `
<li class="row">
  <button class="row__main" disabled>
    <span class="row__kind">${text(user.role)}</span>
    <span class="row__summary">${text(user.name)}</span>
    <span class="row__meta">${text(id)}</span>
  </button>
  <button data-action="freeze-user" data-account="${account}" data-user="${id}">freeze</button>
  <button data-action="unfreeze-user" data-account="${account}" data-user="${id}">unfreeze</button>
</li>`;
    })
    .join('');
  const action = state.lastAction;
  return `
<section class="card">
  <h2>Identity</h2>
  <p class="muted">${text((state.admin?.accounts ?? []).length)} account(s)</p>
  <ul class="rows">${accounts || '<li class="muted">No accounts.</li>'}</ul>
  <form class="search" data-form="account-create">
    <label for="acct-id">Account id</label>
    <input id="acct-id" name="account_id" autocomplete="off" />
    <label for="acct-tenant">Tenant</label>
    <input id="acct-tenant" name="tenant_id" value="${attributeValue(who.tenantId)}" autocomplete="off" />
    <label for="acct-name">Name</label>
    <input id="acct-name" name="name" autocomplete="off" />
    <button type="submit">Create account</button>
  </form>
  ${
    state.admin?.selectedAccountId
      ? `
<h3>Users of ${text(state.admin.selectedAccountId)}</h3>
<ul class="rows">${users || '<li class="muted">No users.</li>'}</ul>
<form class="search" data-form="user-create">
  <label for="usr-id">User id</label>
  <input id="usr-id" name="user_id" autocomplete="off" />
  <label for="usr-name">Name</label>
  <input id="usr-name" name="name" autocomplete="off" />
  <label for="usr-role">Role</label>
  <select id="usr-role" name="role">
    <option value="user">user</option>
    <option value="admin">admin</option>
  </select>
  <button type="submit">Create user</button>
</form>`
      : '<p class="muted">Select an account to manage its users.</p>'
  }
  <form class="search" data-form="key-issue">
    <label for="key-user">User id</label>
    <input id="key-user" name="user_id" autocomplete="off" />
    <label for="key-id">Key id</label>
    <input id="key-id" name="key_id" autocomplete="off" />
    <label for="key-scopes">Scopes (comma-separated)</label>
    <input id="key-scopes" name="scopes" value="memory:read" autocomplete="off" />
    <button type="submit">Issue key</button>
  </form>
  ${
    state.issuedKey
      ? `
<p class="badge badge--warn">Shown once — copy it now; it is never stored.</p>
<code class="issued-key">${text(state.issuedKey.api_key)}</code>
<p class="muted">${text(state.issuedKey.key_id)}</p>
<button data-action="forget-key">forget</button>`
      : ''
  }
  <form class="search" data-form="key-revoke">
    <label for="revoke-key">Key id</label>
    <input id="revoke-key" name="key_id" autocomplete="off" />
    <button type="submit">Revoke</button>
  </form>
  ${
    action
      ? `<p class="muted">Last action: <code>${text(action.op)}</code> — ${text(action.message)}</p>`
      : ''
  }
</section>`;
}

/**
 * The asset-console navigation (admin surface). One link per offered family;
 * a family the principal cannot use is not linked at all (I-4), and when
 * nothing is offered the nav says so instead of showing empty links.
 *
 * @param {object} state
 * @returns {string}
 */
export function renderAssetNav(state) {
  const caps = stateCapabilities(state);
  // The requirements review-queue badge: candidates still awaiting a decision
  // (status 'candidate'). Zero is not rendered — an empty queue is not a
  // signal (I-4: the nav does not fabricate attention).
  const pendingRequirements = (state.assets?.requirements?.items ?? [])
    .filter((item) => item?.status === 'candidate')
    .length;
  // Families offered by the current phase; later phases add their entries
  // here (the structure already carries the full set). An entry's optional
  // `badge` (a pending-count) is shown only when it is > 0.
  const families = [
    { id: 'memory', label: 'Memory assets', offered: caps.canBrowse },
    {
      id: 'requirements',
      label: 'Requirements review',
      offered:
        caps.canListRequirements ||
        caps.canExtractRequirements ||
        caps.canReviewRequirements,
      badge: pendingRequirements,
    },
    { id: 'templates', label: 'Templates', offered: caps.canManageTemplates },
    { id: 'snapshots', label: 'Snapshots', offered: caps.canManageSnapshots },
    { id: 'kanban', label: 'Kanban', offered: caps.canManageKanban },
    { id: 'watches', label: 'Watches', offered: caps.canBrowseDocuments },
  ];
  const links = families
    .filter((family) => family.offered)
    .map((family) => {
      const badge =
        family.badge > 0
          ? ` <span class="badge badge--warn">${attributeValue(family.badge)}</span>`
          : '';
      return `<a href="#asset-${attributeValue(family.id)}">${text(family.label)}${badge}</a>`;
    })
    .join('');
  return `
<nav class="asset-nav" aria-label="Knowledge assets">
  ${links || '<span class="badge badge--warn">read-only — no knowledge-asset consoles offered</span>'}
</nav>`;
}

/**
 * The memory-asset console (admin surface, §5.1): list (kinds filter) →
 * detail (the selected record, whose etag stays in state) → action forms →
 * the audit line. Write forms are offered when `memory:write` + `memory:read`
 * hold; the validity form when `memory:review`; the forget button when
 * `memory:forget` — a gate the principal lacks is not rendered, and a section
 * the principal cannot use at all is a "not offered" placeholder (I-4).
 *
 * @param {object} state
 * @returns {string}
 */
export function renderMemoryAssets(state, who) {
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
  const kinds = MEMORY_KINDS.map(
    (kind) => `<option value="${attributeValue(kind)}">${text(kind)}</option>`,
  ).join('');
  const list = caps.canBrowse
    ? `
<form class="search" data-form="memory-kind-filter">
  <label for="asset-memory-kind">Kind</label>
  <select id="asset-memory-kind" name="kind">
    <option value="">all</option>
    ${kinds}
  </select>
  <button type="submit">Filter</button>
</form>
<p class="muted">${text((state.treeItems ?? []).length)} of ${text(state.treeTotal ?? 0)} shown</p>
<ul class="rows">${rows || '<li class="muted">No records on this page.</li>'}</ul>
${
  state.treeCursor
    ? `<button data-action="memory-load-more" data-cursor="${attributeValue(state.treeCursor)}">Load more</button>`
    : ''
}`
    : '<p class="badge badge--warn">You do not have <code>memory:read</code>, so nothing is shown.</p>';
  const detail = state.selected
    ? `
<h3>${text(state.selected.reference?.id)}</h3>
<p class="muted">kind ${text(state.selected.reference?.kind ?? state.selected.kind)} · etag <code>${text(
      memoryEtag(state.selected) ?? '—',
    )}</code></p>
<p class="muted">Edit through the editor; the etag is the precondition of the next save.</p>`
    : '<p class="muted">Select a record to see its detail.</p>';
  const episodeTypes = EPISODE_TYPES.map(
    (type) => `<option value="${attributeValue(type)}">${text(type)}</option>`,
  ).join('');
  const outcomes = EPISODE_OUTCOMES.map(
    (outcome) => `<option value="${attributeValue(outcome)}">${text(outcome)}</option>`,
  ).join('');
  const episodeForm = `
<form data-form="memory-episode-create" class="asset-form">
  <h3>Store an episode</h3>
  <label for="episode-session">Session id (optional)</label>
  <input id="episode-session" name="session_id" value="${text(who?.studioSessionId)}" placeholder="studio" autocomplete="off" />
  <label for="episode-type">Episode type</label>
  <select id="episode-type" name="episode_type"><option value="" disabled selected>choose</option>${episodeTypes}</select>
  <label for="episode-summary">Summary</label>
  <textarea id="episode-summary" name="summary" rows="2" required></textarea>
  <label for="episode-outcome">Outcome</label>
  <select id="episode-outcome" name="outcome"><option value="">—</option>${outcomes}</select>
  <button type="submit">Store episode</button>
</form>`;
  const factForm = `
<form data-form="memory-fact-create" class="asset-form">
  <h3>Propose a fact</h3>
  <p class="muted">${text(MEMORY_FACT_REVIEW_NOTE)}</p>
  <label for="fact-subject">Subject id</label>
  <input id="fact-subject" name="subject_id" autocomplete="off" required />
  <label for="fact-predicate">Predicate</label>
  <input id="fact-predicate" name="predicate" autocomplete="off" required />
  <label for="fact-object">Object</label>
  <input id="fact-object" name="object" autocomplete="off" required />
  <label for="fact-confidence">Confidence (0–1)</label>
  <input id="fact-confidence" name="confidence" type="number" step="0.01" min="0" max="1" required />
  <button type="submit">Propose for review</button>
</form>`;
  const writeSection = !caps.canBrowse
    ? ''
    : caps.canManageMemoryAssets
      ? `${episodeForm}
${factForm}`
      : '<p class="badge badge--warn">You do not have <code>memory:write</code>, so creating is unavailable.</p>';
  const validityForm = caps.canReview
    ? `
<form data-form="memory-validity-set" class="asset-form">
  <h3>Set validity</h3>
  <label for="validity-id">Record id</label>
  <input id="validity-id" name="id" value="${attributeValue(state.selectedId ?? '')}" autocomplete="off" required />
  <label for="validity-applicable">Applicable</label>
  <select id="validity-applicable" name="applicable">
    <option value="true">true</option>
    <option value="false">false</option>
  </select>
  <label for="validity-reason">Reason</label>
  <input id="validity-reason" name="reason" autocomplete="off" />
  <button type="submit">Set validity</button>
</form>`
    : '';
  const codeLinkForm = caps.canManageMemoryAssets
    ? `
<form data-form="memory-code-link" class="asset-form">
  <h3>Link to code</h3>
  <label for="cl-memory">Memory ref</label>
  <input id="cl-memory" name="memory_ref" value="${attributeValue(state.selectedId ?? '')}" autocomplete="off" required />
  <label for="cl-code">Code ref</label>
  <input id="cl-code" name="code_ref" autocomplete="off" required />
  <label for="cl-kind">Kind</label>
  <select id="cl-kind" name="kind">
    <option value="implements">implements</option>
    <option value="references">references</option>
  </select>
  <label for="cl-confidence">Confidence (0–1)</label>
  <input id="cl-confidence" name="confidence" type="number" step="0.01" min="0" max="1" />
  <button type="submit">Link</button>
</form>`
    : '';
  // code_unlink is a memory:forget operation in the registry — a distinct
  // gate from the write forms.
  const codeUnlinkForm = caps.canDelete
    ? `
<form data-form="memory-code-unlink" class="asset-form">
  <h3>Unlink from code</h3>
  <label for="cul-link">Link id</label>
  <input id="cul-link" name="link_id" autocomplete="off" required />
  <label for="cul-reason">Reason</label>
  <input id="cul-reason" name="reason" autocomplete="off" />
  <button type="submit">Unlink</button>
</form>`
    : '';
  const armed = state.assets?.forgetArmed;
  const forget = caps.canDelete
    ? `
<form data-form="memory-forget" class="asset-form">
  <h3>Forget a record</h3>
  <p class="muted">${text(MEMORY_FORGET_TOMBSTONE_NOTE)}</p>
  <label for="forget-id">Record id</label>
  <input id="forget-id" name="id" value="${attributeValue(state.selectedId ?? '')}" autocomplete="off" required />
  <label for="forget-reason">Reason</label>
  <input id="forget-reason" name="reason" autocomplete="off" />
  ${
    armed
      ? `<button type="submit" data-armed="true">confirm? ${text(armed.id)}</button>`
      : '<button type="submit" data-armed="false">Forget</button>'
  }
</form>`
    : '';
  const audit = state.assets?.lastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.lastAction.op)}</code> — ${text(
        state.assets.lastAction.message,
      )}</p>`
    : '';
  // The shared `memoryOps` slot: the result of the last invoked domain
  // operation (the generic panels land here, like the code/trace pages).
  const memoryOpsHtml = state.memoryOps
    ? `<h3>Domain operation result</h3><pre class="result">${text(
        JSON.stringify(state.memoryOps, null, 2),
      )}</pre>`
    : '';
  // The Fractal memory domain: the full `memory.*` operation surface beyond
  // the asset list/episode/fact forms above. Each panel is gated by the
  // operation's registry `required_scopes` (I-4: a panel the scope cannot
  // back is not offered). Results land in the shared `memoryOps` slot.
  const fractal = caps.canBrowse
    ? `
<h3>Fractal memory domain</h3>
<p class="muted">The full <code>memory.*</code> operation surface. A panel that is not offered is not shown (I-4).</p>
${renderGenericOpPanel('mem-stats', 'memory.stats', 'Stats', 'null', 'memoryOps')}
${renderGenericOpPanel('mem-context', 'memory.context', 'Compile context', '{"limit": 20}', 'memoryOps')}
${renderGenericOpPanel('mem-layers', 'memory.layers', 'Layers', '{"memory": {"id": "...", "kind": "episodic", "revision": "1"}, "level": null}', 'memoryOps')}
${renderGenericOpPanel('mem-conflicts', 'memory.find_conflicts', 'Find conflicts', '{"fact": {"id": "...", "kind": "semantic", "revision": "1"}, "max_results": 10}', 'memoryOps')}
${renderGenericOpPanel('mem-page-in', 'memory.page_in', 'Page in', '{"page_ref": {"id": "...", "kind": "episodic", "revision": "1"}, "expected_hash": "sha256:..."}', 'memoryOps')}
${caps.canEdit
  ? `${renderGenericOpPanel('mem-remember', 'memory.remember', 'Remember', '{"content": "...", "kind": "episodic", "scope": null}', 'memoryOps')}
${renderGenericOpPanel('mem-extract', 'memory.extract', 'Extract proposals', '{"source": "...", "proposals": []}', 'memoryOps')}
${renderGenericOpPanel('mem-import-history', 'memory.import_history', 'Import history', '{"import_key": "...", "content": "...", "preview": true}', 'memoryOps')}
${renderGenericOpPanel('mem-refresh-summary', 'memory.refresh_summary', 'Refresh summary', '{"max_records": 50}', 'memoryOps')}
${renderGenericOpPanel('mem-page-out', 'memory.page_out', 'Page out', '{"block": {"id": "...", "kind": "working", "revision": "1"}, "policy_id": "..."}', 'memoryOps')}`
  : ''}
${caps.canFoldMemory
  ? renderGenericOpPanel('mem-fold', 'memory.fold', 'Fold', '{"input": {"episode_refs": [{"id": "...", "kind": "episodic", "revision": "1"}], "max_tokens": 4096, "policy_id": "default", "target_agent_id": "web-studio"}}', 'memoryOps')
  : ''}
${caps.canTriggerConsolidation
  ? renderGenericOpPanel('mem-merge-gate', 'memory.merge_gate', 'Merge gate', '{"target_ref": "...", "candidate_fact_ids": []}', 'memoryOps')
  : ''}
${caps.canReview
  ? renderGenericOpPanel('mem-verify-fact', 'memory.verify_fact', 'Verify fact', '{"fact": {"id": "...", "kind": "semantic", "revision": "1"}, "decision": "verify", "expected_etag": "...", "evidence_ids": []}', 'memoryOps')
  : ''}
${caps.canDelegateMemory
  ? `${renderGenericOpPanel('mem-open-scope', 'memory.open_agent_scope', 'Open agent scope', '{"grant": {"parent_agent_id": "...", "child_agent_id": "...", "session_id": "...", "task_id": "...", "depth": 1, "max_context_tokens": 8192, "allowed_scopes": ["memory:read"], "allowed_tools": [], "expires_at": "1970-01-01T00:00:00Z"}}', 'memoryOps')}
${renderGenericOpPanel('mem-close-scope', 'memory.close_agent_scope', 'Close agent scope', '{"scope_id": "...", "reason": "...", "fold_on_close": false}', 'memoryOps')}`
  : ''}
${caps.canDeleteSessions
  ? renderGenericOpPanel('mem-auto-commit-policy', 'memory.session_auto_commit_policy_set', 'Set session auto-commit policy', '{"enabled": true, "trigger": "turn_end"}', 'memoryOps')
  : ''}`
    : '';
  return `
<section class="card" id="asset-memory">
  <h2>Memory assets</h2>
  ${list}
  ${detail}
  ${writeSection}
  ${validityForm}
  ${codeLinkForm}
  ${codeUnlinkForm}
  ${forget}
  ${fractal}
  ${memoryOpsHtml}
  ${audit}
</section>`;
}

/**
 * Resolve which page to render for the current state and principal.
 *
 * `state.view` names the page the operator selected. A known page always
 * renders: its console self-gates and shows the honest notice when the
 * current scope cannot back it (I-4), and the menu independently hides any
 * page that is not offered, so the operator can only click pages they can
 * back. Only an unknown id (stale or mistyped) falls back to the dashboard
 * so a bad id can never break the render.
 *
 * @param {object} state
 * @param {object} caps  kept for signature stability
 * @returns {string} a known page id
 */
export function resolveActiveView(state, caps) {
  // A known page always renders; its console self-gates and shows the honest
  // notice when the scope cannot back it (I-4). Only an unknown view id falls
  // back to the dashboard so a stale id can never break the render.
  if (findPage(state.view)) return state.view;
  return 'dashboard';
}

/**
 * The function menu: top-level pages and domain groups (submenus). A page is
 * shown only when offered to the current principal (I-4); a group whose pages
 * are all unoffered is hidden. The requirements item carries the pending
 * candidate count — shown only when > 0 (the nav does not fabricate attention).
 *
 * Each group's toggle is a real toggle button (`data-action="nav-toggle"`):
 * clicking it opens that group's submenu and closes every other group;
 * clicking the open group's toggle again closes it. At most one submenu is
 * open at a time — the single `state.navOpen` field makes exclusivity
 * structural, not just visual. The toggle's *selected* highlight follows the
 * single `state.navSelected` field — set on every toggle click and kept in
 * sync with the page on screen by `setView` — so exactly one group is
 * selected at a time and clicking a menu option always moves the visible
 * selection. The open/selected state lives in the app state, so it survives
 * every repaint.
 *
 * @param {object} state
 * @param {string} activeView  the resolved page id (for the active highlight)
 * @returns {string}
 */
export function renderNav(state, activeView) {
  const caps = stateCapabilities(state);
  const pendingRequirements = (state.assets?.requirements?.items ?? [])
    .filter((item) => item?.status === 'candidate')
    .length;
  const badgeFor = (id) =>
    id === 'requirements' && pendingRequirements > 0
      ? ` <span class="badge badge--warn">${attributeValue(pendingRequirements)}</span>`
      : '';
  const items = [];
  for (const entry of NAV) {
    if (entry.pages) {
      const pages = entry.pages.filter((p) => p.offered(caps));
      if (pages.length === 0) continue;
      // Submenu items follow the selection like every other option: the
      // selected page is the one highlighted. (The selection is the page's
      // own id once navigated to, so this lights exactly the current page.)
      const submenu = pages
        .map(
          (p) =>
            `<li><button type="button" class="nav-link${state.navSelected === p.id ? ' nav-link--active' : ''}" data-action="nav" data-view="${attributeValue(p.id)}" aria-current="${state.navSelected === p.id ? 'true' : 'false'}">${text(p.label)}${badgeFor(p.id)}</button></li>`,
        )
        .join('');
      // The toggle is a real toggle: data-action="nav-toggle" carries the
      // group id, app.js flips state.navOpen (open this / close that / close
      // this). The toggle's selected highlight follows the single navSelected
      // field (the selected *page* id): the group is selected when the
      // selected page lives inside it. setView stores the page id on every
      // navigation, and the toggle click selects the group's first page — so
      // exactly one option is selected at a time and clicking a menu option
      // always moves the visible selection. aria-expanded reports the open
      // state (not the selection): the attribute describes what the button
      // does.
      const open = state.navOpen === entry.id;
      const selected = pages.some((p) => p.id === state.navSelected);
      items.push(`
<li class="nav-group${open ? ' nav-group--open' : ''}" id="nav-${attributeValue(entry.id)}">
  <button type="button" class="nav-toggle${selected ? ' nav-toggle--active' : ''}" data-action="nav-toggle" data-group="${attributeValue(entry.id)}" aria-haspopup="true" aria-expanded="${open ? 'true' : 'false'}" aria-current="${selected ? 'true' : 'false'}">${text(entry.label)}<span class="nav-caret" aria-hidden="true">▾</span></button>
  <ul class="nav-menu" role="menu">${submenu}</ul>
</li>`);
    } else if (entry.offered(caps)) {
      // A direct page's highlight follows the selection, not the rendered
      // page: the dashboard is the default view, so keying on activeView
      // would light it on every page that has not been navigated to yet.
      // navSelected names the last clicked option (setView clears it for
      // direct pages, so clicking Dashboard selects it and nothing else).
      const selected = state.navSelected === entry.id;
      items.push(`<li><button type="button" class="nav-link${selected ? ' nav-link--active' : ''}" data-action="nav" data-view="${attributeValue(entry.id)}" aria-current="${selected ? 'true' : 'false'}">${text(entry.label)}${badgeFor(entry.id)}</button></li>`);
    }
  }
  return `
<nav class="nav" aria-label="Function menu">
  <ul class="nav-bar">${items.join('')}</ul>
</nav>`;
}

/**
 * The "Open an extraction" form. It used to be a static section rendered at
 * the bottom of every page; now it is part of the review page only, where
 * opening an extraction is relevant.
 *
 * @returns {string}
 */
function renderExtractionOpen() {
  return `
<section class="card" id="extraction-open">
  <h2>Open an extraction</h2>
  <form class="search" data-form="extraction">
    <label for="extraction_id">Extraction id</label>
    <input id="extraction_id" name="extraction_id" autocomplete="off" />
    <button type="submit">Open review</button>
  </form>
</section>`;
}

/**
 * Closed value sets — fields whose domain is exactly this list render as a
 * dropdown. Only exhaustive sets belong here (the three compiled db drivers;
 * the two graph query directions); a partial list would lock the operator out
 * of valid values, so partial suggestions use a datalist instead.
 */
const FIELD_SELECTS = {
  engine: ['sqlite', 'postgres', 'mysql'],
  direction: ['in', 'out'],
};

/**
 * Suggested values by field name (last path segment). Rendered as a
 * `<datalist>`: the operator gets a dropdown of known values but can still
 * type any other string. Only values the operation templates / gateway
 * contracts are known to accept are listed.
 */
const FIELD_SUGGESTIONS = {
  kind: ['episodic', 'semantic', 'working'],
  format: ['json', 'markdown'],
  parser_profile: ['default', 'rust'],
  mine_kind: ['hotspots'],
  decision: ['verify', 'accept'],
  trigger: ['turn_end'],
  dimension: ['code'],
  scope: ['all'],
  dirty_policy: ['snapshot'],
  method: ['derive'],
};

/**
 * One cell control inside a record-row table: the same type rules as
 * `renderOpField`, but without a `<label for>` (the table header names the
 * column; the control carries an `aria-label` with its full path) and without
 * emitting a datalist — suggestion datalists are emitted once per table by
 * `renderRecordTable`.
 *
 * @param {unknown} value  the template value of this record field
 * @param {string} path    dotted field name (also the FormData name)
 * @param {string} stateKey
 * @returns {string}
 */
function renderOpCell(value, path, stateKey) {
  const last = path.split('.').pop();
  if (value !== null && typeof value === 'object') {
    // A record field whose value is itself an object/array has no faithful
    // cell control — an honest JSON textarea (the only escape hatch).
    return `<textarea aria-label="${attributeValue(path)}" name="${attributeValue(path)}" rows="2">${text(JSON.stringify(value, null, 2))}</textarea>`;
  }
  if (typeof value === 'boolean') {
    const opts = ['true', 'false']
      .map((v) => `<option value="${v}"${String(value) === v ? ' selected' : ''}>${v}</option>`)
      .join('');
    return `<select aria-label="${attributeValue(path)}" name="${attributeValue(path)}">${opts}</select>`;
  }
  if (typeof value === 'number') {
    return `<input aria-label="${attributeValue(path)}" name="${attributeValue(path)}" type="number" step="any" value="${attributeValue(value)}" autocomplete="off" />`;
  }
  if (value === null) {
    return `<input aria-label="${attributeValue(path)}" name="${attributeValue(path)}" value="" autocomplete="off" placeholder="optional" />`;
  }
  if (FIELD_SELECTS[last]) {
    const opts = FIELD_SELECTS[last]
      .map((v) => `<option value="${v}"${value === v ? ' selected' : ''}>${v}</option>`)
      .join('');
    return `<select aria-label="${attributeValue(path)}" name="${attributeValue(path)}">${opts}</select>`;
  }
  if (FIELD_SUGGESTIONS[last]) {
    // The datalist lives outside the table (one per suggestion set), so every
    // row's input references the shared id.
    return `<input aria-label="${attributeValue(path)}" name="${attributeValue(path)}" value="${attributeValue(value)}" list="${attributeValue(`${stateKey}-dl-${last}`)}" autocomplete="off" />`;
  }
  return `<input aria-label="${attributeValue(path)}" name="${attributeValue(path)}" value="${attributeValue(value)}" autocomplete="off" />`;
}

/**
 * A list of records as a table: one row per record, one input control per
 * field (text inputs, number inputs, dropdowns for closed sets, datalist
 * inputs for suggested sets). Row add/remove buttons carry `data-action`
 * (`op-row-add` / `op-row-remove`); the invoke handler's `buildGenericInput`
 * reads the indexed field names (`<path>.<row>.<field>`) back into an array.
 *
 * @param {Array<object>} records  the template's records (the shape source)
 * @param {string} path            dotted path of the list field
 * @param {string} stateKey
 * @returns {string}
 */
function renderRecordTable(records, path, stateKey) {
  const columns = [];
  for (const record of records) {
    for (const key of Object.keys(record)) {
      if (!columns.includes(key)) columns.push(key);
    }
  }
  const head = columns
    .map((column) => `<th scope="col">${text(column)}</th>`)
    .join('');
  const rows = records
    .map((record, rowIndex) => {
      const cells = columns
        .map((column) => {
          const fieldPath = `${path}.${rowIndex}.${column}`;
          return `<td>${renderOpCell(record[column], fieldPath, stateKey)}</td>`;
        })
        .join('\n');
      return `<tr data-op-row="${rowIndex}">\n${cells}\n<td class="op-rows__actions"><button type="button" data-action="op-row-remove" data-path="${attributeValue(path)}">remove</button></td>\n</tr>`;
    })
    .join('\n');
  // One datalist per suggested set used by a column (deduped: two tables of
  // the same panel may share a suggestion key).
  const datalists = [
    ...new Set(columns.filter((column) => FIELD_SUGGESTIONS[column])),
  ]
    .map(
      (column) =>
        `<datalist id="${attributeValue(`${stateKey}-dl-${column}`)}">${FIELD_SUGGESTIONS[column]
          .map((v) => `<option value="${v}"></option>`)
          .join('')}</datalist>`,
    )
    .join('\n');
  return `<label>${text(path)} (one row per record)</label>
<table class="op-rows" data-op-rows="${attributeValue(path)}">
<thead>
<tr>${head}<th scope="col" class="op-rows__actions"><span class="muted">row</span></th></tr>
</thead>
<tbody>
${rows}
</tbody>
</table>
${datalists}
<button type="button" data-action="op-row-add" data-path="${attributeValue(path)}">Add row</button>`;
}

/**
 * One input control for one template field. The control type follows the
 * template value's type: booleans and closed sets are dropdowns, numbers are
 * number inputs, strings of a suggested set carry a datalist, null fields are
 * optional text inputs (empty sends null), string lists are comma-separated,
 * and lists of records render as an input-per-field table (the JSON textarea
 * remains only for lists with no record shape to derive columns from).
 *
 * @param {unknown} value  the template value at this path
 * @param {string} path    dotted field name (also the FormData name)
 * @param {string} stateKey
 * @returns {string}
 */
function renderOpField(value, path, stateKey) {
  const id = `${stateKey}-f-${path}`;
  if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
    const inner = Object.entries(value)
      .map(([k, v]) => renderOpField(v, `${path}.${k}`, stateKey))
      .join('\n');
    return `<fieldset class="op-fields"><legend>${text(path)}</legend>\n${inner}\n</fieldset>`;
  }
  if (Array.isArray(value)) {
    if (value.every((v) => typeof v === 'string')) {
      return `<label for="${attributeValue(id)}">${text(path)} (comma-separated list)</label>
<input id="${attributeValue(id)}" name="${attributeValue(path)}" value="${attributeValue(value.join(', '))}" autocomplete="off" placeholder="a, b, c" />`;
    }
    if (
      value.length > 0 &&
      value.every((v) => v !== null && typeof v === 'object' && !Array.isArray(v))
    ) {
      return renderRecordTable(value, path, stateKey);
    }
    // No record shape to derive columns from (an empty list or a mixed
    // array): the JSON textarea is the honest boundary.
    return `<label for="${attributeValue(id)}">${text(path)} (JSON array of records)</label>
<textarea id="${attributeValue(id)}" name="${attributeValue(path)}" rows="3">${text(JSON.stringify(value, null, 2))}</textarea>`;
  }
  const last = path.split('.').pop();
  if (typeof value === 'boolean') {
    const opts = ['true', 'false']
      .map((v) => `<option value="${v}"${String(value) === v ? ' selected' : ''}>${v}</option>`)
      .join('');
    return `<label for="${attributeValue(id)}">${text(path)}</label>
<select id="${attributeValue(id)}" name="${attributeValue(path)}">${opts}</select>`;
  }
  if (typeof value === 'number') {
    return `<label for="${attributeValue(id)}">${text(path)}</label>
<input id="${attributeValue(id)}" name="${attributeValue(path)}" type="number" step="any" value="${attributeValue(value)}" />`;
  }
  if (value === null) {
    return `<label for="${attributeValue(id)}">${text(path)} (optional — empty sends null)</label>
<input id="${attributeValue(id)}" name="${attributeValue(path)}" value="" autocomplete="off" />`;
  }
  if (FIELD_SELECTS[last]) {
    const opts = FIELD_SELECTS[last]
      .map((v) => `<option value="${v}"${value === v ? ' selected' : ''}>${v}</option>`)
      .join('');
    return `<label for="${attributeValue(id)}">${text(path)}</label>
<select id="${attributeValue(id)}" name="${attributeValue(path)}">${opts}</select>`;
  }
  if (FIELD_SUGGESTIONS[last]) {
    const dlId = `${stateKey}-dl-${path}`;
    return `<label for="${attributeValue(id)}">${text(path)}</label>
<input id="${attributeValue(id)}" name="${attributeValue(path)}" value="${attributeValue(value)}" list="${attributeValue(dlId)}" autocomplete="off" />
<datalist id="${attributeValue(dlId)}">${FIELD_SUGGESTIONS[last].map((v) => `<option value="${v}"></option>`).join('')}</datalist>`;
  }
  return `<label for="${attributeValue(id)}">${text(path)}</label>
<input id="${attributeValue(id)}" name="${attributeValue(path)}" value="${attributeValue(value)}" autocomplete="off" />`;
}

/**
 * The fields for a whole operation template: top-level fields directly, a
 * nested object becomes a fieldset. A `null` template (operations that take
 * no input, e.g. memory.stats) renders no fields at all.
 *
 * @param {unknown} template
 * @param {string} stateKey
 * @returns {string}
 */
function renderGenericFields(template, stateKey) {
  if (template === null || template === undefined) return '';
  if (typeof template === 'object' && !Array.isArray(template)) {
    return Object.entries(template)
      .map(([k, v]) => renderOpField(v, k, stateKey))
      .join('\n');
  }
  return renderOpField(template, 'input', stateKey);
}

/**
 * Generic operation panel: a form for any operation, with one input control
 * per template field (dropdowns for closed value sets, number inputs for
 * numbers, booleans as true/false dropdowns) instead of one JSON textarea.
 * The template itself travels on the form (`data-template`) so the invoke
 * handler can rebuild the request body with the right types for each field —
 * untouched fields keep their template value.
 *
 * `resultSlot` names the state property the result is stored in, so the page
 * that owns the panel renders it (the invoke handler reads `data-result`).
 *
 * @param {string} stateKey
 * @param {string} operationId
 * @param {string} label
 * @param {string} defaultInput
 * @param {string} resultSlot
 * @returns {string}
 */
function renderGenericOpPanel(stateKey, operationId, label, defaultInput = '{}', resultSlot) {
  let template;
  try {
    template = JSON.parse(defaultInput);
  } catch {
    template = {};
  }
  const fields = renderGenericFields(template, stateKey);
  return `
<section class="card">
  <h2>${text(label)}</h2>
  <p class="muted">Operation: <code>${text(operationId)}</code> — one field per part of the request; unchanged fields are sent with their template value.</p>
  <form data-form="${stateKey}" data-op="${attributeValue(operationId)}" data-result="${attributeValue(resultSlot ?? '')}" data-template="${attributeValue(defaultInput)}" class="asset-form">
${fields}
    <button type="submit">Invoke</button>
  </form>
</section>`;
}

/**
 * Code Intelligence: symbol lookup and exploration.
 *
 * @param {object} state
 * @returns {string}
 */
function renderCodeSymbols(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadCode) {
    return '<section class="card"><h2>Code symbols</h2><p class="badge badge--warn">You do not have <code>code:read</code>.</p></section>';
  }
  const result = state.codeSymbols;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Code symbols</h2>
  <p class="muted">Find symbols by name, query callers/callees, or get detailed symbol info.</p>
  <form data-form="code-find-symbols" class="asset-form">
    <label for="code-symbol-name">Symbol name (query)</label>
    <input id="code-symbol-name" name="name" autocomplete="off" required />
    <label for="code-symbol-repo">Repository id</label>
    <input id="code-symbol-repo" name="repositoryId" value="default" autocomplete="off" required />
    <label for="code-symbol-rev">Revision</label>
    <input id="code-symbol-rev" name="revision" value="@cwd" autocomplete="off" required />
    <label for="code-symbol-kind">Kind (optional: function, class, etc.)</label>
    <input id="code-symbol-kind" name="kind" autocomplete="off" />
    <button type="submit">Find symbols</button>
  </form>
  ${renderGenericOpPanel('code-get-symbol', 'code.get_symbol', 'Get symbol detail', '{"symbol_id": "..."}', 'codeSymbols')}
    ${renderGenericOpPanel('code-detailed-symbol', 'code.get_detailed_symbol', 'Get detailed symbol', '{"repository_id": "default", "revision": "@cwd", "symbol_id": "..."}', 'codeSymbols')}
    ${renderGenericOpPanel('code-implementors', 'code.find_implementors', 'Find implementors', '{"repository_id": "default", "revision": "@cwd", "target_symbol_id": "...", "page": {"limit": 20}}', 'codeSymbols')}
    ${renderGenericOpPanel('code-references', 'code.find_references', 'Find references', '{"symbol_id": "...", "include_declaration": true, "relation_kinds": [], "page": {"limit": 20}}', 'codeSymbols')}
    ${renderGenericOpPanel('code-related-tests', 'code.find_related_tests', 'Find related tests', '{"symbol_id": "...", "repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeSymbols')}
    ${resultHtml}
</section>`;
}

/**
 * Code Intelligence: search operations.
 *
 * @param {object} state
 * @returns {string}
 */
function renderCodeSearch(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadCode) {
    return '<section class="card"><h2>Code search</h2><p class="badge badge--warn">You do not have <code>code:read</code>.</p></section>';
  }
  const result = state.codeSearch;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Code search</h2>
  <p class="muted">Search by pattern, error, or signature.</p>
  ${renderGenericOpPanel('code-search-pattern', 'code.search_by_pattern', 'Search by pattern', '{"pattern": "...", "repository_id": "default", "revision": "@cwd", "scope": "all", "page": {"limit": 20}}', 'codeSearch')}
  ${renderGenericOpPanel('code-search-error', 'code.search_by_error', 'Search by error', '{"error": "...", "error_types": [], "repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeSearch')}
  ${renderGenericOpPanel('code-search-signature', 'code.find_by_signature', 'Find by signature', '{"signature": "...", "modifiers": [], "repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeSearch')}
    ${renderGenericOpPanel('code-search-git-history', 'code.search_git_history', 'Search git history', '{"query": "...", "repository_id": "default"}', 'codeSearch')}
    ${renderGenericOpPanel('code-by-imports', 'code.find_by_imports', 'Find by imports', '{"imported": "...", "repository_id": "default", "revision": "@cwd"}', 'codeSearch')}
    ${renderGenericOpPanel('code-mining-history', 'code.mining_history', 'Mining history', '{"mine_kind": "hotspots", "repository_id": "default", "revision": "@cwd"}', 'codeSearch')}
    ${renderGenericOpPanel('code-mining-history-file', 'code.mining_history_file', 'Mining history (file)', '{"path": "...", "repository_id": "default"}', 'codeSearch')}
    ${renderGenericOpPanel('code-read-context', 'code.get_read_context', 'Read context', '{"repository_id": "default", "revision": "@cwd"}', 'codeSearch')}
    ${renderGenericOpPanel('code-edit-context', 'code.get_edit_context', 'Edit context', '{"repository_id": "default", "revision": "@cwd", "intent": "...", "max_tokens": 4000, "target_refs": []}', 'codeSearch')}
    ${resultHtml}
  </section>`;
}

/**
 * Code Intelligence: impact analysis and dependency queries.
 *
 * @param {object} state
 * @returns {string}
 */
function renderCodeImpact(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadCode) {
    return '<section class="card"><h2>Code impact</h2><p class="badge badge--warn">You do not have <code>code:read</code>.</p></section>';
  }
  const result = state.codeImpact;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Code impact</h2>
  <p class="muted">Analyze change impact, query callers/callees, find dependents.</p>
  ${renderGenericOpPanel('code-analyze-impact', 'code.analyze_impact', 'Analyze impact', '{"symbol_id": "...", "changed": [], "edge_kinds": [], "include_test_candidates": false, "max_depth": 3, "max_nodes": 200, "revision": "@cwd"}', 'codeImpact')}
  ${renderGenericOpPanel('code-query-callers', 'code.query_callers', 'Query callers', '{"symbol_id": "...", "direction": "in", "edge_kinds": [], "max_depth": 3, "max_nodes": 200, "page": {"limit": 20}}', 'codeImpact')}
  ${renderGenericOpPanel('code-query-callees', 'code.query_callees', 'Query callees', '{"symbol_id": "...", "direction": "out", "edge_kinds": [], "max_depth": 3, "max_nodes": 200, "page": {"limit": 20}}', 'codeImpact')}
  ${renderGenericOpPanel('code-query-deps', 'code.query_dependencies', 'Query dependencies', '{"symbol_id": "...", "direction": "out", "edge_kinds": [], "max_depth": 3, "max_nodes": 200, "page": {"limit": 20}}', 'codeImpact')}
    ${renderGenericOpPanel('code-control-flow', 'code.control_flow', 'Control flow', '{"repository_id": "default", "revision": "@cwd", "symbol": "..."}', 'codeImpact')}
    ${renderGenericOpPanel('code-parameter-flow', 'code.parameter_flow', 'Parameter flow', '{"repository_id": "default", "revision": "@cwd", "symbol": "...", "parameter": "..."}', 'codeImpact')}
    ${renderGenericOpPanel('code-traverse', 'code.traverse', 'Traverse graph', '{"repository_id": "default", "revision": "@cwd", "start_symbol_id": "...", "direction": "out", "edge_kinds": [], "max_depth": 3, "max_nodes": 200, "page": {"limit": 20}}', 'codeImpact')}
    ${renderGenericOpPanel('code-affected-cross-tier', 'code.affected_cross_tier', 'Affected (cross-tier)', '{"repository_id": "default", "revision": "@cwd", "target": "..."}', 'codeImpact')}
    ${renderGenericOpPanel('code-change-classify', 'code.change_classify', 'Classify change', '{"repository_id": "default", "base_revision": "...", "head_revision": "..."}', 'codeImpact')}
    ${renderGenericOpPanel('code-compare-revisions', 'code.compare_revisions', 'Compare revisions', '{"repository_id": "default", "from_revision": "...", "to_revision": "...", "page": {"limit": 20}}', 'codeImpact')}
    ${renderGenericOpPanel('code-dead-code', 'code.dead_code', 'Dead code', '{"repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeImpact')}
    ${resultHtml}
  </section>`;
}

/**
 * Code Intelligence: graph status and indexing.
 *
 * @param {object} state
 * @returns {string}
 */
function renderCodeGraph(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadCode) {
    return '<section class="card"><h2>Code graph</h2><p class="badge badge--warn">You do not have <code>code:read</code>.</p></section>';
  }
  const result = state.codeGraph;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  const indexForm = caps.canIndexCode
    ? `${renderGenericOpPanel('code-index-files', 'code.index_files', 'Index files', '{"paths": ["."], "repository_id": "default", "base_revision": "@cwd", "parser_profile": "rust", "files": []}', 'codeGraph')}
${renderGenericOpPanel('code-index-directory', 'code.index_directory', 'Index directory', '{"repository_id": "default", "base_revision": "@cwd", "path_prefix": ".", "parser_profile": "default"}', 'codeGraph')}
${renderGenericOpPanel('code-branch-rescan', 'code.branch_rescan', 'Branch rescan', '{"repository_id": "default", "branch": "main"}', 'codeGraph')}
${renderGenericOpPanel('code-cancel-analysis-job', 'code.cancel_analysis_job', 'Cancel analysis job', '{"job_id": "...", "reason": "..."}', 'codeGraph')}`
    : '<p class="badge badge--warn">You do not have <code>code:index</code>.</p>';
  const invalidateForm = caps.canAdminCodeIndex
    ? renderGenericOpPanel('code-invalidate-revision', 'code.invalidate_revision', 'Invalidate revision', '{"repository_id": "default", "revision": "@cwd", "expected_etag": "...", "reason": "..."}', 'codeGraph')
    : '';
  return `
  <section class="card">
    <h2>Code graph</h2>
    <p class="muted">Graph status, indexing, and file tree.</p>
    ${renderGenericOpPanel('code-graph-status', 'code.graph_status', 'Graph status', '{}', 'codeGraph')}
    ${renderGenericOpPanel('code-list-tree', 'code.list_file_tree', 'List file tree', '{"repository_id": "default", "revision": "@cwd"}', 'codeGraph')}
    ${renderGenericOpPanel('code-list-routes', 'code.list_routes', 'List routes', '{"repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeGraph')}
    ${renderGenericOpPanel('code-get-analysis-job', 'code.get_analysis_job', 'Get analysis job', '{"job_id": "..."}', 'codeGraph')}
    ${indexForm}
    ${invalidateForm}
    ${resultHtml}
</section>`;
}

/**
 * Code Intelligence: generic operations panel.
 *
 * @param {object} state
 * @returns {string}
 */
function renderCodeOps(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadCode) {
    return '<section class="card"><h2>Code operations</h2><p class="badge badge--warn">You do not have <code>code:read</code>.</p></section>';
  }
  const result = state.codeOps;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Code operations</h2>
  <p class="muted">Advanced code intelligence operations (analysis, complexity, circular deps, etc.).</p>
  ${renderGenericOpPanel('code-analyze-repo', 'code.analyze_repository', 'Analyze repository', '{"asynchronous": true, "include_globs": [], "exclude_globs": [], "parser_profile": "rust", "revision": {"repository_id": "default", "commit_sha": "@cwd", "tree_sha": null, "vcs": "git", "dirty_policy": "snapshot"}}', 'codeOps')}
  ${renderGenericOpPanel('code-analyze-complexity', 'code.analyze_complexity', 'Analyze complexity', '{"symbol_id": "...", "symbol_ids": [], "max_results": 50, "repository_id": "default", "revision": "@cwd"}', 'codeOps')}
  ${renderGenericOpPanel('code-circular-deps', 'code.find_circular_deps', 'Find circular deps', '{"edge_kinds": [], "repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeOps')}
  ${renderGenericOpPanel('code-hot-paths', 'code.find_hot_paths', 'Find hot paths', '{"max_results": 20, "repository_id": "default", "revision": "@cwd"}', 'codeOps')}
  ${renderGenericOpPanel('code-dead-imports', 'code.find_dead_imports', 'Find dead imports', '{"repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeOps')}
  ${renderGenericOpPanel('code-module-summary', 'code.get_module_summary', 'Module summary', '{"module": "...", "repository_id": "default", "revision": "@cwd", "page": {"limit": 1}}', 'codeOps')}
  ${renderGenericOpPanel('code-ai-context', 'code.get_ai_context', 'AI context', '{"repository_id": "default", "revision": "@cwd", "intent": "explain", "max_tokens": 4096, "target_refs": []}', 'codeOps')}
  ${renderGenericOpPanel('code-curated-context', 'code.get_curated_context', 'Curated context', '{"repository_id": "default", "revision": "@cwd", "query": "...", "max_results": 10}', 'codeOps')}
    ${renderGenericOpPanel('code-export-graph', 'code.export_graph', 'Export graph', '{"repository_id": "default", "revision": "@cwd", "format": "json", "edge_kinds": [], "max_nodes": 1000}', 'codeOps')}
    ${renderGenericOpPanel('code-entry-points', 'code.find_entry_points', 'Find entry points', '{"repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeOps')}
    ${renderGenericOpPanel('code-importers', 'code.find_importers', 'Find importers', '{"module_name": "...", "repository_id": "default", "revision": "@cwd", "page": {"limit": 20}}', 'codeOps')}
    ${renderGenericOpPanel('code-pr-context', 'code.pr_context', 'PR context', '{"repository_id": "default", "base_revision": "...", "head_revision": "...", "format": "markdown", "max_depth": 3, "max_nodes": 500}', 'codeOps')}
    ${renderGenericOpPanel('code-parse-file', 'code.parse_file', 'Parse file', '{"path": "...", "content": "..."}', 'codeOps')}
    ${resultHtml}
  </section>`;
}

/**
 * Traceability: link management.
 *
 * @param {object} state
 * @returns {string}
 */
function renderTraceLinks(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadTrace) {
    return '<section class="card"><h2>Traceability links</h2><p class="badge badge--warn">You do not have <code>trace:read</code>.</p></section>';
  }
  const result = state.traceLinks;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  const writeForm = caps.canWriteTrace
    ? renderGenericOpPanel('trace-propose-link', 'traceability.propose_link', 'Propose link', '{"link": {"source": {"id": "...", "kind": "...", "revision": "1"}, "target": {"id": "...", "kind": "...", "revision": "1"}, "kind": "IMPLEMENTS", "evidence": [], "rationale": "..."}}', 'traceLinks')
    : '';
  // The link-lifecycle verbs are each a distinct registry scope (I-4):
  // validate is `trace:verify`, accept/revoke are `trace:approve`.
  const verifyForm = caps.canVerifyTrace
    ? renderGenericOpPanel('trace-validate-link', 'traceability.validate_link', 'Validate link', '{"link": {"id": "...", "kind": "...", "revision": "1"}, "expected_etag": "...", "evidence_ids": []}', 'traceLinks')
    : '';
  const approveForm = caps.canApproveTrace
    ? `${renderGenericOpPanel('trace-accept-link', 'traceability.accept_link', 'Accept link', '{"link": {"id": "...", "kind": "...", "revision": "1"}, "decision": "accept", "expected_etag": "..."}', 'traceLinks')}
${renderGenericOpPanel('trace-revoke-link', 'traceability.revoke_link', 'Revoke link', '{"link": {"id": "...", "kind": "...", "revision": "1"}, "reason": "...", "expected_etag": "..."}', 'traceLinks')}`
    : '';
  return `
  <section class="card">
    <h2>Traceability links</h2>
    <p class="muted">List, propose, validate, and manage traceability links.</p>
    ${renderGenericOpPanel('trace-list-links', 'traceability.list_links', 'List links', '{"endpoint": {"id": "...", "kind": "...", "revision": "1"}, "kinds": [], "page": {"limit": 20}, "states": []}', 'traceLinks')}
    ${writeForm}
    ${verifyForm}
    ${approveForm}
    ${renderGenericOpPanel('trace-get-link', 'traceability.get_link', 'Get link', '{"link": {"id": "...", "kind": "...", "revision": "1"}}', 'traceLinks')}
    ${resultHtml}
  </section>`;
}

/**
 * Traceability: coverage queries.
 *
 * @param {object} state
 * @param {object} [who] The current identity — the scope templates prefill the
 *   live tenant/project because the server refuses a `requirement_scope` that
 *   is not the caller's own context scope (tenant isolation).
 * @returns {string}
 */
function renderTraceCoverage(state, who) {
  const caps = stateCapabilities(state);
  if (!caps.canReadTrace) {
    return '<section class="card"><h2>Traceability coverage</h2><p class="badge badge--warn">You do not have <code>trace:read</code>.</p></section>';
  }
  const result = state.traceCoverage;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Traceability coverage</h2>
  <p class="muted">Query coverage, explain with evidence, analyze change impact.</p>
  ${renderGenericOpPanel('trace-query-coverage', 'traceability.query_coverage', 'Query coverage', `{"accepted_only": false, "implementation_kinds": [], "include_unindexed": false, "page": {"limit": 20}, "requirement_refs": [], "requirement_scope": {"tenant_id": "${attributeValue(who?.tenantId ?? 'default')}", "project_id": "${attributeValue(who?.projectId ?? 'default')}"}}`, 'traceCoverage')}
  ${renderGenericOpPanel('trace-explain', 'traceability.explain_with_evidence', 'Explain with evidence', '{"claim": "...", "max_tokens": 500, "refs": []}', 'traceCoverage')}
  ${renderGenericOpPanel('trace-change-impact', 'traceability.analyze_change_impact', 'Analyze change impact', '{"changed": [], "kinds": [], "max_depth": 2, "page": {"limit": 20}}', 'traceCoverage')}
  ${resultHtml}
</section>`;
}

/**
 * Traceability: generic operations panel.
 *
 * @param {object} state
 * @param {object} [who] The current identity — the scope templates prefill the
 *   live tenant/project (the server refuses a foreign scope).
 * @returns {string}
 */
function renderTraceOps(state, who) {
  const caps = stateCapabilities(state);
  if (!caps.canReadTrace) {
    return '<section class="card"><h2>Traceability operations</h2><p class="badge badge--warn">You do not have <code>trace:read</code>.</p></section>';
  }
  const result = state.traceOps;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  return `
<section class="card">
  <h2>Traceability operations</h2>
  <p class="muted">Advanced traceability operations (design gaps, revalidation, derivations, etc.).</p>
  ${renderGenericOpPanel('trace-design-gaps', 'traceability.find_design_gaps', 'Find design gaps', `{"requirement_refs": [], "scope": {"tenant_id": "${attributeValue(who?.tenantId ?? 'default')}", "project_id": "${attributeValue(who?.projectId ?? 'default')}"}}`, 'traceOps')}
  ${renderGenericOpPanel('trace-design-verify', 'traceability.design_verify', 'Design verify', '{"design_ref": "...", "dimension": "code"}', 'traceOps')}
  ${renderGenericOpPanel('trace-compare-revs', 'traceability.compare_revisions', 'Compare revisions', `{"from_revision": "...", "to_revision": "...", "scope": {"tenant_id": "${attributeValue(who?.tenantId ?? 'default')}", "project_id": "${attributeValue(who?.projectId ?? 'default')}"}}`, 'traceOps')}
  ${renderGenericOpPanel('trace-derivation-record', 'traceability.derivation_record', 'Record derivation', '{"derivation": {"derivation_id": "...", "method": "derive", "producer": "agent", "inputs": [], "confidence": 0.9, "produced_at": "1970-01-01T00:00:00Z", "source_hash": "sha256:...", "target_hash": "sha256:..."}}', 'traceOps')}
  ${renderGenericOpPanel('trace-derivation-get', 'traceability.derivation_get', 'Get derivation', '{"derivation_id": "..."}', 'traceOps')}
  ${renderGenericOpPanel('trace-revalidate', 'traceability.revalidate_stale', 'Revalidate stale', '{"asynchronous": true, "link_refs": [], "policy_id": "..."}', 'traceOps')}
    ${renderGenericOpPanel('trace-get-revalidation-job', 'traceability.get_revalidation_job', 'Get revalidation job', '{"job_id": "..."}', 'traceOps')}
    ${caps.canApproveTrace
      ? renderGenericOpPanel('trace-revalidation-policy', 'traceability.revalidation_policy_set', 'Set revalidation policy', '{"policy_id": "...", "triggers": []}', 'traceOps')
      : ''}
    ${resultHtml}
  </section>`;
}

/**
 * Database Intelligence: the connections & queries console.
 *
 * Typed forms for the six registry operations (DBAPI-01..06). Each form is
 * gated by its own registry scope — the console never offers a button the
 * gateway would refuse (I-4). The connection list is credential-free: the
 * wire `ConnectionView` never carries the credential, and the connect form
 * sends its credential over the wire only (never persisted by the studio).
 *
 * @param {object} state
 * @returns {string}
 */
function renderDatabaseConsole(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadDatabase && !caps.canConnectDatabase && !caps.canQueryDatabase) {
    return '<section class="card"><h2>Database</h2><p class="badge badge--warn">You do not have <code>database:read</code>, <code>database:connect</code>, or <code>database:query</code>.</p></section>';
  }
  const connections = Array.isArray(state.dbConnections) ? state.dbConnections : [];
  // The connection selector every per-connection form submits. An empty list
  // disables the selector rather than offering a submit that cannot work.
  const connectionSelect = (name, required = true) => `
  <label for="db-${attributeValue(name)}">connection</label>
  <select id="db-${attributeValue(name)}" name="${attributeValue(name)}"${required && connections.length === 0 ? ' disabled' : ''}>
    <option value=""${required ? ' selected disabled' : ''}>— select —</option>
    ${connections
      .map(
        (conn) => `<option value="${attributeValue(conn.connection_id ?? '')}">${text(conn.connection_id ?? '?')} (${text(conn.engine ?? '?')})</option>`,
      )
      .join('')}
  </select>`;

  const listForm = caps.canReadDatabase
    ? `
<form data-form="db-connections-list" class="asset-form">
  <h3>Registered connections</h3>
  <label class="row"><input type="checkbox" name="include_profiles" /> include cached profile summaries</label>
  <button type="submit">Refresh list</button>
</form>`
    : '';

  const connectionsTable =
    connections.length > 0
      ? `<table class="asset-table">
  <thead><tr><th>connection</th><th>engine</th><th>endpoint</th><th>database</th><th>profile</th><th>last probe</th></tr></thead>
  <tbody>
    ${connections
      .map(
        (conn) => `<tr>
  <td><code>${text(conn.connection_id ?? '—')}</code></td>
  <td>${text(conn.engine ?? '—')}</td>
  <td><code>${text(conn.endpoint ?? '—')}</code></td>
  <td>${text(conn.database || '—')}</td>
  <td>${conn.profile_built ? 'built' : 'not built'}</td>
  <td>${text(conn.last_probe ?? '—')}</td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '<p class="muted">No connections registered in this scope yet.</p>';

  const connectForm = caps.canConnectDatabase
    ? `
<form data-form="db-connect" class="asset-form">
  <h3>Register a connection</h3>
  <p class="muted">The credential travels over the wire for this call only — the studio never persists it, and the server never logs or echoes it. For the boot-time file config (the <code>db</code> section of the unified config, auto-connected at the next gateway start) use <code>ukma db-setup</code> on the server host or <code>system.db_config_set</code> over the wire.</p>
  <label for="db-connect-engine">engine</label>
  <select id="db-connect-engine" name="engine" required>
    <option value="sqlite">sqlite</option>
    <option value="postgres">postgres</option>
    <option value="mysql">mysql</option>
  </select>
  <label for="db-connect-endpoint">endpoint (host:port, or a SQLite file path)</label>
  <input id="db-connect-endpoint" name="endpoint" autocomplete="off" required />
  <label for="db-connect-database">database / schema (optional; empty for SQLite)</label>
  <input id="db-connect-database" name="database" autocomplete="off" />
  <label for="db-connect-connection-id">connection id (optional; generated when absent)</label>
  <input id="db-connect-connection-id" name="connection_id" autocomplete="off" />
  <label for="db-connect-credential">credential (optional)</label>
  <input id="db-connect-credential" name="credential" type="password" autocomplete="new-password" />
  <button type="submit">Connect</button>
</form>`
    : '<p class="badge badge--warn">Registering connections needs <code>database:connect</code>.</p>';

  const disconnectForm = caps.canConnectDatabase
    ? `
<form data-form="db-disconnect" class="asset-form">
  <h3>Remove a connection</h3>
  ${connectionSelect('disconnect')}
  <button type="submit"${connections.length === 0 ? ' disabled' : ''}>Disconnect</button>
</form>`
    : '';

  const profileForm = caps.canReadDatabase
    ? `
<form data-form="db-profile" class="asset-form">
  <h3>Read or rebuild a profile</h3>
  <p class="muted"><code>refresh</code> off returns the cached profile; on forces a fresh introspection round-trip.</p>
  ${connectionSelect('profile')}
  <label class="row"><input type="checkbox" name="refresh" /> refresh (force re-introspection)</label>
  <button type="submit"${connections.length === 0 ? ' disabled' : ''}>Get profile</button>
</form>`
    : '';

  const queryForm = caps.canQueryDatabase
    ? `
<form data-form="db-query" class="asset-form">
  <h3>Query</h3>
  <p class="muted">A natural-language question or a <code>SELECT</code> statement (validated against the connection's profile). The plan is shown with the rows — truncation is reported, never silent.</p>
  ${connectionSelect('connection')}
  <label for="db-query-q">question or SELECT</label>
  <textarea id="db-query-q" name="query" rows="3" required></textarea>
  <label for="db-query-max">max rows (optional; service default when absent)</label>
  <input id="db-query-max" name="max_rows" type="number" min="0" step="1" />
  <button type="submit"${connections.length === 0 ? ' disabled' : ''}>Run query</button>
</form>`
    : '';

  const generateForm = caps.canQueryDatabase
    ? `
<form data-form="db-generate" class="asset-form">
  <h3>Generate grounded content</h3>
  <p class="muted">Queries the connection, then generates content grounded in the rows. The generator is reported honestly (the development build is <code>rule-based/1</code>).</p>
  ${connectionSelect('connection')}
  <label for="db-generate-q">question or SELECT</label>
  <textarea id="db-generate-q" name="query" rows="3" required></textarea>
  <label for="db-generate-instruction">instruction (optional)</label>
  <textarea id="db-generate-instruction" name="instruction" rows="2"></textarea>
  <label for="db-generate-max">max rows (optional)</label>
  <input id="db-generate-max" name="max_rows" type="number" min="0" step="1" />
  <button type="submit"${connections.length === 0 ? ' disabled' : ''}>Generate</button>
</form>`
    : '';

  const audit = state.assets?.dbLastAction
    ? `<p class="muted">Last action: <code>${text(state.assets.dbLastAction.op)}</code> — ${text(state.assets.dbLastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-database">
  <h2>Database</h2>
  <p class="muted">Registered connections, schema profiles, and grounded queries (registry DBAPI-01..06).</p>
  ${listForm}
  <h3>Connections (${connections.length})</h3>
  ${connectionsTable}
  ${connectForm}
  ${disconnectForm}
  ${profileForm}
  ${queryForm}
  ${generateForm}
  ${renderDbResult(state.dbResult)}
  ${audit}
</section>`;
}

/**
 * One `database.*` result, typed by its wire shape:
 * generate (`GeneratedContent`), query (`QueryExecution`), profile
 * (`DatabaseProfile`), or a JSON dump for anything else.
 *
 * @param {object|null} result
 * @returns {string}
 */
function renderDbResult(result) {
  if (!result || typeof result !== 'object') return '<p class="muted">No result yet.</p>';
  if (typeof result.content === 'string' && result.plan && result.result) {
    // GeneratedContent: the content plus its grounding evidence.
    return `
<h3>Generated content</h3>
<p class="muted">generator <code>${text(result.generator ?? '—')}</code> · strategy ${text(result.plan.strategy ?? '—')} · SQL <code>${text(result.plan.sql ?? '—')}</code></p>
<pre class="result">${text(result.content)}</pre>
${renderDbRows(result.result)}`;
  }
  if (result.plan && result.result) {
    // QueryExecution: the plan plus its executed rows.
    return `
<h3>Query result</h3>
<p class="muted">strategy ${text(result.plan.strategy ?? '—')} · row limit ${text(result.plan.row_limit ?? '—')} · tables ${text((result.plan.tables ?? []).join(', ') || '—')}</p>
<p>SQL: <code>${text(result.plan.sql ?? '—')}</code></p>
${renderDbRows(result.result)}`;
  }
  if (Array.isArray(result.tables) && result.connection_id) {
    // DatabaseProfile: the live schema as introspected.
    const rows = result.tables
      .map(
        (table) => `<tr>
  <td><code>${text(table.table ?? table.name ?? '—')}</code></td>
  <td>${Array.isArray(table.columns) ? table.columns.map((col) => text(typeof col === 'string' ? col : (col.name ?? '?'))).join(', ') : '—'}</td>
</tr>`,
      )
      .join('');
    return `
<h3>Profile of <code>${text(result.connection_id)}</code></h3>
<p class="muted">engine ${text(result.engine ?? '—')} · database ${text(result.database || '—')} · built ${text(result.built_at ?? '—')}</p>
<table class="asset-table">
  <thead><tr><th>table</th><th>columns</th></tr></thead>
  <tbody>${rows}</tbody>
</table>`;
  }
  return `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`;
}

/**
 * A `DbClientResult` as a table (columns in order; `null` is SQL NULL).
 *
 * @param {{columns?: unknown, rows?: unknown, truncated?: boolean}} result
 * @returns {string}
 */
function renderDbRows(result) {
  const columns = Array.isArray(result?.columns) ? result.columns : [];
  const rows = Array.isArray(result?.rows) ? result.rows : [];
  const body = rows
    .map(
      (row) => `<tr>${(Array.isArray(row) ? row : [row])
        .map((cell) => `<td>${cell === null ? '<span class="muted">NULL</span>' : text(String(cell))}</td>`)
        .join('')}</tr>`,
    )
    .join('');
  return `
${rows.length > 0
    ? `<table class="asset-table">
  <thead><tr>${columns.map((col) => `<th>${text(String(col))}</th>`).join('')}</tr></thead>
  <tbody>${body}</tbody>
</table>`
    : '<p class="muted">No rows returned.</p>'}
${result?.truncated ? '<p class="badge badge--warn">truncated — the driver stopped at the row ceiling</p>' : ''}`;
}

/**
 * Database Intelligence: generic panels for all six operations, each gated by
 * its registry scope. This is the surface an operator uses when the typed
 * console does not cover a field they need (each panel is a structured form —
 * one input control per request field, no hand-written JSON).
 *
 * @param {object} state
 * @returns {string}
 */
function renderDatabaseOps(state) {
  const caps = stateCapabilities(state);
  if (!caps.canReadDatabase && !caps.canConnectDatabase && !caps.canQueryDatabase) {
    return '<section class="card"><h2>Database operations</h2><p class="badge badge--warn">You do not have any <code>database:*</code> scope.</p></section>';
  }
  const result = state.dbOps;
  const resultHtml = result
    ? `<h3>Result</h3><pre class="result">${text(JSON.stringify(result, null, 2))}</pre>`
    : '<p class="muted">No result yet.</p>';
  const listPanel = caps.canReadDatabase
    ? renderGenericOpPanel('db-ops-connections', 'database.connections', 'List connections', '{"include_profiles": false}', 'dbOps')
    : '';
  const profilePanel = caps.canReadDatabase
    ? renderGenericOpPanel('db-ops-profile', 'database.profile', 'Get / rebuild profile', '{"connection_id": "...", "refresh": false}', 'dbOps')
    : '';
  const connectPanel = caps.canConnectDatabase
    ? renderGenericOpPanel('db-ops-connect', 'database.connect', 'Register connection', '{"engine": "sqlite", "endpoint": "...", "database": "", "connection_id": null, "credential": null}', 'dbOps')
    : '';
  const disconnectPanel = caps.canConnectDatabase
    ? renderGenericOpPanel('db-ops-disconnect', 'database.disconnect', 'Remove connection', '{"connection_id": "..."}', 'dbOps')
    : '';
  const queryPanel = caps.canQueryDatabase
    ? renderGenericOpPanel('db-ops-query', 'database.query', 'Query', '{"connection_id": "...", "query": "...", "max_rows": null}', 'dbOps')
    : '';
  const generatePanel = caps.canQueryDatabase
    ? renderGenericOpPanel('db-ops-generate', 'database.generate', 'Generate grounded content', '{"connection_id": "...", "query": "...", "instruction": null, "max_rows": null}', 'dbOps')
    : '';
  return `
<section class="card">
  <h2>Database operations</h2>
  <p class="muted">Structured panels for every registry database operation (DBAPI-01..06) — one input per request field, including the fields the typed console does not cover. Panels appear only for the scopes this principal holds; the gateway enforces the same scopes either way.</p>
  ${listPanel}
  ${connectPanel}
  ${disconnectPanel}
  ${profilePanel}
  ${queryPanel}
  ${generatePanel}
  ${resultHtml}
</section>`;
}

/**
 * The unified config sections, in display order (ADR-105). The resolved read
 * (`system.config_get`) and the file write (`system.config_set`) share these
 * names.
 *
 * @type {string[]}
 */
const CONFIG_SECTIONS = [
  'profile', 'encryption', 'llm', 'vlm', 'embedding', 'rerank', 'db',
  'gateway', 'hooks', 'daemon', 'extraction', 'media', 'security',
];

/**
 * The writable fields of every section, in form order — one entry per field,
 * shared by the typed write form and (through `configSectionPrefill`) the
 * resolved view's display order. Types: `text` (a plain input), `number`
 * (a numeric input; the handler coerces), `bool` (a tri-state select:
 * keep / true / false). `profile` and `db.connections` are absent: the
 * profile has its dedicated editor and the connection list is edited with
 * `ukma db-setup` / `system.db_config_set`.
 *
 * `hint` documents a non-obvious field (an env-var name, a unit); it is
 * never interpolated into the field's accessible name.
 *
 * @type {Record<string, Array<{name: string, type: 'text'|'number'|'bool', hint?: string}>>}
 */
const CONFIG_FORM_SECTIONS = {
  encryption: [
    { name: 'key_env', hint: 'the environment variable holding the at-rest key' },
    { name: 'key_id' },
    { name: 'required', type: 'bool' },
  ],
  llm: [
    { name: 'base_url' },
    { name: 'api_key_env', hint: 'the environment variable holding the API key' },
    { name: 'model' },
    { name: 'timeout_secs', type: 'number' },
    { name: 'via_gateway', hint: 'set to 1 to route the model port through the local gateway proxy' },
    { name: 'gateway_key_env', hint: 'the environment variable holding the issued gateway key' },
    { name: 'gateway_port', type: 'number' },
  ],
  vlm: [
    { name: 'base_url' },
    { name: 'api_key_env', hint: 'the environment variable holding the API key' },
    { name: 'model' },
  ],
  embedding: [
    { name: 'base_url' },
    { name: 'api_key_env', hint: 'the environment variable holding the API key' },
    { name: 'model' },
    { name: 'dimension', type: 'number' },
    { name: 'onnx_model_path', hint: 'the provisioned model_int8.onnx path' },
    { name: 'onnx_tokenizer_path' },
    { name: 'onnx_models_dir', hint: 'root directory for provisioned ONNX models' },
  ],
  rerank: [
    { name: 'model_dir', hint: 'directory of a provisioned cross-encoder reranker' },
    { name: 'model' },
  ],
  db: [
    { name: 'tenant_id' },
    { name: 'project_id' },
  ],
  gateway: [
    { name: 'url' },
    { name: 'key_env', hint: 'the environment variable holding the issued gateway key' },
    { name: 'port', type: 'number' },
  ],
  hooks: [
    { name: 'scopes', hint: 'comma-separated scope list' },
    { name: 'tenant_id' },
    { name: 'project_id' },
    { name: 'agent_id' },
    { name: 'session_id' },
  ],
  daemon: [
    { name: 'poll_secs', type: 'number' },
    { name: 'idle_secs', type: 'number' },
  ],
  extraction: [{ name: 'compile_model' }],
  media: [
    { name: 'tesseract_bin' },
    { name: 'base_url' },
    { name: 'api_key_env', hint: 'the environment variable holding the API key' },
    { name: 'model' },
  ],
  security: [
    { name: 'root_api_key_env', hint: 'the environment variable holding the root API key bootstrap' },
  ],
};

/**
 * Render one typed form field. Blank (or "keep" for a boolean) keeps the
 * current value; a filled field is the only thing that travels in the merge
 * body. The field's accessible name is just `section.field` — the hint, if
 * any, is a sibling paragraph, so screen readers do not read the boilerplate
 * "(blank keeps the current value)" dozens of times.
 *
 * @param {string} section
 * @param {{name: string, type?: 'text'|'number'|'bool', hint?: string}} field
 * @param {string} prefill the resolved current value, as a string ('' when unset)
 * @returns {string}
 */
function renderConfigField(section, field, prefill) {
  const id = `settings-cfg-${section}-${field.name}`;
  const name = `${section}.${field.name}`;
  if (field.type === 'bool') {
    return `  <label for="${id}">${section}.${field.name}</label>
  <select id="${id}" name="${attributeValue(name)}">
    <option value="" selected>keep the current value</option>
    <option value="true"${prefill === 'true' ? ' selected' : ''}>true</option>
    <option value="false"${prefill === 'false' ? ' selected' : ''}>false</option>
  </select>`;
  }
  const numeric = field.type === 'number';
  return `  <label for="${id}">${section}.${field.name}${field.hint ? ` — ${text(field.hint)}` : ''}</label>
  <input id="${id}" name="${attributeValue(name)}" value="${attributeValue(prefill)}" autocomplete="off"${numeric ? ' type="number" min="0" step="1"' : ''} />`;
}

/**
 * The prefill string for one field of the resolved view: `null`/undefined is
 * blank (the file layer never set it), a boolean renders as "true"/"false"
 * for the tri-state select.
 *
 * @param {object} sectionView
 * @param {string} name
 * @returns {string}
 */
function configFieldPrefill(sectionView, name) {
  const value = sectionView?.[name];
  if (value === null || value === undefined) return '';
  return typeof value === 'boolean' ? String(value) : String(value);
}

/**
 * The typed write form for every section except `profile` (its own editor)
 * — one collapsible `<details>` per section, each prefilled from the last
 * resolved read when one exists. A single submit sends every filled field
 * across all sections; blank fields keep their current values.
 *
 * @param {object} state
 * @returns {string}
 */
function renderConfigForm(state) {
  const file = state.configFile ?? {};
  const details = Object.entries(CONFIG_FORM_SECTIONS)
    .map(
      ([section, fields]) => `<details class="op-fields">
  <summary><code>${text(section)}</code></summary>
${fields.map((field) => renderConfigField(section, field, configFieldPrefill(file[section], field.name))).join('\n')}
</details>`,
    )
    .join('\n');
  return `
<form data-form="settings-config-form-set" class="asset-form">
  <h3>Write the unified configuration</h3>
  <p class="muted">Typed form for <code>system.config_set</code> (SYS-54; needs <code>system:manage</code>): one collapsible group per section. The form is prefilled with the resolved values on arrival (the page pulls the read automatically; Refresh via Read for the latest). <strong>Blank fields keep their current values</strong> (field-level merge, not a section replacement). The <code>profile</code> section has its own editor; <code>db.connections</code> (the boot-time connection list) is edited with <code>ukma db-setup</code> on the host or <code>system.db_config_set</code> over the wire. Credentials are <strong>environment-variable names</strong> (<code>api_key_env</code>, <code>key_env</code>, …) — a plaintext secret is refused. <strong>Takes effect at the next gateway boot</strong> — the runtime reads the file once per process.</p>
${details}
  <button type="submit">Write ukma.json</button>
</form>`;
}

/**
 * One config value: scalars as text, booleans as on/off badges, nested
 * objects/arrays as JSON. Credentials arrive masked on the wire, so a JSON
 * value can never echo a secret (ADR-105).
 *
 * @param {unknown} value
 * @returns {string}
 */
function renderConfigValue(value) {
  if (value === null || value === undefined) return '—';
  if (typeof value === 'boolean') {
    return `<span class="badge${value ? '' : ' badge--warn'}">${value ? 'on' : 'off'}</span>`;
  }
  if (typeof value === 'object') {
    return `<code>${text(JSON.stringify(value))}</code>`;
  }
  return `<code>${text(value)}</code>`;
}

/**
 * One config section as a key → value table (the resolved view).
 *
 * @param {string} name
 * @param {object} section
 * @returns {string}
 */
function renderConfigSection(name, section) {
  if (!section || typeof section !== 'object') {
    return `<h3>${text(name)}</h3><p class="muted">—</p>`;
  }
  const rows = Object.entries(section)
    .map(
      ([key, value]) => `<tr>
  <td><code>${text(key)}</code></td>
  <td>${renderConfigValue(value)}</td>
</tr>`,
    )
    .join('');
  return `
<h3>${text(name)}</h3>
<table class="asset-table">
  <thead><tr><th>field</th><th>resolved value</th></tr></thead>
  <tbody>${rows}</tbody>
</table>`;
}

/**
 * The unified `ukma.json` resolved view (`system.config_get`): the file paths,
 * the layer load report, and every section with its resolved values. Two
 * honest boundaries stay on the page:
 * - **credentials are masked** — `*_set` plus the fixed mask `***` come back,
 *   never the secret; the write names the environment variable, not the value.
 * - **writes take effect at the next boot** — the runtime reads the file once
 *   per process; the write response says so (`restart_required`).
 *
 * @param {object|null} data
 * @returns {string}
 */
function renderConfigFile(data) {
  if (!data || typeof data !== 'object') return '<p class="muted">No file read yet.</p>';
  const report = data.report ?? {};
  const layerRow = (name) => {
    const layer = report[name];
    if (!layer || typeof layer !== 'object') {
      return `<tr><td>${text(name)}</td><td>—</td><td>—</td></tr>`;
    }
    const loaded = layer.loaded === true;
    return `<tr>
  <td>${text(name)}</td>
  <td><span class="badge${loaded ? '' : ' badge--warn'}">${loaded ? 'loaded' : 'not loaded'}</span></td>
  <td><code>${text(layer.path ?? '—')}</code></td>
</tr>`;
  };
  const layers = ['project', 'user'].map(layerRow).join('');
  const warnings =
    Array.isArray(report.warnings) && report.warnings.length > 0
      ? `<p class="muted">Warnings: ${report.warnings
          .map((w) => `<span class="badge badge--warn">${text(w)}</span>`)
          .join(' ')}</p>`
      : '<p class="muted">No warnings.</p>';
  const sections = CONFIG_SECTIONS.filter((name) => data[name] !== undefined)
    .map((name) => renderConfigSection(name, data[name]))
    .join('');
  return `
<p><span class="badge">unified config</span> project <code>${text(data.path ?? '—')}</code> · user <code>${text(data.user_path ?? '—')}</code></p>
<h3>Layer load report</h3>
<table class="asset-table">
  <thead><tr><th>layer</th><th>status</th><th>path</th></tr></thead>
  <tbody>${layers}</tbody>
</table>
${warnings}
${sections}`;
}

/**
 * Models & configuration — the unified-config page (ADR-105).
 *
 * The page is organised around the one config file the runtime reads:
 * `.ukma/ukma.json` / `~/.ukma/ukma.json`.
 *
 * - **Status** — the gateway's own report: model wiring (`system.capabilities`)
 *   and the storage profile it is actually serving (`system.storage_status`).
 *   A snapshot, not a poll — the Refresh button re-pulls both.
 * - **Read** — `system.config_get`: the resolved effective values of all
 *   sections plus the layer load report, credentials masked.
 * - **Edit** — `system.config_set`: the storage-profile editor (kind dropdown
 *   + the backend fields that kind makes relevant) and one collapsible group
 *   per remaining section. Blank fields keep their current values.
 * - **Runtime** — `system.update_configuration`: a running-process key, not
 *   persisted; labeled as such.
 *
 * The legacy host-file surface (SYS-49..52) is retired from the page: its
 * handlers already write the unified file's `[llm]` and `[db]` sections. The
 * wire operations remain for remote operators; `ukma llm-setup` /
 * `ukma db-setup` manage the same values from the host shell.
 *
 * Two honest boundaries stay on the page:
 * - **writes take effect at the next boot** — the runtime reads the file
 *   once per process; the response says so (`restart_required`).
 * - **credentials are masked on the read path** — `*_set` plus the fixed
 *   mask `***`; the file stores environment-variable names, never secrets.
 *
 * @param {object} state
 * @returns {string}
 */
function renderSettings(state) {
  const caps = stateCapabilities(state);
  const settings = state.settings ?? { capabilities: null, lastAction: null };
  const caps_ = settings.capabilities;
  const storage = settings.storageStatus ?? null;
  const llm = caps_ && typeof caps_ === 'object' ? caps_.llm : null;

  if (!caps.canReadSystem && !caps.canManageConfig) {
    return '<section class="card"><h2>Models &amp; configuration</h2><p class="badge badge--warn">You do not have <code>system:read</code> or <code>system:manage</code>.</p></section>';
  }

  // ---- 1. status ----
  const llmBlock = !llm
    ? ''
    : llm && llm.status === 'wired'
      ? `<p><span class="badge">model wired</span> provider <code>${text(llm.provider ?? '—')}</code> · model ${text(llm.model ?? '—')} · timeout ${text(llm.timeout_secs ?? '—')}s</p>`
      : `<p><span class="badge badge--warn">model unwired</span> ${text(llm?.note ?? 'no model provider is configured in this build')}</p>`;
  const storageBlock = !storage
    ? ''
    : `<p><span class="badge${storage.durable ? '' : ' badge--warn'}">storage ${text(storage.profile ?? '—')}</span> ${storage.durable ? 'durable' : 'not durable (tests/benchmarks only)'} · adapter <code>${text((storage.adapters ?? [])[0] ?? '—')}</code>${Array.isArray(storage.warnings) && storage.warnings.length > 0 ? ` · ${storage.warnings.map((w) => `<span class="badge badge--warn">${text(w)}</span>`).join(' ')}` : ''}</p>`;
  const statusBlock = caps.canReadSystem
    ? `
<section>
  <h3>Status</h3>
  ${llmBlock || storageBlock ? `${llmBlock}${storageBlock}` : '<p class="muted">No snapshot yet — press Refresh to pull the gateway report.</p>'}
  <form data-form="settings-capabilities" class="asset-form">
    <button type="submit">Refresh status</button>
  </form>
</section>`
    : '';

  // The capabilities snapshot keeps its detail tables (adapters, domain
  // counts) in a collapsible block — the summary line above is what most
  // operators need at a glance.
  const adaptersTable =
    Array.isArray(caps_?.adapters) && caps_.adapters.length > 0
      ? `<table class="asset-table">
  <thead><tr><th>adapter</th><th>version</th><th>backend</th><th>ports</th></tr></thead>
  <tbody>
    ${caps_.adapters
      .map(
        (adapter) => `<tr>
  <td><code>${text(adapter.adapter_id ?? '—')}</code></td>
  <td>${text(adapter.adapter_version ?? '—')}</td>
  <td>${text(adapter.backend_kind ?? '—')}</td>
  <td>${(adapter.supported_ports ?? []).map((port) => `<code>${text(port)}</code>`).join(' ')}</td>
</tr>`,
      )
      .join('')}
  </tbody>
</table>`
      : '';
  const domainsTable =
    caps_ && typeof caps_.domains === 'object'
      ? `<p class="muted">${Object.entries(caps_.domains)
          .map(([domain, count]) => `${text(domain)}: ${text(count)}`)
          .join(' · ')}</p>`
      : '';
  const capsDetail =
    adaptersTable || domainsTable
      ? `<details class="op-fields">
  <summary>Adapter &amp; operation details</summary>
  ${adaptersTable}
  ${domainsTable}
</details>`
      : '';

  // The legacy host-file forms (SYS-49..52) are retired from this page:
  // their handlers already read and write the *unified* config file
  // (ADR-105), so they were a duplicate surface over the same `[llm]` and
  // `[db]` sections the typed form covers. The wire operations remain
  // for remote operators; only the page stops offering them.

  const manageWarn = caps.canManageConfig
    ? ''
    : '<p class="badge badge--warn">Editing configuration needs <code>system:manage</code>.</p>';

  // ---- 3. runtime (not persisted) ----
  const runtimeForm = caps.canManageConfig
    ? `
<section>
  <h3>Runtime key <span class="badge badge--warn">runtime-only</span></h3>
  <form data-form="settings-config-set" class="asset-form">
    <p class="muted">Writes one gateway runtime configuration key (<code>system.update_configuration</code>, SYS-47; needs <code>system:manage</code>). <strong>Runtime-only: it changes this running process and is not persisted to <code>ukma.json</code></strong> — a restart discards it; use the config editors above for durable changes. The call is idempotent and etag-gated: submit the current <code>expected_etag</code> when you know it — the gateway promotes an inline <code>expected_etag</code> into the request context.</p>
    <label for="settings-config-key">key</label>
    <input id="settings-config-key" name="key" autocomplete="off" required />
    <label for="settings-config-value-type">value type</label>
    <select id="settings-config-value-type" name="value_type">
      <option value="string" selected>string</option>
      <option value="number">number</option>
      <option value="boolean">boolean</option>
      <option value="json">json (for objects / arrays)</option>
    </select>
    <label for="settings-config-value">value</label>
    <input id="settings-config-value" name="value" autocomplete="off" />
    <label for="settings-config-value-json">value — JSON (used only when the type is "json")</label>
    <textarea id="settings-config-value-json" name="value_json" rows="2" hidden>{}</textarea>
    <p class="muted">The typed fields cover strings, numbers and booleans; objects and arrays need the JSON field — switch the type to "json" to use it.</p>
    <label for="settings-config-etag">expected_etag (the gateway requires it — e.g. <code>config-v0</code>; each successful set advances it)</label>
    <input id="settings-config-etag" name="expected_etag" autocomplete="off" />
    <button type="submit">Set key</button>
  </form>
</section>`
    : '';

  // ---- 2. read ----
  const configFileReadForm = caps.canReadSystem
    ? `
<section>
  <h3>Read the unified configuration</h3>
  <form data-form="settings-config-file-get" data-op="system.config_get" data-result="configFile" class="asset-form">
    <p class="muted">Reads the server host's unified config file (<code>system.config_get</code>, SYS-53; needs <code>system:read</code>): the resolved effective values of all sections plus the layer load report. Credentials are masked on the wire — <code>*_set</code> and the fixed mask <code>***</code> come back, never the secret. The read also prefills the editors below.</p>
    <button type="submit">Read ukma.json</button>
  </form>
  ${state.configFile ? `<h4>ukma.json (resolved)</h4>${renderConfigFile(state.configFile)}` : ''}
</section>`
    : '';

  // ---- 3. edit ----
  // ---- the typed storage-profile editor ----
  // A typed wrapper around `system.config_set` for the `profile` section:
  // a kind dropdown plus the backend fields that kind makes relevant. Only
  // the fields matching the selected kind travel in the merge body, so
  // switching kind never sends (or erases) the previous backend's URL; the
  // form states the merge boundary honestly. The fields prefill from the
  // last resolved read (`state.configFile`) when one exists.
  const PROFILE_KINDS = ['memory', 'embedded', 'sqlite', 'postgres', 'mysql'];
  let profileEditForm = '';
  if (caps.canManageConfig) {
    const p = state.configFile?.profile ?? {};
    const kind = PROFILE_KINDS.includes(p.kind) ? p.kind : 'sqlite';
    const kindOptions = PROFILE_KINDS.map(
      (v) => `<option value="${v}"${kind === v ? ' selected' : ''}>${v}</option>`,
    ).join('');
    // The shared-mode preview: the derived DB path for the recommended
    // same-host team deployment. The runtime factory default stays
    // project-local (`<cwd>/.ukma/ukma.sqlite`); this block only prefills a
    // shared location into `db_path` — no new wire field is introduced.
    const currentDbPath = String(p.db_path ?? '').trim();
    const derivedPathLabel = currentDbPath || '<dir>/ukma-team.sqlite';
    // `kindValue` may name several kinds (space-separated) when one field
    // serves more than one backend — `db_path` is shared by `sqlite` and
    // `embedded`. The fieldset shows when the selected kind is in the list.
    const kindField = (kindValue, fieldName, legend, hint) => `
<fieldset data-kind-for="${kindValue}"${kindValue.split(/\s+/).includes(kind) ? '' : ' hidden'}>
  <legend>${legend}</legend>
  <label for="settings-profile-${fieldName}">${fieldName} (optional; blank keeps the current value)</label>
  <input id="settings-profile-${fieldName}" name="${fieldName}" value="${attributeValue(p[fieldName] ?? '')}" autocomplete="off" />
  <p class="muted">${hint}</p>
</fieldset>`;
    profileEditForm = `
<form data-form="settings-config-profile-set" class="asset-form">
  <h4>Storage profile <code>(profile)</code></h4>
  <p class="muted">Typed editor for the <code>profile</code> section via <code>system.config_set</code> (SYS-54; needs <code>system:manage</code>). The kind dropdown picks the L1 storage backend; the matching backend field follows it. <strong>Blank fields keep their current values</strong> (field-level merge) — switching kind does not erase the previous backend's URL. <strong>Takes effect at the next gateway boot</strong> — the runtime reads the file once per process. The fields are prefilled with the resolved values on arrival.</p>
  <label for="settings-profile-kind">kind</label>
  <select id="settings-profile-kind" name="profile_kind">${kindOptions}</select>
  <fieldset>
    <legend>Scope</legend>
    <label for="settings-profile-tenant_id">tenant_id (optional)</label>
    <input id="settings-profile-tenant_id" name="tenant_id" value="${attributeValue(p.tenant_id ?? '')}" autocomplete="off" />
    <label for="settings-profile-project_id">project_id (optional)</label>
    <input id="settings-profile-project_id" name="project_id" value="${attributeValue(p.project_id ?? '')}" autocomplete="off" />
  </fieldset>
${kindField('sqlite embedded', 'db_path', 'Storage file', 'The storage file used when kind is <code>sqlite</code> (SQLite database) or <code>embedded</code> (JSON canonical store). The parent directory must already exist.')}
${kindField('postgres', 'postgres_url', 'PostgreSQL', 'The PostgreSQL DSN used when kind is <code>postgres</code>.')}
<fieldset data-kind-for="sqlite"${kind === 'sqlite' ? '' : ' hidden'}>
  <legend>Same-host small-team sharing (recommended for teams)</legend>
  <p class="muted">The runtime factory default stays <code>&lt;cwd&gt;/.ukma/ukma.sqlite</code> (project-local, usable before <code>ukma init</code>). For a team-shared database, point <code>db_path</code> at a dedicated directory on the <strong>local filesystem</strong>: type a shared directory below and it prefills <code>db_path</code> (above) as <code>&lt;dir&gt;/ukma-team.sqlite</code> — still editable by hand.</p>
  <label for="settings-profile-shared_dir">Shared directory</label>
  <input id="settings-profile-shared_dir" name="shared_dir" placeholder="D:\\ukma-shared or /var/lib/ukma" autocomplete="off" data-shared-dir />
  <p class="muted">Derived DB path: <code id="settings-profile-derived-path">${derivedPathLabel}</code></p>
  <ul class="muted">
    <li>Local filesystem only — not NFS/SMB network drives, not cloud-synced folders (OneDrive/Dropbox).</li>
    <li>The directory must already exist: a custom <code>db_path</code> with a missing parent is a named error, never a silent mkdir.</li>
    <li>Never inside a project's <code>.ukma/</code> — <code>ukma uninit</code> removes that directory.</li>
    <li>Set a distinct <code>tenant_id</code>/<code>project_id</code> per user or team: the defaults (<code>default</code>) share one scope.</li>
    <li>Back up the DB file together with the adjacent <code>ukma-team.artifacts/</code> directory.</li>
    <li>Enable at-rest encryption (<code>UKMA_ENCRYPTION_KEY</code>) for a shared file.</li>
  </ul>
</fieldset>
${kindField('mysql', 'mysql_url', 'MySQL', 'The MySQL DSN (<code>mysql://user[:pass@]host[:port]/database</code>) used when kind is <code>mysql</code>.')}
  <label for="settings-profile-qdrant_url">qdrant_url (optional; the vector backend for the postgres profile)</label>
  <input id="settings-profile-qdrant_url" name="qdrant_url" value="${attributeValue(p.qdrant_url ?? '')}" autocomplete="off" />
  <label for="settings-profile-neo4j_url">neo4j_url (optional; the graph add-on for the postgres profile — requires the <code>neo4jprofile</code> build)</label>
  <input id="settings-profile-neo4j_url" name="neo4j_url" value="${attributeValue(p.neo4j_url ?? '')}" autocomplete="off" />
  <p class="muted">When <code>neo4j_url</code> is set under kind <code>postgres</code>, the Graph port is served by Neo4j instead of the PostgreSQL graph tables; credentials stay in the server environment (<code>UKMA_NEO4J_USER</code> / <code>UKMA_NEO4J_PASSWORD</code> / <code>UKMA_NEO4J_DATABASE</code>), never in the file. A build without the add-on feature refuses the configuration at boot.</p>
  <button type="submit">Write storage profile</button>
</form>`;
  }

  const configFileWriteForm = caps.canManageConfig ? renderConfigForm(state) : '';

  const audit = settings.lastAction
    ? `<p class="muted">Last action: <code>${text(settings.lastAction.op)}</code> — ${text(settings.lastAction.message)}</p>`
    : '';

  return `
<section class="card" id="asset-settings">
  <h2>Models &amp; configuration</h2>
  <p class="muted">The gateway's unified config file (<code>.ukma/ukma.json</code>, <code>~/.ukma/ukma.json</code>, ADR-105): status, resolved read, typed editors, and runtime-only keys. File writes take effect at the next gateway boot; the CLI wizards (<code>ukma llm-setup</code> / <code>ukma db-setup</code>) manage the same values from the host shell. The legacy <code>llm.json</code> / <code>db.json</code> file forms are retired — the unified config covers the same sections (<code>llm</code>, <code>db</code>).</p>
  ${statusBlock}
  ${capsDetail}
  ${configFileReadForm}
  <section>
    <h3>Edit the configuration</h3>
    ${manageWarn}
    ${profileEditForm}
    ${configFileWriteForm}
  </section>
  ${runtimeForm}
  ${audit}
</section>`;
}

/**
 * Map from a page id (nav.js) to the markup it renders. Every page is an
 * existing section builder; only the active page renders per navigation. The
 * review page wraps the extraction (rendering its empty state when none is
 * open) and offers the open-an-extraction form.
 *
 * @type {Record<string, (state: object, options: {who: object, health: object, extraction?: object, diff?: object}) => string>}
 */
const PAGE_RENDERERS = {
  dashboard: (s, o) => renderDashboard(s, o.health, o.who),
  browser: (s, o) => renderBrowser(s, o.who),
  tree: (s, o) => renderTree(s, o.who),
  editor: (s, o) => renderEditor(s, o.who),
  review: (s, o) => `${renderExtractionOpen()}${renderReview(s, o.extraction?.model, o.extraction?.id)}`,
  'memory-assets': (s, o) => renderMemoryAssets(s, o.who),
  sessions: (s, o) => renderSessions(s, o.who),
  working: (s) => renderWorkingConsole(s),
  privacy: (s) => renderPrivacyConsole(s),
  rules: (s) => renderRulesConsole(s),
  procedures: (s) => renderProceduresConsole(s),
  consolidation: (s) => renderConsolidationConsole(s),
  requirements: (s) => renderRequirementsConsole(s),
  templates: (s) => renderTemplatesConsole(s),
  snapshots: (s) => renderSnapshotsConsole(s),
  kanban: (s) => renderKanbanConsole(s),
  documents: (s) => renderDocuments(s),
  skills: (s) => renderSkills(s),
  jobs: (s) => renderJobs(s),
  namespace: (s, o) => renderNamespace(s, o.who),
  monitoring: (s) => renderMonitoring(s),
  logs: (s) => renderLogs(s),
  watches: (s) => renderWatches(s),
  compile: (s) => renderCompile(s),
  acl: (s, o) => renderAcl(s, o.who),
  identity: (s, o) => renderAdmin(s, o.who),
  connection: (s, o) => renderConnection(s, o.who),
  'gateway-resources': (s, o) => renderGatewayResources(s, o.who),
  chat: (s) => renderChat(s),
  oauth: (s) => renderOauth(s),
  'code-symbols': (s) => renderCodeSymbols(s),
  'code-search': (s) => renderCodeSearch(s),
  'code-impact': (s) => renderCodeImpact(s),
  'code-graph': (s) => renderCodeGraph(s),
  'code-ops': (s) => renderCodeOps(s),
  'trace-links': (s) => renderTraceLinks(s),
  'trace-coverage': (s, o) => renderTraceCoverage(s, o.who),
  'trace-ops': (s, o) => renderTraceOps(s, o.who),
  database: (s) => renderDatabaseConsole(s),
  'database-ops': (s) => renderDatabaseOps(s),
  settings: (s) => renderSettings(s),
};

/**
 * The whole page body for the current state: the function menu, then only the
 * active page (plus the diff overlay when present). The old anchor nav is gone
 * — the function menu replaces it, and same-domain pages live in one submenu.
 *
 * The menu and the page live in a two-column `.layout`: on wide screens the
 * menu becomes a sticky left sidebar with always-expanded group lists
 * (styles.css media query); on narrow screens it falls back to the wrapping
 * top bar with hover-revealed dropdowns. The markup is identical either way —
 * only CSS switches, so no script and no state is involved.
 *
 * @param {object} state
 * @param {{who: object, health: object, extraction?: object, diff?: object}} options
 * @returns {string}
 */
export function renderStudio(state, options) {
  const { diff } = options;
  const caps = stateCapabilities(state);
  const activeView = resolveActiveView(state, caps);
  const render = PAGE_RENDERERS[activeView] ?? PAGE_RENDERERS.dashboard;
  const pageHtml = render(state, options);
  const diffHtml = diff ? renderDiff(diff.sections, diff.labels) : '';
  const errorBanner =
    state.error && state.phase === 'error'
      ? `<div class="banner banner--error" role="alert">
          <span class="banner__icon" aria-hidden="true">&#9888;</span>
          <span class="banner__body">
            <strong class="banner__code">${text(state.error.code)}</strong>
            <span class="banner__message">${text(state.error.message)}</span>
          </span>
          <button type="button" class="banner__dismiss" data-action="dismiss-error" aria-label="Dismiss error">&#10005;</button>
        </div>`
      : '';
  return `
<div class="layout">
${renderNav(state, activeView)}
<div class="layout__content">
${errorBanner}
${pageHtml}
${diffHtml}
</div>
</div>`.trim();
}
