// MC-UI-04: a reviewer decides on what the server says will change.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applyDecision,
  describeProposal,
  isDecidable,
  reviewInput,
  reviewModel,
} from '../src/review.js';

function entry(overrides = {}) {
  return {
    proposal_id: 'p-1',
    key: 'deploy-key-rotation',
    kind: 'semantic',
    change: 'create',
    after_digest: 'sha256:abc',
    before_etag: null,
    ...overrides,
  };
}

test('the model counts what still needs a human', () => {
  const model = reviewModel({
    entries: [
      entry({ proposal_id: 'a', change: 'create' }),
      entry({ proposal_id: 'b', change: 'update' }),
      entry({ proposal_id: 'c', change: 'noop' }),
      entry({ proposal_id: 'd', change: 'decided' }),
    ],
  });
  assert.equal(model.proposals.length, 4);
  assert.equal(model.pending, 2);
  assert.equal(model.decided, 1);
  assert.equal(model.noop, 1);
});

test('a no-op is not decidable and a decided one is not either', () => {
  assert.equal(isDecidable(entry({ change: 'create' })), true);
  assert.equal(isDecidable(entry({ change: 'update' })), true);
  assert.equal(isDecidable(entry({ change: 'noop' })), false);
  assert.equal(isDecidable(entry({ change: 'decided' })), false);
  assert.equal(isDecidable(null), false);
});

test('a decision is an explicit boolean, so no verb can be coerced', () => {
  const input = reviewInput('ext-1', { proposalId: 'p-1', accept: false });
  assert.deepEqual(input, {
    extraction_id: 'ext-1',
    decisions: [{ proposal_id: 'p-1', accept: false }],
  });
});

test('a reason travels with a rejection', () => {
  const input = reviewInput('ext-1', {
    proposalId: 'p-1',
    accept: false,
    reason: 'duplicate of mem-9',
  });
  assert.equal(input.decisions[0].reason, 'duplicate of mem-9');
});

test('an ambiguous decision is refused rather than guessed', () => {
  assert.throws(() => reviewInput('ext-1', { proposalId: 'p-1', accept: 'yes' }), /boolean/);
  assert.throws(() => reviewInput('ext-1', { proposalId: 'p-1' }), /boolean/);
  assert.throws(() => reviewInput('ext-1', { accept: true }), /proposal id/);
});

test('a local decision marks the entry so the panel does not ask again', () => {
  const entries = [entry({ proposal_id: 'a' }), entry({ proposal_id: 'b' })];
  const accepted = applyDecision(entries, 'a', true);
  assert.equal(accepted[0].change, 'decided');
  assert.equal(accepted[1].change, 'create', 'other entries are untouched');
  assert.equal(isDecidable(accepted[0]), false);
});

test('a rejection is recorded distinctly from an acceptance', () => {
  const rejected = applyDecision([entry()], 'p-1', false);
  assert.equal(rejected[0].change, 'rejected');
});

test('a proposal is described in terms a reviewer can read', () => {
  assert.equal(describeProposal(entry({ change: 'create', kind: 'semantic' })), 'create semantic `deploy-key-rotation`');
  assert.equal(describeProposal(entry({ change: 'noop', kind: 'episodic' })), 'no change to episodic `deploy-key-rotation`');
});
