// Pure logic for the identity console: accounts and users (S12-A).
//
// The gateway is the authority: `system.account_list` and `system.user_list`
// refuse a principal without `system:key_admin`. The console mirrors that
// client-side so an operator without the scope sees an honest "not offered"
// instead of a button that would fail (MC-UI-05, extended to the system
// domain).

import { capabilities } from './permissions.js';
import { ROLE_TOKENS } from './workbench.js';

/**
 * Whether this principal may use the identity console.
 *
 * @param {string[]} scopes
 * @returns {boolean}
 */
export function canUseAdmin(scopes) {
  return capabilities(scopes).canKeyAdmin;
}

/**
 * Apply a `system.account_list` result.
 *
 * @param {object} state
 * @param {{accounts?: unknown[]}} page
 * @returns {object} a new state
 */
export function applyAccounts(state, page) {
  const accounts = Array.isArray(page?.accounts) ? page.accounts : [];
  return {
    ...state,
    admin: { ...state.admin, accounts, error: null },
  };
}

/**
 * Select an account; the console loads its users on the next action.
 *
 * @param {object} state
 * @param {string} accountId
 * @returns {object} a new state
 */
export function selectAdminAccount(state, accountId) {
  const id = String(accountId ?? '').trim();
  return {
    ...state,
    admin: { ...state.admin, selectedAccountId: id || null, users: [] },
  };
}

/**
 * Apply a `system.user_list` result.
 *
 * @param {object} state
 * @param {{users?: unknown[]}} page
 * @returns {object} a new state
 */
export function applyUsers(state, page) {
  const users = Array.isArray(page?.users) ? page.users : [];
  return {
    ...state,
    admin: { ...state.admin, users, error: null },
  };
}

/**
 * Validate a `system.account_create` input.
 *
 * @param {{accountId?: string, tenantId?: string, name?: string}} fields
 * @returns {string|null} an error message, or null when the input is valid
 */
export function validateAccountCreate(fields) {
  if (!String(fields?.accountId ?? '').trim()) return 'an account id is required';
  if (!String(fields?.tenantId ?? '').trim()) return 'a tenant id is required';
  if (!String(fields?.name ?? '').trim()) return 'a name is required';
  return null;
}

/**
 * Validate a `system.user_create` input.
 *
 * @param {{accountId?: string, userId?: string, name?: string, role?: string}} fields
 * @returns {string|null} an error message, or null when the input is valid
 */
export function validateUserCreate(fields) {
  if (!String(fields?.accountId ?? '').trim()) return 'an account id is required';
  if (!String(fields?.userId ?? '').trim()) return 'a user id is required';
  if (!String(fields?.name ?? '').trim()) return 'a name is required';
  const role = String(fields?.role ?? '').trim();
  if (!ROLE_TOKENS.includes(role)) {
    return `a role is required (${ROLE_TOKENS.join(', ')})`;
  }
  return null;
}

/**
 * Validate a `system.user_freeze` input.
 *
 * @param {{accountId?: string, userId?: string, action?: string}} fields
 * @returns {string|null} an error message, or null when the input is valid
 */
export function validateUserFreeze(fields) {
  if (!String(fields?.accountId ?? '').trim()) return 'an account id is required';
  if (!String(fields?.userId ?? '').trim()) return 'a user id is required';
  const action = String(fields?.action ?? '').trim();
  if (action !== 'freeze' && action !== 'unfreeze') {
    return 'the action must be freeze or unfreeze';
  }
  return null;
}

/**
 * Validate a `system.key_issue` input.
 *
 * The scopes list is parsed from a comma-separated string; at least one
 * scope is required (a key with no scope is unusable), and every token must
 * be non-empty.
 *
 * @param {{userId?: string, keyId?: string, scopes?: string}} fields
 * @returns {{input: object, error: string|null}}
 */
export function keyIssueInput(fields) {
  const userId = String(fields?.userId ?? '').trim();
  const keyId = String(fields?.keyId ?? '').trim();
  if (!userId) return { input: {}, error: 'a user id is required' };
  if (!keyId) return { input: {}, error: 'a key id is required' };
  const scopes = String(fields?.scopes ?? '')
    .split(',')
    .map((token) => token.trim())
    .filter(Boolean);
  if (scopes.length === 0) {
    return { input: {}, error: 'at least one scope is required' };
  }
  return { input: { user_id: userId, key_id: keyId, scopes }, error: null };
}

/**
 * Validate a `system.key_revoke` input.
 *
 * @param {string} keyId
 * @returns {string|null} an error message, or null when the input is valid
 */
export function validateKeyRevoke(keyId) {
  return String(keyId ?? '').trim() ? null : 'a key id is required';
}
