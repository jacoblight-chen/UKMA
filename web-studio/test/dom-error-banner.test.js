//! Regression pins from the K5 browser test: a refused operation must leave
//! its error banner on screen. Two handlers used to `flash` (which paints the
//! banner) and then immediately repaint with `phase: 'idle'`, wiping the
//! banner — a gateway refusal rendered as an empty result with no
//! explanation. The rule pinned here: after `flash`, no further paint.
import assert from 'node:assert/strict';
import test from 'node:test';

import { start } from '../src/app.js';

const IDENTITY = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'memory:write', 'code:read'],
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

function FormDataShim(form) {
  const values = form.__values ?? {};
  return { get: (name) => (name in values ? values[name] : null) };
}

function makeForm(name, values = {}, fields = {}) {
  const form = {
    dataset: { form: name },
    __values: values,
    querySelector: (selector) => {
      const match = /^\[name="(.+)"\]$/.exec(selector);
      if (match && match[1] in fields) return { value: fields[match[1]] };
      if (match) return { value: values[match[1]] ?? '' };
      return null;
    },
  };
  form.closest = () => form;
  return form;
}

/** Boot reads answer `ok`; `overrides` answers a named operation with an error envelope. */
function fetchWith(calls, overrides) {
  return async (url, init) => {
    const envelope = JSON.parse(init.body);
    calls.push(envelope);
    const operation = envelope.operation;
    if (operation in overrides) {
      const body = overrides[operation];
      return { ok: true, async json() { return body; } };
    }
    const data = (() => {
      switch (operation) {
        case 'system.metrics':
          return { memory_health: { records: 0, sessions: 0, facts: 0, summaries: 0 } };
        case 'memory.session_list':
          return { items: [], next_cursor: null };
        case 'memory.list':
          return { items: [], next_cursor: null, total: 0 };
        default:
          return {};
      }
    })();
    return { ok: true, async json() { return { status: 'ok', data }; } };
  };
}

async function bootStudio(calls, overrides) {
  const doc = fakeDocument();
  const win = {
    UKMA_STUDIO: { ...IDENTITY },
    fetch: fetchWith(calls, overrides),
    FormData: FormDataShim,
    setTimeout: () => 1,
    clearTimeout: () => {},
  };
  const studio = await start(doc, { win, fetchImpl: win.fetch });
  const submit = (name, values, fields) =>
    doc.listeners.get('submit')({ target: makeForm(name, values, fields), preventDefault() {} });
  return { studio, doc, submit };
}

const settle = async () => {
  for (let i = 0; i < 6; i += 1) {
    await new Promise((resolve) => {
      setTimeout(resolve, 0);
    });
  }
};

const FORBIDDEN_ENVELOPE = {
  status: 'error',
  error: { code: 'FORBIDDEN', safe_message: 'scope denied', retryable: false },
};

test('mc_k5_a_refused_symbol_lookup_keeps_its_error_banner', async () => {
  const calls = [];
  const { studio, doc, submit } = await bootStudio(calls, { 'code.find_symbols': FORBIDDEN_ENVELOPE });
  await submit('code-find-symbols', { name: 'memory', repositoryId: 'default', revision: '@cwd', kind: '' });
  await settle();
  assert.ok(
    calls.some((c) => c.operation === 'code.find_symbols'),
    'the lookup was issued',
  );
  // The banner is rendered from `state.error` + `phase === 'error'`; a paint
  // after the flash with `phase: 'idle'` would erase it.
  assert.ok(
    doc.root.innerHTML.includes('banner--error'),
    'the error banner survives the failed lookup',
  );
  assert.ok(doc.root.innerHTML.includes('scope denied'), 'the safe message is shown');
  studio.destroy();
});

test('mc_k5_a_refused_episode_write_keeps_its_error_banner', async () => {
  const calls = [];
  const { studio, doc, submit } = await bootStudio(calls, { 'memory.store_episode': FORBIDDEN_ENVELOPE });
  await submit('tree-write', {}, {
    session_id: 'studio',
    summary: 'a summary that passes validation',
    episodeType: 'reflection',
    keyFacts: 'one fact',
  });
  await settle();
  assert.ok(
    calls.some((c) => c.operation === 'memory.store_episode'),
    'the episode write was issued',
  );
  assert.ok(
    doc.root.innerHTML.includes('banner--error'),
    'the error banner survives the refused write',
  );
  assert.ok(doc.root.innerHTML.includes('scope denied'), 'the safe message is shown');
  studio.destroy();
});