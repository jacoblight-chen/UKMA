// The studio's state machine: browse → select → edit → save, with etag safety.
//
// Editing a memory is an optimistic-concurrency write. The studio holds the etag
// it read, sends it as `expected_etag`, and treats a mismatch as a *user
// decision* — reload and reapply, or discard — never as an automatic overwrite
// (MC-UI-02). Losing someone else's revision silently is the failure this whole
// module exists to prevent.

import { capabilities, visibleItems } from './permissions.js';

/** @typedef {'idle'|'loading'|'conflict'|'saving'|'error'} StudioPhase */

/**
 * Create an empty studio state.
 *
 * @param {object} options
 * @param {string[]} options.scopes
 * @returns {object}
 */
export function createState({ scopes }) {
  return {
    scopes: [...scopes],
    phase: /** @type {StudioPhase} */ ('idle'),
    query: '',
    items: [],
    selectedId: null,
    /** The view as it was read; the etag here is the precondition. */
    selected: null,
    draft: null,
    conflict: null,
    error: null,
    lastSavedRevision: null,
    /** Sessions visible to this principal (M9-S12-T9). */
    sessions: [],
    /** The session currently open in the browser. */
    selectedSessionId: null,
    /** The turns of the selected session, when loaded. */
    selectedSession: null,
    /** Tree rows accumulated across pages (M9-S12-T6). */
    treeItems: [],
    /** Cursor for the next tree page; null when exhausted. */
    treeCursor: null,
    /** Total records the tree filter matched. */
    treeTotal: 0,
  };
}

/**
 * Apply a `memory.session_list` result.
 *
 * @param {object} state
 * @param {{items?: unknown[]}} page
 * @returns {object} a new state
 */
export function applySessions(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, sessions: items, error: null };
}

/**
 * Select a session for viewing its turns.
 *
 * @param {object} state
 * @param {object} sessionView
 * @returns {object}
 */
export function selectSession(state, sessionView) {
  return {
    ...state,
    selectedSessionId: sessionView?.session_id ?? null,
    selectedSession: sessionView ?? null,
  };
}

/**
 * Apply a `memory.list` page to the tree (M9-S12-T6). The tree is the live
 * cursor-paged listing; `next_cursor` is what "load more" passes back.
 *
 * @param {object} state
 * @param {{items?: unknown[], next_cursor?: string|null, total?: number}} page
 * @returns {object} a new state
 */
export function applyTreePage(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return {
    ...state,
    treeItems: [...(state.treeItems ?? []), ...items],
    treeCursor: page?.next_cursor ?? null,
    treeTotal: typeof page?.total === 'number' ? page.total : (state.treeTotal ?? items.length),
  };
}

/**
 * Reset the tree to an empty first page.
 *
 * @param {object} state
 * @returns {object}
 */
export function resetTree(state) {
  return { ...state, treeItems: [], treeCursor: null, treeTotal: 0 };
}

/**
 * The capabilities implied by the current scopes.
 *
 * @param {object} state
 */
export function stateCapabilities(state) {
  return capabilities(state.scopes);
}

/**
 * Apply a `memory.search` result.
 *
 * @param {object} state
 * @param {{items?: unknown[]}} page
 * @param {string} query
 * @returns {object} a new state
 */
export function applySearch(state, page, query) {
  const items = visibleItems(state.scopes, page);
  return { ...state, phase: 'idle', query, items, error: null };
}

/**
 * Select a record for viewing and editing.
 *
 * The etag of the selected view is what a later save must present.
 *
 * @param {object} state
 * @param {object} view
 * @returns {object}
 */
export function selectMemory(state, view) {
  const etag = view?.reference?.etag ?? null;
  return {
    ...state,
    phase: 'idle',
    selectedId: view?.reference?.id ?? null,
    selected: view ?? null,
    draft: view
      ? {
          summary: view.summary ?? '',
          content: view.content ?? '',
        }
      : null,
    conflict: null,
    error: null,
    lastSavedRevision: etag,
  };
}

/**
 * Update the draft without touching the selected view.
 *
 * @param {object} state
 * @param {{summary?: string, content?: string}} patch
 * @returns {object}
 */
export function editDraft(state, patch) {
  if (!state.draft) return state;
  return { ...state, draft: { ...state.draft, ...patch } };
}

/**
 * Whether the draft differs from what was read.
 *
 * @param {object} state
 * @returns {boolean}
 */
export function isDirty(state) {
  if (!state.draft || !state.selected) return false;
  return (
    state.draft.summary !== (state.selected.summary ?? '') ||
    state.draft.content !== (state.selected.content ?? '')
  );
}

/**
 * Build the `memory.update_revision` input for the current draft.
 *
 * The etag travels in the context as `expected_etag` (see `editInput`), not in
 * the input body, because that is where the registry declares the precondition.
 *
 * @param {object} state
 * @returns {{input: object, expectedEtag: string}|null}
 */
export function editInput(state) {
  if (!state.draft || !state.selected) return null;
  const etag = state.selected.reference?.etag;
  if (!etag) return null;
  const patch = {};
  if (state.draft.summary !== (state.selected.summary ?? '')) {
    patch.summary = state.draft.summary;
  }
  if (state.draft.content !== (state.selected.content ?? '')) {
    patch.content = state.draft.content;
  }
  return {
    input: {
      memory: {
        id: state.selected.reference.id,
        kind: state.selected.kind,
        etag,
      },
      patch,
      expected_etag: etag,
    },
    expectedEtag: etag,
  };
}

/**
 * Apply the outcome of a save.
 *
 * A successful save replaces the selected view and clears the draft's baseline.
 * An `ETAG_MISMATCH` moves the studio into `conflict` and keeps the draft, so
 * the user's typing is never lost; any other failure keeps the draft and records
 * the error.
 *
 * @param {object} state
 * @param {{ok: boolean, data?: any, error?: any}} result
 * @param {(id: string) => Promise<{ok: boolean, data?: any, error?: any}>} [reload]
 * @returns {Promise<object>}
 */
export async function applySave(state, result, reload) {
  if (result.ok) {
    const revision = result.data?.revision ?? null;
    const next = {
      ...state,
      phase: 'idle',
      conflict: null,
      error: null,
      lastSavedRevision: revision,
    };
    if (reload && state.selectedId) {
      const reread = await reload(state.selectedId);
      if (reread.ok && reread.data) {
        return {
          ...next,
          selected: reread.data,
          draft: {
            summary: reread.data.summary ?? '',
            content: reread.data.content ?? '',
          },
        };
      }
    }
    return next;
  }
  const code = result.error?.code ?? 'INTERNAL';
  if (code === 'ETAG_MISMATCH') {
    return {
      ...state,
      phase: 'conflict',
      conflict: {
        code,
        message:
          'This memory changed since you opened it. Reload to see the new revision, or discard your edit.',
      },
      error: null,
    };
  }
  return {
    ...state,
    phase: 'error',
    error: { code, message: result.error?.message ?? 'save failed' },
  };
}

/**
 * Resolve a conflict by taking the reloaded view and dropping the draft.
 *
 * @param {object} state
 * @param {{ok: boolean, data?: any, error?: any}} reloaded
 * @returns {object}
 */
export function resolveConflictByReload(state, reloaded) {
  if (!reloaded.ok || !reloaded.data) {
    return {
      ...state,
      phase: 'error',
      error: { code: reloaded.error?.code ?? 'INTERNAL', message: 'reload failed' },
    };
  }
  return selectMemory(state, reloaded.data);
}

/**
 * Resolve a conflict by keeping the draft and re-basing it on the new revision.
 *
 * The user's text wins, but the *precondition* becomes the new etag, so the next
 * save is guarded by what they actually saw.
 *
 * @param {object} state
 * @param {{ok: boolean, data?: any, error?: any}} reloaded
 * @returns {object}
 */
export function resolveConflictByKeepingDraft(state, reloaded) {
  if (!reloaded.ok || !reloaded.data) {
    return {
      ...state,
      phase: 'error',
      error: { code: reloaded.error?.code ?? 'INTERNAL', message: 'reload failed' },
    };
  }
  return {
    ...state,
    phase: 'idle',
    selected: reloaded.data,
    conflict: null,
    error: null,
  };
}
