// Permission filtering for the studio (MC-UI-05).
//
// The gateway is the authority: it refuses an operation whose scope is missing.
// The studio does the same reduction client-side for a different reason — so an
// operator never sees an action that would fail. Hiding a button is not access
// control; it is honesty about what this principal can do.

/** Scopes the studio reasons about. */
export const SCOPES = {
  read: 'memory:read',
  write: 'memory:write',
  review: 'memory:review',
  forget: 'memory:forget',
  manage: 'memory:manage',
  systemManage: 'system:manage',
  systemRead: 'system:read',
  keyAdmin: 'system:key_admin',
  documentRead: 'document:read',
  documentIndex: 'document:index',
  gatewayRead: 'gateway:read',
  gatewayWrite: 'gateway:write',
};

/**
 * @typedef {object} Capabilities
 * @property {boolean} canBrowse
 * @property {boolean} canEdit
 * @property {boolean} canReview
 * @property {boolean} canDelete
 * @property {boolean} canExport
 * @property {boolean} canSeeGraph
 * @property {boolean} canBrowseDocuments
 * @property {boolean} canReadSystem
 * @property {boolean} canKeyAdmin
 * @property {boolean} canManageWatches
 * @property {boolean} canSeeLogs
 * @property {boolean} canGatewayWrite
 */

/**
 * Reduce a scope list to what the studio should offer.
 *
 * @param {string[]} scopes
 * @returns {Capabilities}
 */
export function capabilities(scopes) {
  const has = (scope) => Array.isArray(scopes) && scopes.includes(scope);
  return {
    canBrowse: has(SCOPES.read),
    canEdit: has(SCOPES.write) && has(SCOPES.read),
    canReview: has(SCOPES.review) && has(SCOPES.read),
    canDelete: has(SCOPES.forget) && has(SCOPES.read),
    canExport: has(SCOPES.systemManage),
    canSeeGraph: has(SCOPES.read),
    canBrowseDocuments: has(SCOPES.documentRead),
    canReadSystem: has(SCOPES.systemRead),
    canKeyAdmin: has(SCOPES.keyAdmin),
    canManageWatches: has(SCOPES.documentIndex),
    canSeeLogs: has(SCOPES.gatewayRead),
    canGatewayWrite: has(SCOPES.gatewayWrite),
  };
}

/**
 * Filter a search page to the records this principal may see.
 *
 * The response is already scope-filtered by the gateway, so this is a
 * belt-and-braces check: a record without a `reference.id` cannot be rendered
 * or acted on, so it is dropped rather than shown as a broken row.
 *
 * @param {string[]} scopes
 * @param {{items?: unknown[]}} page
 * @returns {unknown[]}
 */
export function visibleItems(scopes, page) {
  if (!capabilities(scopes).canBrowse) return [];
  const items = page && Array.isArray(page.items) ? page.items : [];
  return items.filter(
    (item) => item && item.reference && typeof item.reference.id === 'string' && item.reference.id,
  );
}

/**
 * Filter namespaces to the caller's own tenant.
 *
 * A namespace switcher must not offer a tenant the principal cannot read: the
 * gateway would refuse the request, and offering it anyway trains an operator to
 * distrust the UI.
 *
 * @param {string} tenantId
 * @param {string[]} namespaces
 * @returns {string[]}
 */
export function allowedNamespaces(tenantId, namespaces) {
  const list = Array.isArray(namespaces) ? namespaces : [];
  return list.filter((namespace) => {
    const trimmed = String(namespace).replace(/\/+$/, '');
    return trimmed === tenantId || trimmed.startsWith(`${tenantId}/`);
  });
}
