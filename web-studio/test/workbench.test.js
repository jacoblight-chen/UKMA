// S12-A workbench: monitoring, request logs, resource watches, context
// compilation and the ACL console. Pure state transitions, testable
// without a browser.
import assert from 'node:assert/strict';
import test from 'node:test';

import { createState } from '../src/state.js';
import {
  applyAclGroups,
  applyAclMembers,
  applyCompile,
  applyLogs,
  applyMetrics,
  applyStorage,
  applyWatches,
  compileInput,
  logPageBounds,
  logsInput,
  markAclGrantRevoked,
  recordAclGrant,
  selectAclGroup,
  validateAclGrant,
  watchInput,
  ACL_ACTIONS,
  COMPILE_KINDS,
  LOG_OUTCOMES,
  WATCH_SCHEDULE_FLOOR_SECONDS,
} from '../src/workbench.js';

const state = () => createState({ scopes: [] });

// -- monitoring --------------------------------------------------------------

test('apply_metrics_keeps_the_snapshot', () => {
  const next = applyMetrics(state(), {
    total_success: 12,
    total_failure: 2,
    classes: [{ class: 'read', success: 10, failure: 0 }],
    durations: [{ operation_id: 'memory.search', count: 3, total_ms: 42 }],
  });
  assert.equal(next.metrics.totalSuccess, 12);
  assert.equal(next.metrics.totalFailure, 2);
  assert.equal(next.metrics.classes.length, 1);
});

test('apply_metrics_on_a_broken_result_yields_zeros', () => {
  const next = applyMetrics(state(), null);
  assert.equal(next.metrics.totalSuccess, 0);
  assert.deepEqual(next.metrics.classes, []);
});

test('apply_storage_keeps_the_profile', () => {
  const next = applyStorage(state(), {
    profile: 'sqlite',
    durable: true,
    encryption: 'none',
    adapters: ['memory', 'artifact'],
    warnings: ['artifact store not wired'],
  });
  assert.equal(next.storage.profile, 'sqlite');
  assert.equal(next.storage.durable, true);
  assert.equal(next.storage.warnings.length, 1);
});

// -- request logs ------------------------------------------------------------

test('logs_input_omits_empty_filters_and_clamps_the_page', () => {
  const { input, error } = logsInput({
    keyId: '  ',
    outcome: '',
    from: '',
    to: '',
    limit: 999,
    offset: -3,
  });
  assert.equal(error, null);
  assert.deepEqual(input, { limit: 200, offset: 0 });
});

test('logs_input_rejects_an_unknown_outcome', () => {
  const { error } = logsInput({ outcome: 'exploded' });
  assert.ok(error);
  assert.ok(error.includes('outcome must be one of'));
});

test('logs_input_rejects_a_reversed_time_range', () => {
  const { error } = logsInput({
    from: '2026-12-08T10:00:00Z',
    to: '2026-12-08T09:00:00Z',
  });
  assert.ok(error);
  assert.ok(error.includes('before its end'));
});

test('logs_input_accepts_valid_filters', () => {
  const { input, error } = logsInput({
    keyId: 'key-1',
    outcome: 'ok',
    from: '2026-12-08T00:00:00Z',
    to: '2026-12-08T23:59:59Z',
    limit: 10,
    offset: 20,
  });
  assert.equal(error, null);
  assert.deepEqual(input, {
    key_id: 'key-1',
    outcome: 'ok',
    from: '2026-12-08T00:00:00Z',
    to: '2026-12-08T23:59:59Z',
    limit: 10,
    offset: 20,
  });
});

test('apply_logs_keeps_the_page_and_the_query', () => {
  const next = applyLogs(
    state(),
    {
      logs: [{ log_id: 'log-1', key_id: 'key-1', outcome: 'ok' }],
      total: 1,
      limit: 50,
      offset: 0,
    },
    { keyId: 'key-1' },
  );
  assert.equal(next.logs.rows.length, 1);
  assert.equal(next.logs.lastQuery.keyId, 'key-1');
});

test('log_page_bounds_compute_the_navigation', () => {
  assert.deepEqual(logPageBounds({ offset: 0, limit: 50, total: 120 }), {
    next: 50,
    prev: null,
  });
  assert.deepEqual(logPageBounds({ offset: 50, limit: 50, total: 120 }), {
    next: 100,
    prev: 0,
  });
  assert.deepEqual(logPageBounds({ offset: 100, limit: 50, total: 120 }), {
    next: null,
    prev: 50,
  });
});

// -- resource watches ----------------------------------------------------------

test('watch_input_validates_against_the_gateway_floor', () => {
  assert.equal(watchInput('', 'ref', 3600).error, 'a watch needs a url');
  assert.equal(watchInput('https://x', '', 3600).error, 'a watch needs a source ref');
  assert.ok(watchInput('https://x', 'ref', 299).error);
  const ok = watchInput('https://x', 'ref', 3600);
  assert.equal(ok.error, null);
  assert.deepEqual(ok.input, {
    url: 'https://x',
    source_ref: 'ref',
    schedule_seconds: 3600,
  });
});

test('the_watch_floor_constant_matches_the_gateway', () => {
  assert.equal(WATCH_SCHEDULE_FLOOR_SECONDS, 300);
});

test('apply_watches_keeps_the_rows', () => {
  const next = applyWatches(state(), {
    items: [
      {
        watch_id: 'watch-1',
        url: 'https://x',
        source_ref: 'ref',
        schedule_seconds: 3600,
        stale: false,
      },
    ],
  });
  assert.equal(next.watches.length, 1);
});

// -- context compilation -------------------------------------------------------

test('compile_input_requires_a_known_kind', () => {
  assert.ok(compileInput('prose', '').error);
  assert.equal(compileInput('wiki', '').error, null);
  assert.ok(
    COMPILE_KINDS.includes('wiki') &&
      COMPILE_KINDS.includes('knowledge_graph') &&
      COMPILE_KINDS.includes('daily_report'),
  );
});

test('compile_input_validates_the_since_instant', () => {
  assert.ok(compileInput('wiki', 'yesterday').error);
  const { input, error } = compileInput('wiki', '2026-12-01T00:00:00Z');
  assert.equal(error, null);
  assert.equal(input.since, '2026-12-01T00:00:00Z');
});

test('apply_compile_keeps_the_artifact', () => {
  const next = applyCompile(state(), {
    kind: 'wiki',
    uri: 'ukma://acme/prod/compile/wiki/0123456789abcdef',
    title: 'The wiki',
    markdown: '# The wiki\n\nbody',
    sections: [{ heading: 'Intro', body: 'body', source_ids: ['mem-1'] }],
  });
  assert.equal(next.compile.title, 'The wiki');
  assert.equal(next.compile.sections.length, 1);
});

// -- the ACL console -----------------------------------------------------------

test('validate_acl_grant_checks_the_prefix_and_the_actions', () => {
  assert.equal(validateAclGrant({ accountId: 'a', grantId: 'g', prefix: 'https://x', actions: ['read'] }), 'the prefix must be a ukma:// address');
  assert.equal(validateAclGrant({ accountId: 'a', grantId: 'g', prefix: 'ukma://acme/', actions: [] }), 'at least one action is required');
  assert.ok(validateAclGrant({ accountId: 'a', grantId: 'g', prefix: 'ukma://acme/', actions: ['bogus'] }));
  assert.equal(
    validateAclGrant({ accountId: 'a', grantId: 'g', prefix: 'ukma://acme/', actions: ['read', 'admin'] }),
    null,
  );
});

test('the_action_tokens_are_stable', () => {
  assert.deepEqual(ACL_ACTIONS, ['read', 'write', 'admin']);
  assert.deepEqual(LOG_OUTCOMES, ['ok', 'unreachable', 'auth_failed', 'budget', 'timeout']);
});

test('apply_acl_groups_and_selection_reset_the_members', () => {
  let next = applyAclGroups(state(), {
    groups: [{ group_id: 'g-1', name: 'ops', member_count: 2 }],
  });
  next = selectAclGroup(next, 'g-1');
  assert.equal(next.acl.selectedGroupId, 'g-1');
  assert.equal(next.acl.members, null);
  next = applyAclMembers(next, { group_id: 'g-1', members: ['u-1', 'u-2'] });
  assert.equal(next.acl.members.length, 2);
});

test('record_and_revoke_track_console_issued_grants', () => {
  let next = recordAclGrant(state(), {
    grant_id: 'grant-1',
    prefix: 'ukma://acme/prod/',
    actions: ['read'],
  });
  assert.equal(next.acl.grants.length, 1);
  assert.equal(next.acl.grants[0].revoked, false);
  next = markAclGrantRevoked(next, 'grant-1');
  assert.equal(next.acl.grants[0].revoked, true);
  assert.equal(markAclGrantRevoked(next, 'unknown').acl.grants[0].revoked, true, 'an unknown id is a no-op');
});
