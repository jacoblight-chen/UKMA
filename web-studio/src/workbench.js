// Pure logic for the workbench views: monitoring, request logs, resource
// watches, context compilation and the ACL console (ADR-072/084/103/112).
//
// The same split as the rest of the studio: state transitions and input
// validation live here and are testable without a browser; only `render.js`
// produces markup, and only `app.js` touches the DOM.

/** The compile kinds `memory.compile_context` accepts (MAPI-45). */
export const COMPILE_KINDS = ['wiki', 'knowledge_graph', 'daily_report'];

/** The outcome tokens a log filter may use (ADR-103). */
export const LOG_OUTCOMES = ['ok', 'unreachable', 'auth_failed', 'budget', 'timeout'];

/** The action tokens an ACL grant may allow (ADR-068). */
export const ACL_ACTIONS = ['read', 'write', 'admin'];

/** The role tokens `system.user_create` accepts (ADR-068). */
export const ROLE_TOKENS = ['root', 'admin', 'user'];

/** The floor the gateway enforces on a watch schedule (ADR-084). */
export const WATCH_SCHEDULE_FLOOR_SECONDS = 300;

/**
 * Apply a `system.metrics` snapshot beyond the health block.
 *
 * @param {object} state
 * @param {{total_success?: number, total_failure?: number, classes?: unknown[], durations?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyMetrics(state, result) {
  return {
    ...state,
    metrics: {
      totalSuccess: result?.total_success ?? 0,
      totalFailure: result?.total_failure ?? 0,
      classes: Array.isArray(result?.classes) ? result.classes : [],
      durations: Array.isArray(result?.durations) ? result.durations : [],
    },
  };
}

/**
 * Apply a `system.storage_status` result.
 *
 * @param {object} state
 * @param {{profile?: string, durable?: boolean, encryption?: string, adapters?: string[], warnings?: string[]}} result
 * @returns {object} a new state
 */
export function applyStorage(state, result) {
  return {
    ...state,
    storage: {
      profile: String(result?.profile ?? '—'),
      durable: Boolean(result?.durable),
      encryption: String(result?.encryption ?? '—'),
      adapters: Array.isArray(result?.adapters) ? result.adapters : [],
      warnings: Array.isArray(result?.warnings) ? result.warnings : [],
    },
  };
}

/**
 * Build a `gateway.logs` input from the console's form fields.
 *
 * Empty fields are omitted rather than sent (the gateway treats an absent
 * field as "no filter"); an invalid outcome or a reversed time range is
 * rejected client-side so the form cannot only produce queries it would be
 * refused.
 *
 * @param {{keyId?: string, outcome?: string, from?: string, to?: string, limit?: number, offset?: number}} fields
 * @returns {{input: object, error: string|null}}
 */
export function logsInput(fields) {
  const keyId = String(fields?.keyId ?? '').trim();
  const outcome = String(fields?.outcome ?? '').trim();
  const from = String(fields?.from ?? '').trim();
  const to = String(fields?.to ?? '').trim();
  if (outcome && !LOG_OUTCOMES.includes(outcome)) {
    return { input: {}, error: `outcome must be one of ${LOG_OUTCOMES.join(', ')}` };
  }
  if ((from && !isTimestamp(from)) || (to && !isTimestamp(to))) {
    return { input: {}, error: 'time bounds must be RFC3339 instants' };
  }
  if (from && to && from > to) {
    return { input: {}, error: 'the time range start must be before its end' };
  }
  const limit = Number(fields?.limit ?? 50);
  const offset = Number(fields?.offset ?? 0);
  const input = {};
  if (keyId) input.key_id = keyId;
  if (outcome) input.outcome = outcome;
  if (from) input.from = from;
  if (to) input.to = to;
  input.limit = Number.isFinite(limit) ? Math.max(1, Math.min(200, Math.trunc(limit))) : 50;
  input.offset = Number.isFinite(offset) && offset > 0 ? Math.trunc(offset) : 0;
  return { input, error: null };
}

/**
 * Apply a `gateway.logs` page.
 *
 * @param {object} state
 * @param {{logs?: unknown[], total?: number, limit?: number, offset?: number}} page
 * @param {{keyId?: string, outcome?: string, from?: string, to?: string}} [query]
 * @returns {object} a new state
 */
export function applyLogs(state, page, query = null) {
  return {
    ...state,
    logs: {
      rows: Array.isArray(page?.logs) ? page.logs : [],
      total: Number(page?.total ?? 0),
      limit: Number(page?.limit ?? 50),
      offset: Number(page?.offset ?? 0),
      lastQuery: query,
      error: null,
    },
  };
}

/**
 * The next/previous page offsets for the log console.
 *
 * @param {{offset: number, limit: number, total: number}} logs
 * @returns {{next: number|null, prev: number|null}}
 */
export function logPageBounds(logs) {
  const offset = Number(logs?.offset ?? 0);
  const limit = Number(logs?.limit ?? 50);
  const total = Number(logs?.total ?? 0);
  return {
    next: offset + limit < total ? offset + limit : null,
    prev: offset > 0 ? Math.max(0, offset - limit) : null,
  };
}

/**
 * Apply a `document.watch_list` page.
 *
 * @param {object} state
 * @param {{items?: unknown[]}} page
 * @returns {object} a new state
 */
export function applyWatches(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, watches: items };
}

/**
 * Build a `document.watch` input, validating against the gateway's floor
 * (ADR-084: an empty url or a sub-300s schedule is refused).
 *
 * @param {string} url
 * @param {string} sourceRef
 * @param {number} scheduleSeconds
 * @returns {{input: object, error: string|null}}
 */
export function watchInput(url, sourceRef, scheduleSeconds) {
  const urlText = String(url ?? '').trim();
  const ref = String(sourceRef ?? '').trim();
  const schedule = Number(scheduleSeconds);
  if (!urlText) return { input: {}, error: 'a watch needs a url' };
  if (!ref) return { input: {}, error: 'a watch needs a source ref' };
  if (!Number.isFinite(schedule) || schedule < WATCH_SCHEDULE_FLOOR_SECONDS) {
    return { input: {}, error: `the schedule is at least ${WATCH_SCHEDULE_FLOOR_SECONDS}s` };
  }
  return {
    input: { url: urlText, source_ref: ref, schedule_seconds: Math.trunc(schedule) },
    error: null,
  };
}

/**
 * Apply a `memory.compile_context` result.
 *
 * @param {object} state
 * @param {{kind?: string, uri?: string, title?: string, markdown?: string, sections?: unknown[]}} result
 * @returns {object} a new state
 */
export function applyCompile(state, result) {
  return {
    ...state,
    compile: {
      kind: String(result?.kind ?? '—'),
      uri: String(result?.uri ?? ''),
      title: String(result?.title ?? ''),
      markdown: String(result?.markdown ?? ''),
      sections: Array.isArray(result?.sections) ? result.sections : [],
    },
  };
}

/**
 * Build a `memory.compile_context` input (MAPI-45).
 *
 * @param {string} kind
 * @param {string} [since]
 * @returns {{input: object, error: string|null}}
 */
export function compileInput(kind, since) {
  const kindText = String(kind ?? '').trim();
  if (!COMPILE_KINDS.includes(kindText)) {
    return { input: {}, error: `kind must be one of ${COMPILE_KINDS.join(', ')}` };
  }
  const sinceText = String(since ?? '').trim();
  if (sinceText && !isTimestamp(sinceText)) {
    return { input: {}, error: 'since must be an RFC3339 instant' };
  }
  const input = { kind: kindText };
  if (sinceText) input.since = sinceText;
  return { input, error: null };
}

/**
 * Apply a `system.group_list` result.
 *
 * @param {object} state
 * @param {{groups?: unknown[]}} page
 * @returns {object} a new state
 */
export function applyAclGroups(state, page) {
  const groups = Array.isArray(page?.groups) ? page.groups : [];
  return {
    ...state,
    acl: { ...state.acl, groups, members: null },
  };
}

/**
 * Select an ACL group for member management.
 *
 * @param {object} state
 * @param {string} groupId
 * @returns {object} a new state
 */
export function selectAclGroup(state, groupId) {
  const id = String(groupId ?? '').trim();
  return {
    ...state,
    acl: { ...state.acl, selectedGroupId: id || null, members: null },
  };
}

/**
 * Apply a `system.group_members` result.
 *
 * @param {object} state
 * @param {{group_id?: string, members?: string[]}} result
 * @returns {object} a new state
 */
export function applyAclMembers(state, result) {
  return {
    ...state,
    acl: {
      ...state.acl,
      members: Array.isArray(result?.members) ? result.members : null,
    },
  };
}

/**
 * Validate an `system.acl_grant` input before it is sent.
 *
 * The prefix must be a `ukma://` address (the grammar the gateway
 * resolves); the actions must be a non-empty subset of the action tokens;
 * a group target is optional.
 *
 * @param {{accountId?: string, grantId?: string, prefix?: string, actions?: string[], group?: string}} fields
 * @returns {string|null} an error message, or null when the input is valid
 */
export function validateAclGrant(fields) {
  if (!String(fields?.accountId ?? '').trim()) return 'an account id is required';
  if (!String(fields?.grantId ?? '').trim()) return 'a grant id is required';
  const prefix = String(fields?.prefix ?? '').trim();
  if (!prefix.startsWith('ukma://')) return 'the prefix must be a ukma:// address';
  const actions = Array.isArray(fields?.actions) ? fields.actions : [];
  if (actions.length === 0) return 'at least one action is required';
  if (!actions.every((token) => ACL_ACTIONS.includes(token))) {
    return `actions must be a subset of ${ACL_ACTIONS.join(', ')}`;
  }
  return null;
}

/**
 * Record a grant issued from this console (the server has no grant-list
 * operation, so the console tracks what it issued and labels it as such).
 *
 * @param {object} state
 * @param {{grant_id?: string, prefix?: string, group?: string|null, actions?: string[]}} grant
 * @returns {object} a new state
 */
export function recordAclGrant(state, grant) {
  return {
    ...state,
    acl: {
      ...state.acl,
      grants: [
        {
          grantId: String(grant?.grant_id ?? ''),
          prefix: String(grant?.prefix ?? ''),
          group: grant?.group ?? null,
          actions: Array.isArray(grant?.actions) ? grant.actions : [],
          revoked: false,
        },
        ...state.acl.grants,
      ],
    },
  };
}

/**
 * Mark a console-issued grant as revoked (or drop it when unknown).
 *
 * @param {object} state
 * @param {string} grantId
 * @returns {object} a new state
 */
export function markAclGrantRevoked(state, grantId) {
  const id = String(grantId ?? '').trim();
  return {
    ...state,
    acl: {
      ...state.acl,
      grants: state.acl.grants.map((grant) =>
        grant.grantId === id ? { ...grant, revoked: true } : grant,
      ),
    },
  };
}

/**
 * Validate an RFC3339 instant without importing a date library.
 *
 * @param {string} text
 * @returns {boolean}
 */
function isTimestamp(text) {
  return /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?$/.test(
    String(text ?? ''),
  );
}
