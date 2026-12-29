// T0.9: the memory-asset console, driven headlessly through the studio's
// own event wiring — the envelopes it sends (wrapped inputs, expected_etag
// in the context, idempotency keys), the armed two-step confirm (an
// un-armed click sends nothing), the conflict UI on ETAG_MISMATCH, and a
// refused tombstone (DELETION_BLOCKED) shown as-is without a retry.
import assert from 'node:assert/strict';
import test from 'node:test';

import { start } from '../src/app.js';
import {
  renderPrivacyConsole,
  renderProceduresConsole,
  renderConsolidationConsole,
  renderRequirementsConsole,
  renderRulesConsole,
  renderTemplatesConsole,
  renderSnapshotsConsole,
} from '../src/render.js';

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
          return {
            items: [{ session_id: 's-1', state: 'active', turn_count: 3, updated_at: 't0', etag: 'e1' }],
            next_cursor: null,
          };
        case 'memory.session_get':
          return {
            session_id: 's-1',
            state: 'active',
            turn_count: 3,
            archived_through: null,
            archives: [],
            created_at: 't0',
            updated_at: 't0',
            etag: 'e1',
            turns: [],
          };
        case 'memory.session_append':
          return { session_id: 's-1', index: 3, etag: 'e2', appended: true };
        case 'memory.session_commit':
          return { session_id: 's-1', archive_uri: 'ukma://a-1', archived_through: 3, job_id: null, etag: 'e2' };
        case 'memory.session_delete':
          return { session_id: 's-1', tombstoned_at: 't1', deletion_ledger_ref: 'ledger-1' };
        case 'memory.list':
          return {
            items: [
              {
                // The wire MemoryRef is { id, kind, revision }; the etag
                // travels as `version` (mirrored into reference.revision).
                reference: { id: 'mem-1', kind: 'episodic', revision: 'e1' },
                kind: 'episodic',
                summary: 'deploy key rotates on fridays',
                version: 'e1',
                trust: 0.5,
              },
            ],
            next_cursor: null,
            total: 1,
          };
        case 'memory.retrieve':
          return {
            reference: { id: 'mem-1', kind: 'episodic', revision: 'e1' },
            kind: 'episodic',
            summary: 'deploy key rotates on fridays',
            content: 'rotate it with the console',
            state: 'active',
            version: 'e1',
            key_facts: [],
          };
        case 'memory.store_episode':
        case 'memory.propose_fact':
        case 'memory.validity_set':
        case 'memory.code_link':
        case 'memory.code_unlink':
        case 'memory.forget':
        case 'skill.create':
        case 'memory.skill_register':
        case 'document.reindex':
        case 'document.set_tags':
        case 'document.batch_set_tags':
        case 'document.set_attrs':
        case 'memory.skill_validate':
        case 'memory.skill_audit':
        case 'memory.skill_find':
          return {};
        case 'document.list_doc_sources':
          return { items: [{ document_id: 'd1', source_uri: 'https://example.com/a.md', media_type: 'text/markdown', block_count: 2, revision: 'v1' }], next_cursor: null };
        case 'document.ingest':
          return { job_id: 'job-1', kind: 'ingest', stage: 'queued' };
        case 'document.get_ingest_job':
          return { job_id: 'job-1', kind: 'ingest', stage: 'done', canonical_committed: true };
        case 'document.search':
          return { items: [{ document_id: 'd1', block_id: 'b1', kind: 'text', snippet: 'hit', span: [0, 3], score: 0.9 }], next_cursor: null };
        case 'document.remove_source':
          return { document_id: 'd1', removed_blocks: 2, deleted: true };
        case 'memory.list_working_blocks':
          return {
            items: [
              {
                reference: { id: 'w-1', kind: 'working', etag: 'e1', revision: 'e1' },
                kind: 'working',
                summary: 'task state: mid-deploy',
                token_count: 12,
              },
            ],
            next_cursor: null,
          };
        case 'memory.put_working_block':
          return { id: 'w-2', kind: 'working', revision: 'e2' };
        case 'memory.remove_working_block':
          return { id: 'w-1', kind: 'working', revision: 'e1', tombstoned: true, memory: { id: 'w-1' } };
        case 'memory.evaluate_eviction':
          return {
            candidates: [{ id: 'w-1', kind: 'working' }],
            protected: [],
            model_profile: 'deterministic',
            deterministic_fallback: false,
            overflow_safe_failure: false,
            policy_version: '1',
            decision_reason: 'within budget',
            policy_id: 'deterministic-v1',
          };
        case 'memory.privacy_get':
          return {
            key: 'card-1',
            category: 'card',
            value: '4242-4242',
            fields: ['number'],
            version: 3,
          };
        case 'memory.privacy_scan':
          return {
            detections: [
              { category: 'email', offset: 4, length: 6 },
              { category: 'card', offset: 14, length: 15 },
            ],
            count: 2,
          };
        case 'memory.privacy_upsert':
          return {
            key: 'phone-1',
            category: 'phone',
            placeholder: '[[phone]]',
            version: 1,
            catalog_version: 'v1',
          };
        case 'memory.privacy_activate':
          return { enabled: true, catalog_version: 'v1', entries: 3 };
        case 'memory.rule_search':
          return {
            mode: 'hybrid',
            hits: [
              { rule_id: 'r-1', version: 1, score: 0.9, matched_conditions: [{ field: 'kind', op: '==', value: 'doc' }] },
              { rule_id: 'r-2', version: 2, score: 0.8, matched_conditions: [] },
            ],
          };
        case 'memory.rule_compile':
          return {
            rule_id: 'r-1',
            name: 'deploy-rotates',
            version: 1,
            expression: 'kind == "doc"',
            clauses: [{ field: 'kind', op: '==', value: 'doc' }],
            action: 'flag',
          };
        case 'memory.recall_policy_set':
          return { mode: 'relevance', version: 3 };
        case 'memory.register_procedure_candidate':
          return {
            reference: { id: 'p-1', kind: 'procedural', revision: 'e1' },
            state: 'candidate',
            success_rate: 0.7,
            run_count: 3,
            permissions: ['memory:read'],
            evidence: [
              { evidence_id: 'ev-1', source_ref: 'ref-1', confidence: 0.8, source_group: 'g1' },
            ],
          };
        case 'memory.review_procedure':
          return {
            reference: { id: 'p-1', kind: 'procedural', revision: 'e2' },
            state: 'active',
            success_rate: 0.9,
            run_count: 5,
            permissions: [],
            evidence: [],
          };
        case 'memory.record_procedure_outcome':
          return { resource_id: 'p-1', etag: 'e3', changed: true, events: [] };
        case 'memory.consolidate':
          return { job_id: 'job-1', kind: 'consolidation', stage: 'queued' };
        case 'memory.get_consolidation_job':
          return {
            job_id: 'job-1',
            kind: 'consolidation',
            stage: 'running',
            canonical_committed: false,
            diagnostics: [],
          };
        case 'memory.get_budget':
          return {
            model_context: 200,
            available: 100,
            agent_budget: 80,
            wm: 50,
            core: 30,
            ring: 10,
            used: 20,
          };
        case 'memory.begin_reconsolidation':
          return {
            fact: { id: 'f-1', kind: 'semantic', revision: 'e1' },
            window_id: 'w-1',
            expires_at: '2025-01-01T00:00:00Z',
            state: 'open',
          };
        case 'memory.commit_reconsolidation':
          return { resource_id: 'f-1', etag: 'e2', changed: true, events: [] };
        case 'document.list_requirements':
          return {
            items: [
              { id: 'c-1', text: 'must do X', normative_strength: 'must', confidence: 80, verification: 'unverified', status: 'candidate', revision: 'r1', etag: 'e1', extracted_from: ['s-1'] },
              { id: 'c-2', text: 'should do Y', normative_strength: 'should', confidence: 60, verification: 'unverified', status: 'candidate', revision: 'r2', etag: 'e2', extracted_from: [] },
            ],
            next_cursor: 'cur-1',
          };
        case 'document.extract_requirements':
          return {
            items: [
              { id: 'c-3', text: 'may do Z', normative_strength: 'may', confidence: 40, verification: 'unverified', status: 'candidate', revision: 'r3', etag: 'e3', extracted_from: ['s-2'] },
            ],
            next_cursor: null,
          };
        case 'document.review_requirement':
          return {
            requirement: { id: 'c-1', text: 'must do X', normative_strength: 'must', confidence: 80, verification: 'verified', status: 'approved', revision: 'r1', etag: 'e2', extracted_from: ['s-1'] },
            receipt: { resource_id: 'c-1', etag: 'e2', changed: true, events: [] },
          };
        case 'system.template_list':
          return {
            templates: [
              { kind: 'working', default: { default_trust: 50, ttl_hours: 24, consolidate: false }, effective: { default_trust: 50, ttl_hours: 24, consolidate: false }, source: 'default' },
              { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 70, ttl_hours: null, consolidate: true }, source: 'default' },
            ],
          };
        case 'system.template_get':
          return { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 75, ttl_hours: null, consolidate: true }, source: 'override' };
        case 'system.template_publish':
          return { account_id: 'acct-1', kind: 'working', source: 'override' };
        case 'system.template_delete':
          return { account_id: 'acct-1', kind: 'working', source: 'default' };
        case 'system.snapshot_log':
          return {
            entries: [
              { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
              { id: 'snap-1', created_at: 't1', parent_id: null, entity_count: 5, ignore_rules_version: 0, restored_from: null },
            ],
            total: 2,
            has_more: false,
          };
        case 'system.snapshot_versions':
          return {
            uri: 'a/x',
            entries: [{ manifest_id: 'snap-2', created_at: 't2', revision_id: 'rev-2', present: true }],
            total: 1,
            has_more: false,
          };
        case 'system.snapshot_show':
          return {
            manifest: { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
            uri_status: { uri: 'a/x', in_manifest: true, pinned_revision: 'rev-2', pinned_present: true, current_live: true, current_revision: 'rev-2' },
          };
        case 'system.snapshot_diff':
          return { added: ['a/new'], changed: ['a/changed'], removed: ['a/gone'] };
        case 'system.snapshot_diff_paths':
          return { entries: [{ uri: 'a/changed', kind: 'changed' }], offset: 0, limit: 50, total: 1, has_more: false };
        case 'system.snapshot_commit':
          return { manifest: { id: 'snap-3', created_at: 't3', parent_id: 'snap-2', entity_count: 12, ignore_rules_version: 1, restored_from: null }, created: true, applied: 2 };
        case 'system.snapshot_restore':
          return {
            outcome: {
              rolled_back: ['rev-3'],
              reapplied: ['rev-2'],
              tombstoned: ['a/gone'],
              manifest: { id: 'snap-1' },
              no_op: false,
            },
          };
        case 'system.snapshot_ignore_rules':
          return { patterns: ['a/*'], version: 2, bumped: true };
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
    // The asset forms live on the Memory assets page; boot onto it.
    UKMA_STUDIO: { ...IDENTITY, scopes, view: 'memory-assets' },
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

test('selecting_a_memory_passes_the_row_revision_to_retrieve', async () => {
  const calls = [];
  const { studio, click } = await bootStudio(IDENTITY.scopes, calls);
  await click('select', { id: 'mem-1' });
  const call = calls.find((entry) => entry.operation === 'memory.retrieve');
  assert.deepEqual(call.input.memory, {
    id: 'mem-1',
    kind: 'episodic',
    revision: 'e1',
  });
  studio.destroy();
});

test('code_symbol_query_supplies_all_schema_required_fields', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['code:read'], calls);
  await submit('code-find-symbols', {
    name: 'renderNav',
    repositoryId: 'default',
    revision: '@cwd',
    kind: '',
  });
  const call = calls.find((entry) => entry.operation === 'code.find_symbols');
  assert.deepEqual(call.input, {
    query: 'renderNav',
    repository_id: 'default',
    revision: '@cwd',
    kinds: [],
    page: { limit: 20 },
    language: null,
    path_glob: null,
  });
  studio.destroy();
});

test('namespace_mutations_carry_idempotency_and_expected_etag_in_context', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(NS_SCOPES, calls);
  const base = 'ukma://acme/prod/memory/e2e';
  const expectedEtag = 'etag-1';
  const writes = [
    ['ns-write', { uri: base, content_ref: 'artifact:e2e', expected_etag: expectedEtag }, 'namespace.write'],
    ['ns-edit', { uri: base, old_string: 'old', new_string: 'new', expected_etag: expectedEtag }, 'namespace.edit'],
    ['ns-mkdir', { uri: `${base}-dir`, expected_etag: expectedEtag }, 'namespace.mkdir'],
    ['ns-attrs', { uri: base, attrs: 'owner=e2e', expected_etag: expectedEtag }, 'namespace.set_attrs'],
    ['ns-move', { source: base, target: `${base}-moved`, expected_etag: expectedEtag }, 'namespace.move'],
    ['ns-copy', { source: base, target: `${base}-copy`, expected_etag: expectedEtag }, 'namespace.copy'],
    ['ns-remove', { uri: base, confirm_uri: base, expected_etag: expectedEtag }, 'namespace.remove'],
  ];
  for (const [form, values, operation] of writes) await submit(form, values);
  for (const [, , operation] of writes) {
    const call = calls.find((entry) => entry.operation === operation);
    assert.ok(call?.context.idempotency_key, `${operation} has an idempotency key`);
    assert.equal(call.context.expected_etag, expectedEtag, `${operation} carries its CAS token`);
  }
  studio.destroy();
});

test('identity_key_revoke_is_idempotency_keyed', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('key-revoke', { key_id: 'key-e2e' });
  const call = calls.find((entry) => entry.operation === 'system.key_revoke');
  assert.ok(call?.context.idempotency_key);
  studio.destroy();
});

test('oauth_mutations_are_idempotency_keyed', async () => {
  const calls = [];
  const scopes = ['memory:read', 'system:manage', 'system:read'];
  const { studio, submit } = await bootStudio(scopes, calls);
  const redirectUri = 'https://e2e.example.test/callback';
  await submit('oauth-client-register', { name: 'E2E client', redirect_uri: redirectUri });
  await submit('oauth-consent', { client_id: 'client-e2e', redirect_uri: redirectUri });
  await submit('oauth-token', {
    client_id: 'client-e2e',
    code: 'code-e2e',
    verifier: 'verifier-e2e',
    redirect_uri: redirectUri,
  });
  for (const operation of ['oauth.client_register', 'oauth.authorize', 'oauth.token']) {
    const call = calls.find((entry) => entry.operation === operation);
    assert.ok(call?.context.idempotency_key, `${operation} has an idempotency key`);
  }
  studio.destroy();
});

test('forgetting_the_one_time_oauth_secret_clears_the_disclosure', async () => {
  const calls = [];
  const scopes = ['memory:read', 'system:manage', 'system:read'];
  const { studio, submit, click } = await bootStudio(scopes, calls, {
    'oauth.token': {
      status: 'ok',
      data: { access_token: 'tok-e2e', principal_id: 'p-e2e', scopes: ['memory:read'] },
    },
  });
  await submit('oauth-token', {
    client_id: 'client-e2e',
    code: 'code-e2e',
    verifier: 'verifier-e2e',
    redirect_uri: 'https://e2e.example.test/callback',
  });
  assert.ok(
    studio.state.oauth?.issuedSecret,
    'the token exchange records a one-time secret for disclosure',
  );
  assert.equal(studio.state.oauth.issuedSecret.secret, 'tok-e2e');

  // Regression: the click wrapper was named `forgetOauthSecret`, the same
  // identifier as the imported state transition, so the inner call resolved
  // to the wrapper itself and recursed until it threw — leaving the
  // disclosure on screen (the live E2E read `forgotten: false`).
  await click('forget-oauth-secret');
  assert.equal(studio.state.oauth.issuedSecret, null, 'the disclosure is cleared');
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
  assert.equal(call.input.input.session_id, 'studio', 'an empty session id defaults to the stable studio boot session');
  // `outcome` is required on the wire, so an unspecified outcome travels as
  // the neutral `success` default rather than being omitted.
  assert.equal(call.input.input.outcome, 'success', 'an empty outcome maps to the neutral success default');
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

// ---- T1.4: the documents / skills console, driven headlessly ----

const DOC_SCOPES = ['memory:read', 'document:read', 'document:index'];
const DOC_ADMIN = ['memory:read', 'document:read', 'document:index', 'document:index_admin'];
const SKILL_SCOPES = ['memory:read', 'skill:write', 'memory:procedure_write'];
const NS_SCOPES = ['memory:read', 'namespace:read', 'namespace:write'];

test('a_document_principal_boots_the_existing_set_plus_the_doc_list_only', async () => {
  const calls = [];
  const { studio } = await bootStudio(DOC_SCOPES, calls);
  const ops = calls.map((call) => call.operation).sort();
  assert.deepEqual(ops, [
    'document.list_doc_sources',
    'document.watch_list',
    'memory.list',
    'memory.session_list',
    'memory.skill_list',
    'system.metrics',
  ]);
  studio.destroy();
});

test('the_document_ingest_envelope_is_flat_asynchronous_and_keyed', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-ingest', {
    url: 'https://example.com/a.md',
    sourceRef: '',
    mediaType: 'text/markdown',
    parserProfile: 'md',
    revision: '',
    languageHint: '',
    schedule: '',
  });
  const call = calls.find((entry) => entry.operation === 'document.ingest');
  assert.ok(call, 'the ingest is sent');
  assert.equal(call.input.asynchronous, true, 'a synchronous contract is refused by design');
  assert.equal(call.input.include_images, false, 'no OCR in this build (ADR-048)');
  assert.equal(call.input.source.content_hash, 'sha256:placeholder');
  assert.ok(!('input' in call.input), 'the document wire is flat, not wrapped');
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-document-ingest-'));
  assert.equal(studio.state.assets.docIngestJob?.jobId, 'job-1', 'the job handle is tracked');
  assert.equal(studio.state.assets.docLastAction?.op, 'document.ingest');
  studio.destroy();
});

test('a_document_ingest_with_a_schedule_chains_a_contained_watch', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-ingest', {
    url: 'https://example.com/a.md',
    sourceRef: '',
    mediaType: 'text/markdown',
    parserProfile: 'md',
    revision: '',
    languageHint: '',
    schedule: '600',
  });
  const watch = calls.find((entry) => entry.operation === 'document.watch');
  assert.ok(watch, 'the schedule chains a document watch');
  assert.equal(watch.input.schedule_seconds, 600);
  studio.destroy();
});

test('the_ingest_job_check_is_manual_and_updates_the_stage', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-ingest', {
    url: 'https://example.com/a.md',
    sourceRef: '',
    mediaType: 'text/markdown',
    parserProfile: 'md',
    revision: '',
    languageHint: '',
    schedule: '',
  });
  assert.equal(count(calls, 'document.get_ingest_job'), 0, 'no polling: the job is not re-read on its own');
  await click('doc-ingest-job', { id: 'job-1' });
  assert.equal(count(calls, 'document.get_ingest_job'), 1, 'one manual check');
  assert.equal(studio.state.assets.docIngestJob?.stage, 'done');
  assert.equal(studio.state.assets.docIngestJob?.canonicalCommitted, true);
  studio.destroy();
});

test('an_unarmed_remove_submit_sends_nothing_and_arms', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_ADMIN, calls);
  await submit('doc-remove', { documentId: 'd1', confirmId: '' });
  assert.equal(count(calls, 'document.remove_source'), 0, 'the first click must not send a request');
  assert.equal(studio.state.assets.docRemoveArmed?.id, 'd1', 'the first click arms');

  await submit('doc-remove', { documentId: 'd1', confirmId: 'wrong' });
  assert.equal(count(calls, 'document.remove_source'), 0, 'a mistyped id must not send');
  assert.match(studio.state.error.message, /type the document id/);

  await submit('doc-remove', { documentId: 'd1', confirmId: 'd1' });
  assert.equal(count(calls, 'document.remove_source'), 1, 'the typed-id confirm sends once');
  assert.equal(studio.state.assets.docRemoveArmed, null, 'the arm is consumed');
  const call = calls.find((entry) => entry.operation === 'document.remove_source');
  assert.deepEqual(call.input, { document_id: 'd1' });
  assert.equal(call.context.idempotency_key, 'studio-admin-document-remove_source-d1');
  studio.destroy();
});

test('a_principal_without_document_index_admin_cannot_remove', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-remove', { documentId: 'd1', confirmId: 'd1' });
  assert.equal(count(calls, 'document.remove_source'), 0);
  assert.match(studio.state.error.message, /document:index_admin/);
  assert.equal(studio.state.assets.docRemoveArmed, null, 'the arm is never set without the scope');
  studio.destroy();
});

test('the_namespace_edit_submit_sends_the_expected_etag_cas', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(NS_SCOPES, calls);
  await submit('ns-edit', {
    uri: 'ukma://acme/prod/memory/entity-1',
    old_string: 'old',
    new_string: 'new',
    expected_etag: 'e1',
  });
  assert.equal(count(calls, 'namespace.edit'), 1, 'the edit sends once');
  const call = calls.find((entry) => entry.operation === 'namespace.edit');
  assert.equal(call.input.expected_etag, 'e1', 'the etag CAS travels in the input');
  assert.equal(call.input.resource.entity_id, 'entity-1');
  studio.destroy();
});

test('an_unarmed_namespace_remove_sends_nothing_until_the_uri_is_retyped', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(NS_SCOPES, calls);
  await submit('ns-remove', { uri: 'ukma://acme/prod/memory/entity-1', confirm_uri: 'wrong' });
  assert.equal(count(calls, 'namespace.remove'), 0, 'a mistyped URI must not send');
  assert.match(studio.state.error.message, /type the full uri/i);

  await submit('ns-remove', {
    uri: 'ukma://acme/prod/memory/entity-1',
    confirm_uri: 'ukma://acme/prod/memory/entity-1',
  });
  assert.equal(count(calls, 'namespace.remove'), 1, 'the typed-URI confirm sends once');
  const call = calls.find((entry) => entry.operation === 'namespace.remove');
  assert.equal(call.input.resource.entity_id, 'entity-1');
  studio.destroy();
});

test('the_search_envelope_embeds_the_caller_scope', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-search', { query: 'key rotation', documentRefs: 'ref-1', languages: '' });
  const call = calls.find((entry) => entry.operation === 'document.search');
  assert.ok(call, 'the search is sent');
  assert.equal(call.input.tenant_id, 'acme', 'the scope travels inside the input');
  assert.equal(call.input.project_id, 'prod');
  assert.ok(!call.context.idempotency_key, 'a read carries no idempotency key');
  assert.equal(studio.state.assets.docSearch?.items?.length, 1);
  studio.destroy();
});

test('an_invalid_doc_form_sends_nothing', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(DOC_SCOPES, calls);
  await submit('doc-ingest', {
    url: '',
    sourceRef: '',
    mediaType: 'text/markdown',
    parserProfile: 'md',
    revision: '',
    languageHint: '',
    schedule: '',
  });
  assert.equal(count(calls, 'document.ingest'), 0);
  assert.match(studio.state.error.message, /exactly one of url \/ source_ref/);
  studio.destroy();
});

test('the_direct_skill_create_is_flat_and_keyed', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(SKILL_SCOPES, calls);
  await submit('skill-create', { skillId: 'sk-1', name: 's', source: '', content: '# S' });
  const call = calls.find((entry) => entry.operation === 'skill.create');
  assert.ok(call, 'the direct create is sent');
  assert.deepEqual(call.input, { skill_id: 'sk-1', name: 's', content: '# S' });
  assert.ok(!('input' in call.input), 'the skill wire is flat, not wrapped');
  assert.equal(call.context.idempotency_key, 'studio-admin-skill-create-sk-1');
  studio.destroy();
});

test('the_pipeline_register_is_a_different_operation_with_its_own_key', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(SKILL_SCOPES, calls);
  await submit('skill-register', { name: 's', description: 'd', requires: '', body: '# S' });
  const call = calls.find((entry) => entry.operation === 'memory.skill_register');
  assert.ok(call, 'the register goes through the procedure pipeline op');
  assert.deepEqual(call.input, { name: 's', description: 'd', body: '# S' });
  assert.equal(call.context.idempotency_key, 'studio-admin-memory-skill_register-s');
  assert.equal(count(calls, 'skill.create'), 0, 'the two surfaces never mix');
  studio.destroy();
});

test('a_principal_without_skill_write_cannot_create_but_can_register', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read', 'memory:procedure_write'], calls);
  await submit('skill-create', { skillId: 'sk-1', name: 's', source: '', content: '# S' });
  assert.equal(count(calls, 'skill.create'), 0);
  assert.match(studio.state.error.message, /skill:write/);
  await submit('skill-register', { name: 's', description: 'd', requires: '', body: '# S' });
  assert.equal(count(calls, 'memory.skill_register'), 1);
  studio.destroy();
});

test('the_skill_find_result_is_stored_and_note_counts_it', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(SKILL_SCOPES, calls, {
    'memory.skill_find': {
      status: 'ok',
      data: { mode: 'lexical', hits: [{ name: 's1', version: 1 }] },
    },
  });
  await submit('skill-find', { query: 's', maxResults: '' });
  const call = calls.find((entry) => entry.operation === 'memory.skill_find');
  assert.deepEqual(call.input, { query: 's' });
  assert.equal(studio.state.assets.skillFind?.length, 1);
  assert.match(studio.state.assets.skillLastAction?.message, /1 hit\(s\)/);
  studio.destroy();
});

test('a_direct_skill_can_be_listed_found_and_read_after_create', async () => {
  const calls = [];
  const directSkill = {
    skill_id: 'sk-direct',
    name: 'E2E direct skill',
    source: 'test',
    source_kind: 'data',
    content: '# E2E direct skill',
  };
  const { studio, submit, click } = await bootStudio([...SKILL_SCOPES, 'skill:read'], calls, {
    'skill.list': () => ({
      status: 'ok',
      data: calls.some((entry) => entry.operation === 'skill.create') ? [directSkill] : [],
    }),
    'memory.skill_find': { status: 'ok', data: { mode: 'lexical', hits: [] } },
    'skill.read': { status: 'ok', data: directSkill },
  });

  await submit('skill-create', {
    skillId: directSkill.skill_id,
    name: directSkill.name,
    source: directSkill.source,
    content: directSkill.content,
  });
  assert.equal(studio.state.directSkills[0]?.skill_id, directSkill.skill_id);

  await submit('skill-find', { query: 'E2E direct', maxResults: '' });
  assert.equal(studio.state.assets.skillFind?.length, 0, 'MemoryDomain results stay separate');
  assert.equal(studio.state.assets.skillFindDirect?.[0]?.skill_id, directSkill.skill_id);

  await click('select-direct-skill', { id: directSkill.skill_id });
  assert.equal(studio.state.selectedDirectSkill?.content, directSkill.content);
  assert.equal(count(calls, 'skill.list'), 2, 'the direct store reloads after create');
  assert.equal(count(calls, 'skill.read'), 1);
  studio.destroy();
});

// ---- T2.1: the sessions console ----

const SESSION_WRITE = ['memory:read', 'memory:write'];
const SESSION_ALL = ['memory:read', 'memory:write', 'memory:session_manage'];

test('a_write_principal_cannot_delete_a_session', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(SESSION_WRITE, calls);
  await click('select-session', { id: 's-1' });
  assert.ok(studio.state.selectedSession, 'a session is selected before the test');
  await submit('session-delete', { reason: 'gone', confirmId: 's-1' });
  assert.equal(count(calls, 'memory.session_delete'), 0, 'no request without memory:session_manage');
  assert.match(studio.state.error.message, /session_manage/);
  studio.destroy();
});

test('the_session_append_envelope_is_flat_and_keyed', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(SESSION_ALL, calls);
  await click('select-session', { id: 's-1' });
  await submit('session-append', { role: 'user', content: 'hi' });
  const call = calls.find((entry) => entry.operation === 'memory.session_append');
  assert.deepEqual(call.input, { session_id: 's-1', role: 'user', text: 'hi', index: null });
  assert.equal(call.context.idempotency_key, 'studio-admin-memory-session_append-s-1');
  assert.equal(studio.state.selectedSession.turn_count, 4, 'the count bumped');
  assert.equal(studio.state.assets.sessionLastAction.op, 'memory.session_append');
  studio.destroy();
});

test('an_invalid_append_role_sends_nothing', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(SESSION_ALL, calls);
  await click('select-session', { id: 's-1' });
  await submit('session-append', { role: 'operator', content: 'hi' });
  assert.equal(count(calls, 'memory.session_append'), 0);
  assert.match(studio.state.error.message, /role/);
  studio.destroy();
});

test('the_session_commit_envelope_maps_retain_and_extract', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(SESSION_ALL, calls);
  await click('select-session', { id: 's-1' });
  await submit('session-commit', { retainRecentTurns: '4', extract: 'on' });
  const call = calls.find((entry) => entry.operation === 'memory.session_commit');
  assert.deepEqual(call.input, { session_id: 's-1', retain_recent_turns: 4, extract: true });
  assert.equal(call.context.idempotency_key, 'studio-admin-memory-session_commit-s-1');
  assert.equal(studio.state.selectedSession.archived_through, 3);
  assert.deepEqual(studio.state.selectedSession.archives, ['ukma://a-1']);
  studio.destroy();
});

test('an_unarmed_session_delete_sends_nothing_and_arms', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(SESSION_ALL, calls);
  await click('select-session', { id: 's-1' });
  await submit('session-delete', { reason: 'gone' });
  assert.equal(count(calls, 'memory.session_delete'), 0, 'the first click must not send a request');
  assert.equal(studio.state.assets.sessionDeleteArmed?.id, 's-1', 'the first click arms');

  await submit('session-delete', { reason: 'gone', confirmId: 'other' });
  assert.equal(count(calls, 'memory.session_delete'), 0, 'a mismatched confirm sends nothing');
  assert.match(studio.state.error.message, /type the session id/);

  await submit('session-delete', { reason: 'gone', confirmId: 's-1' });
  assert.equal(count(calls, 'memory.session_delete'), 1, 'the matching confirm sends once');
  const call = calls.find((entry) => entry.operation === 'memory.session_delete');
  assert.deepEqual(call.input, { session_id: 's-1', reason: 'gone' });
  assert.equal(call.context.idempotency_key, 'studio-admin-memory-session_delete-s-1');
  assert.equal(studio.state.assets.sessionDeleteArmed, null, 'the arm is consumed');
  assert.equal(studio.state.selectedSession.state, 'deleted');
  assert.equal(studio.state.selectedSession.deletion_ledger_ref, 'ledger-1');
  studio.destroy();
});

test('a_reader_cannot_append_to_a_session', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(['memory:read'], calls);
  await click('select-session', { id: 's-1' });
  await submit('session-append', { role: 'user', content: 'hi' });
  assert.equal(count(calls, 'memory.session_append'), 0);
  assert.match(studio.state.error.message, /memory:write/);
  studio.destroy();
});

// ---- T2.2: the working blocks console ----

const WORKING_WRITE = ['memory:read', 'memory:write'];
const WORKING_MANAGE = ['memory:read', 'memory:manage'];

test('the_working_list_envelope_scopes_session_and_agent', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(WORKING_WRITE, calls);
  await submit('working-list', { sessionId: 's-1', agentId: 'agent-main' });
  const call = calls.find((entry) => entry.operation === 'memory.list_working_blocks');
  assert.deepEqual(call.input, {
    session_id: 's-1',
    agent_id: 'agent-main',
    page: { cursor: null, limit: 50 },
  });
  assert.equal(studio.state.assets.workingBlocks.items.length, 1);
  assert.equal(studio.state.assets.workingBlocks.items[0].reference.id, 'w-1');
  studio.destroy();
});

test('an_invalid_working_put_sends_nothing', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(WORKING_WRITE, calls);
  // missing block content
  await submit('working-put', {
    sessionId: 's-1',
    agentId: 'agent-main',
    blockType: 'task_state',
    language: 'en',
    priority: '0.5',
  });
  assert.equal(count(calls, 'memory.put_working_block'), 0, 'no request for an incomplete form');
  studio.destroy();
});

test('the_working_put_envelope_is_wrapped_and_keyed', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(WORKING_WRITE, calls);
  await submit('working-put', {
    sessionId: 's-1',
    agentId: 'agent-main',
    blockType: 'task_state',
    content: 'mid-deploy',
    language: 'en',
    priority: '0.5',
  });
  const call = calls.find((entry) => entry.operation === 'memory.put_working_block');
  assert.deepEqual(call.input, {
    input: {
      session_id: 's-1',
      agent_id: 'agent-main',
      block_type: 'task_state',
      content: 'mid-deploy',
      language: 'en',
      priority: 0.5,
      protected: false,
      expires_after_turns: null,
    },
    automatic: false,
  });
  assert.equal(
    call.context.idempotency_key,
    'studio-admin-memory-put_working_block-s-1/agent-main',
  );
  assert.equal(studio.state.assets.workingLastAction.op, 'memory.put_working_block');
  studio.destroy();
});

test('a_reader_cannot_write_a_working_block', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('working-put', {
    sessionId: 's-1',
    agentId: 'agent-main',
    blockType: 'task_state',
    content: 'x',
    language: 'en',
    priority: '0.5',
  });
  assert.equal(count(calls, 'memory.put_working_block'), 0);
  assert.match(studio.state.error.message, /memory:write/);
  studio.destroy();
});

test('an_unarmed_working_remove_sends_nothing_and_arms', async () => {
  const calls = [];
  const { studio, submit, click } = await bootStudio(WORKING_WRITE, calls);
  await submit('working-list', { sessionId: 's-1', agentId: 'agent-main' });
  await click('select-working', { id: 'w-1' });
  assert.ok(studio.state.selectedWorkingBlock, 'a block is selected before the test');
  await submit('working-remove', {});
  assert.equal(count(calls, 'memory.remove_working_block'), 0, 'the first click must not send a request');
  assert.equal(studio.state.assets.workingRemoveArmed?.id, 'w-1', 'the first click arms');

  await submit('working-remove', { confirmId: 'other' });
  assert.equal(count(calls, 'memory.remove_working_block'), 0, 'a mismatched confirm sends nothing');
  assert.match(studio.state.error.message, /type the block id/);

  await submit('working-remove', { confirmId: 'w-1' });
  assert.equal(count(calls, 'memory.remove_working_block'), 1, 'the matching confirm sends once');
  const call = calls.find((entry) => entry.operation === 'memory.remove_working_block');
  assert.deepEqual(call.input, {
    block: { id: 'w-1', kind: 'working', revision: 'e1' },
    expected_etag: 'e1',
  });
  assert.equal(studio.state.assets.workingRemoveArmed, null, 'the arm is consumed');
  assert.equal(studio.state.selectedWorkingBlock, null, 'the selection is cleared');
  assert.equal(studio.state.assets.workingBlocks.items.length, 0, 'the block left the list');
  studio.destroy();
});

test('the_eviction_envelope_is_keyed_and_stores_the_plan', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(WORKING_MANAGE, calls);
  await submit('working-evict', {
    sessionId: 's-1',
    agentId: 'agent-main',
    requiredTokens: '128',
    dryRun: 'on',
  });
  const call = calls.find((entry) => entry.operation === 'memory.evaluate_eviction');
  assert.deepEqual(call.input, {
    agent_id: 'agent-main',
    session_id: 's-1',
    policy_id: 'deterministic-v1',
    dry_run: true,
    required_tokens: 128,
  });
  assert.equal(
    call.context.idempotency_key,
    'studio-admin-memory-evaluate_eviction-s-1/agent-main',
  );
  assert.equal(studio.state.assets.workingEviction.decision_reason, 'within budget');
  studio.destroy();
});

test('a_write_principal_cannot_plan_an_eviction', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(WORKING_WRITE, calls);
  await submit('working-evict', {
    sessionId: 's-1',
    agentId: 'agent-main',
    requiredTokens: '128',
  });
  assert.equal(count(calls, 'memory.evaluate_eviction'), 0);
  assert.match(studio.state.error.message, /memory:manage/);
  studio.destroy();
});

// ---- T2.3: the privacy rules console ----

test('the_privacy_get_envelope_is_raw_input_and_stores_the_entry', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('privacy-get', { key: 'card-1', raw: 'on' });
  const call = calls.find((entry) => entry.operation === 'memory.privacy_get');
  assert.deepEqual(call.input, { key: 'card-1', raw: true });
  assert.equal(studio.state.assets.privacyEntry.key, 'card-1');
  assert.equal(studio.state.assets.privacyEntry.version, 3);
  studio.destroy();
});

test('an_invalid_privacy_upsert_sends_nothing', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  // missing field
  await submit('privacy-upsert', { category: 'phone', value: '12345' });
  assert.equal(count(calls, 'memory.privacy_upsert'), 0, 'no request for an incomplete form');
  studio.destroy();
});

test('a_write_only_principal_can_upsert_a_privacy_value', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('privacy-upsert', { category: 'phone', field: 'phone', value: '12345' });
  const call = calls.find((entry) => entry.operation === 'memory.privacy_upsert');
  assert.deepEqual(call.input, { category: 'phone', field: 'phone', value: '12345' });
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-memory-privacy_upsert'));
  assert.equal(studio.state.assets.privacyUpsert.key, 'phone-1');
  studio.destroy();
});

test('a_reader_cannot_upsert_a_privacy_value', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('privacy-upsert', { category: 'phone', field: 'phone', value: '12345' });
  assert.equal(count(calls, 'memory.privacy_upsert'), 0);
  assert.match(studio.state.error.message, /memory:write/);
  studio.destroy();
});

test('the_privacy_scan_envelope_reports_detections_and_count', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('privacy-scan', { text: 'my email is a@b.co and my card 4242-4242' });
  const call = calls.find((entry) => entry.operation === 'memory.privacy_scan');
  assert.deepEqual(call.input, { text: 'my email is a@b.co and my card 4242-4242' });
  assert.equal(studio.state.assets.privacyScanCount, 2);
  assert.equal(studio.state.assets.privacyScan.length, 2);
  studio.destroy();
});

test('the_privacy_activate_envelope_wraps_the_toggle', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('privacy-activate', { enabled: 'on' });
  const call = calls.find((entry) => entry.operation === 'memory.privacy_activate');
  assert.deepEqual(call.input, { enabled: true });
  assert.ok(call.context.idempotency_key?.startsWith('studio-admin-memory-privacy_activate'));
  assert.equal(studio.state.assets.privacyState.enabled, true);
  studio.destroy();
});

test('a_write_only_principal_can_toggle_privacy_masking', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('privacy-activate', { enabled: 'on' });
  assert.equal(count(calls, 'memory.privacy_activate'), 1, 'a write-only principal may toggle masking');
  studio.destroy();
});

test('the_privacy_console_renders_no_delete_control_i4', async () => {
  const calls = [];
  const { studio } = await bootStudio(IDENTITY.scopes, calls);
  const section = renderPrivacyConsole(studio.state);
  assert.ok(!section.includes('privacy-remove'), 'the registry has no delete; no delete form is rendered');
  assert.ok(!/<button[^>]*>\s*(Delete|Remove)/i.test(section), 'no delete/remove button is rendered');
  assert.ok(!/data-form="privacy-remove"/.test(section), 'no delete action is offered');
  studio.destroy();
});

test('a_reader_sees_only_the_read_zone_in_the_privacy_console', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderPrivacyConsole(studio.state);
  assert.ok(section.includes('data-form="privacy-get"'), 'the read zone is offered');
  assert.ok(!section.includes('data-form="privacy-upsert"'), 'the write zone is withheld from a reader');
  assert.ok(!section.includes('data-form="privacy-activate"'), 'the write zone is withheld from a reader');
  studio.destroy();
});

// ---- T2.4: the rules & recall policy console ----

test('the_rule_search_envelope_is_a_nested_query_and_stores_hits', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('rule-search', { text: 'rotate', max_results: '20', threshold: '0.8' });
  const call = calls.find((entry) => entry.operation === 'memory.rule_search');
  assert.deepEqual(call.input, { query: { text: 'rotate' }, max_results: 20, threshold: 0.8 });
  assert.equal(studio.state.assets.ruleSearch.mode, 'hybrid');
  assert.equal(studio.state.assets.ruleSearch.hits.length, 2);
  studio.destroy();
});

test('an_all_blank_rule_search_sends_nothing', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('rule-search', {});
  assert.equal(count(calls, 'memory.rule_search'), 0, 'no request for an empty query');
  assert.match(studio.state.error.message, /at least one query field/);
  studio.destroy();
});

test('a_manage_only_principal_can_compile_a_rule', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:manage'], calls);
  await submit('rule-compile', {
    name: 'deploy-rotates',
    expression: 'kind == "doc"',
    action: 'flag',
  });
  const call = calls.find((entry) => entry.operation === 'memory.rule_compile');
  assert.deepEqual(call.input, {
    name: 'deploy-rotates',
    expression: 'kind == "doc"',
    action: 'flag',
  });
  assert.ok(
    call.context.idempotency_key?.startsWith('studio-admin-memory-rule_compile'),
  );
  assert.equal(studio.state.assets.ruleCompiled.rule_id, 'r-1');
  studio.destroy();
});

test('a_reader_cannot_compile_a_rule', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('rule-compile', { name: 'r', expression: 'e', action: 'a' });
  assert.equal(count(calls, 'memory.rule_compile'), 0);
  assert.match(studio.state.error.message, /memory:manage/);
  studio.destroy();
});

test('a_manage_only_principal_can_set_the_recall_policy', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:manage'], calls);
  await submit('recall-policy-set', { mode: 'relevance', fallback_allowed: 'on' });
  const call = calls.find((entry) => entry.operation === 'memory.recall_policy_set');
  assert.deepEqual(call.input, { mode: 'relevance', fallback_allowed: true });
  assert.ok(
    call.context.idempotency_key?.startsWith(
      'studio-admin-memory-recall_policy_set',
    ),
  );
  assert.equal(studio.state.assets.recallPolicy.version, 3);
  studio.destroy();
});

test('a_recall_policy_without_fallback_omits_the_field', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:manage'], calls);
  await submit('recall-policy-set', { mode: 'exact_identity' });
  const call = calls.find((entry) => entry.operation === 'memory.recall_policy_set');
  assert.deepEqual(
    call.input,
    { mode: 'exact_identity' },
    'fallback_allowed is absent (defaults to false)',
  );
  assert.equal(
    call.context.expected_etag,
    undefined,
    'a blank observed-etag field sends no expected_etag (the registry declares the op concurrency: not_applicable — the guard is optional)',
  );
  studio.destroy();
});

test('a_recall_policy_with_an_observed_etag_sends_it_in_the_context', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:manage'], calls);
  await submit('recall-policy-set', { mode: 'relevance', etag: 'recall-policy-v3' });
  const call = calls.find((entry) => entry.operation === 'memory.recall_policy_set');
  assert.equal(call.context.expected_etag, 'recall-policy-v3');
  assert.deepEqual(
    call.input,
    { mode: 'relevance' },
    'the etag rides in the context, never in the wire input struct',
  );
  studio.destroy();
});

test('the_rules_console_renders_no_delete_control_i4', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read', 'memory:manage'], calls);
  const section = renderRulesConsole(studio.state);
  assert.ok(
    !section.includes('rule-remove'),
    'the registry has no delete; no delete form is rendered',
  );
  assert.ok(!/data-form="rule-remove"/.test(section), 'no delete action is offered');
  assert.ok(
    !/<button[^>]*>\s*(Delete|Remove)\b/i.test(section),
    'no delete/remove button is rendered',
  );
  studio.destroy();
});

test('a_reader_sees_only_the_search_zone_in_the_rules_console', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderRulesConsole(studio.state);
  assert.ok(section.includes('data-form="rule-search"'), 'the search zone is offered');
  assert.ok(
    !section.includes('data-form="rule-compile"'),
    'the write zone is withheld from a reader',
  );
  assert.ok(
    !section.includes('data-form="recall-policy-set"'),
    'the write zone is withheld from a reader',
  );
  studio.destroy();
});

test('a_manage_only_principal_sees_only_the_write_zone_in_the_rules_console', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:manage'], calls);
  const section = renderRulesConsole(studio.state);
  assert.ok(section.includes('data-form="rule-compile"'), 'the write zone is offered');
  assert.ok(
    section.includes('data-form="recall-policy-set"'),
    'the write zone is offered',
  );
  assert.ok(
    !section.includes('data-form="rule-search"'),
    'search is withheld from a manage-only principal (it needs read)',
  );
  studio.destroy();
});

// ---- T2.5: procedures console (DOM) ----

test('a_write_only_principal_registers_a_candidate', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:procedure_write'], calls);
  await submit('procedure-register', {
    name: 'r2',
    language: 'zh-TW',
    steps: 'step one\nstep two',
    preconditions: '',
    permissions: 'memory:read',
    source_episodes: 'mem:default:default:1',
    evidence_id: 'ev-1',
    evidence_source_ref: 'ref-1',
    evidence_confidence: '0.8',
    evidence_source_group: 'g1',
  });
  const call = calls.find((entry) => entry.operation === 'memory.register_procedure_candidate');
  assert.ok(call, 'the register goes through the procedure pipeline op');
  assert.deepEqual(call.input, {
    draft: {
      name: 'r2',
      preconditions: [],
      steps: ['step one', 'step two'],
      evidence: [
        { evidence_id: 'ev-1', source_ref: 'ref-1', confidence: 0.8, source_group: 'g1' },
      ],
      permissions: ['memory:read'],
      source_episodes: [{ id: 'mem:default:default:1', kind: 'episodic', revision: '1' }],
      language: 'zh-TW',
    },
  });
  assert.match(
    call.context.idempotency_key,
    /^studio-admin-memory-register_procedure_candidate-r2$/,
  );
  assert.equal(studio.state.assets.procedureRegistered.state, 'candidate');
  studio.destroy();
});

test('a_write_only_principal_records_a_run', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:procedure_write'], calls);
  await submit('procedure-outcome', { procedure_id: 'p-1', success: 'on', etag: 'e2' });
  const call = calls.find((entry) => entry.operation === 'memory.record_procedure_outcome');
  assert.ok(call, 'the record-run goes through the procedure pipeline op');
  assert.deepEqual(call.input, {
    procedure: { id: 'p-1', kind: 'procedural', revision: 'e2' },
    success: true,
    evidence: [],
    expected_etag: 'e2',
  });
  assert.match(call.context.idempotency_key, /record_procedure_outcome-p-1\/ok$/);
  assert.equal(studio.state.assets.procedureOutcome.changed, true);
  studio.destroy();
});

test('a_write_only_principal_cannot_review', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:procedure_write'], calls);
  await submit('procedure-review', { procedure_id: 'p-1', decision: 'activate', etag: 'e1' });
  assert.equal(count(calls, 'memory.review_procedure'), 0);
  assert.match(studio.state.error.message, /memory:procedure_review/);
  studio.destroy();
});

test('a_review_only_principal_reviews_a_candidate', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:procedure_review'], calls);
  await submit('procedure-review', {
    procedure_id: 'p-1',
    decision: 'activate',
    evidence_ids: 'ev-1, ev-2',
    etag: 'e1',
  });
  const call = calls.find((entry) => entry.operation === 'memory.review_procedure');
  assert.ok(call, 'the review goes through the procedure pipeline op');
  assert.deepEqual(call.input, {
    procedure: { id: 'p-1', kind: 'procedural', revision: 'e1' },
    decision: 'activate',
    evidence_ids: ['ev-1', 'ev-2'],
    expected_etag: 'e1',
  });
  assert.equal(studio.state.assets.procedureReviewed.state, 'active');
  studio.destroy();
});

test('a_review_only_principal_cannot_register_or_record', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:procedure_review'], calls);
  await submit('procedure-register', {
    name: 'r',
    language: 'en',
    steps: 's',
    evidence_id: 'e',
    evidence_source_ref: 'r',
    evidence_confidence: '0.5',
  });
  await submit('procedure-outcome', { procedure_id: 'p-1', success: 'on', etag: 'e1' });
  assert.equal(count(calls, 'memory.register_procedure_candidate'), 0);
  assert.equal(count(calls, 'memory.record_procedure_outcome'), 0);
  assert.match(studio.state.error.message, /memory:procedure_write/);
  studio.destroy();
});

test('the_procedures_console_renders_no_delete_control_i4', async () => {
  const calls = [];
  const { studio } = await bootStudio(
    ['memory:procedure_write', 'memory:procedure_review'],
    calls,
  );
  const section = renderProceduresConsole(studio.state);
  assert.ok(
    !section.includes('procedure-remove'),
    'the registry has no delete; no delete form is rendered',
  );
  assert.ok(!/data-form="procedure-remove"/.test(section), 'no delete action is offered');
  assert.ok(
    !/<button[^>]*>\s*(Delete|Remove)\b/i.test(section),
    'no delete/remove button is rendered',
  );
  studio.destroy();
});

test('a_write_only_principal_sees_register_and_outcome_but_not_review', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:procedure_write'], calls);
  const section = renderProceduresConsole(studio.state);
  assert.ok(section.includes('data-form="procedure-register"'), 'the register zone is offered');
  assert.ok(section.includes('data-form="procedure-outcome"'), 'the record-run zone is offered');
  assert.ok(
    !section.includes('data-form="procedure-review"'),
    'the review zone is withheld from a write-only principal',
  );
  studio.destroy();
});

test('a_review_only_principal_sees_only_the_review_zone', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:procedure_review'], calls);
  const section = renderProceduresConsole(studio.state);
  assert.ok(section.includes('data-form="procedure-review"'), 'the review zone is offered');
  assert.ok(!section.includes('data-form="procedure-register"'), 'the register zone is withheld');
  assert.ok(!section.includes('data-form="procedure-outcome"'), 'the record-run zone is withheld');
  studio.destroy();
});

test('a_reader_sees_no_procedure_zone_and_the_scope_badges', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderProceduresConsole(studio.state);
  assert.ok(!section.includes('data-form="procedure-register"'), 'no register zone for a reader');
  assert.ok(!section.includes('data-form="procedure-review"'), 'no review zone for a reader');
  assert.ok(!section.includes('data-form="procedure-outcome"'), 'no record-run zone for a reader');
  assert.ok(section.includes('memory:procedure_write'), 'the write scope badge is shown');
  assert.ok(section.includes('memory:procedure_review'), 'the review scope badge is shown');
  studio.destroy();
});

// ---- T2.6: consolidation / budget / reconsolidation console (DOM) ----

test('a_consolidate_principal_triggers_a_job', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:consolidate'], calls);
  await submit('consolidate', { episode_ids: 'e1, e2', policy_id: 'policy:default' });
  const call = calls.find((entry) => entry.operation === 'memory.consolidate');
  assert.ok(call, 'the trigger goes through the consolidate op');
  assert.deepEqual(call.input, {
    episode_refs: [
      { id: 'e1', kind: 'episodic', revision: '' },
      { id: 'e2', kind: 'episodic', revision: '' },
    ],
    policy_id: 'policy:default',
    asynchronous: true,
  });
  assert.match(call.context.idempotency_key, /^studio-admin-memory-consolidate-e1\+e2$/);
  assert.equal(studio.state.assets.consolidationTrigger.job_id, 'job-1');
  studio.destroy();
});

test('a_reader_checks_a_consolidation_job', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('get-consolidation-job', { job_id: 'job-1' });
  const call = calls.find((entry) => entry.operation === 'memory.get_consolidation_job');
  assert.ok(call, 'the check goes through the read op');
  assert.deepEqual(call.input, { job_id: 'job-1' });
  assert.equal(studio.state.assets.consolidationJob.stage, 'running');
  studio.destroy();
});

test('a_reader_reads_the_budget', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('get-budget', { agent_id: 'agent-1', session_id: 'session-1' });
  const call = calls.find((entry) => entry.operation === 'memory.get_budget');
  assert.ok(call, 'the read goes through the budget op');
  assert.deepEqual(call.input, { agent_id: 'agent-1', session_id: 'session-1' });
  assert.equal(studio.state.assets.budget.available, 100);
  studio.destroy();
});

test('a_write_principal_opens_a_window', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('begin-reconsolidation', { fact_id: 'f-1', etag: 'e1', window_hours: '6' });
  const call = calls.find((entry) => entry.operation === 'memory.begin_reconsolidation');
  assert.ok(call, 'the open goes through the RevisionCas op');
  assert.deepEqual(call.input, {
    fact: { id: 'f-1', kind: 'semantic', revision: 'e1' },
    expected_etag: 'e1',
    window_hours: 6,
  });
  assert.equal(studio.state.assets.reconsolidationWindow.state, 'open');
  studio.destroy();
});

test('a_write_principal_commits_a_window', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('commit-reconsolidation', {
    window_id: 'w-1',
    etag: 'e2',
    summary: 'updated',
    content: '',
  });
  const call = calls.find((entry) => entry.operation === 'memory.commit_reconsolidation');
  assert.ok(call, 'the commit goes through the RevisionCas op');
  assert.deepEqual(call.input, {
    window_id: 'w-1',
    patch: { summary: 'updated' },
    evidence: [],
    expected_etag: 'e2',
  });
  assert.equal(studio.state.assets.reconsolidationReceipt.changed, true);
  studio.destroy();
});

test('an_empty_commit_patch_is_rejected_before_any_call', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:write'], calls);
  await submit('commit-reconsolidation', { window_id: 'w-1', etag: 'e2' });
  assert.equal(
    count(calls, 'memory.commit_reconsolidation'),
    0,
    'no request is sent for an empty patch',
  );
  assert.match(studio.state.error.message, /patch field/i);
  studio.destroy();
});

test('a_reader_cannot_trigger_a_consolidation', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('consolidate', { episode_ids: 'e1', policy_id: 'policy:default' });
  assert.equal(count(calls, 'memory.consolidate'), 0);
  assert.match(studio.state.error.message, /memory:consolidate/);
  studio.destroy();
});

test('a_reader_cannot_open_or_commit_a_window', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('begin-reconsolidation', { fact_id: 'f-1', etag: 'e1' });
  assert.equal(count(calls, 'memory.begin_reconsolidation'), 0);
  assert.match(studio.state.error.message, /memory:write/);
  studio.destroy();
});

test('a_consolidate_principal_sees_only_the_trigger_zone', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:consolidate'], calls);
  const section = renderConsolidationConsole(studio.state);
  assert.ok(section.includes('data-form="consolidate"'), 'the trigger zone is offered');
  assert.ok(
    !section.includes('data-form="get-consolidation-job"'),
    'the job-check zone is withheld (no read)',
  );
  assert.ok(!section.includes('data-form="get-budget"'), 'the budget zone is withheld (no read)');
  assert.ok(
    !section.includes('data-form="begin-reconsolidation"'),
    'the window zones are withheld (no write)',
  );
  studio.destroy();
});

test('a_reader_sees_the_read_zones_and_the_scope_badges', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderConsolidationConsole(studio.state);
  assert.ok(section.includes('data-form="get-consolidation-job"'), 'the job-check zone is offered');
  assert.ok(section.includes('data-form="get-budget"'), 'the budget zone is offered');
  assert.ok(!section.includes('data-form="consolidate"'), 'no trigger zone for a reader');
  assert.ok(!section.includes('data-form="begin-reconsolidation"'), 'no window zone for a reader');
  assert.ok(section.includes('memory:consolidate'), 'the consolidate scope badge is shown');
  assert.ok(section.includes('memory:write'), 'the write scope badge is shown');
  studio.destroy();
});

// ---- T2.7: requirements console (DOM) ----

test('a_reader_lists_a_documents_requirements', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:read'], calls);
  await submit('requirements-list', { document_id: 'doc-1', statuses: 'candidate,approved' });
  const call = calls.find((entry) => entry.operation === 'document.list_requirements');
  assert.ok(call, 'the list goes through the read op');
  assert.deepEqual(call.input, {
    document_id: 'doc-1',
    page: { limit: 50 },
    statuses: ['candidate', 'approved'],
  });
  assert.equal(studio.state.assets.requirements.items.length, 2);
  assert.equal(studio.state.assets.requirements.cursor, 'cur-1');
  assert.equal(studio.state.assets.requirements.selectedRequirementId, 'c-1');
  studio.destroy();
});

test('an_analyze_principal_extracts_candidates', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:analyze'], calls);
  await submit('requirements-extract', { document_id: 'doc-1', extractor_profile: 'normative-keyword/1' });
  const call = calls.find((entry) => entry.operation === 'document.extract_requirements');
  assert.ok(call, 'the extract goes through the analyze op');
  assert.deepEqual(call.input, {
    document_id: 'doc-1',
    extractor_profile: 'normative-keyword/1',
    page: { limit: 50 },
  });
  assert.equal(studio.state.assets.requirements.items[0].id, 'c-3');
  studio.destroy();
});

test('a_review_principal_reviews_a_candidate', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:review'], calls);
  await submit('requirement-review', {
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: 'supported by the source',
    evidence_ids: 'ev-1, ev-2',
    etag: 'e1',
  });
  const call = calls.find((entry) => entry.operation === 'document.review_requirement');
  assert.ok(call, 'the review goes through the RevisionCas op');
  assert.deepEqual(call.input, {
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: 'supported by the source',
    evidence_ids: ['ev-1', 'ev-2'],
    expected_etag: 'e1',
  });
  assert.match(call.context.idempotency_key, /^studio-admin-document-review_requirement-c-1$/);
  assert.equal(studio.state.assets.requirements.reviewReceipt.etag, 'e2');
  assert.equal(studio.state.assets.requirements.items[0].status, 'approved');
  studio.destroy();
});

test('an_extract_call_omits_empty_section_refs_and_uses_the_fixed_profile', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:analyze'], calls);
  await submit('requirements-extract', { document_id: 'doc-1' });
  const call = calls.find((entry) => entry.operation === 'document.extract_requirements');
  assert.ok(call, 'the extract goes through the analyze op');
  assert.equal(call.input.section_refs, undefined, 'empty section refs are omitted');
  assert.equal(call.input.extractor_profile, 'normative-keyword/1', 'the fixed profile is sent when the form default is empty');
  studio.destroy();
});

test('a_reader_cannot_review_a_requirement', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:read'], calls);
  await submit('requirement-review', {
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: 'supported',
    evidence_ids: 'ev-1',
    etag: 'e1',
  });
  assert.equal(count(calls, 'document.review_requirement'), 0);
  assert.match(studio.state.error.message, /document:review/);
  studio.destroy();
});

test('an_analyze_principal_cannot_review_a_requirement', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['document:analyze'], calls);
  await submit('requirement-review', {
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: 'supported',
    evidence_ids: 'ev-1',
    etag: 'e1',
  });
  assert.equal(count(calls, 'document.review_requirement'), 0);
  assert.match(studio.state.error.message, /document:review/);
  studio.destroy();
});

test('an_analyze_principal_sees_only_the_extract_zone', async () => {
  const calls = [];
  const { studio } = await bootStudio(['document:analyze'], calls);
  const section = renderRequirementsConsole(studio.state);
  assert.ok(section.includes('data-form="requirements-extract"'), 'the extract zone is offered');
  assert.ok(!section.includes('data-form="requirements-list"'), 'the list zone is withheld (no read)');
  assert.ok(!section.includes('data-form="requirement-review"'), 'the review zone is withheld (no review)');
  studio.destroy();
});

test('a_review_principal_sees_the_review_zone_and_the_scope_badges', async () => {
  const calls = [];
  const { studio } = await bootStudio(['document:review'], calls);
  const section = renderRequirementsConsole(studio.state);
  assert.ok(section.includes('data-form="requirement-review"'), 'the review zone is offered');
  assert.ok(!section.includes('data-form="requirements-list"'), 'the list zone is withheld (no read)');
  assert.ok(!section.includes('data-form="requirements-extract"'), 'the extract zone is withheld (no analyze)');
  assert.ok(section.includes('document:read'), 'the read scope badge is shown');
  assert.ok(section.includes('document:analyze'), 'the analyze scope badge is shown');
  studio.destroy();
});

// ---- T3.1: templates console (DOM) ----

test('a_key_admin_lists_a_tenants_templates', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-list', { account_id: 'acct-1' });
  const call = calls.find((entry) => entry.operation === 'system.template_list');
  assert.ok(call, 'the list goes through the read op');
  assert.deepEqual(call.input, { account_id: 'acct-1' });
  assert.equal(studio.state.assets.templates.items.length, 2);
  assert.equal(studio.state.assets.templates.selectedTemplateId, 'working');
  studio.destroy();
});

test('a_key_admin_reads_a_kinds_template', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-get', { account_id: 'acct-1', kind: 'semantic' });
  const call = calls.find((entry) => entry.operation === 'system.template_get');
  assert.ok(call, 'the get goes through the read op');
  assert.deepEqual(call.input, { account_id: 'acct-1', kind: 'semantic' });
  assert.equal(studio.state.assets.templates.detail.kind, 'semantic');
  assert.equal(studio.state.assets.templates.selectedTemplateId, 'semantic');
  studio.destroy();
});

test('a_key_admin_publishes_an_account_override', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-publish', { account_id: 'acct-1', kind: 'working', default_trust: '55', ttl_hours: '24', consolidate: 'true' });
  const call = calls.find((entry) => entry.operation === 'system.template_publish');
  assert.ok(call, 'the publish goes through the write op');
  assert.deepEqual(call.input, {
    account_id: 'acct-1',
    kind: 'working',
    template: { default_trust: 55, ttl_hours: 24, consolidate: true },
  });
  assert.match(call.context.idempotency_key, /^studio-admin-template-publish-working$/);
  assert.equal(studio.state.assets.templates.receipt.source, 'override');
  studio.destroy();
});

test('a_key_admin_publishes_with_a_null_ttl_and_false_consolidate_when_empty', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-publish', { account_id: 'acct-1', kind: 'semantic', default_trust: '70', ttl_hours: '', consolidate: '' });
  const call = calls.find((entry) => entry.operation === 'system.template_publish');
  assert.ok(call, 'the publish goes through the write op');
  assert.deepEqual(call.input.template, { default_trust: 70, ttl_hours: null, consolidate: false });
  studio.destroy();
});

test('a_key_admin_deletes_an_override_to_restore_the_default', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-delete', { account_id: 'acct-1', kind: 'working' });
  const call = calls.find((entry) => entry.operation === 'system.template_delete');
  assert.ok(call, 'the delete goes through the write op');
  assert.deepEqual(call.input, { account_id: 'acct-1', kind: 'working' });
  assert.match(call.context.idempotency_key, /^studio-admin-template-delete-working$/);
  assert.equal(studio.state.assets.templates.receipt.source, 'default');
  studio.destroy();
});

test('a_reader_cannot_list_templates', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('template-list', { account_id: 'acct-1' });
  assert.equal(count(calls, 'system.template_list'), 0);
  assert.match(studio.state.error.message, /system:key_admin/);
  studio.destroy();
});

test('a_reader_cannot_publish_a_template', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('template-publish', { account_id: 'acct-1', kind: 'working', default_trust: '55', ttl_hours: '24', consolidate: '' });
  assert.equal(count(calls, 'system.template_publish'), 0);
  assert.match(studio.state.error.message, /system:key_admin/);
  studio.destroy();
});

test('an_invalid_trust_is_rejected_before_the_request', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:key_admin'], calls);
  await submit('template-publish', { account_id: 'acct-1', kind: 'working', default_trust: '101', ttl_hours: '24', consolidate: '' });
  assert.equal(count(calls, 'system.template_publish'), 0);
  assert.match(studio.state.error.message, /default trust/);
  studio.destroy();
});

test('a_key_admin_sees_all_four_template_zones', async () => {
  const calls = [];
  const { studio } = await bootStudio(['system:key_admin'], calls);
  const section = renderTemplatesConsole(studio.state);
  assert.ok(section.includes('data-form="template-list"'), 'the list zone is offered');
  assert.ok(section.includes('data-form="template-get"'), 'the get zone is offered');
  assert.ok(section.includes('data-form="template-publish"'), 'the publish zone is offered');
  assert.ok(section.includes('data-form="template-delete"'), 'the delete zone is offered');
  studio.destroy();
});

test('a_reader_sees_the_templates_console_as_not_offered', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderTemplatesConsole(studio.state);
  assert.ok(section.includes('so the templates console is not offered'), 'the console is a placeholder');
  assert.ok(!section.includes('data-form="template-list"'), 'no list zone');
  assert.ok(!section.includes('data-form="template-publish"'), 'no publish zone');
  assert.ok(!section.includes('data-form="template-delete"'), 'no delete zone');
  studio.destroy();
});

// ---- T3.2: snapshots console (DOM) ----

test('a_snapshot_manager_lists_the_manifest_chain', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-log', { limit: '' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_log');
  assert.ok(call, 'the list goes through the read op');
  assert.deepEqual(call.input, {});
  assert.equal(studio.state.assets.snapshots.chain.length, 2);
  assert.equal(studio.state.assets.snapshots.chainTotal, 2);
  studio.destroy();
});

test('a_snapshot_manager_lists_with_a_limit', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-log', { limit: '25' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_log');
  assert.deepEqual(call.input, { limit: 25 });
  studio.destroy();
});

test('a_snapshot_manager_reads_per_uri_revision_history', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-versions', { uri: 'a/x', limit: '' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_versions');
  assert.ok(call, 'the history goes through the read op');
  assert.deepEqual(call.input, { uri: 'a/x' });
  assert.equal(studio.state.assets.snapshots.versions.length, 1);
  assert.equal(studio.state.assets.snapshots.versionsUri, 'a/x');
  studio.destroy();
});

test('a_snapshot_manager_inspects_a_manifest', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-show', { snapshot_id: 'snap-2', uri: 'a/x' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_show');
  assert.ok(call, 'the inspect goes through the read op');
  assert.deepEqual(call.input, { snapshot_id: 'snap-2', uri: 'a/x' });
  assert.equal(studio.state.assets.snapshots.show.manifest.id, 'snap-2');
  assert.equal(studio.state.assets.snapshots.show.uri_status.in_manifest, true);
  studio.destroy();
});

test('a_snapshot_manager_computes_a_diff', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-diff', { base_manifest: 'snap-1', target_manifest: 'snap-2' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_diff');
  assert.ok(call, 'the diff goes through the read op');
  assert.deepEqual(call.input, { base_manifest: 'snap-1', target_manifest: 'snap-2' });
  assert.equal(studio.state.assets.snapshots.diff.added.length, 1);
  studio.destroy();
});

test('a_snapshot_manager_lists_paged_diff_paths', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-diff-paths', { base_manifest: 'snap-1', target_manifest: 'snap-2', offset: '0', limit: '' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_diff_paths');
  assert.ok(call, 'the paged diff goes through the read op');
  assert.deepEqual(call.input, { base_manifest: 'snap-1', target_manifest: 'snap-2', offset: 0, limit: 50 });
  assert.equal(studio.state.assets.snapshots.diffPaths.total, 1);
  studio.destroy();
});

test('a_snapshot_manager_commits_a_snapshot', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-commit', { changes: 'a/x::hello\nb/y::', compact: 'rev-a' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_commit');
  assert.ok(call, 'the commit goes through the write op');
  assert.deepEqual(call.input, {
    changes: [
      { uri: 'a/x', content: 'hello' },
      { uri: 'b/y', content: null },
    ],
    compact: ['rev-a'],
  });
  assert.match(call.context.idempotency_key, /^studio-admin-snapshot-commit-.+/);
  assert.equal(studio.state.assets.snapshots.commit.created, true);
  assert.equal(studio.state.assets.snapshots.commit.applied, 2);
  studio.destroy();
});

test('an_unarmed_restore_submit_sends_nothing_and_arms', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-restore', { snapshot_id: 'snap-1' });
  assert.equal(count(calls, 'system.snapshot_restore'), 0, 'an un-armed restore sends nothing');
  assert.equal(studio.state.assets.snapshotRestoreArmed.id, 'snap-1', 'the arm is recorded');
  studio.destroy();
});

test('a_snapshot_manager_restores_an_armed_snapshot_with_a_typed_confirmation', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-restore', { snapshot_id: 'snap-1' });
  await submit('snapshot-restore', { snapshot_id: 'snap-1', confirmId: 'snap-1' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_restore');
  assert.ok(call, 'the restore fires once the typed confirmation matches');
  assert.deepEqual(call.input, { snapshot_id: 'snap-1' });
  assert.match(call.context.idempotency_key, /^studio-admin-snapshot-restore-snap-1$/);
  assert.equal(studio.state.assets.snapshots.restore.outcome.no_op, false);
  assert.equal(studio.state.assets.snapshotRestoreArmed, null, 'the arm is cleared after firing');
  studio.destroy();
});

test('a_mismatched_typed_restore_confirmation_is_rejected', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-restore', { snapshot_id: 'snap-2' });
  await submit('snapshot-restore', { snapshot_id: 'snap-2', confirmId: 'not-snap-2' });
  assert.equal(count(calls, 'system.snapshot_restore'), 0, 'a mismatched confirmation never fires');
  assert.match(studio.state.error.message, /type the snapshot id to confirm/);
  studio.destroy();
});

test('a_fail_closed_restore_is_shown_as_is_and_is_not_a_conflict', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls, {
    'system.snapshot_restore': {
      status: 'error',
      error: { code: 'SNAPSHOT_RESTORE_INCOMPLETE', safe_message: 'the restore did not complete cleanly', retryable: false },
    },
  });
  await submit('snapshot-restore', { snapshot_id: 'snap-1' });
  await submit('snapshot-restore', { snapshot_id: 'snap-1', confirmId: 'snap-1' });
  assert.ok(calls.find((entry) => entry.operation === 'system.snapshot_restore'), 'the attempt is made');
  assert.notEqual(studio.state.phase, 'conflict', 'SNAPSHOT_RESTORE_INCOMPLETE is not a conflict');
  assert.equal(studio.state.error.code, 'SNAPSHOT_RESTORE_INCOMPLETE', 'the failure is shown as-is (V-8)');
  studio.destroy();
});

test('a_snapshot_manager_sets_the_ignore_rules', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-ignore-rules', { action: 'set', patterns: 'a/*\nb/*' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_ignore_rules');
  assert.ok(call, 'the set goes through the write op');
  assert.deepEqual(call.input, { action: 'set', patterns: ['a/*', 'b/*'] });
  assert.match(call.context.idempotency_key, /^studio-admin-snapshot-ignore_rules-.+/);
  assert.equal(studio.state.assets.snapshots.ignoreRules.version, 2);
  assert.equal(studio.state.assets.snapshots.ignoreRules.bumped, true);
  studio.destroy();
});

test('a_snapshot_manager_reads_the_ignore_rules', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-ignore-rules', { action: 'get', patterns: '' });
  const call = calls.find((entry) => entry.operation === 'system.snapshot_ignore_rules');
  assert.ok(call, 'the get goes through the op');
  assert.deepEqual(call.input, { action: 'get', patterns: [] });
  studio.destroy();
});

test('a_reader_cannot_list_snapshots', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('snapshot-log', { limit: '' });
  assert.equal(count(calls, 'system.snapshot_log'), 0);
  assert.match(studio.state.error.message, /system:snapshot/);
  studio.destroy();
});

test('a_reader_cannot_commit_a_snapshot', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['memory:read'], calls);
  await submit('snapshot-commit', { changes: 'a/x::hello', compact: '' });
  assert.equal(count(calls, 'system.snapshot_commit'), 0);
  assert.match(studio.state.error.message, /system:snapshot/);
  studio.destroy();
});

test('an_invalid_limit_is_rejected_before_the_request', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-log', { limit: '501' });
  assert.equal(count(calls, 'system.snapshot_log'), 0);
  assert.match(studio.state.error.message, /limit of 1-500/);
  studio.destroy();
});

test('a_malformed_change_line_is_rejected_before_the_request', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(['system:snapshot'], calls);
  await submit('snapshot-commit', { changes: 'no-separator', compact: '' });
  assert.equal(count(calls, 'system.snapshot_commit'), 0);
  assert.match(studio.state.error.message, /change line/);
  studio.destroy();
});

test('a_snapshot_manager_sees_all_eight_snapshot_zones', async () => {
  const calls = [];
  const { studio } = await bootStudio(['system:snapshot'], calls);
  const section = renderSnapshotsConsole(studio.state);
  assert.ok(section.includes('data-form="snapshot-log"'), 'the log zone is offered');
  assert.ok(section.includes('data-form="snapshot-versions"'), 'the versions zone is offered');
  assert.ok(section.includes('data-form="snapshot-show"'), 'the show zone is offered');
  assert.ok(section.includes('data-form="snapshot-diff"'), 'the diff zone is offered');
  assert.ok(section.includes('data-form="snapshot-diff-paths"'), 'the diff-paths zone is offered');
  assert.ok(section.includes('data-form="snapshot-commit"'), 'the commit zone is offered');
  assert.ok(section.includes('data-form="snapshot-restore"'), 'the restore zone is offered');
  assert.ok(section.includes('data-form="snapshot-ignore-rules"'), 'the ignore-rules zone is offered');
  studio.destroy();
});

test('a_reader_sees_the_snapshots_console_as_unavailable', async () => {
  const calls = [];
  const { studio } = await bootStudio(['memory:read'], calls);
  const section = renderSnapshotsConsole(studio.state);
  assert.ok(section.includes('the snapshots console is unavailable'), 'the console is a placeholder');
  assert.ok(!section.includes('data-form="snapshot-log"'), 'no log zone');
  assert.ok(!section.includes('data-form="snapshot-commit"'), 'no commit zone');
  assert.ok(!section.includes('data-form="snapshot-restore"'), 'no restore zone');
  studio.destroy();
});

// ---- the Database console: connect auto-builds the profile ----

// The gateway refuses a query whose connection has no built profile ("run
// database.profile first"); the studio introspects a fresh connection right
// after a successful connect so "Run query" works without a second step.
test('a_successful_connect_auto_builds_the_profile_so_query_works', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(
    ['database:read', 'database:connect', 'database:query'],
    calls,
    {
      'database.connect': {
        status: 'ok',
        data: { connection_id: 'demo-db', engine: 'sqlite', endpoint: 'f:/x.db', profile_built: false },
      },
    },
  );
  await submit('db-connect', {
    engine: 'sqlite',
    endpoint: 'F:/UKMA/target/studio-test.db',
    database: '',
    connection_id: 'demo-db',
    credential: '',
  });
  assert.ok(
    calls.some((entry) => entry.operation === 'database.connect'),
    'the connect request went out',
  );
  const profile = calls.find((entry) => entry.operation === 'database.profile');
  assert.ok(profile, 'the profile is built right after connect');
  assert.deepEqual(profile.input, { connection_id: 'demo-db', refresh: false });
  studio.destroy();
});

test('a_profile_failure_after_connect_does_not_roll_it_back', async () => {
  const calls = [];
  const { studio, submit } = await bootStudio(
    ['database:read', 'database:connect'],
    calls,
    {
      'database.connect': { status: 'ok', data: { connection_id: 'demo-db' } },
      'database.profile': {
        status: 'error',
        error: { code: 'INTERNAL', safe_message: 'introspection failed', retryable: false },
      },
    },
  );
  await submit('db-connect', {
    engine: 'sqlite',
    endpoint: 'F:/x.db',
    database: '',
    connection_id: '',
    credential: '',
  });
  const profile = calls.find((entry) => entry.operation === 'database.profile');
  assert.ok(profile, 'the profile attempt still goes out');
  assert.equal(
    studio.state.phase,
    'idle',
    'the connect success is not rolled back by a profile failure',
  );
  studio.destroy();
});
