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
    UKMA_STUDIO: IDENTITY,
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
