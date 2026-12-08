// Pure logic for the domain views: documents, skills, jobs and the `ukma://`
// namespace console.
//
// The same split as the rest of the studio: state transitions and input
// validation live here and are testable without a browser; only `render.js`
// produces markup, and only `app.js` touches the DOM.

/**
 * Apply a `document.list_doc_sources` page.
 *
 * @param {object} state
 * @param {{items?: unknown[]}} page
 * @returns {object} a new state
 */
export function applyDocuments(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, documents: items, error: null };
}

/**
 * Select a document for viewing its parsed blocks.
 *
 * @param {object} state
 * @param {object} documentView
 * @returns {object}
 */
export function selectDocument(state, documentView) {
  return { ...state, selectedDocument: documentView ?? null };
}

/**
 * Apply a `memory.skill_list` page.
 *
 * @param {object} state
 * @param {{items?: unknown[]}} page
 * @returns {object} a new state
 */
export function applySkills(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, skills: items, error: null };
}

/**
 * Select a skill for viewing its SKILL.md body.
 *
 * @param {object} state
 * @param {object} skillView
 * @returns {object}
 */
export function selectSkill(state, skillView) {
  return { ...state, selectedSkill: skillView ?? null };
}

/**
 * Apply a `system.list_jobs` page.
 *
 * @param {object} state
 * @param {{jobs?: unknown[], total?: number}} page
 * @returns {object} a new state
 */
export function applyJobs(state, page) {
  const items = Array.isArray(page?.jobs) ? page.jobs : [];
  return { ...state, jobs: items, error: null };
}

/**
 * Select a job for viewing its record.
 *
 * @param {object} state
 * @param {object} jobView
 * @returns {object}
 */
export function selectJob(state, jobView) {
  return { ...state, selectedJob: jobView ?? null };
}

/**
 * Build a `ukma://` address for the caller's own scope.
 *
 * A namespace console must never offer a foreign tenant: the gateway answers
 * `CROSS_SCOPE_DENIED` for one, so building the URI from the caller's own
 * identity is the only thing the console should do.
 *
 * @param {string} tenantId
 * @param {string} projectId
 * @param {string[]} [segments]
 * @returns {string}
 */
export function namespaceUri(tenantId, projectId, segments = []) {
  const parts = [tenantId, projectId, ...segments].map((segment) =>
    String(segment).replace(/[^a-zA-Z0-9._-]/g, ''),
  );
  return `ukma://${parts.join('/')}`;
}

/**
 * Validate a namespace URI for the console.
 *
 * The grammar is `ukma://<tenant>/<project>[/<segments>]`; an empty tenant or
 * project segment is rejected rather than sent (the gateway would reject it,
 * and a form that can only produce valid input is friendlier).
 *
 * @param {string} uri
 * @returns {string|null} an error message, or null when the URI is valid
 */
export function validateNamespaceUri(uri) {
  const text = String(uri ?? '').trim();
  if (!text.startsWith('ukma://')) return 'a namespace URI must start with ukma://';
  const rest = text.slice('ukma://'.length);
  if (!rest) return 'a namespace URI needs a tenant and a project';
  const [tenant, project] = rest.split('/');
  if (!tenant) return 'a namespace URI needs a tenant';
  if (!project) return 'a namespace URI needs a project after the tenant';
  return null;
}

/**
 * Apply a `system.namespace_ls` result.
 *
 * @param {object} state
 * @param {{uri?: string, children?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyNamespaceLs(state, result) {
  return {
    ...state,
    namespace: {
      ...state.namespace,
      children: Array.isArray(result?.children) ? result.children : [],
      treeEntries: [],
      matches: [],
      lastOp: `ls ${result?.uri ?? ''}`,
    },
  };
}

/**
 * Apply a `system.namespace_tree` result.
 *
 * @param {object} state
 * @param {{uri?: string, entries?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyNamespaceTree(state, result) {
  return {
    ...state,
    namespace: {
      ...state.namespace,
      children: [],
      treeEntries: Array.isArray(result?.entries) ? result.entries : [],
      matches: [],
      lastOp: `tree ${result?.uri ?? ''}`,
    },
  };
}

/**
 * Apply a `system.namespace_grep` result.
 *
 * @param {object} state
 * @param {{uri?: string, matches?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyNamespaceGrep(state, result) {
  return {
    ...state,
    namespace: {
      ...state.namespace,
      children: [],
      treeEntries: [],
      matches: Array.isArray(result?.matches) ? result.matches : [],
      lastOp: `grep ${result?.uri ?? ''}`,
    },
  };
}

/**
 * Validate a grep pattern for the console.
 *
 * The pattern is sent verbatim to the gateway, so the only client-side rule
 * is that it is non-empty after trimming.
 *
 * @param {string} pattern
 * @returns {string|null} an error message, or null when the pattern is usable
 */
export function validateGrepPattern(pattern) {
  return String(pattern ?? '').trim() ? null : 'a grep pattern is required';
}
