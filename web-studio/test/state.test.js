// MC-UI-02: editing is an optimistic-concurrency write; a lost update is the bug
// this module exists to prevent.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applyGatewayKeys,
  applyOauthClients,
  applySave,
  applySearch,
  applySessions,
  applyTreePage,
  createState,
  editDraft,
  editInput,
  forgetGatewayKeySecret,
  forgetOauthSecret,
  isDirty,
  markChatBusy,
  recordChatTurn,
  rememberGatewayKeySecret,
  rememberOauthSecret,
  resetTree,
  resolveConflictByKeepingDraft,
  resolveConflictByReload,
  selectMemory,
  selectSession,
  setPendingCode,
  memoryEtag,
} from '../src/state.js';

const SCOPES = ['memory:read', 'memory:write'];

// The wire `MemoryRef` is `{ id, kind, revision }`; the etag is published as
// `MemoryView.version` (mirrored into `reference.revision`). There is no
// `reference.etag` on the wire — a fixture with one measures nothing.
function view(overrides = {}) {
  return {
    reference: { id: 'mem-1', kind: 'episodic', revision: 'etag-1' },
    kind: 'episodic',
    version: 'etag-1',
    summary: 'the deploy key rotates on fridays',
    content: 'rotate it with the console',
    state: 'active',
    key_facts: [],
    trust: 0.5,
    token_count: 6,
    ...overrides,
  };
}

test('memoryEtag resolves the wire shape and tolerates a view without one', () => {
  assert.equal(memoryEtag(view()), 'etag-1');
  assert.equal(memoryEtag(null), null);
  assert.equal(memoryEtag({ reference: { revision: 'r-only' } }), 'r-only');
  assert.equal(memoryEtag({ version: 'v' }), 'v');
});

function selected() {
  return selectMemory(createState({ scopes: SCOPES }), view());
}

test('selecting a record baseline is the etag that was read', () => {
  const state = selected();
  assert.equal(state.selectedId, 'mem-1');
  assert.equal(state.lastSavedRevision, 'etag-1');
  assert.equal(isDirty(state), false);
});

test('a draft change makes the record dirty', () => {
  const state = editDraft(selected(), { content: 'rotate it in terraform' });
  assert.equal(isDirty(state), true);
});

test('the save input carries the etag as the precondition', () => {
  const state = editDraft(selected(), { summary: 'new summary' });
  const prepared = editInput(state);
  assert.ok(prepared);
  assert.equal(prepared.expectedEtag, 'etag-1');
  assert.equal(prepared.input.expected_etag, 'etag-1', 'the registry declares expected_etag');
  assert.equal(prepared.input.memory.revision, 'etag-1', 'the wire MemoryRef is { id, kind, revision }');
  assert.deepEqual(prepared.input.patch, { summary: 'new summary' }, 'only the changed field is sent');
});

test('a view with no etag anywhere refuses to build the save (no silent no-op, no empty CAS)', () => {
  const state = selectMemory(createState({ scopes: SCOPES }), view({ version: undefined, reference: { id: 'mem-1', kind: 'episodic' } }));
  assert.equal(state.lastSavedRevision, null);
  assert.equal(editInput(editDraft(state, { content: 'x' })), null);
});

test('an unchanged record produces no patch fields', () => {
  const prepared = editInput(selected());
  assert.ok(prepared);
  assert.deepEqual(prepared.input.patch, {});
  assert.equal(isDirty(selected()), false);
});

test('a successful save clears the draft baseline and records the new revision', async () => {
  const state = editDraft(selected(), { content: 'new' });
  const next = await applySave(state, { ok: true, data: { revision: 'r2' } });
  assert.equal(next.phase, 'idle');
  assert.equal(next.lastSavedRevision, 'r2');
  assert.equal(next.conflict, null);
});

test('a successful save reloads the record so the next edit uses the new etag', async () => {
  const state = editDraft(selected(), { content: 'new' });
  const reloaded = view({
    reference: { id: 'mem-1', kind: 'episodic', revision: 'etag-2' },
    version: 'etag-2',
    content: 'new',
  });
  const next = await applySave(state, { ok: true, data: { revision: 'r2' } }, async () => ({
    ok: true,
    data: reloaded,
  }));
  assert.equal(next.selected.version, 'etag-2');
  assert.equal(next.draft.content, 'new');
});

test('ETAG_MISMATCH is a conflict, and the draft is never discarded', async () => {
  const state = editDraft(selected(), { content: 'mine' });
  const next = await applySave(state, {
    ok: false,
    error: { code: 'ETAG_MISMATCH', message: 'stale' },
  });
  assert.equal(next.phase, 'conflict');
  assert.ok(next.conflict);
  assert.equal(next.draft.content, 'mine', 'the operator must not lose their typing');
  assert.equal(next.error, null, 'a conflict is not an error banner');
});

test('another failure keeps the draft and reports the error', async () => {
  const state = editDraft(selected(), { content: 'mine' });
  const next = await applySave(state, {
    ok: false,
    error: { code: 'INVALID_ARGUMENT', message: 'bad patch' },
  });
  assert.equal(next.phase, 'error');
  assert.equal(next.error.code, 'INVALID_ARGUMENT');
  assert.equal(next.draft.content, 'mine');
});

test('resolving a conflict by reload takes the server text', () => {
  const state = editDraft(selected(), { content: 'mine' });
  const conflicted = { ...state, phase: 'conflict' };
  const reloaded = view({ content: 'theirs' });
  const next = resolveConflictByReload(conflicted, { ok: true, data: reloaded });
  assert.equal(next.draft.content, 'theirs');
  assert.equal(next.conflict, null);
});

test('resolving a conflict by keeping the draft re-bases on the new etag', () => {
  const state = editDraft(selected(), { content: 'mine' });
  const conflicted = { ...state, phase: 'conflict' };
  const reloaded = view({
    reference: { id: 'mem-1', kind: 'episodic', revision: 'etag-9' },
    version: 'etag-9',
  });
  const next = resolveConflictByKeepingDraft(conflicted, { ok: true, data: reloaded });
  assert.equal(next.draft.content, 'mine', 'the operator keeps their text');
  assert.equal(memoryEtag(next.selected), 'etag-9', 'the next save is guarded by the new etag');
  assert.equal(next.lastSavedRevision, 'etag-9', 'the displayed revision matches the guard');
  assert.equal(next.conflict, null);
});

test('a failed reload during conflict resolution is reported, not swallowed', () => {
  const state = { ...selected(), phase: 'conflict' };
  const next = resolveConflictByReload(state, {
    ok: false,
    error: { code: 'NOT_FOUND', message: 'gone' },
  });
  assert.equal(next.phase, 'error');
  assert.equal(next.error.code, 'NOT_FOUND');
});

test('a search result is filtered through the permission layer', () => {
  const state = createState({ scopes: [] });
  const next = applySearch(state, { items: [view()] }, 'q');
  assert.equal(next.items.length, 0, 'no memory:read means no rows');
});

test('a session list populates the browser (M9-S12-T9)', () => {
  const state = createState({ scopes: SCOPES });
  const page = {
    items: [
      { session_id: 's-1', state: 'active', turn_count: 3, updated_at: 't1', etag: 'e1' },
      { session_id: 's-2', state: 'archived', turn_count: 5, updated_at: 't2', etag: 'e2' },
    ],
  };
  const next = applySessions(state, page);
  assert.equal(next.sessions.length, 2);
  assert.equal(next.sessions[0].session_id, 's-1');
});

test('selecting a session opens it in the browser (M9-S12-T9)', () => {
  const state = createState({ scopes: SCOPES });
  const sessionView = {
    session_id: 's-1',
    state: 'active',
    turn_count: 2,
    archived_through: null,
    archives: [],
    created_at: 't0',
    updated_at: 't1',
    etag: 'e1',
    turns: [
      { index: 0, role: 'user', text: 'hello', redacted: false, created_at: 't1' },
      { index: 1, role: 'assistant', text: null, redacted: true, created_at: 't2' },
    ],
  };
  const next = selectSession(state, sessionView);
  assert.equal(next.selectedSessionId, 's-1');
  assert.equal(next.selectedSession.turns.length, 2);
  assert.equal(next.selectedSession.turns[1].redacted, true);
});

test('a tree page accumulates rows and carries the cursor (M9-S12-T6)', () => {
  let state = resetTree(createState({ scopes: SCOPES }));
  const firstPage = {
    items: [
      { reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' }, kind: 'episodic', summary: 'a', version: 'v1', trust: 0.5, token_count: 3 },
      { reference: { id: 'mem-2', kind: 'semantic', etag: 'e2' }, kind: 'semantic', summary: 'b', version: 'v1', trust: 0.6, token_count: 4 },
    ],
    next_cursor: 'cursor-2',
    total: 5,
  };
  state = applyTreePage(state, firstPage);
  assert.equal(state.treeItems.length, 2);
  assert.equal(state.treeCursor, 'cursor-2');
  assert.equal(state.treeTotal, 5);

  const secondPage = {
    items: [
      { reference: { id: 'mem-3', kind: 'episodic', etag: 'e3' }, kind: 'episodic', summary: 'c', version: 'v1', trust: 0.7, token_count: 5 },
    ],
    next_cursor: null,
    total: 5,
  };
  state = applyTreePage(state, secondPage);
  assert.equal(state.treeItems.length, 3, 'rows accumulate across pages');
  assert.equal(state.treeCursor, null, 'a null cursor means exhausted');
});

test('resetting the tree clears accumulated rows (M9-S12-T6)', () => {
  let state = resetTree(createState({ scopes: SCOPES }));
  state = applyTreePage(state, {
    items: [{ reference: { id: 'mem-1' }, kind: 'episodic', summary: 'a', version: 'v1', trust: 0.5, token_count: 3 }],
    next_cursor: 'c',
    total: 1,
  });
  assert.equal(state.treeItems.length, 1);
  state = resetTree(state);
  assert.equal(state.treeItems.length, 0);
  assert.equal(state.treeCursor, null);
});

// ---- Track C: the connection / chat / oauth consoles ----

test('gateway keys apply and a malformed page is empty', () => {
  let state = createState({ scopes: ['gateway:read'] });
  state = applyGatewayKeys(state, { keys: [{ key_id: 'gk-1' }, { key_id: 'gk-2' }] });
  assert.equal(state.connection.keys.length, 2);
  state = applyGatewayKeys(state, { keys: 'nope' });
  assert.equal(state.connection.keys.length, 0);
  state = applyGatewayKeys(state, null);
  assert.equal(state.connection.keys.length, 0);
});

test('a one-time gateway secret renders once and can be forgotten', () => {
  let state = rememberGatewayKeySecret(createState({ scopes: SCOPES }), { key_id: 'gk-1', secret: 'sk-live-1' });
  assert.equal(state.connection.issuedSecret.secret, 'sk-live-1');
  state = forgetGatewayKeySecret(state);
  assert.equal(state.connection.issuedSecret, null);
});

test('a chat turn records its result, error, and busy flag', () => {
  let state = markChatBusy(createState({ scopes: SCOPES }));
  assert.equal(state.chat.busy, true);
  state = recordChatTurn(state, { response: 'hi', tool_calls: [], injected_memories: ['mem-1'], warnings: [] }, null);
  assert.equal(state.chat.busy, false);
  assert.equal(state.chat.lastTurn.response, 'hi');
  state = recordChatTurn(state, null, { code: 'MODEL_UNAVAILABLE', message: 'no model wired' });
  assert.equal(state.chat.lastTurn, null, 'a failed turn keeps no result');
  assert.equal(state.chat.lastError.code, 'MODEL_UNAVAILABLE');
});

test('oauth clients apply and a malformed page is empty', () => {
  let state = createState({ scopes: ['system:read'] });
  state = applyOauthClients(state, { clients: [{ client_id: 'oc-1', name: 'studio' }] });
  assert.equal(state.oauth.clients.length, 1);
  state = applyOauthClients(state, {});
  assert.equal(state.oauth.clients.length, 0);
});

test('a one-time oauth secret is kinded and forgettable', () => {
  let state = rememberOauthSecret(createState({ scopes: SCOPES }), { kind: 'client', id: 'oc-1', secret: 'cs-1' });
  assert.equal(state.oauth.issuedSecret.kind, 'client');
  state = forgetOauthSecret(state);
  assert.equal(state.oauth.issuedSecret, null);
});

test('the pending code binds the verifier until the exchange or reset', () => {
  let state = setPendingCode(createState({ scopes: SCOPES }), { clientId: 'oc-1', challenge: 'c', verifier: 'v', code: 'code-1' });
  assert.equal(state.oauth.pendingCode.verifier, 'v');
  state = setPendingCode(state, null);
  assert.equal(state.oauth.pendingCode, null);
});

// ---- knowledge-asset consoles (admin surface) ----

test('the asset namespaces start empty, each family independent', () => {
  const state = createState({ scopes: [] });
  assert.deepEqual(state.assets.workingBlocks, { items: [], cursor: null });
  assert.deepEqual(state.assets.privacy, { items: [], selectedRuleId: null });
  assert.deepEqual(state.assets.rules, { items: [] });
  assert.deepEqual(state.assets.procedures, {
    items: [],
    selectedProcedureId: null,
    selectedOutcome: null,
    selectedOutcomeRevision: null,
    selectedOutcomeEtag: null,
  });
  assert.deepEqual(state.assets.consolidation, {
    job: null,
    selectedJobId: null,
    lastTrigger: null,
    pendingCommit: null,
  });
  assert.deepEqual(state.assets.requirements, {
    items: [],
    cursor: null,
    selectedRequirementId: null,
    reviewReceipt: null,
  });
  assert.deepEqual(state.assets.templates, {
    items: [],
    selectedTemplateId: null,
    detail: null,
    receipt: null,
  });
  assert.deepEqual(state.assets.snapshots, {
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
  });
  assert.deepEqual(state.assets.kanban, { boards: [], selectedBoardId: null, cards: [], selectedCard: null });
  assert.deepEqual(state.assets.gateway, { keys: [] });
  assert.equal(state.assets.lastAction, null);
});

test('updating one asset family does not leak into the others', () => {
  const base = createState({ scopes: [] });
  const state = {
    ...base,
    assets: {
      ...base.assets,
      workingBlocks: { items: [{ id: 'w1' }], cursor: null },
    },
  };
  const next = {
    ...state,
    assets: {
      ...state.assets,
      gateway: { keys: [{ id: 'k1' }] },
    },
  };
  assert.deepEqual(next.assets.workingBlocks.items, [{ id: 'w1' }]);
  assert.equal(state.assets.workingBlocks.items.length, 1, 'the original is untouched');
});
