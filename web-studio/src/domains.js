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
 * Validate a namespace *resource* URI for the write forms.
 *
 * The write ops address a specific resource, so beyond the tenant and project
 * a domain segment and an entity are required; a bare `ukma://t/p` is
 * rejected rather than sent.
 *
 * @param {string} uri
 * @returns {string|null} an error message, or null when the resource URI is valid
 */
export function validateNamespaceResourceUri(uri) {
  const base = validateNamespaceUri(uri);
  if (base) return base;
  const rest = String(uri ?? '').trim().replace(/^ukma:\/\//, '');
  const segments = rest.split('/').filter((segment) => segment !== '');
  if (segments.length < 4) return 'a namespace resource URI needs a domain and an entity';
  return null;
}

/**
 * Build a `NamespaceRef` from a validated namespace URI (R5: own scope).
 *
 * `ukma://<tenant>/<project>/<domain>/<entity...>` →
 * `{ path, domain, entity_id }`; `path` is the canonical URI verbatim,
 * `domain` is the segment after tenant/project, and `entity_id` is the rest.
 *
 * @param {string} uri
 * @returns {{path: string, domain: string, entity_id: string}}
 */
export function namespaceRefFromUri(uri) {
  const text = String(uri ?? '').trim();
  const rest = text.replace(/^ukma:\/\//, '');
  const segments = rest.split('/');
  return {
    path: text,
    domain: segments.length >= 3 ? segments[2] : '',
    entity_id: segments.length >= 4 ? segments.slice(3).join('/') : '',
  };
}

/**
 * Apply a namespace *write* op result (write, edit, move, remove, copy,
 * mkdir, set_attrs).
 *
 * The write receipt is stored as `lastWrite` for the console to display; the
 * lastOp line is set to `<op> <resource>`.
 *
 * @param {object} state
 * @param {{data?: unknown}} result
 * @param {string} op
 * @returns {object} a new state
 */
export function applyNamespaceWrite(state, result, op) {
  const data = result?.data ?? {};
  const target =
    data?.uri ??
    data?.resource ??
    data?.path ??
    (data?.resource ? data.resource : '');
  return {
    ...state,
    namespace: {
      ...state.namespace,
      lastOp: `${op} ${target}`,
      lastWrite: { op, data },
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

// The ten maintenance job kinds the gateway will run synchronously
// (`system.run_job`). Mirrors `memory_domain::jobs::JobKind::ALL`.
export const JOB_KINDS = [
  'ttl_sweep',
  'fsrs_refresh',
  'entropy_candidate_scan',
  'consolidation',
  'reconsolidation_close',
  'translation_cache_warm',
  'index_rebuild',
  'stale_knowledge_ref_scan',
  'procedure_review',
  'watch_refresh',
];

/**
 * Validate a `system.run_job` request. The kind token is required; the
 * gateway rejects an unknown token as `INVALID_ARGUMENT`, so the console
 * only enforces that the operator picked a non-empty known kind.
 *
 * @param {{kind?: unknown}} fields
 * @returns {string|null} an error message, or null when the request is valid
 */
export function validateJobRun(fields) {
  const kind = String(fields?.kind ?? '').trim();
  if (!kind) return 'a job kind is required';
  if (!JOB_KINDS.includes(kind)) return 'pick one of the available job kinds';
  return null;
}

/**
 * Apply a `system.run_job` outcome to the console state. The run is
 * synchronous, so the receipt carries the `job_id`, kind, status, summary
 * and touched/checkpoint counts.
 *
 * @param {object} state
 * @param {object} result the raw gateway result (`{data}`)
 * @returns {object} a new state
 */
export function applyJobRun(state, result) {
  const data = result?.data ?? {};
  return {
    ...state,
    jobRunResult: data,
    error: null,
  };
}
