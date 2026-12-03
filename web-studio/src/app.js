// DOM wiring for the studio.
//
// This file owns *behaviour*, never markup: it calls the pure modules and hands
// their output to the renderer. The split is what lets the interesting logic
// (etag handling, diffing, permissions, escaping) be tested without a browser.

import { createClient } from './api.js';
import { capabilities } from './permissions.js';
import { diffRevisions } from './diff.js';
import { applyDecision, reviewInput, reviewModel } from './review.js';
import {
  applySave,
  applySearch,
  applySessions,
  applyTreePage,
  createState,
  editDraft,
  editInput,
  isDirty,
  resetTree,
  resolveConflictByKeepingDraft,
  resolveConflictByReload,
  selectMemory,
  selectSession,
} from './state.js';
import { renderStudio } from './render.js';

/**
 * Where the page gets its identity. The server injects
 * `window.UKMA_STUDIO = {tenantId, projectId, principalId, scopes, baseUrl}`;
 * query parameters are the fallback for a hand-opened page.
 *
 * @param {any} win
 * @returns {{tenantId: string, projectId: string, principalId: string, scopes: string[], baseUrl: string}}
 */
export function readConfig(win = globalThis) {
  const injected = win.UKMA_STUDIO ?? {};
  const params = new win.URLSearchParams?.(win.location?.search ?? '') ?? new URLSearchParams();
  return {
    tenantId: injected.tenantId ?? params.get('tenant') ?? 'default',
    projectId: injected.projectId ?? params.get('project') ?? 'default',
    principalId: injected.principalId ?? params.get('principal') ?? 'anonymous',
    scopes: injected.scopes ?? (params.get('scopes') ?? '').split(',').filter(Boolean),
    baseUrl: injected.baseUrl ?? '',
  };
}

/**
 * Identity the server can provide for a studio page (M9-S12-T10).
 *
 * A browser cannot send an API key it does not have, so the server exposes the
 * already-authenticated identity at `/studio/config.json`. When the page was
 * opened by hand (no injection, no server) the query-parameter fallback stands.
 *
 * @param {any} win
 * @param {object} options
 * @returns {Promise<{tenantId: string, projectId: string, principalId: string, scopes: string[], baseUrl: string}>}
 */
export async function loadConfig(win = globalThis, options = {}) {
  const config = readConfig(win);
  if (win.UKMA_STUDIO) return config;
  const fetchImpl = options.fetchImpl ?? win.fetch;
  if (typeof fetchImpl !== 'function') return config;
  try {
    const response = await fetchImpl('config.json', {
      headers: { accept: 'application/json' },
    });
    if (!response?.ok) return config;
    const body = await response.json();
    return {
      ...config,
      tenantId: body.tenant_id ?? config.tenantId,
      projectId: body.project_id ?? config.projectId,
      principalId: body.principal_id ?? config.principalId,
      scopes: Array.isArray(body.scopes) ? body.scopes : config.scopes,
    };
  } catch {
    return config;
  }
}

/**
 * The kind of a record, from the result list. `memory.retrieve` needs it, and the
 * studio already knows it for every row it rendered.
 *
 * @param {object} state
 * @param {string} id
 * @returns {string}
 */
export function inferKind(state, id) {
  const found = state.items.find((item) => item.reference?.id === id);
  if (found?.kind) return found.kind;
  if (state.selected?.reference?.id === id && state.selected.kind) return state.selected.kind;
  return 'episodic';
}

/**
 * Wire the studio to a document.
 *
 * @param {Document} doc
 * @param {object} [options]
 * @returns {Promise<{state: object, destroy: () => void}>}
 */
export async function start(doc, options = {}) {
  const win = options.win ?? globalThis;
  const config = await loadConfig(win, options);
  const who = {
    tenantId: config.tenantId,
    projectId: config.projectId,
    principalId: config.principalId,
  };
  const client =
    options.client ??
    createClient({
      baseUrl: config.baseUrl,
      context: {
        tenantId: config.tenantId,
        projectId: config.projectId,
        principalId: config.principalId,
        scopes: config.scopes,
      },
      fetchImpl: options.fetchImpl,
    });

  let state = { ...createState({ scopes: config.scopes }), plan: false };
  let health = null;
  let extraction = null;
  let diff = null;

  const root = doc.getElementById('studio');

  const paint = () => {
    root.innerHTML = renderStudio(state, {
      who,
      health,
      extraction: extraction
        ? { id: extraction.id, model: reviewModel({ entries: extraction.entries }) }
        : null,
      diff,
    });
  };

  const flash = (code, message) => {
    state = { ...state, phase: 'error', error: { code, message } };
    paint();
  };

  const loadHealth = async () => {
    const result = await client.call('system.metrics', {});
    if (result.ok) health = result.data?.memory_health ?? null;
  };

  const loadSessions = async () => {
    const result = await client.call('memory.session_list', {
      state: null,
      page: { cursor: null, limit: 50 },
    });
    if (!result.ok) return;
    state = applySessions(state, result.data);
  };

  const openSession = async (sessionId) => {
    const result = await client.call('memory.session_get', {
      session_id: sessionId,
      include_turns: true,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = selectSession(state, result.data);
    paint();
  };

  const loadTreePage = async (cursor) => {
    const result = await client.call('memory.list', {
      kinds: [],
      page: { cursor, limit: 50 },
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = applyTreePage(state, result.data);
    paint();
  };

  const resetAndLoadTree = async () => {
    state = resetTree(state);
    await loadTreePage(null);
  };

  const search = async (query, plan) => {
    const result = await client.call('memory.search', {
      query: {
        query,
        kinds: [],
        max_results: 25,
        detail: 'summary',
        max_tokens: 20000,
        plan,
      },
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = { ...applySearch(state, result.data, query), plan };
    paint();
  };

  const retrieve = (id) =>
    client.call('memory.retrieve', {
      memory: { id, kind: inferKind(state, id) },
      detail: 'full',
      max_tokens: 20000,
    });

  const select = async (id) => {
    const result = await retrieve(id);
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    state = selectMemory(state, result.data);
    diff = null;
    paint();
  };

  const save = async () => {
    const prepared = editInput(state);
    if (!prepared) return;
    if (!capabilities(state.scopes).canEdit) {
      flash('FORBIDDEN', 'editing needs memory:write');
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.update_revision', prepared.input, {
      expectedEtag: prepared.expectedEtag,
      idempotencyKey: `studio-save-${prepared.expectedEtag}`,
    });
    state = await applySave(state, result, async (memoryId) => retrieve(memoryId));
    await loadHealth();
    diff = null;
    paint();
  };

  const showDiff = () => {
    if (!state.selected) return;
    // Compare what was read with what is drafted: the studio shows the pending
    // change before it is written.
    diff = {
      sections: diffRevisions(
        { summary: state.selected.summary ?? '', content: state.selected.content ?? '' },
        { summary: state.draft?.summary ?? '', content: state.draft?.content ?? '' },
      ),
      labels: { before: 'as read', after: 'as drafted' },
    };
    paint();
  };

  const openExtraction = async (extractionId) => {
    const result = await client.call('memory.diff', { extraction_id: extractionId });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    extraction = { id: extractionId, entries: result.data?.entries ?? [] };
    diff = null;
    paint();
  };

  const decide = async (extractionId, proposalId, accept) => {
    const input = reviewInput(extractionId, { proposalId, accept });
    const result = await client.call('memory.review_extraction', input, {
      idempotencyKey: `studio-review-${extractionId}-${proposalId}-${accept}`,
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      return;
    }
    extraction = {
      id: extractionId,
      entries: applyDecision(extraction.entries, proposalId, accept),
    };
    paint();
  };

  const onInput = (event) => {
    const target = event.target;
    if (!target || !target.name) return;
    if (target.name === 'summary' || target.name === 'content') {
      state = editDraft(state, { [target.name]: target.value });
      // Enable/disable Save without a full repaint, which would move the caret.
      const dirty = isDirty(state);
      const saveButton = root.querySelector('[data-action="save"]');
      const revertButton = root.querySelector('[data-action="revert"]');
      if (saveButton) saveButton.disabled = !dirty;
      if (revertButton) revertButton.disabled = !dirty;
    }
  };

  // M9-S12-T7: write from the tree.
  const writeFromTree = async (form) => {
    const kind = form.querySelector('[name="kind"]')?.value?.trim() || 'episodic';
    const summary = form.querySelector('[name="summary"]')?.value?.trim() || '';
    if (!summary) {
      flash('INVALID_ARGUMENT', 'summary is required');
      return;
    }
    if (!capabilities(state.scopes).canEdit) {
      flash('FORBIDDEN', 'writing needs memory:write');
      return;
    }
    state = { ...state, phase: 'saving' };
    paint();
    const result = await client.call('memory.store_episode', {
      session_id: `studio-${Date.now()}`,
      agent_id: 'web-studio',
      agent_depth: 0,
      episode_type: kind,
      summary,
      key_facts: [],
      outcome: 'success',
      source_refs: [],
      importance_score: 0.5,
      language: 'en',
    });
    if (!result.ok) {
      flash(result.error.code, result.error.message);
      state = { ...state, phase: 'idle' };
      paint();
      return;
    }
    state = { ...state, phase: 'idle' };
    await loadHealth();
    await resetAndLoadTree();
    paint();
  };

  const onClick = async (event) => {
    const target = event.target?.closest?.('[data-action]');
    if (!target) return;
    const action = target.dataset.action;
    if (action === 'select') {
      await select(target.dataset.id);
    } else if (action === 'save') {
      await save();
    } else if (action === 'revert') {
      state = selectMemory(state, state.selected);
      diff = null;
      paint();
    } else if (action === 'diff') {
      showDiff();
    } else if (action === 'conflict-reload') {
      if (!state.selectedId) return;
      state = resolveConflictByReload(state, await retrieve(state.selectedId));
      diff = null;
      paint();
    } else if (action === 'conflict-keep') {
      if (!state.selectedId) return;
      state = resolveConflictByKeepingDraft(state, await retrieve(state.selectedId));
      paint();
    } else if (action === 'review') {
      await decide(
        target.dataset.extraction,
        target.dataset.proposal,
        target.dataset.accept === 'true',
      );
    } else if (action === 'select-session') {
      await openSession(target.dataset.id);
    } else if (action === 'load-more-tree') {
      await loadTreePage(target.dataset.cursor);
    } else if (action === 'reset-tree') {
      await resetAndLoadTree();
    }
  };

  const onSubmit = async (event) => {
    const form = event.target?.closest?.('[data-form]');
    if (!form) return;
    if (form.dataset.form === 'tree-write') {
      event.preventDefault();
      await writeFromTree(form);
      return;
    }
    if (form.dataset.form !== 'search') return;
    event.preventDefault();
    const data = new win.FormData(form);
    await search(String(data.get('q') ?? ''), data.get('plan') === 'on');
  };

  const openForm = doc.querySelector('[data-form="extraction"]');
  const onOpenExtraction = async (event) => {
    event.preventDefault();
    const data = new win.FormData(openForm);
    const id = String(data.get('extraction_id') ?? '').trim();
    if (id) await openExtraction(id);
  };

  doc.addEventListener('input', onInput);
  doc.addEventListener('click', onClick);
  doc.addEventListener('submit', onSubmit);
  openForm?.addEventListener('submit', onOpenExtraction);

  await loadHealth();
  await loadSessions();
  await resetAndLoadTree();
  paint();

  return {
    get state() {
      return state;
    },
    destroy() {
      doc.removeEventListener('input', onInput);
      doc.removeEventListener('click', onClick);
      doc.removeEventListener('submit', onSubmit);
      openForm?.removeEventListener('submit', onOpenExtraction);
    },
  };
}
