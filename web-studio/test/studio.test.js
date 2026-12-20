// MC-UI-01 and the envelope contract: the studio is one more client of the same
// wire protocol, not a private one.
import assert from 'node:assert/strict';
import test from 'node:test';

import { API_VERSION, buildContext, buildEnvelope, createClient, readEnvelope } from '../src/api.js';
import { renderStudio } from '../src/render.js';
import { createState, editDraft, selectMemory } from '../src/state.js';

const CONTEXT = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'memory:write'],
};

function view() {
  return {
    reference: { id: 'mem-1', kind: 'episodic', etag: 'etag-1' },
    kind: 'episodic',
    summary: 'deploy key rotates on fridays',
    content: 'rotate it with the console',
    state: 'active',
    key_facts: ['rotation is manual'],
    trust: 0.62,
    token_count: 6,
  };
}

// MC-UI-01
test('mc_ui_01_the_browser_lists_what_the_search_returned', () => {
  const state = {
    ...createState({ scopes: CONTEXT.scopes }),
    items: [view()],
    query: 'deploy key',
  };
  const opts = {
    who: CONTEXT,
    health: { records: 12, sessions: 3, facts: 4, summaries: 2 },
  };
  const dashboard = renderStudio(state, opts);
  assert.ok(dashboard.includes('Memory health'));
  assert.ok(dashboard.includes('>12<'), 'the record count is shown');

  const browser = renderStudio({ ...state, view: 'browser' }, opts);
  assert.ok(browser.includes('deploy key rotates on fridays'));
  assert.ok(browser.includes('1 result(s)'));
  assert.ok(browser.includes('ukma://acme/prod/memory/episodic/mem-1'));
});

test('an envelope names the operation and carries the context', () => {
  const envelope = buildEnvelope('memory.search', { query: { query: 'x' } }, CONTEXT, {
    idempotencyKey: 'k1',
    expectedEtag: 'e1',
  });
  assert.equal(envelope.api_version, API_VERSION);
  assert.equal(envelope.operation, 'memory.search');
  assert.equal(envelope.context.scope.tenant_id, 'acme');
  assert.equal(envelope.context.scope.project_id, 'prod');
  assert.equal(envelope.context.principal_id, 'sam');
  assert.deepEqual(envelope.context.scopes, CONTEXT.scopes);
  assert.equal(envelope.context.idempotency_key, 'k1');
  assert.equal(envelope.context.expected_etag, 'e1');
  assert.ok(envelope.context.request_id);
  assert.ok(envelope.context.trace_id);
  assert.notEqual(envelope.context.request_id, envelope.context.trace_id);
});

test('a null input is preserved (ops like memory.stats take input: null)', () => {
  const envelope = buildEnvelope('memory.stats', null, CONTEXT);
  assert.strictEqual(envelope.input, null);
});

test('a context without an agent omits the field rather than sending null', () => {
  const context = buildContext(CONTEXT);
  assert.ok(!('agent_id' in context.scope));
});

test('a successful envelope exposes its data and no error', () => {
  const read = readEnvelope({ status: 'ok', data: { items: [] } });
  assert.equal(read.ok, true);
  assert.deepEqual(read.data, { items: [] });
  assert.equal(read.error, null);
});

test('a partial envelope still counts as data', () => {
  const read = readEnvelope({ status: 'partial', data: { items: [] } });
  assert.equal(read.ok, true);
});

test('an error envelope becomes a typed error, not a string', () => {
  const read = readEnvelope({
    status: 'error',
    error: { code: 'ETAG_MISMATCH', safe_message: 'stale', retryable: false },
  });
  assert.equal(read.ok, false);
  assert.equal(read.error.code, 'ETAG_MISMATCH');
  assert.equal(read.error.message, 'stale');
  assert.equal(read.error.retryable, false);
});

test('a response with no body is a transport error, distinguishable from a protocol error', () => {
  assert.equal(readEnvelope(null).error.code, 'TRANSPORT');
  assert.equal(readEnvelope(undefined).error.code, 'TRANSPORT');
});

test('the client posts the envelope and returns the parsed outcome', async () => {
  const calls = [];
  const client = createClient({
    baseUrl: 'http://localhost:8080',
    context: CONTEXT,
    fetchImpl: async (url, init) => {
      calls.push({ url, init });
      return {
        json: async () => ({ status: 'ok', data: { items: [view()] } }),
      };
    },
  });
  const result = await client.call('memory.search', { query: { query: 'x' } });
  assert.equal(result.ok, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, 'http://localhost:8080/api/v1/memory/search');
  assert.equal(calls[0].init.method, 'POST');
  const body = JSON.parse(calls[0].init.body);
  assert.equal(body.operation, 'memory.search');
});

test('a network failure is reported as retryable, not raised', async () => {
  const client = createClient({
    baseUrl: '',
    context: CONTEXT,
    fetchImpl: async () => {
      throw new Error('connection refused');
    },
  });
  const result = await client.call('memory.search', {});
  assert.equal(result.ok, false);
  assert.equal(result.error.code, 'TRANSPORT');
  assert.equal(result.error.retryable, true);
});

test('a non-JSON response is a transport error', async () => {
  const client = createClient({
    baseUrl: '',
    context: CONTEXT,
    fetchImpl: async () => ({
      json: async () => {
        throw new Error('not json');
      },
    }),
  });
  const result = await client.call('memory.search', {});
  assert.equal(result.error.code, 'TRANSPORT');
});

test('the editor panel appears only once a record is selected', () => {
  const empty = { ...createState({ scopes: CONTEXT.scopes }), view: 'editor' };
  const before = renderStudio(empty, { who: CONTEXT, health: null });
  assert.ok(before.includes('Select a record'));
  assert.ok(!before.includes('Save'));

  const selected = editDraft(selectMemory(empty, view()), { content: 'changed' });
  const after = renderStudio({ ...selected, view: 'editor' }, { who: CONTEXT, health: null });
  assert.ok(after.includes('>Save<'));
  assert.ok(after.includes('Show changes'));
});

test('a read-only principal sees no editor controls', () => {
  const state = {
    ...selectMemory(createState({ scopes: ['memory:read'] }), view()),
    view: 'editor',
  };
  const html = renderStudio(state, { who: CONTEXT, health: null });
  assert.ok(html.includes('Editing needs'));
  assert.ok(!html.includes('data-action="save"'));
});

test('the open-an-extraction form shows only on the review page', () => {
  const reviewer = {
    ...CONTEXT,
    scopes: ['memory:read', 'memory:write', 'memory:review'],
  };
  const opts = { who: reviewer, health: null };
  const review = renderStudio(
    { ...createState({ scopes: reviewer.scopes }), view: 'review' },
    opts,
  );
  assert.ok(
    review.includes('Open an extraction'),
    'the review page offers the form',
  );
  assert.ok(review.includes('data-form="extraction"'));

  const dashboard = renderStudio(
    { ...createState({ scopes: reviewer.scopes }) },
    opts,
  );
  assert.ok(
    !dashboard.includes('Open an extraction'),
    'other pages no longer render the static form',
  );
});

test('the prominent error banner appears only when a write fails', () => {
  const base = { ...createState({ scopes: [] }) };
  const errorState = {
    ...base,
    phase: 'error',
    error: {
      code: 'SCHEMA_REJECTED',
      message: 'block_type must be one of the allowed kinds',
    },
  };
  const opts = { who: CONTEXT, health: null };
  const errorHtml = renderStudio(errorState, opts);
  assert.ok(errorHtml.includes('banner--error'), 'banner shown on error');
  assert.ok(errorHtml.includes('SCHEMA_REJECTED'), 'error code shown');
  assert.ok(
    errorHtml.includes('block_type must be one of the allowed kinds'),
    'safe message shown',
  );
  assert.ok(
    errorHtml.includes('data-action="dismiss-error"'),
    'dismiss button present',
  );

  const okHtml = renderStudio(base, opts);
  assert.ok(!okHtml.includes('banner--error'), 'no banner when idle');
});
