// P4 (T4.1 / T4.2 / T4.3): the gateway-resources console, driven headlessly
// through the studio's own event wiring. The upstream / profile / key CRUD
// envelopes, the armed two-step delete and revoke (an un-armed click sends
// nothing), the one-time key secret, the idempotency keys, and the typed +
// armed data purge (0 requests unless armed and the full string is typed).
// Renderer gates: the console is offered only with gateway:read; the write
// surface only with gateway:write ??gateway:read; the purge zone only with
// gateway:admin.
import assert from 'node:assert/strict';
import test from 'node:test';

import { start } from '../src/app.js';
import { renderGatewayResources } from '../src/render.js';
import {
  createState,
  rememberGatewayResourceSecret,
} from '../src/state.js';

const TENANT = 'acme';
const WHO = {
  tenantId: TENANT,
  projectId: 'prod',
  principalId: 'sam',
  baseUrl: 'https://gateway.example.com',
};
const SCOPES = ['gateway:read', 'gateway:write', 'gateway:admin', 'system:read'];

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
 * A fetch that answers the boot reads (including the four gateway reads) and
 * the gateway-resource write operations. `overrides` maps operation id ->
 * response factory (for error cases).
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
        case 'gateway.overview':
          return {
            caller_permissions: ['gateway:read', 'gateway:write', 'gateway:admin'],
            deployment_warnings: [],
          };
        case 'gateway.upstream_list':
          return {
            upstreams: [
              {
                identifier: 'up-1',
                base_url: 'https://up1.example.com',
                has_api_key: true,
                status: 'active',
                model_aliases: ['m1'],
                capability_tags: ['c1'],
                last_check: '2026-01-01T00:00:00Z',
                last_outcome: 'ok',
              },
              {
                identifier: 'up-2',
                base_url: 'https://up2.example.com',
                has_api_key: false,
                status: 'disabled',
                model_aliases: [],
                capability_tags: [],
              },
            ],
          };
        case 'gateway.profile_list':
          return {
            profiles: [
              {
                identifier: 'prof-1',
                capability_tags: ['c1'],
                primary_upstream: 'up-1',
                fallback_chain: ['up-2'],
                token_budget: 1000,
                timeout_seconds: 30,
                updated_at: '2026-01-01T00:00:00Z',
              },
            ],
          };
        case 'gateway.key_list':
          return {
            keys: [
              { key_id: 'gk-1', label: 'deploy', status: 'active', prefix: 'gw' },
              { key_id: 'gk-2', label: 'ci', status: 'revoked', prefix: 'gw' },
            ],
          };
        case 'gateway.upstream_create':
          return { created: true, upstream: { identifier: 'up-new', base_url: 'https://up-new.example.com', has_api_key: false, status: 'active' } };
        case 'gateway.upstream_update':
          return { upstream: { identifier: 'up-1', base_url: 'https://up1.example.com', has_api_key: true, model_aliases: ['m1'] } };
        case 'gateway.upstream_test':
          return { outcome: 'ok' };
        case 'gateway.upstream_delete':
          return { deleted: true };
        case 'gateway.profile_upsert':
          return { profile: { identifier: 'prof-new', capability_tags: ['c1'], primary_upstream: 'up-1', fallback_chain: [], token_budget: 500, timeout_seconds: 20 } };
        case 'gateway.profile_delete':
          return { deleted: true };
        case 'gateway.key_issue':
          return { key_id: 'gk-new', secret: 'gw-secret-once', status: 'active', label: 'deploy', prefix: 'gw' };
        case 'gateway.key_revoke':
          return { revoked: true };
        case 'gateway.data_purge':
          return { purged_records: 3 };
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
    UKMA_STUDIO: { ...WHO, scopes },
    fetch: assetFetch(calls, overrides),
    FormData: FormDataShim,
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

/**
 * Let the (non-awaited) submit/click handler's `client.call` finish. One
 * macrotask can be too early for the fetch's synchronous `calls.push` to
 * have run, so settle a few ticks before asserting.
 */
const settle = async () => {
  for (let i = 0; i < 4; i += 1) {
    await new Promise((resolve) => {
      setTimeout(resolve, 0);
    });
  }
};

function seededGatewayState(scopes, patch = {}) {
  const state = {
    ...createState({ scopes }),
    gatewayResources: {
      overview: { caller_permissions: ['gateway:read', 'gateway:write'], deployment_warnings: [] },
      upstreams: [
        { identifier: 'up-1', base_url: 'https://up1.example.com', has_api_key: true, status: 'active', model_aliases: ['m1'], capability_tags: ['c1'], last_check: 't0', last_outcome: 'ok' },
      ],
      profiles: [
        { identifier: 'prof-1', capability_tags: ['c1'], primary_upstream: 'up-1', fallback_chain: [], token_budget: 1000, timeout_seconds: 30, updated_at: 't0' },
      ],
      keys: [{ key_id: 'gk-1', label: 'deploy', status: 'active', prefix: 'gw' }],
      upstreamDeleteArmed: null,
      profileDeleteArmed: null,
      keyRevokeArmed: null,
      purgeArmed: null,
      issuedSecret: null,
      ...patch,
    },
  };
  return state;
}

// ---- renderer gates ----

test('the gateway resources console is offered only with gateway:read', () => {
  const offered = renderGatewayResources(seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin']), WHO);
  assert.match(offered, /Gateway resources/);
  assert.doesNotMatch(offered, /not offered/);
  const denied = renderGatewayResources(seededGatewayState(['memory:read']), WHO);
  assert.match(denied, /Gateway resources/);
  assert.match(denied, /Reading gateway resources needs <code>gateway:read<\/code>/);
  assert.doesNotMatch(denied, /data-form="gateway-upstream-create"/);
});

test('the upstream / profile / key write surface needs gateway:write ??gateway:read', () => {
  const readOnly = renderGatewayResources(seededGatewayState(['gateway:read']), WHO);
  assert.doesNotMatch(readOnly, /data-form="gateway-upstream-create"/);
  assert.doesNotMatch(readOnly, /data-form="gateway-profile-upsert"/);
  assert.doesNotMatch(readOnly, /data-form="gateway-resource-key-issue"/);
  assert.doesNotMatch(readOnly, /data-action="delete-gateway-upstream"/);

  const write = renderGatewayResources(seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin']), WHO);
  assert.match(write, /data-form="gateway-upstream-create"/);
  assert.match(write, /data-form="gateway-profile-upsert"/);
  assert.match(write, /data-form="gateway-resource-key-issue"/);
  assert.match(write, /data-action="delete-gateway-upstream"/);
});

test('the data purge zone is offered only with gateway:admin', () => {
  const withoutAdmin = renderGatewayResources(seededGatewayState(['gateway:read', 'gateway:write']), WHO);
  assert.doesNotMatch(withoutAdmin, /data-action="arm-gateway-purge"/);
  const admin = renderGatewayResources(seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin']), WHO);
  assert.match(admin, /data-action="arm-gateway-purge"/);
  assert.match(admin, /data-form="gateway-purge"/);
});

test('an armed upstream delete renders the two-step confirm; the probe outcome renders', () => {
  const armed = seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin'], {
    upstreamDeleteArmed: { id: 'up-1', until: Date.now() + 30_000 },
  });
  assert.match(renderGatewayResources(armed, WHO), /confirm delete/);
  const tested = seededGatewayState(['gateway:read'], {
    upstreamTest: { identifier: 'up-1', outcome: 'failed' },
  });
  assert.match(renderGatewayResources(tested, WHO), /probe up-1: failed/);
});

test('a one-time gateway key secret renders with a forget button (INV-18)', () => {
  const state = seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin']);
  const withSecret = rememberGatewayResourceSecret(state, { key_id: 'gk-1', secret: 'gw-secret-once' });
  const html = renderGatewayResources(withSecret, WHO);
  assert.match(html, /gw-secret-once/);
  assert.match(html, /shown <strong>once<\/strong>/);
  assert.match(html, /data-action="forget-gateway-resource-secret"/);
});

test('hostile values in the gateway resources console stay escaped', () => {
  const state = seededGatewayState(['gateway:read', 'gateway:write', 'gateway:admin'], {
    upstreams: [{ identifier: '<img src=x onerror=alert(1)>', base_url: 'https://<b>up</b>', has_api_key: false, status: 'active', model_aliases: [], capability_tags: [], last_check: 't0', last_outcome: 'ok' }],
  });
  const html = renderGatewayResources(state, WHO);
  assert.doesNotMatch(html, /<img src=x/);
  assert.doesNotMatch(html, /<b>up/);
  assert.match(html, /&lt;img src=x/);
});

// ---- DOM behaviour ----

test('the gateway resources boot issues its reads', async () => {
  const calls = [];
  await bootStudio(SCOPES, calls);
  // `gateway.upstream_list` and `gateway.profile_list` are unique to
  // loadGatewayResources (the connection console also reads key_list, so that
  // count is >= 1 rather than exactly 1).
  assert.equal(count(calls, 'gateway.overview'), 1);
  assert.equal(count(calls, 'gateway.upstream_list'), 1);
  assert.equal(count(calls, 'gateway.profile_list'), 1);
  assert.ok(count(calls, 'gateway.key_list') >= 1);
});

test('upstream create sends once with the form payload', async () => {
  const calls = [];
  const { submit } = await bootStudio(SCOPES, calls);
  submit('gateway-upstream-create', { identifier: 'up-new', base_url: 'https://up-new.example.com', api_key: '', model_aliases: 'm1, m2', capability_tags: 'c1' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_create'), 1);
  const sent = calls.find((call) => call.operation === 'gateway.upstream_create');
  assert.deepEqual(sent.input.model_aliases, ['m1', 'm2']);
  assert.deepEqual(sent.input.capability_tags, ['c1']);
});

test('upstream create sends nothing without gateway:write', async () => {
  const calls = [];
  const { submit } = await bootStudio(['gateway:read'], calls);
  submit('gateway-upstream-create', { identifier: 'up-new', base_url: 'https://up-new.example.com' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_create'), 0);
});

test('upstream update sends once with an idempotency key', async () => {
  const calls = [];
  const { submit } = await bootStudio(SCOPES, calls);
  submit('gateway-upstream-update', { identifier: 'up-1', model_aliases: 'm9', capability_tags: '' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_update'), 1);
  const sent = calls.find((call) => call.operation === 'gateway.upstream_update');
  assert.match(sent.context?.idempotency_key, /^studio-admin-upstream-up-1$/);
});

test('upstream probe sends once', async () => {
  const calls = [];
  const { click } = await bootStudio(SCOPES, calls);
  click('test-gateway-upstream', { id: 'up-1' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_test'), 1);
});

test('upstream delete is armed: the first click sends nothing, the second sends once', async () => {
  const calls = [];
  const { click } = await bootStudio(SCOPES, calls);
  click('delete-gateway-upstream', { id: 'up-1' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_delete'), 0, 'an un-armed click sends nothing');
  click('delete-gateway-upstream', { id: 'up-1' });
  await settle();
  assert.equal(count(calls, 'gateway.upstream_delete'), 1, 'the second click sends once');
});

test('profile upsert sends once', async () => {
  const calls = [];
  const { submit } = await bootStudio(SCOPES, calls);
  submit('gateway-profile-upsert', { identifier: 'prof-new', primary_upstream: 'up-1', capability_tags: 'c1', fallback_chain: 'up-2', token_budget: '500', timeout_seconds: '20' });
  await settle();
  assert.equal(count(calls, 'gateway.profile_upsert'), 1);
  const sent = calls.find((call) => call.operation === 'gateway.profile_upsert');
  assert.deepEqual(sent.input.fallback_chain, ['up-2']);
  assert.equal(sent.input.token_budget, 500);
});

test('profile delete is armed: the first click sends nothing, the second sends once', async () => {
  const calls = [];
  const { click } = await bootStudio(SCOPES, calls);
  click('delete-gateway-profile', { id: 'prof-1' });
  await settle();
  assert.equal(count(calls, 'gateway.profile_delete'), 0);
  click('delete-gateway-profile', { id: 'prof-1' });
  await settle();
  assert.equal(count(calls, 'gateway.profile_delete'), 1);
});

test('key issue sends once and renders the one-time secret', async () => {
  const calls = [];
  const { submit, studio } = await bootStudio(SCOPES, calls);
  submit('gateway-resource-key-issue', { label: 'deploy' });
  await settle();
  assert.equal(count(calls, 'gateway.key_issue'), 1);
  assert.equal(studio.state.gatewayResources.issuedSecret?.secret, 'gw-secret-once');
});

test('key revoke is armed: the first click sends nothing, the second sends once', async () => {
  const calls = [];
  const { click } = await bootStudio(SCOPES, calls);
  click('revoke-gateway-resource-key', { id: 'gk-1' });
  await settle();
  assert.equal(count(calls, 'gateway.key_revoke'), 0);
  click('revoke-gateway-resource-key', { id: 'gk-1' });
  await settle();
  assert.equal(count(calls, 'gateway.key_revoke'), 1);
});

test('the purge sends nothing when not armed', async () => {
  const calls = [];
  const { submit } = await bootStudio(SCOPES, calls);
  submit('gateway-purge', { key_id: 'gk-1', confirm: `PURGE ${TENANT}` });
  await settle();
  assert.equal(count(calls, 'gateway.data_purge'), 0);
});

test('the purge sends nothing when armed but the confirmation is mistyped', async () => {
  const calls = [];
  const { submit, click } = await bootStudio(SCOPES, calls);
  click('arm-gateway-purge');
  await settle();
  submit('gateway-purge', { key_id: 'gk-1', confirm: 'PURGE wrong-tenant' });
  await settle();
  assert.equal(count(calls, 'gateway.data_purge'), 0);
});

test('the purge sends once with an idempotency key when armed and the full string is typed', async () => {
  const calls = [];
  const { submit, click } = await bootStudio(SCOPES, calls);
  click('arm-gateway-purge');
  await settle();
  submit('gateway-purge', { key_id: 'gk-1', confirm: `PURGE ${TENANT}` });
  await settle();
  assert.equal(count(calls, 'gateway.data_purge'), 1);
  const sent = calls.find((call) => call.operation === 'gateway.data_purge');
  assert.match(sent.context?.idempotency_key, /^studio-admin-purge-gk-1-t\d+$/);
});

test('the purge is refused without gateway:admin (arm is a no-op, submit sends nothing)', async () => {
  const calls = [];
  const { submit, click } = await bootStudio(['gateway:read', 'gateway:write'], calls);
  click('arm-gateway-purge');
  await settle();
  submit('gateway-purge', { key_id: 'gk-1', confirm: `PURGE ${TENANT}` });
  await settle();
  assert.equal(count(calls, 'gateway.data_purge'), 0);
});
