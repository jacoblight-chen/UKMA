// S12-A identity console: accounts and users, offered only to a
// `system:key_admin` principal (MC-UI-05, extended to the system domain).
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applyAccounts,
  applyUsers,
  canUseAdmin,
  keyIssueInput,
  selectAdminAccount,
  validateAccountCreate,
  validateKeyRevoke,
  validateUserCreate,
  validateUserFreeze,
} from '../src/admin.js';
import { createState } from '../src/state.js';

const state = () => createState({ scopes: [] });

test('can_use_admin_requires_the_key_admin_scope', () => {
  assert.equal(canUseAdmin(['system:read', 'memory:read']), false);
  assert.equal(canUseAdmin(['system:key_admin']), true);
  assert.equal(canUseAdmin([]), false);
  assert.equal(canUseAdmin(null), false);
});

test('apply_accounts_keeps_the_rows_and_clears_the_error', () => {
  const next = applyAccounts(state(), {
    accounts: [
      {
        account_id: 'acct-1',
        tenant_id: 'acme',
        name: 'Platform',
        created_at: '2026-05-01T00:00:00Z',
      },
    ],
  });
  assert.equal(next.admin.accounts.length, 1);
  assert.equal(next.admin.accounts[0].account_id, 'acct-1');
  assert.equal(next.admin.error, null);
});

test('apply_accounts_on_a_broken_page_yields_no_rows', () => {
  const next = applyAccounts(state(), { accounts: 'nope' });
  assert.deepEqual(next.admin.accounts, []);
});

test('select_admin_account_clears_the_users_of_the_previous_account', () => {
  let next = applyUsers(state(), { users: [{ user_id: 'u-old' }] });
  next = selectAdminAccount(next, 'acct-1');
  assert.equal(next.admin.selectedAccountId, 'acct-1');
  assert.deepEqual(next.admin.users, []);
  next = selectAdminAccount(next, '  ');
  assert.equal(next.admin.selectedAccountId, null);
});

test('apply_users_keeps_the_rows', () => {
  const next = applyUsers(state(), {
    users: [
      { user_id: 'u-1', account_id: 'acct-1', name: 'Sam', role: 'admin' },
    ],
  });
  assert.equal(next.admin.users.length, 1);
  assert.equal(next.admin.users[0].role, 'admin');
});

// -- the directory mutations (S12-A) --------------------------------------------

test('validate_account_create_requires_every_field', () => {
  assert.ok(validateAccountCreate({ accountId: '', tenantId: 't', name: 'n' }));
  assert.ok(validateAccountCreate({ accountId: 'a', tenantId: ' ', name: 'n' }));
  assert.ok(validateAccountCreate({ accountId: 'a', tenantId: 't', name: '' }));
  assert.equal(validateAccountCreate({ accountId: 'a', tenantId: 't', name: 'n' }), null);
});

test('validate_user_create_requires_a_known_role', () => {
  assert.ok(
    validateUserCreate({
      accountId: 'a',
      userId: 'u',
      name: 'n',
      role: 'overlord',
    }),
  );
  assert.equal(
    validateUserCreate({ accountId: 'a', userId: 'u', name: 'n', role: 'admin' }),
    null,
  );
  assert.ok(validateUserCreate({ accountId: 'a', userId: '', name: 'n', role: 'user' }));
});

test('validate_user_freeze_requires_a_known_action', () => {
  assert.ok(validateUserFreeze({ accountId: 'a', userId: 'u', action: 'ban' }));
  assert.equal(
    validateUserFreeze({ accountId: 'a', userId: 'u', action: 'freeze' }),
    null,
  );
  assert.equal(
    validateUserFreeze({ accountId: 'a', userId: 'u', action: 'unfreeze' }),
    null,
  );
});

test('key_issue_input_requires_a_scope_bearing_key', () => {
  assert.ok(keyIssueInput({ userId: '', keyId: 'k', scopes: 'memory:read' }).error);
  assert.ok(keyIssueInput({ userId: 'u', keyId: '', scopes: 'memory:read' }).error);
  assert.ok(keyIssueInput({ userId: 'u', keyId: 'k', scopes: ' , ' }).error);
  const { input, error } = keyIssueInput({
    userId: 'u-1',
    keyId: 'key-1',
    scopes: 'memory:read, system:read ',
  });
  assert.equal(error, null);
  assert.deepEqual(input.scopes, ['memory:read', 'system:read']);
});

test('validate_key_revoke_requires_an_id', () => {
  assert.equal(validateKeyRevoke('  '), 'a key id is required');
  assert.equal(validateKeyRevoke('key-1'), null);
});
