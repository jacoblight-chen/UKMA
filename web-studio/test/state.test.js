// MC-UI-02: editing is an optimistic-concurrency write; a lost update is the bug
// this module exists to prevent.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applySave,
  applySearch,
  createState,
  editDraft,
  editInput,
  isDirty,
  resolveConflictByKeepingDraft,
  resolveConflictByReload,
  selectMemory,
} from '../src/state.js';

const SCOPES = ['memory:read', 'memory:write'];

function view(overrides = {}) {
  return {
    reference: { id: 'mem-1', kind: 'episodic', etag: 'etag-1' },
    kind: 'episodic',
    summary: 'the deploy key rotates on fridays',
    content: 'rotate it with the console',
    state: 'active',
    key_facts: [],
    trust: 0.5,
    token_count: 6,
    ...overrides,
  };
}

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
  assert.equal(prepared.input.memory.etag, 'etag-1');
  assert.deepEqual(prepared.input.patch, { summary: 'new summary' }, 'only the changed field is sent');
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
  const reloaded = view({ reference: { id: 'mem-1', kind: 'episodic', etag: 'etag-2' }, content: 'new' });
  const next = await applySave(state, { ok: true, data: { revision: 'r2' } }, async () => ({
    ok: true,
    data: reloaded,
  }));
  assert.equal(next.selected.reference.etag, 'etag-2');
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
  const reloaded = view({ reference: { id: 'mem-1', kind: 'episodic', etag: 'etag-9' } });
  const next = resolveConflictByKeepingDraft(conflicted, { ok: true, data: reloaded });
  assert.equal(next.draft.content, 'mine', 'the operator keeps their text');
  assert.equal(next.selected.reference.etag, 'etag-9', 'the next save is guarded by the new etag');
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
