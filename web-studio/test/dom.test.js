//! A headless boot test for the studio (M9-S12-T8).
//!
//! A real browser is not available in this build's test environment, so the
//! studio is exercised against a minimal DOM shim: it must still resolve its
//! identity, issue the gateway envelopes, and paint the page. The properties
//! that matter are protocol and state, not layout.

import assert from 'node:assert/strict';
import test from 'node:test';

import { loadConfig, start } from '../src/app.js';

const IDENTITY = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'memory:write'],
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

/** A fetch that answers the three boot reads the studio issues. */
function bootFetch(calls) {
  return async (url, init) => {
    const envelope = JSON.parse(init.body);
    calls.push(envelope.operation);
    const data = (() => {
      switch (envelope.operation) {
        case 'system.metrics':
          return { memory_health: { records: 7, sessions: 1, facts: 2, summaries: 1 } };
        case 'memory.session_list':
          return {
            items: [
              {
                session_id: 's-1',
                state: 'active',
                turn_count: 2,
                updated_at: 't1',
                etag: 'e1',
              },
            ],
            next_cursor: null,
          };
        case 'memory.list':
          return {
            items: [
              {
                reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' },
                kind: 'episodic',
                summary: 'deploy key rotates on fridays',
                version: 'v1',
                trust: 0.5,
                token_count: 3,
              },
            ],
            next_cursor: null,
            total: 1,
          };
        default:
          return {};
      }
    })();
    return {
      ok: true,
      async json() {
        return { status: 'ok', data };
      },
    };
  };
}

test('mc_ui_t8_the_studio_boots_headlessly_and_paints', async () => {
  const doc = fakeDocument();
  const calls = [];
  const win = {
    // The multi-page studio boots onto the dashboard by default; deep-link
    // onto the memory tree page — the boot loads the first tree page
    // (memory.list → treeItems), which the tree page paints (the browser
    // page shows search-result items instead).
    UKMA_STUDIO: { ...IDENTITY, view: 'tree' },
    fetch: bootFetch(calls),
  };
  const studio = await start(doc, { win, fetchImpl: win.fetch });
  // The boot issues the memory reads (health, sessions, tree) plus the skill
  // index, which a `memory:read` principal may back; the document, job and
  // identity consoles stay silent without their scopes.
  assert.deepEqual(calls.sort(), [
    'memory.list',
    'memory.session_list',
    'memory.skill_list',
    'system.metrics',
  ]);
  assert.ok(doc.root.innerHTML.includes('deploy key rotates on fridays'));
  assert.ok(doc.root.innerHTML.includes('Sessions'));
  assert.equal(studio.state.sessions.length, 1);
  studio.destroy();
  assert.equal(doc.listeners.size, 0, 'destroy removes every listener');
});

test('mc_ui_t10_the_identity_is_loaded_from_the_server_when_not_injected', async () => {
  const calls = [];
  const win = {
    fetch: async (url, init) => {
      if (url === 'config.json') {
        return {
          ok: true,
          async json() {
            return {
              tenant_id: 'acme',
              project_id: 'prod',
              principal_id: 'user:ada',
              scopes: ['memory:read'],
            };
          },
        };
      }
      return bootFetch(calls)(url, init);
    },
  };
  const config = await loadConfig(win, { fetchImpl: win.fetch });
  assert.equal(config.tenantId, 'acme');
  assert.equal(config.principalId, 'user:ada');
  assert.deepEqual(config.scopes, ['memory:read']);
});

test('mc_ui_t11_the_config_fetch_forwards_the_deep_link_query', async () => {
  // A hand-opened page carries tenant/project/scopes in its URL query; a
  // bare `config.json` fetch drops them, so the server's query fallback
  // (M9-S12-T10) must receive them verbatim to resolve the same identity.
  const requested = [];
  const win = {
    location: {
      search:
        '?tenant=studio&project=web-studio&principal=operator' +
        '&scopes=memory%3Aread%2Cmemory%3Awrite&view=memory-working',
    },
    fetch: async (url) => {
      requested.push(url);
      if (url.startsWith('config.json?')) {
        const params = new URLSearchParams(url.slice('config.json'.length));
        return {
          ok: true,
          async json() {
            return {
              tenant_id: params.get('tenant'),
              project_id: params.get('project'),
              principal_id: params.get('principal'),
              scopes: (params.get('scopes') ?? '').split(',').filter(Boolean),
            };
          },
        };
      }
      return { ok: false };
    },
  };
  const config = await loadConfig(win, { fetchImpl: win.fetch });
  assert.equal(requested.length, 1);
  assert.ok(requested[0].startsWith('config.json?'), 'query is forwarded');
  assert.equal(config.tenantId, 'studio');
  assert.equal(config.projectId, 'web-studio');
  assert.equal(config.principalId, 'operator');
  assert.deepEqual(config.scopes, ['memory:read', 'memory:write']);
});

test('mc_ui_t12_an_explicit_view_deep_link_wins_over_the_session_landing', async () => {
  // A URL carrying both `session` and `view` must land on the explicit view:
  // the session deep link still opens (its turns load), but it must not
  // silently swallow the view the operator asked for.
  const doc = fakeDocument();
  const calls = [];
  const fetchImpl = async (url, init) => {
    const envelope = JSON.parse(init.body);
    calls.push(envelope.operation);
    if (envelope.operation === 'memory.session_get') {
      return {
        ok: true,
        async json() {
          return {
            status: 'ok',
            data: {
              session_id: 's-1',
              state: 'active',
              turn_count: 1,
              turns: [],
              etag: 'e1',
              updated_at: 't1',
            },
          };
        },
      };
    }
    return bootFetch(calls)(url, init);
  };
  const win = {
    UKMA_STUDIO: { ...IDENTITY, view: 'browser', session: 's-1' },
    fetch: fetchImpl,
  };
  const studio = await start(doc, { win, fetchImpl });
  assert.equal(studio.state.view, 'browser', 'the explicit view survives boot');
  assert.ok(calls.includes('memory.session_get'), 'the session still opens');
  assert.equal(studio.state.selectedSession?.session_id, 's-1');
  studio.destroy();
});
