/**
 * The function-menu model (multi-page studio).
 *
 * A top-level entry is either a single page, or a domain group — a submenu —
 * whose `pages` are the function pages that belong to that domain. The operator
 * switches pages from this menu; the studio renders only the active page (plus
 * the diff overlay), not every section at once.
 *
 * Each page carries an `offered` predicate over the principal's capabilities.
 * A page that is not offered to the current principal is not shown in the menu
 * (I-4: not offered = not rendered). The gate mirrors the gate the page's own
 * section uses to decide whether to render its content, so the menu never points
 * at a placeholder.
 *
 * This module is deliberately pure: no DOM, no state object, no render imports.
 * `render.js` consumes it to build the menu markup; `app.js` consumes it to
 * validate a view id on click.
 */

/**
 * @typedef {object} Page
 * @property {string} id       Stable id — the value carried by `state.view`.
 * @property {string} label    Menu label.
 * @property {(caps: object) => boolean} offered  True when the page is offered.
 */

/**
 * @typedef {object} Group
 * @property {string} id
 * @property {string} label
 * @property {Page[]} pages
 */

/**
 * @typedef {Page|Group} NavEntry
 */

/**
 * @type {NavEntry[]}
 */
export const NAV = [
  {
    id: 'dashboard',
    label: 'Dashboard',
    offered: () => true,
  },
  {
    id: 'memory',
    label: 'Memory',
    pages: [
      { id: 'browser', label: 'Search & browse', offered: (c) => c.canBrowse },
      { id: 'tree', label: 'All records', offered: (c) => c.canBrowse },
      { id: 'editor', label: 'Editor', offered: (c) => c.canBrowse },
      { id: 'review', label: 'Review', offered: (c) => c.canReview },
      { id: 'memory-assets', label: 'Memory assets', offered: (c) => c.canBrowse },
      { id: 'sessions', label: 'Sessions', offered: (c) => c.canBrowse },
      { id: 'working', label: 'Working blocks', offered: (c) => c.canBrowse },
    ],
  },
  {
    id: 'memory-governance',
    label: 'Memory governance',
    pages: [
      {
        id: 'privacy',
        label: 'Privacy rules',
        offered: (c) => c.canReadPrivacy || c.canWritePrivacy,
      },
      {
        id: 'rules',
        label: 'Rules & recall',
        offered: (c) => c.canSearchRules || c.canManageRules,
      },
      {
        id: 'procedures',
        label: 'Procedures',
        offered: (c) => c.canManageProcedures || c.canReviewProcedures,
      },
      {
        id: 'consolidation',
        label: 'Consolidation',
        offered: (c) => c.canReadConsolidation || c.canManageConsolidation,
      },
      {
        id: 'requirements',
        label: 'Requirements',
        offered: (c) =>
          c.canListRequirements || c.canExtractRequirements || c.canReviewRequirements,
      },
      { id: 'templates', label: 'Templates', offered: (c) => c.canManageTemplates },
      { id: 'snapshots', label: 'Snapshots', offered: (c) => c.canManageSnapshots },
      { id: 'kanban', label: 'Kanban', offered: (c) => c.canManageKanban },
    ],
  },
  {
    id: 'documents-skills',
    label: 'Documents & skills',
    pages: [
      {
        id: 'documents',
        label: 'Documents',
        offered: (c) => c.canBrowseDocuments || c.canIngestDocuments,
      },
      {
        id: 'skills',
        label: 'Skills',
        offered: (c) => c.canManageSkills || c.canReadSkills || c.canRegisterSkill || c.canBrowse,
      },
      { id: 'jobs', label: 'Jobs', offered: (c) => c.canReadSystem },
    ],
  },
  {
    id: 'system',
    label: 'System',
    pages: [
      { id: 'namespace', label: 'Namespace', offered: (c) => c.canReadSystem },
      { id: 'monitoring', label: 'Monitoring', offered: (c) => c.canReadSystem },
      { id: 'logs', label: 'Gateway logs', offered: (c) => c.canSeeLogs },
      { id: 'watches', label: 'Watches', offered: (c) => c.canManageWatches },
      { id: 'compile', label: 'Compile', offered: (c) => c.canBrowse },
      {
        id: 'settings',
        label: 'Models & configuration',
        offered: (c) => c.canReadSystem || c.canManageConfig,
      },
    ],
  },
  {
    id: 'access',
    label: 'Access & identity',
    pages: [
      { id: 'acl', label: 'ACL', offered: (c) => c.canKeyAdmin },
      { id: 'identity', label: 'Identity', offered: (c) => c.canKeyAdmin },
      {
        id: 'connection',
        label: 'Connection',
        offered: (c) => c.canGatewayWrite || c.canExport,
      },
      {
        id: 'gateway-resources',
        label: 'Gateway resources',
        offered: (c) => c.canManageGateway,
      },
      {
        id: 'oauth',
        label: 'OAuth',
        offered: (c) => c.canBrowse || c.canReadSystem || c.canSeeLogs,
      },
      { id: 'chat', label: 'Chat', offered: (c) => c.canBrowse },
    ],
  },
  {
    id: 'code',
    label: 'Code Intelligence',
    pages: [
      { id: 'code-symbols', label: 'Symbols', offered: (c) => c.canReadCode },
      { id: 'code-search', label: 'Search', offered: (c) => c.canReadCode },
      { id: 'code-impact', label: 'Impact', offered: (c) => c.canReadCode },
      { id: 'code-graph', label: 'Graph status', offered: (c) => c.canReadCode },
      { id: 'code-ops', label: 'Operations', offered: (c) => c.canReadCode },
    ],
  },
  {
    id: 'traceability',
    label: 'Traceability',
    pages: [
      { id: 'trace-links', label: 'Links', offered: (c) => c.canReadTrace },
      { id: 'trace-coverage', label: 'Coverage', offered: (c) => c.canReadTrace },
      { id: 'trace-ops', label: 'Operations', offered: (c) => c.canReadTrace },
    ],
  },
  {
    id: 'database',
    label: 'Database Intelligence',
    pages: [
      {
        id: 'database',
        label: 'Connections & queries',
        offered: (c) => c.canReadDatabase || c.canConnectDatabase || c.canQueryDatabase,
      },
      {
        id: 'database-ops',
        label: 'Operations',
        offered: (c) => c.canReadDatabase || c.canConnectDatabase || c.canQueryDatabase,
      },
    ],
  },
];

/**
 * Flatten every page (top-level and group members) into one ordered array.
 *
 * @returns {Page[]}
 */
export function allPages() {
  /** @type {Page[]} */
  const pages = [];
  for (const entry of NAV) {
    if (entry.pages) {
      for (const page of entry.pages) pages.push(page);
    } else {
      pages.push(entry);
    }
  }
  return pages;
}

/**
 * Look up a page by id.
 *
 * @param {string} id
 * @returns {Page|null}
 */
export function findPage(id) {
  return allPages().find((p) => p.id === id) ?? null;
}

/**
 * True when the id names a known page.
 *
 * @param {string} id
 * @returns {boolean}
 */
export function isKnownView(id) {
  return findPage(id) != null;
}

/**
 * The pages (in display order) that are offered to `caps`.
 *
 * @param {object} caps
 * @returns {Page[]}
 */
export function offeredPages(caps) {
  return allPages().filter((p) => p.offered(caps));
}
