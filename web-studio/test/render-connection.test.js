// Track C rendering: the connection / chat / oauth consoles appear, hostile
// values stay escaped (MC-UI-06), and a view is offered only to a scope that
// can back it (MC-UI-05).
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderChat, renderConnection, renderOauth, renderStudio } from '../src/render.js';
import { createState } from '../src/state.js';

const who = (extra = {}) => ({
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  baseUrl: 'https://gateway.example.com',
  ...extra,
});

test('the studio pages name every track-c console', () => {
  const base = {
    ...createState({ scopes: ['memory:read', 'gateway:read', 'gateway:write', 'system:read', 'system:manage'] }),
    plan: false,
  };
  const opts = { who: who(), health: null };
  assert.match(renderStudio({ ...base, view: 'connection' }, opts), /<h2>Connection<\/h2>/);
  assert.match(renderStudio({ ...base, view: 'chat' }, opts), /<h2>Chat<\/h2>/);
  assert.match(renderStudio({ ...base, view: 'oauth' }, opts), /<h2>OAuth<\/h2>/);
});

test('the connection console shows the identity and a key form only with gateway:write', () => {
  const read = renderConnection(createState({ scopes: ['gateway:read'] }), who());
  assert.match(read, /sam/);
  assert.match(read, /https:\/\/gateway\.example\.com/);
  assert.doesNotMatch(read, /data-form="gateway-key-issue"/);

  const write = renderConnection(createState({ scopes: ['gateway:read', 'gateway:write'] }), who());
  assert.match(write, /data-form="gateway-key-issue"/);
});

test('a gateway key list row gets a revoke button only with gateway:write', () => {
  const state = {
    ...createState({ scopes: ['gateway:read'] }),
    connection: { keys: [{ key_id: 'gk-1', label: 'deploy' }], issuedSecret: null },
  };
  assert.doesNotMatch(renderConnection(state, who()), /data-action="revoke-gateway-key"/);
  const admin = {
    ...createState({ scopes: ['gateway:read', 'gateway:write'] }),
    connection: { keys: [{ key_id: 'gk-1', label: 'deploy' }], issuedSecret: null },
  };
  assert.match(renderConnection(admin, who()), /data-action="revoke-gateway-key"/);
});

test('a one-time gateway secret renders with a forget button', () => {
  const state = {
    ...createState({ scopes: ['gateway:read'] }),
    connection: { keys: [], issuedSecret: { key_id: 'gk-1', secret: 'sk-live-1' } },
  };
  const html = renderConnection(state, who());
  assert.match(html, /sk-live-1/);
  assert.match(html, /data-action="forget-gateway-key"/);
});

test('client registration is offered only with system:manage', () => {
  assert.doesNotMatch(renderConnection(createState({ scopes: ['system:read'] }), who()), /data-form="oauth-client-register"/);
  assert.match(renderConnection(createState({ scopes: ['system:manage'] }), who()), /data-form="oauth-client-register"/);
});

// K5 browser-test pins: the connection console records the shared admin audit
// line (a refused `gateway.key_issue` was invisible without it), and the
// key/oauth rows separate id from status with the app-wide middle dot — the
// three committed `繚` (U+7E5A) mojibake separators were repaired to `·`.
test('the connection console renders the shared last-action audit line', () => {
  const withAction = {
    ...createState({ scopes: ['gateway:read', 'gateway:write'] }),
    lastAction: { op: 'gateway.key_issue', message: 'INVALID_ARGUMENT: label required' },
  };
  const html = renderConnection(withAction, who());
  assert.match(html, /Last action:/);
  assert.match(html, /gateway\.key_issue/);
  assert.match(html, /INVALID_ARGUMENT: label required/);
  assert.doesNotMatch(renderConnection(createState({ scopes: ['gateway:read'] }), who()), /Last action:/);
});

test('key and oauth rows use the middle-dot separator, never the mojibake codepoint', () => {
  const state = {
    ...createState({ scopes: ['gateway:read', 'gateway:write', 'system:manage'] }),
    connection: {
      keys: [{ key_id: 'gk-1', label: 'deploy', status: 'active' }],
      issuedSecret: null,
    },
    oauth: { clients: [{ client_id: 'oc-1', name: 'app', redirect_uri: 'https://example.com/cb' }], issuedSecret: null, pendingCode: null },
  };
  const html = renderConnection(state, who());
  assert.ok(!html.includes('\u7E5A'), 'no mojibake separator survives');
  assert.match(html, /gk-1<\/code> · active/);
  assert.match(html, /oc-1<\/code> · https:\/\/example\.com\/cb/);
});

test('hostile values in the connection console stay escaped', () => {
  const state = {
    ...createState({ scopes: ['gateway:read', 'gateway:write', 'system:manage'] }),
    connection: { keys: [{ key_id: '<img src=x onerror=alert(1)>' }], issuedSecret: null },
    oauth: { clients: [{ client_id: 'oc-1', name: '<script>alert(1)</script>', redirect_uri: 'https://example.com/<b>cb' }], issuedSecret: null, pendingCode: null },
  };
  const html = renderConnection(state, who());
  assert.doesNotMatch(html, /<script>alert/);
  assert.doesNotMatch(html, /<img src=x/);
  assert.match(html, /&lt;script&gt;/);
});

test('chat needs memory:read; a turn result renders its parts', () => {
  assert.doesNotMatch(renderChat(createState({ scopes: [] })), /data-form="chat-turn"/);
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    sessions: [{ session_id: 's-1', state: 'active', turn_count: 1, updated_at: 't' }],
    chat: {
      lastTurn: {
        response: 'the answer',
        tool_calls: [{ name: 'memory.search' }],
        injected_memories: ['mem-1'],
        warnings: ['budget'],
      },
      lastError: null,
      busy: false,
    },
  };
  const html = renderChat(state);
  assert.match(html, /the answer/);
  assert.match(html, /memory\.search/);
  assert.match(html, /mem-1/);
  assert.match(html, /budget/);
});

test('an honest chat error renders its code and a model hint', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    chat: { lastTurn: null, lastError: { code: 'MODEL_UNAVAILABLE', message: 'no model' }, busy: false },
  };
  assert.match(renderChat(state), /MODEL_UNAVAILABLE/);
});

test('the consent form follows memory:read; the pending code renders', () => {
  assert.doesNotMatch(renderOauth(createState({ scopes: [] })), /data-form="oauth-consent"/);
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    oauth: { clients: [], issuedSecret: null, pendingCode: { clientId: 'oc-1', challenge: 'c', verifier: 'v', code: 'code-1' } },
  };
  const html = renderOauth(state);
  assert.match(html, /data-form="oauth-consent"/);
  assert.match(html, /code-1/);
});

test('the token exchange and verify forms follow their scopes', () => {
  assert.doesNotMatch(renderOauth(createState({ scopes: ['memory:read'] })), /data-form="oauth-token"/);
  assert.match(renderOauth(createState({ scopes: ['system:read'] })), /data-form="oauth-token"/);
  assert.doesNotMatch(renderOauth(createState({ scopes: ['system:read'] })), /data-form="oauth-verify"/);
  assert.match(renderOauth(createState({ scopes: ['gateway:read'] })), /data-form="oauth-verify"/);
});

test('a one-time oauth secret renders with a forget button', () => {
  const state = {
    ...createState({ scopes: ['system:manage'] }),
    oauth: { clients: [], issuedSecret: { kind: 'client', id: 'oc-1', secret: 'cs-live-1' }, pendingCode: null },
  };
  const html = renderOauth(state);
  assert.match(html, /cs-live-1/);
  assert.match(html, /data-action="forget-oauth-secret"/);
});

test('a session detail gets a share link button', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    view: 'sessions',
    selectedSession: { session_id: 's-1', state: 'active', turn_count: 1, updated_at: 't', turns: [] },
  };
  assert.match(renderStudio(state, { who: who(), health: null }), /data-action="share-session"/);
});
