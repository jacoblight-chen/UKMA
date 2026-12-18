// T0.9: the memory-asset console, driven headlessly through the studio's
// own event wiring — the envelopes it sends (wrapped inputs, expected_etag
// in the context, idempotency keys), the armed two-step confirm (an
// un-armed click sends nothing), the conflict UI on ETAG_MISMATCH, and a
// refused tombstone (DELETION_BLOCKED) shown as-is without a retry.
import assert from 'node:assert/strict';
import test from 'node:test';

import { start } from '../src/app.js';

const IDENTITY = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'memory:write', 'memory:review', 'memory:forget'],
};

function emptyElement() {
  return {
    innerHTML: '',
    value: '',
    querySelector: () => null,
    addEventListener() {},
    removeEventListener() {},
  };
}

function fakeDocument() {
  const root = emptyElement();
  return {
    root,
    listeners: new Map(),
    getElementById: () => root,
    querySelector: () => null,
    addEventListener(type, handler) {
      this.listeners.set(type, handler);
    },
    removeEventListener(type) {
      this.listeners.delete(type);
    },
  };
}

/** A `win.FormData` stand-in that reads the form's `__values`. */
function FormDataShim(form) {
  const values = form.__values ?? {};
  return { get: (name) => (name in values ? values[name] : null) };
}

function makeForm(name, values = {}) {
  const form = {
    dataset: { form: name },
    __values: values,
    querySelector: (selector) => {
      const match = /^\[name="(.+)"\]$/.exec(selector);
      if (match) return { value: values[match[1]] ?? '' };
      return null;
    },
  };
  form.closest = () => form;
  return form;
}

/**
 * A fetch that answers the boot reads and the memory-asset operations.
 * `overrides` maps operation id -> response factory (for error cases).
 */
function assetFetch(calls, overrides = {}) {
  return async (url, init) => {
    const envelope = JSON.parse(init.body);
    calls.push(envelope);
    const operation = envelope.operation;
    if (operation in overrides) {
      const override = overrides[operation];
      const body = typeof override === 'function' ? override(envelope) : override;
      return { ok: true, async json() { return body; } };
    }
    const data = (() => {
      switch (operation) {
        case 'system.metrics':
          return { memory_health: { records: 1, sessions: 1, facts: 0, summaries: 0 } };
        case 'memory.session_list':
          return { items: [], next_cursor: null };
        case 'memory.list':
          return {
            items: [
              {
                reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' },
                kind: 'episodic',
                summary: 'deploy key rotates on fridays',
                version: 'v1',
                trust: 0.5,
              },
            ],
            next_cursor: null,
            total: 1,
          };
        case 'memory.retrieve':
          return {
            reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' },
            kind: 'episodic',
            summary: 'deploy key rotates on fridays',
            content: 'rotate it with the console',
            state: 'active',
            key_facts: [],
          };
        case 'memory.store_episode':
        case 'memory.propose_fact':
        case 'memory.validity_set':
        case 'memory.code_link':
        case 'memory.code_unlink':
        case 'memory.forget':
          return {};
        default:
          return {};
      }
    })();
    return { ok: true, async json() { return { status: 'ok', data }; } };
  };
}

async function bootStudio(scopes, calls, overrides = {}) {
  const doc = fakeDocument();
  const win = {
    UKMA_STUDIO: { ...IDENTITY, scopes },
    fetch: assetFetch(calls, overrides),
    FormData: FormDataShim,
    // The 30s arm timer must not keep the test process alive: never fires.
    setTimeout: () => 1,
    clearTimeout: () => {},
  };
  const studio = await start(doc, { win, fetchImpl: win.fetch });
  const submit = (name, values) =>
    doc.listeners.get('submit')({ target: makeForm(name, values), preventDefault() {} });
  const click = (action, extra = {}) =>
    doc.listeners.get('click')({
      target: { closest: () => ({ dataset: { action, ...extra } }) },
    });
  return { studio, doc, submit, click };
}

function count(calls, operation) {
  return calls.filter((call) => call.operation === operation).length;
}

test('the_asset_boot_issues_no_new_requests_beyond_the_existing_set', async () => {
  const calls = [];
  const { studio } = await bootStudio(IDENTITY.scopes, calls);
  const ops = calls.map((call) => call.operation).sort();
  assert.deepEqual(ops, [
    'memory.list',
    'memory.session_list',
    'memory.skill_list',
    'system.metrics',
  ]);
  studio.destroy();
});

test('an_unarmed_forget_submit_sends_nothing_and_arms', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(IDENTITY.scopes, calls);
  await click('select', { id: 'mem-1' });
  assert.ok(studio.state.selected, 'a record is selected before the test');

  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  assert.equal(count(calls, 'memory.forget'), 0, 'the first click must not send a request');
  assert.equal(studio.state.assets.forgetArmed?.id, 'mem-1', 'the first click arms');

  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  assert.equal(count(calls, 'memory.forget'), 1, 'the second click within the window sends once');
  assert.equal(studio.state.assets.forgetArmed, null, 'the arm is consumed');
  studio.destroy();
});

test('the_forget_envelope_carries_the_etag_in_the_struct_and_a_key_in_the_context', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(IDENTITY.scopes, calls);
  await click('select', { id: 'mem-1' });
  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  const call = calls.find((entry) => entry.operation === 'memory.forget');
  assert.equal(call.input.memory.id, 'mem-1');
  assert.equal(call.input.expected_etag, 'e1', 'the struct carries the etag');
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-memory-forget-'));
  studio.destroy();
});

test('a_refused_tombstone_is_shown_as_is_and_not_retried', async () => {
  const calls = [];
  const { studio, submit, click, doc } = await bootStudio(IDENTITY.scopes, calls, {
    'memory.forget': {
      status: 'error',
      error: { code: 'DELETION_BLOCKED', safe_message: 'blocked by a legal hold', retryable: false },
    },
  });
  await click('select', { id: 'mem-1' });
  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  await submit('memory-forget', { id: 'mem-1', reason: 'gone' });
  assert.equal(count(calls, 'memory.forget'), 1, 'a refusal is never retried');
  assert.equal(studio.state.assets.lastAction.op, 'memory.forget');
  assert.match(studio.state.assets.lastAction.message, /^DELETION_BLOCKED/);
  assert.ok(doc.root.innerHTML.includes('blocked by a legal hold'), 'the refusal is shown as-is');
  studio.destroy();
});

test('an_etag_mismatch_on_validity_set_moves_the_studio_to_the_conflict_ui', async () => {
  const calls = [];
  const { studio, submit, click, doc } = await bootStudio(IDENTITY.scopes, calls, {
    'memory.validity_set': {
      status: 'error',
      error: { code: 'ETAG_MISMATCH', safe_message: 'the record changed', retryable: false },
    },
  });
  await click('select', { id: 'mem-1' });
  await submit('memory-validity-set', { id: 'mem-1', applicable: 'false', reason: 'stale' });
  const call = calls.find((entry) => entry.operation === 'memory.validity_set');
  assert.equal(call.context.expected_etag, 'e1', 'expected_etag travels in the context');
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-memory-validity_set-'));
  assert.equal(studio.state.phase, 'conflict');
  assert.ok(doc.root.innerHTML.includes('data-action="conflict-reload"'));
  studio.destroy();
});

test('a_stored_episode_is_wrapped_in_input_and_keyed', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(IDENTITY.scopes, calls);
  await submit('memory-episode-create', {
    session_id: '',
    episode_type: 'tool_execution',
    summary: 'rotated the key',
    outcome: '',
  });
  const call = calls.find((entry) => entry.operation === 'memory.store_episode');
  assert.ok(call, 'the episode is stored');
  assert.equal(call.input.input.summary, 'rotated the key', 'the episode is wrapped in `input`');
  assert.match(call.input.input.session_id, /^studio-\d+$/, 'an empty session id is prefilled');
  assert.ok(!('outcome' in call.input.input), 'an empty outcome is omitted');
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-memory-store_episode-'));
  assert.equal(studio.state.assets.lastAction.op, 'memory.store_episode');
  studio.destroy();
});

test('an_invalid_episode_form_sends_nothing', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(IDENTITY.scopes, calls);
  await submit('memory-episode-create', {
    session_id: 's-1',
    episode_type: 'nope',
    summary: 'x',
    outcome: '',
  });
  assert.equal(count(calls, 'memory.store_episode'), 0);
  assert.match(studio.state.error.message, /^episode type must be one of/);
  studio.destroy();
});

test('a_principal_without_memory_write_cannot_store_an_episode', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('memory-episode-create', {
    session_id: 's-1',
    episode_type: 'tool_execution',
    summary: 'x',
    outcome: '',
  });
  assert.equal(count(calls, 'memory.store_episode'), 0);
  assert.match(studio.state.error.message, /memory:write/);
  studio.destroy();
});

test('a_kind_filter_reissues_memory_list_with_the_filter', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(IDENTITY.scopes, calls);
  await submit('memory-kind-filter', { kind: 'working' });
  const listCalls = calls.filter((call) => call.operation === 'memory.list');
  const last = listCalls[listCalls.length - 1];
  assert.deepEqual(last.input.kinds, ['working']);
  assert.deepEqual(studio.state.assets.kindFilter, ['working']);
  studio.destroy();
});
