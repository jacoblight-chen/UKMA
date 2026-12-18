// T0.7: the memory-asset family's pure logic — vocabulary, idempotency keys,
// scope gates, validation, envelope inputs, and list paging.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  ASSET_PAGE_SIZE,
  EPISODE_OUTCOMES,
  EPISODE_TYPES,
  MEMORY_FORGET_TOMBSTONE_NOTE,
  MEMORY_FACT_REVIEW_NOTE,
  MEMORY_KINDS,
  applyMemoryList,
  canForgetMemory,
  canReviewMemory,
  canUseMemoryForms,
  idempotencyKey,
  memoryCodeLinkInput,
  memoryCodeUnlinkInput,
  memoryEpisodeInput,
  memoryFactInput,
  memoryForgetInput,
  memoryListInput,
  memoryValidityInput,
  validateMemoryCodeLink,
  validateMemoryCodeUnlink,
  validateMemoryEpisode,
  validateMemoryFact,
  validateMemoryValidity,
} from '../src/assets.js';

// ---- shared vocabulary ----

test('the memory kinds are the four domain wire tokens', () => {
  assert.deepEqual(MEMORY_KINDS, ['working', 'episodic', 'semantic', 'procedural']);
});

test('the episode types are the four domain wire tokens', () => {
  assert.deepEqual(EPISODE_TYPES, [
    'conversation_turn',
    'tool_execution',
    'reflection',
    'folded_subagent',
  ]);
});

test('the episode outcomes are the three domain wire tokens', () => {
  assert.deepEqual(EPISODE_OUTCOMES, ['success', 'partial', 'failure']);
});

test('the honest notes are non-empty', () => {
  assert.ok(MEMORY_FACT_REVIEW_NOTE.length > 0);
  assert.ok(MEMORY_FORGET_TOMBSTONE_NOTE.length > 0);
});

// ---- idempotency keys ----

test('an idempotency key without a target is prefixed and time-suffixed', () => {
  const key = idempotencyKey('memory', 'store_episode');
  assert.match(key, /^studio-admin-memory-store_episode-t\d+$/);
});

test('an idempotency key with a target is stable for the same target', () => {
  assert.equal(
    idempotencyKey('memory', 'forget', 'mem-1'),
    idempotencyKey('memory', 'forget', 'mem-1'),
  );
  assert.equal(idempotencyKey('memory', 'forget', 'mem-1'), 'studio-admin-memory-forget-mem-1');
  assert.notEqual(idempotencyKey('memory', 'forget', 'mem-1'), idempotencyKey('memory', 'forget', 'mem-2'));
});

// ---- scope gates ----

test('the write forms need memory:write AND memory:read', () => {
  assert.equal(canUseMemoryForms(['memory:write']), false, 'write alone is not enough');
  assert.equal(canUseMemoryForms(['memory:read']), false, 'read alone is not enough');
  assert.equal(canUseMemoryForms(['memory:read', 'memory:write']), true);
});

test('forgetting needs memory:forget AND memory:read', () => {
  assert.equal(canForgetMemory(['memory:forget']), false);
  assert.equal(canForgetMemory(['memory:read']), false);
  assert.equal(canForgetMemory(['memory:read', 'memory:forget']), true);
});

test('reviewing needs memory:review AND memory:read', () => {
  assert.equal(canReviewMemory(['memory:review']), false);
  assert.equal(canReviewMemory(['memory:read', 'memory:review']), true);
});

// ---- validateMemoryEpisode ----

const episodeFields = {
  sessionId: 'studio-1',
  episodeType: 'tool_execution',
  summary: 'rotated the deploy key',
  outcome: 'success',
};

test('a complete episode form passes', () => {
  assert.equal(validateMemoryEpisode(episodeFields), null);
});

test('an empty outcome is allowed (it is optional)', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: '' }), null);
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: null }), null);
});

test('an episode form fails on a missing session id', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, sessionId: '' }), 'a session id is required');
});

test('an episode form fails on a bad episode type', () => {
  assert.match(
    validateMemoryEpisode({ ...episodeFields, episodeType: 'nope' }),
    /^episode type must be one of/,
  );
});

test('an episode form fails on a missing summary', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, summary: '' }), 'a summary is required');
});

test('an episode form fails on a bad outcome', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: 'meh' }), 'outcome must be success, partial, or failure');
});

// ---- validateMemoryFact ----

const factFields = {
  subjectId: 'svc-deploy',
  predicate: 'rotates',
  object: 'weekly',
  confidence: '0.8',
};

test('a complete fact form passes', () => {
  assert.equal(validateMemoryFact(factFields), null);
});

test('a fact form fails on missing subject, predicate, or object', () => {
  assert.equal(validateMemoryFact({ ...factFields, subjectId: '' }), 'a subject id is required');
  assert.equal(validateMemoryFact({ ...factFields, predicate: '' }), 'a predicate is required');
  assert.equal(validateMemoryFact({ ...factFields, object: '' }), 'an object is required');
});

test('a fact form fails on a missing or out-of-range confidence', () => {
  assert.equal(validateMemoryFact({ ...factFields, confidence: '' }), 'a confidence in [0,1] is required');
  assert.equal(validateMemoryFact({ ...factFields, confidence: '1.5' }), 'confidence must be a number in [0,1]');
  assert.equal(validateMemoryFact({ ...factFields, confidence: 'abc' }), 'confidence must be a number in [0,1]');
});

// ---- validateMemoryValidity ----

test('a complete validity form passes', () => {
  assert.equal(validateMemoryValidity({ id: 'mem-1', applicable: false, reason: 'stale' }), null);
});

test('a validity form fails on a missing id', () => {
  assert.equal(validateMemoryValidity({ id: '', applicable: true }), 'a record id is required');
});

test('a validity form fails when applicable is not a boolean', () => {
  assert.equal(validateMemoryValidity({ id: 'mem-1', applicable: 'true' }), 'an applicable state is required');
});

// ---- validateMemoryCodeLink ----

test('a complete code-link form passes', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'apps/svc/src/main.rs', kind: 'implements' }),
    null,
  );
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'apps/svc', kind: 'references' }),
    null,
  );
});

test('a code-link form fails on a bad kind', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'x', kind: 'uses' }),
    'a link kind (implements or references) is required',
  );
});

test('a code-link form fails on a missing ref', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: '', codeRef: 'x', kind: 'implements' }),
    'a memory ref is required',
  );
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: '', kind: 'implements' }),
    'a code ref is required',
  );
});

// ---- validateMemoryCodeUnlink ----

test('a complete code-unlink form passes', () => {
  assert.equal(validateMemoryCodeUnlink({ linkId: 'link-1' }), null);
});

test('a code-unlink form fails on a missing link id', () => {
  assert.equal(validateMemoryCodeUnlink({ linkId: '' }), 'a link id is required');
});

// ---- memoryEpisodeInput ----

test('the episode input wraps the episode in `input` (StoreEpisode struct)', () => {
  const prepared = memoryEpisodeInput({ ...episodeFields, outcome: '' });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-store_episode-t\d+$/);
  assert.deepEqual(Object.keys(prepared.input), ['input']);
  const inner = prepared.input.input;
  assert.equal(inner.session_id, 'studio-1');
  assert.equal(inner.agent_id, 'web-studio');
  assert.equal(inner.agent_depth, 0);
  assert.equal(inner.episode_type, 'tool_execution');
  assert.equal(inner.summary, 'rotated the deploy key');
  assert.ok(!('outcome' in inner), 'an empty outcome is omitted');
  assert.deepEqual(inner.key_facts, []);
  assert.deepEqual(inner.source_refs, []);
  assert.equal(inner.importance_score, 0.5);
  assert.equal(inner.language, 'en');
});

test('the episode input carries a given outcome', () => {
  const prepared = memoryEpisodeInput(episodeFields);
  assert.equal(prepared.input.input.outcome, 'success');
});

// ---- memoryFactInput ----

test('the fact input wraps a Ref subject in `input` (ProposeFact struct)', () => {
  const prepared = memoryFactInput(factFields);
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-propose_fact-t\d+$/);
  const inner = prepared.input.input;
  assert.deepEqual(inner.subject, { id: 'svc-deploy', kind: 'semantic', revision: 'v1' });
  assert.equal(inner.predicate, 'rotates');
  assert.equal(inner.object, 'weekly');
  assert.equal(inner.confidence, 0.8);
  assert.deepEqual(inner.evidence, []);
  assert.equal(inner.language, 'en');
});

// ---- memoryValidityInput ----

test('the validity input is a flat ValiditySet struct', () => {
  const prepared = memoryValidityInput({ id: 'mem-1', applicable: 'true', reason: '' });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-validity_set-mem-1');
  assert.equal(prepared.input.memory_ref, 'mem-1');
  assert.equal(prepared.input.applicable, true, 'coerced to a boolean');
  assert.ok(!('reason' in prepared.input), 'an empty reason is omitted');
});

test('the validity input carries a given reason', () => {
  const prepared = memoryValidityInput({ id: 'mem-1', applicable: false, reason: 'stale' });
  assert.equal(prepared.input.reason, 'stale');
});

// ---- memoryForgetInput ----

test('the forget input is a flat ForgetMemory struct carrying expected_etag', () => {
  const prepared = memoryForgetInput(
    { id: 'mem-1', reason: '' },
    { id: 'mem-1', kind: 'episodic', etag: 'etag-1' },
  );
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-forget-mem-1');
  assert.deepEqual(prepared.input.memory, { id: 'mem-1', kind: 'episodic', revision: 'etag-1' });
  assert.equal(prepared.input.reason, 'removed from the studio', 'a default reason is used');
  assert.equal(prepared.input.expected_etag, 'etag-1');
});

test('the forget input falls back to the record when the form id is empty', () => {
  const prepared = memoryForgetInput(
    { id: '', reason: 'gone' },
    { id: 'mem-9', kind: 'semantic', etag: 'etag-9' },
  );
  assert.equal(prepared.input.memory.id, 'mem-9');
  assert.equal(prepared.input.reason, 'gone');
});

// ---- memoryCodeLinkInput ----

test('the code-link input is a flat MemoryCodeLink struct', () => {
  const prepared = memoryCodeLinkInput({
    memoryRef: 'mem-1',
    codeRef: 'apps/svc/src/main.rs',
    kind: 'implements',
    confidence: '0.9',
  });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-code_link-mem-1');
  assert.equal(prepared.input.memory_ref, 'mem-1');
  assert.equal(prepared.input.code_ref, 'apps/svc/src/main.rs');
  assert.equal(prepared.input.kind, 'implements');
  assert.equal(prepared.input.confidence, 0.9);
});

test('the code-link input omits an empty confidence', () => {
  const prepared = memoryCodeLinkInput({
    memoryRef: 'mem-1',
    codeRef: 'apps/svc',
    kind: 'references',
    confidence: '',
  });
  assert.ok(!('confidence' in prepared.input));
});

// ---- memoryCodeUnlinkInput ----

test('the code-unlink input is a flat MemoryCodeUnlink struct', () => {
  const prepared = memoryCodeUnlinkInput({ linkId: 'link-1', reason: '' });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-code_unlink-link-1');
  assert.equal(prepared.input.link_id, 'link-1');
  assert.ok(!('reason' in prepared.input), 'an empty reason is omitted');
  const withReason = memoryCodeUnlinkInput({ linkId: 'link-1', reason: 'obsolete' });
  assert.equal(withReason.input.reason, 'obsolete');
});

// ---- memoryListInput ----

test('the list input defaults to all kinds and the asset page size', () => {
  assert.equal(ASSET_PAGE_SIZE, 50);
  const input = memoryListInput(null);
  assert.deepEqual(input.kinds, []);
  assert.deepEqual(input.page, { limit: 50 });
  assert.ok(!('cursor' in input.page), 'no cursor on the first page');
});

test('the list input carries a cursor and the kind filter', () => {
  const input = memoryListInput('cur-1', ['working']);
  assert.deepEqual(input.kinds, ['working']);
  assert.deepEqual(input.page, { limit: 50, cursor: 'cur-1' });
});

test('the list input copies the kinds and does not mutate the caller array', () => {
  const kinds = ['working'];
  memoryListInput(null, kinds);
  assert.deepEqual(kinds, ['working']);
});

// ---- applyMemoryList ----

test('applyMemoryList resets the tree store with reset semantics', () => {
  const state = { treeItems: [{ id: 'old' }], treeCursor: 'cur-0', treeTotal: 99 };
  const next = applyMemoryList(state, {
    items: [{ id: 'a' }, { id: 'b' }],
    next_cursor: 'cur-2',
    total: 120,
  });
  assert.deepEqual(next.treeItems, [{ id: 'a' }, { id: 'b' }]);
  assert.equal(next.treeCursor, 'cur-2');
  assert.equal(next.treeTotal, 120);
});

test('applyMemoryList tolerates a malformed page', () => {
  const next = applyMemoryList({}, undefined);
  assert.deepEqual(next.treeItems, []);
  assert.equal(next.treeCursor, null);
  assert.equal(next.treeTotal, 0);
});
