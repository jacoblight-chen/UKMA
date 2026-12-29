// The studio's state machine: browse → select → edit → save, with etag safety.
//
// Editing a memory is an optimistic-concurrency write. The studio holds the etag
// it read, sends it as `expected_etag`, and treats a mismatch as a *user
// decision* — reload and reapply, or discard — never as an automatic overwrite
// (MC-UI-02). Losing someone else's revision silently is the failure this whole
// module exists to prevent.

import { capabilities, visibleItems } from './permissions.js';
import { NAV } from './nav.js';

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
    /** Ingested document sources (S12-A). */
    documents: [],
    /** The document currently open in the browser. */
    selectedDocument: null,
    /** Registered skills (S12-A). */
    skills: [],
    /** The skill currently open in the browser. */
    selectedSkill: null,
    /** Direct-store skills from the `skill` domain. */
    directSkills: [],
    /** The direct-store skill currently open in the browser. */
    selectedDirectSkill: null,
    /** Job records (S12-A). */
    jobs: [],
    /** The job currently open in the browser. */
    selectedJob: null,
    /** The last `system.run_job` receipt (S12-A). */
    jobRunResult: null,
    /** The last `ukma://` namespace result (S12-A). */
    namespace: {
      children: [],
      treeEntries: [],
      matches: [],
      lastOp: null,
      /** The last namespace write receipt (T3.4). */
      lastWrite: null,
    },
    /** The identity directory console (S12-A). */
    admin: {
      accounts: [],
      users: [],
      selectedAccountId: null,
    },
    /** Gateway request logs (ADR-103). */
    logs: { rows: [], total: 0, limit: 50, offset: 0, lastQuery: null, error: null },
    /** The metrics snapshot beyond the health block (ADR-072). */
    metrics: null,
    /** The storage profile status. */
    storage: null,
    /** Registered resource watches (ADR-084). */
    watches: [],
    /** The last compiled context (MAPI-45). */
    compile: null,
    /** The ACL console (ADR-112). */
    acl: { groups: [], members: null, selectedGroupId: null, grants: [] },
    /** The one-time key disclosure after an issue; never persisted. */
    issuedKey: null,
    /** The console's audit line: the last mutation and its outcome. */
    lastAction: null,
    /** Code Intelligence: symbol lookup results. */
    codeSymbols: null,
    /** Code Intelligence: search results. */
    codeSearch: null,
    /** Code Intelligence: impact analysis results. */
    codeImpact: null,
    /** Code Intelligence: graph status results. */
    codeGraph: null,
    /** Code Intelligence: generic operations results. */
    codeOps: null,
    /** Traceability: link results. */
    traceLinks: null,
    /** Traceability: coverage results. */
    traceCoverage: null,
    /** Traceability: generic operations results. */
    traceOps: null,
    /** Database Intelligence: registered connections (credential-free views). */
    dbConnections: [],
    /** Database Intelligence: the last console result (profile / query / generate). */
    dbResult: null,
    /** Database Intelligence: generic operations results. */
    dbOps: null,
    /** Models & configuration: the `system.capabilities` snapshot and config audit. */
    settings: {
      capabilities: null,
      lastAction: null,
    },
    /** The `~/.ukma/llm.json` view (`system.llm_config_get`; credential masked). */
    llmConfigFile: null,
    /** The `~/.ukma/db.json` view (`system.db_config_get`; credential-free). */
    dbConfigFile: null,
    /**
     * The unified `ukma.json` resolved view (`system.config_get`): all 13
     * sections with masked credentials plus the layer load report. ADR-105.
     */
    configFile: null,
    /** Document Intelligence: generic operations results. */
    docOps: null,
    /** Fractal memory domain: generic operations results. */
    memoryOps: null,
    /**
     * The knowledge-asset consoles (admin surface). Each family owns its page;
     * nothing here is persisted by the studio — page data lives until the
     * next reload of that family.
     */
    assets: {
      workingBlocks: { items: [], cursor: null },
      privacy: { items: [], selectedRuleId: null },
      rules: { items: [] },
      procedures: {
        items: [],
        selectedProcedureId: null,
        selectedOutcome: null,
        selectedOutcomeRevision: null,
        selectedOutcomeEtag: null,
      },
      consolidation: {
        job: null,
        selectedJobId: null,
        lastTrigger: null,
        pendingCommit: null,
      },
      requirements: {
        items: [],
        cursor: null,
        selectedRequirementId: null,
        reviewReceipt: null,
      },
      templates: {
        items: [],
        selectedTemplateId: null,
        detail: null,
        receipt: null,
      },
      snapshots: {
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
      },
      kanban: { boards: [], selectedBoardId: null, cards: [], selectedCard: null },
      gateway: { keys: [] },
      /**
       * The armed two-step confirm: `{ id, until }` after the first click;
       * a second click before `until` (30s) sends the mutation, an un-armed
       * click sends nothing.
       */
      forgetArmed: null,
      /** The kind filter of the memory-asset list; empty = all kinds. */
      kindFilter: [],
      lastAction: null,
      /** The kanban console: the last `kanban.*` op, for its own audit line. */
      kanbanLastAction: null,
      /** The kanban console: the two-step transition arm (typed card id + verb), 30s expiry. */
      kanbanTransitionArmed: null,
      /** The documents console: the armed two-step confirm for `document.remove_source`. */
      docRemoveArmed: null,
      /** The sessions console: the two-step delete arm (typed session id), 30s expiry. */
      sessionDeleteArmed: null,
      /** The sessions console: the last append/commit/delete, for its own audit line. */
      sessionLastAction: null,
      /** The documents console: the last ingest job, for the explicit "check again" read (R3: never polled). */
      docIngestJob: null,
      /** The documents console: the last `document.parse_preview` result, shown inline. */
      docPreview: null,
      /** The documents console: the last `document.search` page, shown inline. */
      docSearch: null,
      /** The skills console: the last `memory.skill_validate` result. */
      skillValidate: null,
      /** The skills console: the last `memory.skill_audit` result. */
      skillAudit: null,
      /** The skills console: the last `memory.skill_find` hits. */
      skillFind: null,
      /** Direct-store matches for the current skill search. */
      skillFindDirect: null,
      /** The documents console: its own audit line (kept separate from the memory console's). */
      docLastAction: null,
      /** The database console: its own audit line (kept separate from the others). */
      dbLastAction: null,
      /** The skills console: its own audit line (kept separate from the memory console's). */
      skillLastAction: null,
      /** The working console: the armed two-step confirm for `memory.remove_working_block`, 30s expiry. */
      workingRemoveArmed: null,
      /** The working console: the last `memory.evaluate_eviction` plan, shown inline (the removal candidates). */
      workingEviction: null,
      /** The working console: its own audit line (kept separate from the memory console's). */
      workingLastAction: null,
      /** The privacy console: the last `memory.privacy_get` entry, shown inline. */
      privacyEntry: null,
      /** The privacy console: the last `memory.privacy_scan` detections (offsets, never values). */
      privacyScan: null,
      /** The privacy console: the last `memory.privacy_scan` count. */
      privacyScanCount: null,
      /** The privacy console: the last `memory.privacy_upsert` entry (the placeholder). */
      privacyUpsert: null,
      /** The privacy console: the last `memory.privacy_activate` state. */
      privacyState: null,
      /** The privacy console: its own audit line (kept separate from the memory console's). */
      privacyLastAction: null,
      /** The rules console: the last `memory.rule_search` result (hits carry provenance). */
      ruleSearch: null,
      /** The rules console: the last `memory.rule_compile` result (`RuleView`). */
      ruleCompiled: null,
      /** The rules console: the last `memory.recall_policy_set` result. */
      recallPolicy: null,
      /** The rules console: its own audit line (kept separate from the others). */
      ruleLastAction: null,
      /** The procedures console: the last `memory.register_procedure_candidate` result (`ProcedureView`). */
      procedureRegistered: null,
      /** The procedures console: the last `memory.review_procedure` result (`ProcedureView`). */
      procedureReviewed: null,
      /** The procedures console: the last `memory.record_procedure_outcome` receipt (`ChangeReceipt`). */
      procedureOutcome: null,
      /** The procedures console: its own audit line (kept separate from the others). */
      procedureLastAction: null,
      /** The requirements console: its own audit line (kept separate from the others). */
      requirementsLastAction: null,
      /** The templates console: its own audit line (kept separate from the others). */
      templatesLastAction: null,
      /** The snapshots console: the last `system.snapshot_*` op, for its own audit line. */
      snapshotsLastAction: null,
      /** The snapshots console: the two-step restore arm (typed snapshot id), 30s expiry. */
      snapshotRestoreArmed: null,
      /** The jobs console: the last `system.run_job` / `system.cancel_job` op, for its own audit line. */
      jobsLastAction: null,
      /** The jobs console: the two-step cancel arm (typed job id), 30s expiry. */
      jobCancelArmed: null,
    },
    /** The connection console: issued gateway keys + one-time secrets (Track C). */
    connection: { keys: [], issuedSecret: null },
    /** The chat console: the last turn's honest result (ADR-093). */
    chat: { lastTurn: null, lastError: null, busy: false },
    /** The OAuth console: clients + one-time credentials (ADR-094). */
    oauth: {
      clients: [],
      issuedSecret: null,
      /** The PKCE verifier generated by the console for the pending consent. */
      pendingCode: null,
    },
    /**
     * The gateway-resources console (P4): the overview, the three resource
     * lists (keys, upstreams, profiles), the one-time key secret, the
     * armed two-step confirms, and its own audit line. Independent of the
     * connection console, which is kept as-is.
     */
    gatewayResources: {
      overview: null,
      upstreams: [],
      profiles: [],
      keys: [],
      issuedSecret: null,
      upstreamTest: null,
      upstreamDeleteArmed: null,
      profileDeleteArmed: null,
      keyRevokeArmed: null,
      purgeArmed: null,
      lastAction: null,
    },
    /**
     * The active function page (multi-page studio). A known page id from
     * `nav.js`; defaults to the dashboard. `renderStudio` renders only this
     * page (plus the diff overlay); an unknown id falls back to the
     * dashboard, and a known page's console self-gates with an honest notice
     * when the current scope cannot back it (I-4).
     */
    view: 'dashboard',
    /**
     * The sidebar accordion: the id of the one group whose submenu is open
     * (null = all collapsed). Clicking a group toggle opens it and closes the
     * others; clicking the open group's toggle again closes it. Only this
     * field is ever set to a group id, so at most one submenu is open.
     */
    navOpen: null,
    /**
     * The selected group: the id of the group whose toggle was last clicked
     * (null = none selected). Unlike `navOpen` (which toggles on/off), this
     * only ever moves to a newly clicked group — selecting another group
     * moves the selection, and selecting a page inside a group also selects
     * that group. At most one group is selected at a time.
     */
    navSelected: null,
  };
}

/**
 * Apply a `gateway.key_list` result to the connection console (Track C).
 *
 * @param {object} state
 * @param {{keys?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyGatewayKeys(state, result) {
  const keys = Array.isArray(result?.keys) ? result.keys : [];
  return { ...state, connection: { ...state.connection, keys } };
}

/**
 * Record a one-time gateway key secret; it is cleared by `forgetGatewayKey`
 * and never persisted (the secret renders exactly once, at issue).
 *
 * @param {object} state
 * @param {{key_id?: string, secret?: string}} secret
 * @returns {object}
 */
export function rememberGatewayKeySecret(state, secret) {
  return {
    ...state,
    connection: {
      ...state.connection,
      issuedSecret: { key_id: secret?.key_id ?? '', secret: secret?.secret ?? '' },
    },
  };
}

/** Clear the one-time gateway key disclosure (the operator has saved it). */
export function forgetGatewayKeySecret(state) {
  return { ...state, connection: { ...state.connection, issuedSecret: null } };
}

/**
 * Record a one-time gateway key secret for the gateway-resources console
 * (P4). Like the connection console's, it is shown exactly once and
 * never persisted (V-5); it is cleared by `forgetGatewayResourceSecret`.
 *
 * @param {object} state
 * @param {{key_id?: string, secret?: string}} secret
 * @returns {object}
 */
export function rememberGatewayResourceSecret(state, secret) {
  const gr = state.gatewayResources ?? {
    overview: null, upstreams: [], profiles: [], keys: [],
    issuedSecret: null, upstreamTest: null,
    upstreamDeleteArmed: null, profileDeleteArmed: null,
    keyRevokeArmed: null, purgeArmed: null, lastAction: null,
  };
  return {
    ...state,
    gatewayResources: {
      ...gr,
      issuedSecret: { key_id: secret?.key_id ?? '', secret: secret?.secret ?? '' },
    },
  };
}

/** Clear the one-time gateway key disclosure for the gateway-resources console. */
export function forgetGatewayResourceSecret(state) {
  const gr = state.gatewayResources;
  if (!gr) return state;
  return { ...state, gatewayResources: { ...gr, issuedSecret: null } };
}

/**
 * Apply a `memory.chat` turn result (or its failure) to the chat console.
 *
 * @param {object} state
 * @param {object|null} turn the `ChatTurnView`, or null when the turn failed
 * @param {{code?: string, message?: string}|null} error an honest error block
 * @returns {object}
 */
export function recordChatTurn(state, turn, error) {
  return {
    ...state,
    chat: {
      lastTurn: turn ?? null,
      lastError: error ?? null,
      busy: false,
    },
  };
}

/** Mark a chat turn in flight (disables the form until the answer lands). */
export function markChatBusy(state) {
  return { ...state, chat: { ...state.chat, busy: true } };
}

/**
 * Apply an `oauth.client_list` result to the OAuth console.
 *
 * @param {object} state
 * @param {{clients?: unknown[]}} result
 * @returns {object}
 */
export function applyOauthClients(state, result) {
  const clients = Array.isArray(result?.clients) ? result.clients : [];
  return { ...state, oauth: { ...state.oauth, clients } };
}

/**
 * Record a one-time OAuth secret (client secret or access token). It renders
 * exactly once; `forgetOauthSecret` clears it.
 *
 * @param {object} state
 * @param {{kind: string, id?: string, secret?: string}} secret
 * @returns {object}
 */
export function rememberOauthSecret(state, secret) {
  return {
    ...state,
    oauth: {
      ...state.oauth,
      issuedSecret: {
        kind: secret?.kind ?? '',
        id: secret?.id ?? '',
        secret: secret?.secret ?? '',
      },
    },
  };
}

/** Clear the one-time OAuth disclosure (the operator has saved it). */
export function forgetOauthSecret(state) {
  return { ...state, oauth: { ...state.oauth, issuedSecret: null } };
}

/**
 * Bind the console-generated PKCE pair to the pending consent. The verifier
 * stays in the console state until the token exchange (or a new consent).
 *
 * @param {object} state
 * @param {{clientId: string, challenge: string, verifier: string, code?: string}} pending
 * @returns {object}
 */
export function setPendingCode(state, pending) {
  return {
    ...state,
    oauth: { ...state.oauth, pendingCode: pending ?? null },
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
 * Select a working block for the remove action. The block carries its
 * `Ref` (id + revision/etag) so the removal is a conditional etag mutation.
 *
 * @param {object} state
 * @param {{reference?: {id?: string, revision?: string}, id?: string}} block
 * @returns {object}
 */
export function selectWorkingBlock(state, block) {
  const id = block?.reference?.id ?? block?.id ?? null;
  return {
    ...state,
    selectedWorkingBlockId: id,
    selectedWorkingBlock: block ?? null,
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
 * Switch the active function page. The id must name a known page (see
 * `nav.js`); an unknown id falls back to the dashboard in
 * `resolveActiveView`. A known page always renders, and its console
 * self-gates with an honest notice when the current scope cannot back it
 * (I-4), so a stale view never points at a placeholder.
 *
 * @param {object} state
 * @param {string} viewId
 * @returns {object}
 */
export function setView(state, viewId) {
  // The selection is the selected *page* id — the one option that is
  // highlighted. A direct page selects itself (including the dashboard, the
  // default view: without this, clicking Dashboard would clear the selection
  // and the menu would show nothing selected while the page on screen *is*
  // the dashboard). A group's toggle highlight is derived from this field
  // (renderNav: the group whose pages contain the selected page), so the
  // menu never shows two selections.
  return { ...state, view: viewId, navSelected: viewId };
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
 * Resolve a memory view's etag from where the wire actually puts it.
 *
 * The wire `MemoryRef` carries only `id`, `kind`, and `revision`; the
 * record's etag is published as `MemoryView.version` (the server also
 * mirrors it into `reference.revision`). Reading `reference.etag` is a
 * silent no-op: that field does not exist on the wire.
 *
 * @param {object|null} view
 * @returns {string|null}
 */
export function memoryEtag(view) {
  if (!view) return null;
  return view.version ?? view.reference?.revision ?? null;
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
  const etag = memoryEtag(view);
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
  const etag = memoryEtag(state.selected);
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
      // The wire `MemoryRef` is `{ id, kind, revision }` — the observed
      // revision is the etag; `expected_etag` (context) carries the CAS.
      memory: {
        id: state.selected.reference.id,
        kind: state.selected.kind,
        revision: etag,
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
    // The editor's "revision" line mirrors the guard; re-basing without
    // updating it would show the stale tag beside a save guarded by the new
    // one.
    lastSavedRevision: memoryEtag(reloaded.data),
    conflict: null,
    error: null,
  };
}

/**
 * Apply a `kanban.*` result to the kanban console (Track F, design §5.17).
 *
 * The five operations, all gated by `kanban:read` / `kanban:write` (the section
 * requires both via `canManageKanban`; I-4):
 *
 * - `board_list` (read): `data = { boards: [ { board_id, cards: [...] } ] }` →
 *   `kanban.boards`; the selected board's `cards` is refreshed if present.
 * - `board_create` (write, idempotent): `data = { board_id, card_count }` →
 *   recorded in `kanbanLastAction`.
 * - `card_create` (write, idempotent): `data = { board_id, card_id, status }` →
 *   the new card summary is appended to the board (best-effort) and recorded
 *   in `kanbanLastAction`.
 * - `card_get` (read): `data = { board_id, card_id, card, etag }` →
 *   `kanban.selectedCard` (the card's etag is stored — the guard value
 *   `card_transition` submits as `expected_etag`).
 * - `card_transition` (write, idempotent, etag gate): `data = { board_id,
 *   card_id, status, owner?, updated }` → the card's status is refreshed in the
 *   board's `cards` and in `selectedCard` (whose stored etag goes stale — the
 *   write bumped it and the response carries no new tag), and recorded in
 *   `kanbanLastAction`.
 *
 * There is **no delete** (registry has none): the console renders no
 * "delete board/card" button (design §5.17, honesty). The transition target is
 * free-text (the API has no states-list op; the state machine is validated by
 * the server — shown as-is on failure, V-8).
 *
 * @param {object} state
 * @param {object} page
 * @param {string} op one of the `kanban.*` op names
 * @returns {object} a new state
 */
export function applyKanban(state, page, op) {
  const data = page && typeof page === "object" ? page.data : undefined;
  const kanban = state.assets && state.assets.kanban;
  if (!kanban) return state;
  const next = {
    ...state,
    assets: { ...state.assets, kanban: { ...kanban }, kanbanLastAction: { op, data } },
  };
  switch (op) {
    case "board_list": {
      next.assets.kanban.boards = Array.isArray(data && data.boards) ? data.boards : [];
      const sel = next.assets.kanban.boards.find((b) => b && b.board_id === kanban.selectedBoardId) || null;
      next.assets.kanban.cards = sel ? sel.cards || [] : kanban.cards;
      return next;
    }
    case "card_create": {
      if (data && data.board_id) {
        next.assets.kanban.boards = kanban.boards.map((board) =>
          board && board.board_id === data.board_id
            ? {
                ...board,
                cards: [
                  ...(board.cards || []),
                  { card_id: data.card_id, title: data.card_id, status: data.status, owner: null },
                ],
              }
            : board,
        );
        const sel = next.assets.kanban.boards.find((b) => b && b.board_id === kanban.selectedBoardId) || null;
        next.assets.kanban.cards = sel ? sel.cards : kanban.cards;
      }
      return next;
    }
    case "card_get": {
      if (data && data.card_id) {
        next.assets.kanban.selectedCard = {
          board_id: data.board_id,
          card_id: data.card_id,
          card: data.card || null,
          // The card's etag — the guard value `card_transition` submits as
          // `expected_etag` (optimistic concurrency). Absent when the
          // response carries none (the transition is then refused by name).
          etag: typeof data.etag === "string" && data.etag ? data.etag : null,
        };
      }
      return next;
    }
    case "card_transition": {
      if (data && data.board_id && data.card_id) {
        next.assets.kanban.boards = kanban.boards.map((board) =>
          board && board.board_id === data.board_id
            ? {
                ...board,
                cards: (board.cards || []).map((c) =>
                  c && c.card_id === data.card_id ? { ...c, status: data.status, owner: data.owner ?? c.owner } : c,
                ),
              }
            : board,
        );
        const sel = next.assets.kanban.boards.find((b) => b && b.board_id === kanban.selectedBoardId) || null;
        next.assets.kanban.cards = sel ? sel.cards : kanban.cards;
        if (kanban.selectedCard && kanban.selectedCard.card_id === data.card_id) {
          next.assets.kanban.selectedCard = {
            ...kanban.selectedCard,
            // The write bumped the card's etag and the response carries no
            // new tag: the stored guard is stale, so a re-read
            // (`card_get`) is required before the next transition.
            etag: null,
            card: {
              ...(kanban.selectedCard.card || {}),
              frontmatter: {
                ...(kanban.selectedCard.card?.frontmatter || {}),
                status: data.status,
                owner: data.owner ?? kanban.selectedCard.card?.frontmatter?.owner,
              },
            },
          };
        }
      }
      return next;
    }
    case "board_create":
    default:
      return next;
  }
}

/**
 * Select a kanban board: sets `selectedBoardId`, refreshes `cards` from the
 * board's `cards` array (from `board_list`), and clears `selectedCard`.
 *
 * @param {object} state
 * @param {string} boardId the board id
 * @returns {object} a new state
 */
export function selectKanbanBoard(state, boardId) {
  const id = typeof boardId === "string" ? boardId.trim() : "";
  if (!id) return state;
  const kanban = state.assets && state.assets.kanban;
  if (!kanban) return state;
  const board = kanban.boards.find((b) => b && b.board_id === id) || null;
  return {
    ...state,
    assets: {
      ...state.assets,
      kanban: {
        ...kanban,
        selectedBoardId: id,
        cards: board ? board.cards || [] : [],
        selectedCard: null,
      },
    },
  };
}

/**
 * The kanban console: the board entry for `selectedBoardId`, or null.
 *
 * @param {object} state
 * @returns {?object}
 */
export function getSelectedKanbanBoard(state) {
  const kanban = state.assets && state.assets.kanban;
  if (!kanban || !kanban.selectedBoardId) return null;
  return kanban.boards.find((b) => b && b.board_id === kanban.selectedBoardId) || null;
}

/**
 * The kanban console: the two-step transition arm (V-8). A transition is a
 * state change on an existing card (not a create), so it is armed: the caller
 * types the card id + transition verb; a matching `confirmKanbanTransition`
 * within 30s authorizes the dispatch. A failed transition is shown as-is (the
 * server's state machine rejects it; never re-thrown as a client bug).
 *
 * @param {object} state
 * @param {string} cardId the typed card id
 * @param {string} transition the typed transition verb
 * @param {number} now epoch ms
 * @returns {object} a new state
 */
export function armKanbanTransition(state, cardId, transition, now) {
  const id = typeof cardId === "string" ? cardId.trim() : "";
  const verb = typeof transition === "string" ? transition.trim() : "";
  if (!id || !verb) return state;
  return {
    ...state,
    assets: { ...state.assets, kanbanTransitionArmed: { cardId: id, transition: verb, until: now + 30_000 } },
  };
}

/**
 * Validate the kanban-transition arm: present, not expired, and the typed card
 * id + transition verb unchanged. The caller dispatches the transition only
 * when this is true.
 *
 * @param {object} state
 * @param {string} cardId the typed card id
 * @param {string} transition the typed transition verb
 * @param {number} now epoch ms
 * @returns {boolean}
 */
export function confirmKanbanTransition(state, cardId, transition, now) {
  const arm = state.assets?.kanbanTransitionArmed;
  if (!arm || arm.until <= now) return false;
  const id = typeof cardId === "string" ? cardId.trim() : "";
  const verb = typeof transition === "string" ? transition.trim() : "";
  return id === arm.cardId && verb === arm.transition;
}
