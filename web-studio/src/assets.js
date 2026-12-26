// Knowledge-asset consoles (admin surface) — pure logic layer (I-3).
//
// Each family section owns its input validation, page application, scope
// gates, and the envelope inputs it sends. No DOM here: render.js draws,
// app.js wires. A family section may grow to ~1000 lines before it splits
// into assets_<family>.js (D2).
//
// Wire shapes follow the domain request structs (memory-domain): the value
// handed to `client.call` is the serialised request struct itself, so a
// wrapped struct (`StoreEpisode { input }`) is sent as `{ input: { … } }`.

import { capabilities } from './permissions.js';

// ---- shared vocabulary (registry / domain wire tokens) ----

/** Memory record kinds (memory-domain `MemoryKind` wire tokens). */
export const MEMORY_KINDS = ['working', 'episodic', 'semantic', 'procedural'];

/** Episode types (`EpisodeType`, snake_case wire tokens). */
export const EPISODE_TYPES = [
  'conversation_turn',
  'tool_execution',
  'reflection',
  'folded_subagent',
];

/** Episode outcomes (`EpisodeOutcome` wire tokens). */
export const EPISODE_OUTCOMES = ['success', 'partial', 'failure'];

/**
 * Honest note under the fact form: `memory.propose_fact` enters the review
 * queue; nothing is stored until a reviewer verifies (memory:review).
 */
export const MEMORY_FACT_REVIEW_NOTE =
  'A proposed fact is not stored: it enters the review queue and becomes a semantic record only after a reviewer verifies it.';

/**
 * Honest note under the forget action: `memory.forget` is a tombstone, not a
 * physical delete (ADR-028/029). Source artifacts and verified trace links
 * survive; the gateway may refuse a deletion (DELETION_BLOCKED, legal hold)
 * and the refusal is shown as-is, never retried.
 */
export const MEMORY_FORGET_TOMBSTONE_NOTE =
  'Forgetting is a tombstone, not a physical delete: source artifacts and verified trace links survive, and the gateway may refuse a blocked deletion.';

// ---- idempotency keys ----

/**
 * Build the studio's idempotency key for a mutation. Every write carries one
 * (registry `Idempotency::Required`), and a retried click with the same key
 * must not double-apply.
 *
 * @param {string} family
 * @param {string} action
 * @param {string} [targetId] a stable target id when the action is about one
 * @returns {string}
 */
export function idempotencyKey(family, action, targetId) {
  const suffix = targetId ? targetId : `t${Date.now()}`;
  return `studio-admin-${family}-${action}-${suffix}`;
}

/**
 * The idempotency key for a generic-invoke panel call. Attaching a key to
 * every generic invoke is safe: the gateway's gate fires only on
 * `Idempotency::Required` ops (a key on a `not_required` op is ignored), so
 * this unblocks the Required ones without changing the others. The key is
 * derived from the (operation, payload) identity — a retried call with the
 * same payload dedupes (never double-applies), while a changed payload is a
 * different key (never an IDEMPOTENCY_CONFLICT).
 *
 * @param {string} operationId
 * @param {object} input
 * @returns {string}
 */
export function genericInvokeKey(operationId, input) {
  return idempotencyKey(operationId, 'invoke', JSON.stringify(input ?? {}));
}

/**
 * Look up the template value at a dotted field path (undefined when the path
 * does not exist in the template).
 *
 * @param {unknown} template
 * @param {string} path
 * @returns {unknown}
 */
export function templateLookup(template, path) {
  let node = template;
  for (const part of path.split('.')) {
    if (node === null || typeof node !== 'object') return undefined;
    node = node[part];
  }
  return node;
}

/**
 * Write a value at a dotted field path, creating intermediate objects.
 *
 * @param {object} target
 * @param {string} path
 * @param {unknown} value
 */
function setByPath(target, path, value) {
  const parts = path.split('.');
  let node = target;
  for (let i = 0; i < parts.length - 1; i += 1) {
    if (node[parts[i]] === null || typeof node[parts[i]] !== 'object') {
      node[parts[i]] = {};
    }
    node = node[parts[i]];
  }
  node[parts[parts.length - 1]] = value;
}

/**
 * Coerce one form field's raw string to the type its template value has:
 * numbers stay numbers, booleans stay booleans, a null field sends null when
 * left empty, a string list splits on commas, and a list of records is
 * parsed as JSON (the only field whose control is a JSON textarea — there is
 * no faithful multi-input form for a list of arbitrary records).
 *
 * @param {unknown} tplValue the template value at the field's path
 * @param {string} raw       the raw form value
 * @returns {unknown}
 */
export function coerceOpValue(tplValue, raw) {
  if (Array.isArray(tplValue)) {
    if (tplValue.every((v) => typeof v === 'string')) {
      return String(raw)
        .split(',')
        .map((s) => s.trim())
        .filter((s) => s !== '');
    }
    const parsed = JSON.parse(String(raw));
    if (!Array.isArray(parsed)) throw new Error('not an array');
    return parsed;
  }
  if (typeof tplValue === 'number') {
    if (String(raw).trim() === '') return null;
    const n = Number(raw);
    if (!Number.isFinite(n)) throw new Error('not a number');
    return n;
  }
  if (typeof tplValue === 'boolean') return raw === 'true';
  if (tplValue === null || tplValue === undefined) {
    return String(raw).trim() === '' ? null : String(raw);
  }
  return String(raw);
}

/** A record-row field name: `<list path>.<row index>.<field>`. */
const ROW_FIELD_RE = /^(.+)\.(\d+)\.([^.]+)$/;

/** Whether a template value is a non-empty list of records (a row table). */
function isRecordList(value) {
  return (
    Array.isArray(value) &&
    value.length > 0 &&
    value.every((v) => v !== null && typeof v === 'object' && !Array.isArray(v))
  );
}

/**
 * Rebuild a generic operation's request body from its structured form: start
 * from a copy of the template (so untouched fields keep their default), then
 * overwrite each field with the coerced form value. Record lists rendered as
 * row tables contribute their indexed fields (`<path>.<row>.<field>`): rows
 * are re-collected in index order, a fully empty row is dropped, and each
 * cell is coerced against the template record's field type. A `null` template
 * (ops that take no input) yields `null` and reads no fields. Throws on an
 * invalid record-list or number field; the caller turns that into a named
 * refusal.
 *
 * @param {unknown} template the parsed `data-template`
 * @param {Iterable<[string, string]>} entries FormData entries
 * @returns {unknown} the request body
 */
export function buildGenericInput(template, entries) {
  if (template === null || template === undefined) return null;
  if (typeof template !== 'object' || Array.isArray(template)) {
    throw new Error('the template must be an object or null');
  }
  const input = JSON.parse(JSON.stringify(template));
  // Row-table cells are collected separately: the template's default records
  // must not survive a shorter row set, and an added row's cells coerce
  // against the template record's field types, not against `undefined`.
  const rowSets = new Map();
  for (const [name, raw] of entries) {
    if (name === 'input') continue;
    const match = ROW_FIELD_RE.exec(name);
    const base = match ? templateLookup(template, match[1]) : undefined;
    if (match && isRecordList(base)) {
      let fields = rowSets.get(match[1]);
      if (!fields) {
        fields = new Map();
        rowSets.set(match[1], fields);
      }
      let row = fields.get(Number(match[2]));
      if (!row) {
        row = {};
        fields.set(Number(match[2]), row);
      }
      row[match[3]] = raw;
      continue;
    }
    setByPath(input, name, coerceOpValue(templateLookup(template, name), raw));
  }
  for (const [basePath, rows] of rowSets) {
    const shape = templateLookup(template, basePath)[0];
    const records = [...rows.keys()]
      .sort((a, b) => a - b)
      .map((index) => {
        const record = {};
        for (const [field, raw] of Object.entries(rows.get(index))) {
          record[field] = coerceOpValue(shape[field], raw);
        }
        return record;
      })
      // A row the operator added and left blank carries no record.
      .filter((record) =>
        Object.values(record).some((value) => value !== '' && value !== null),
      );
    setByPath(input, basePath, records);
  }
  return input;
}

/**
 * Collect the db-config connection rows from form entries named
 * `dbconn<i>_<field>`. Rows come back in index order; a row with no fields at
 * all is skipped (a removed row leaves no trace).
 *
 * @param {Iterable<[string, string]>} entries FormData entries
 * @returns {Array<{engine: string, endpoint: string, database: string, credential_env?: string}>}
 */
export function collectDbConnRows(entries) {
  const rows = new Map();
  for (const [name, raw] of entries) {
    const m = /^dbconn(\d+)_(engine|endpoint|database|credential_env)$/.exec(name);
    if (!m) continue;
    const idx = Number(m[1]);
    if (!rows.has(idx)) {
      rows.set(idx, { engine: 'sqlite', endpoint: '', database: '', credential_env: '' });
    }
    rows.get(idx)[m[2]] = String(raw).trim();
  }
  return [...rows.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, row]) => {
      const out = { engine: row.engine, endpoint: row.endpoint, database: row.database };
      if (row.credential_env) out.credential_env = row.credential_env;
      return out;
    });
}

/**
 * Parse the runtime-key value form into a typed JSON value. The typed fields
 * cover strings, numbers and booleans; objects/arrays go through the JSON
 * field (type "json"). Throws on an invalid number or JSON value.
 *
 * @param {string} type    one of string | number | boolean | json
 * @param {string} text    the typed value field
 * @param {string} jsonRaw the JSON escape field
 * @returns {unknown}
 */
export function parseConfigValue(type, text, jsonRaw) {
  const raw = String(text ?? '').trim();
  if (type === 'number') {
    if (raw === '') throw new Error('empty');
    const n = Number(raw);
    if (!Number.isFinite(n)) throw new Error('not a number');
    return n;
  }
  if (type === 'boolean') return raw === 'true';
  if (type === 'json') return JSON.parse(String(jsonRaw ?? ''));
  return String(text ?? '');
}

/**
 * The idempotency key for a chat turn (`memory.chat` is
 * `Idempotency::Required` in the registry). A repeated identical turn in the
 * same session dedupes to the first result (no double turn); a different
 * message is a different key (no IDEMPOTENCY_CONFLICT).
 *
 * @param {string|null} sessionId
 * @param {string} message
 * @returns {string}
 */
export function chatTurnKey(sessionId, message) {
  return idempotencyKey('memory', 'chat', `${sessionId ?? 'default'}:${message}`);
}

// ---- scope gates (delegated to the permission layer) ----

/** Creating episodes/facts, linking code: `memory:write` + `memory:read`. */
export function canUseMemoryForms(scopes) {
  return capabilities(scopes).canManageMemoryAssets;
}

/** Forgetting a record: `memory:forget`. */
export function canForgetMemory(scopes) {
  return capabilities(scopes).canDelete;
}

/** Setting validity: `memory:review`. */
export function canReviewMemory(scopes) {
  return capabilities(scopes).canReview;
}

// ---- memory family: validation ----

const asText = (value) => String(value ?? '').trim();

/**
 * Validate an episode-creation form.
 *
 * @param {object} fields
 * @returns {string|null} an error, or null when the form is complete
 */
export function validateMemoryEpisode(fields) {
  const sessionId = asText(fields.sessionId);
  if (!sessionId) return 'a session id is required';
  const episodeType = asText(fields.episodeType);
  if (!EPISODE_TYPES.includes(episodeType)) {
    return `episode type must be one of ${EPISODE_TYPES.join(', ')}`;
  }
  const summary = asText(fields.summary);
  if (!summary) return 'a summary is required';
  const outcome = fields.outcome == null || asText(fields.outcome) === '' ? null : asText(fields.outcome);
  if (outcome !== null && !EPISODE_OUTCOMES.includes(outcome)) {
    return 'outcome must be success, partial, or failure';
  }
  return null;
}

/**
 * Validate a fact-creation form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateMemoryFact(fields) {
  if (!asText(fields.subjectId)) return 'a subject id is required';
  if (!asText(fields.predicate)) return 'a predicate is required';
  if (!asText(fields.object)) return 'an object is required';
  if (fields.confidence == null || asText(fields.confidence) === '') {
    return 'a confidence in [0,1] is required';
  }
  const confidence = Number(fields.confidence);
  if (!Number.isFinite(confidence) || confidence < 0 || confidence > 1) {
    return 'confidence must be a number in [0,1]';
  }
  return null;
}

/**
 * Validate a validity form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateMemoryValidity(fields) {
  if (!asText(fields.id)) return 'a record id is required';
  if (typeof fields.applicable !== 'boolean') return 'an applicable state is required';
  return null;
}

/**
 * Validate a code-link form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateMemoryCodeLink(fields) {
  if (!asText(fields.memoryRef)) return 'a memory ref is required';
  if (!asText(fields.codeRef)) return 'a code ref is required';
  const kind = asText(fields.kind);
  if (kind !== 'implements' && kind !== 'references') {
    return 'a link kind (implements or references) is required';
  }
  return null;
}

/**
 * Validate a code-unlink form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateMemoryCodeUnlink(fields) {
  if (!asText(fields.linkId)) return 'a link id is required';
  return null;
}

// ---- memory family: envelope inputs ----

/**
 * Build the `memory.store_episode` input (the `StoreEpisode` struct: the
 * episode is wrapped in `input`) plus its idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryEpisodeInput(fields) {
  // `EpisodeInput` marks `evidence` and `outcome` as required (the wire schema's
  // `required` array), so both must always be present. `outcome` has no "none"
  // variant, so the form's "—" placeholder (an unspecified outcome) maps to
  // `success` — the neutral default — rather than being omitted.
  const outcome = asText(fields.outcome);
  const input = {
    session_id: asText(fields.sessionId),
    agent_id: asText(fields.agentId) || 'web-studio',
    agent_depth: 0,
    episode_type: asText(fields.episodeType),
    summary: asText(fields.summary),
    full_text_ref: null,
    // The caller's key facts (one per line in the tree-write form) travel
    // as `key_facts`; blank lines are dropped, not stored as empty facts.
    key_facts: Array.isArray(fields.keyFacts)
      ? fields.keyFacts.map((fact) => asText(fact)).filter(Boolean)
      : [],
    source_refs: [],
    importance_score: 0.5,
    language: 'en',
    outcome: outcome === 'success' || outcome === 'partial' || outcome === 'failure' ? outcome : 'success',
    evidence: [],
  };
  return {
    input: { input },
    idempotencyKey: idempotencyKey('memory', 'store_episode'),
  };
}

/**
 * Build the `memory.propose_fact` input (`ProposeFact` struct: wrapped in
 * `input`; the subject is a `Ref`) plus its idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryFactInput(fields) {
  const input = {
    subject: {
      id: asText(fields.subjectId),
      kind: asText(fields.subjectKind) || 'semantic',
      revision: asText(fields.subjectRevision) || 'v1',
    },
    predicate: asText(fields.predicate),
    object: asText(fields.object),
    language: 'en',
    evidence: [],
    confidence: Number(fields.confidence),
  };
  return {
    input: { input },
    idempotencyKey: idempotencyKey('memory', 'propose_fact'),
  };
}

/**
 * Build the `memory.validity_set` input (`ValiditySet` struct, flat) plus its
 * idempotency key. The `expected_etag` travels in the envelope context.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryValidityInput(fields) {
  const input = {
    memory_ref: asText(fields.id),
    applicable: Boolean(fields.applicable),
  };
  const reason = asText(fields.reason);
  if (reason) input.reason = reason;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'validity_set', asText(fields.id)),
  };
}

/**
 * Build the `memory.forget` input (`ForgetMemory` struct, flat; the struct
 * itself carries `expected_etag`).
 *
 * @param {object} fields
 * @param {object} record the selected record ({ id, kind, etag })
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryForgetInput(fields, record) {
  const input = {
    memory: {
      id: asText(fields.id) || asText(record?.id),
      kind: asText(record?.kind) || 'episodic',
      revision: asText(record?.etag) || 'v1',
    },
    reason: asText(fields.reason) || 'removed from the studio',
    expected_etag: asText(record?.etag),
  };
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'forget', asText(fields.id) || asText(record?.id)),
  };
}

/**
 * Build the `memory.code_link` input (`MemoryCodeLink` struct, flat) plus its
 * idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryCodeLinkInput(fields) {
  const input = {
    memory_ref: asText(fields.memoryRef),
    code_ref: asText(fields.codeRef),
    kind: asText(fields.kind),
  };
  const confidence = fields.confidence == null || asText(fields.confidence) === ''
    ? null
    : Number(fields.confidence);
  if (confidence !== null && Number.isFinite(confidence)) input.confidence = confidence;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'code_link', asText(fields.memoryRef)),
  };
}

/**
 * Build the `memory.code_unlink` input (`MemoryCodeUnlink` struct, flat) plus
 * its idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function memoryCodeUnlinkInput(fields) {
  const input = { link_id: asText(fields.linkId) };
  const reason = asText(fields.reason);
  if (reason) input.reason = reason;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'code_unlink', asText(fields.linkId)),
  };
}

// ---- memory family: list page ----

/** Page size for the asset lists. */
export const ASSET_PAGE_SIZE = 50;

/**
 * Build the `memory.list` input for the asset list.
 *
 * @param {string|null} cursor the cursor from the previous page
 * @param {string[]} kinds kind filter; empty = all kinds
 * @param {boolean} [tenantWide] when true, widen the list to the whole
 *   tenant/project (MAPI-31); only set when `memory:tenant_admin` is granted
 * @returns {object}
 */
export function memoryListInput(cursor, kinds = [], tenantWide = false) {
  const input = {
    kinds: [...kinds],
    page: { limit: ASSET_PAGE_SIZE },
  };
  if (cursor) input.page.cursor = cursor;
  if (tenantWide) input.tenant_wide = true;
  return input;
}

/**
 * Apply a `memory.list` page to the tree state (reset semantics: a filtered
 * list starts a fresh accumulation; the cursor is kept for "load more").
 *
 * @param {object} state
 * @param {object} page
 * @returns {object} a new state
 */
export function applyMemoryList(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return {
    ...state,
    treeItems: items,
    treeCursor: page?.next_cursor ?? null,
    treeTotal: Number(page?.total ?? 0),
  };
}

// ---- sessions family (admin surface, design §5.2) ----
//
// Appending and committing need `memory:write` (they extend or archive the
// audit trail); deleting is a separate scope (`memory:session_manage`) —
// a principal with write but without session_manage sees append/commit and
// no delete control (I-4: no button that always fails).

/** Turn roles `memory.session_append` accepts (MAPI-29). */
export const SESSION_TURN_ROLES = ['user', 'assistant', 'tool', 'system'];

/**
 * Honest note under the delete action: `memory.session_delete` is a
 * tombstone recorded in the deletion ledger (MAPI-33) — the turns are not
 * physically destroyed, the audit trail survives, and the ledger entry
 * keeps the action traceable.
 */
export const SESSION_DELETE_TOMBSTONE_NOTE =
  'Deleting a session is a tombstone recorded in the deletion ledger: the turns are not physically destroyed and the audit trail survives.';

/**
 * Append or commit to a session: `memory:write` + `memory:read`.
 *
 * @param {string[]} scopes
 * @returns {boolean}
 */
export function canManageSessions(scopes) {
  return capabilities(scopes).canManageSessions;
}

/** Delete a session: `memory:session_manage` + `memory:read` (a separate gate from writing). */
export function canDeleteSessions(scopes) {
  return capabilities(scopes).canDeleteSessions;
}

// ---- sessions family: validation ----

/**
 * Validate a session-append form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateSessionAppend(fields) {
  if (!asText(fields.sessionId)) return 'a session is required to append a turn';
  const role = asText(fields.role);
  if (!SESSION_TURN_ROLES.includes(role)) {
    return `role must be one of ${SESSION_TURN_ROLES.join(', ')}`;
  }
  if (!asText(fields.content)) return 'a turn body is required';
  return null;
}

/**
 * Validate a session-commit form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateSessionCommit(fields) {
  if (!asText(fields.sessionId)) return 'a session is required to commit';
  if (fields.retainRecentTurns != null && asText(fields.retainRecentTurns) !== '') {
    const retain = Number(fields.retainRecentTurns);
    if (!Number.isFinite(retain) || !Number.isInteger(retain) || retain < 0) {
      return 'retain recent turns must be a non-negative integer';
    }
  }
  return null;
}

/**
 * Validate a session-delete form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateSessionDelete(fields) {
  if (!asText(fields.sessionId)) return 'a session is required to delete';
  if (!asText(fields.reason)) return 'a reason is required and is recorded in the deletion ledger';
  return null;
}

// ---- sessions family: input builders (flat wire, no wrap) ----

/**
 * Build the `memory.session_append` input (MAPI-29).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function sessionAppendInput(fields) {
  // `index: null` appends at the end; the field is required on the wire.
  return {
    input: {
      session_id: asText(fields.sessionId),
      role: asText(fields.role),
      text: asText(fields.content),
      index: null,
    },
    idempotencyKey: idempotencyKey('memory', 'session_append', asText(fields.sessionId)),
  };
}

/**
 * Build the `memory.session_commit` input (MAPI-32).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function sessionCommitInput(fields) {
  const input = {
    session_id: asText(fields.sessionId),
    retain_recent_turns: null,
    extract: fields.extract === true || asText(fields.extract) === 'true',
  };
  if (asText(fields.retainRecentTurns) !== '') {
    input.retain_recent_turns = Number(fields.retainRecentTurns);
  }
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'session_commit', asText(fields.sessionId)),
  };
}

/**
 * Build the `memory.session_delete` input (MAPI-33).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function sessionDeleteInput(fields) {
  return {
    input: {
      session_id: asText(fields.sessionId),
      reason: asText(fields.reason),
    },
    idempotencyKey: idempotencyKey('memory', 'session_delete', asText(fields.sessionId)),
  };
}

// ---- sessions family: appliers ----

/**
 * Apply a `memory.session_append` receipt: bump the selected session's turn
 * count and etag. A duplicate append (`appended: false`) is an idempotent
 * retry — the count is not bumped again.
 *
 * @param {object} state
 * @param {{session_id?: string, index?: number, etag?: string, appended?: boolean}} receipt
 * @returns {object} a new state
 */
export function applyTurnReceipt(state, receipt) {
  const selected = state.selectedSession;
  if (!selected || selected.session_id !== receipt?.session_id) return state;
  return {
    ...state,
    selectedSession: {
      ...selected,
      turn_count: receipt.appended === false ? selected.turn_count : Number(selected.turn_count ?? 0) + 1,
      etag: String(receipt.etag ?? selected.etag),
    },
  };
}

/**
 * Apply a `memory.session_commit` receipt: the session keeps its etag, and
 * the archive facts land on the selected view.
 *
 * @param {object} state
 * @param {{session_id?: string, archived_through?: number|null, archive_uri?: string|null, etag?: string}} receipt
 * @returns {object} a new state
 */
export function applySessionCommit(state, receipt) {
  const selected = state.selectedSession;
  if (!selected || selected.session_id !== receipt?.session_id) return state;
  return {
    ...state,
    selectedSession: {
      ...selected,
      archived_through: receipt.archived_through ?? null,
      archives: receipt.archive_uri ? [...(selected.archives ?? []), receipt.archive_uri] : selected.archives ?? [],
      etag: String(receipt.etag ?? selected.etag),
    },
  };
}

/**
 * Apply a `memory.session_delete` receipt: the selected session becomes a
 * tombstone (`state: deleted`) while the list row keeps its identity.
 *
 * @param {object} state
 * @param {{session_id?: string, tombstoned_at?: string, deletion_ledger_ref?: string}} receipt
 * @returns {object} a new state
 */
export function applySessionDeletion(state, receipt) {
  const selected = state.selectedSession;
  if (!selected || selected.session_id !== receipt?.session_id) return state;
  return {
    ...state,
    selectedSession: {
      ...selected,
      state: 'deleted',
      deletion_ledger_ref: String(receipt.deletion_ledger_ref ?? ''),
      updated_at: String(receipt.tombstoned_at ?? selected.updated_at),
    },
    sessions: (state.sessions ?? []).map((session) =>
      session.session_id === receipt?.session_id ? { ...session, state: 'deleted' } : session,
    ),
  };
}

// ---- working blocks family (admin surface, design §5.5) ----
//
// Working memory is session/agent scoped and protected by the Context Budget
// (spec §23): a write is refused when it would exceed the budget
// (`RESOURCE_LIMIT`), and an eviction must be *planned* first — the operator
// never deletes a block on a hunch. `memory.evaluate_eviction` is a
// manage-level probe that lists the candidates a policy would evict; a
// protected or task-state block is never a candidate.

/** Working-block kinds (`BlockKind`, snake_case wire tokens). */
export const WORKING_BLOCK_TYPES = [
  'task_state',
  'tool_output',
  'recent_message',
  'active_context',
  'folded_result',
];

/**
 * Honest note under the working console: the working set is bounded by the
 * Context Budget, so a removal should be preceded by an eviction plan
 * (`memory.evaluate_eviction`, `memory:manage`) rather than a direct delete.
 */
export const WORKING_BUDGET_NOTE =
  'Working memory is protected by the Context Budget: a write that would exceed it is refused (RESOURCE_LIMIT), and a removal should be preceded by an eviction plan (memory.evaluate_eviction) rather than a direct delete.';

/**
 * Put or remove a working block: `memory:write` + `memory:read`.
 *
 * @param {string[]} scopes
 * @returns {boolean}
 */
export function canManageWorking(scopes) {
  return capabilities(scopes).canManageWorking;
}

/** Plan an eviction: `memory:manage` (a probe, independent of writing). */
export function canEvaluateEviction(scopes) {
  return capabilities(scopes).canEvaluateEviction;
}

// ---- working blocks family: validation ----

/**
 * Validate a working-block put form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateWorkingPut(fields) {
  if (!asText(fields.sessionId)) return 'a session id is required to write a working block';
  if (!asText(fields.agentId)) return 'an agent id is required to write a working block';
  const blockType = asText(fields.blockType);
  if (!WORKING_BLOCK_TYPES.includes(blockType)) {
    return `block type must be one of ${WORKING_BLOCK_TYPES.join(', ')}`;
  }
  if (!asText(fields.content)) return 'block content is required';
  if (!asText(fields.language)) return 'a BCP-47 language tag is required';
  const priority = Number(fields.priority);
  if (!Number.isFinite(priority) || priority < 0 || priority > 1) {
    return 'priority must be a number in [0,1]';
  }
  if (asText(fields.ttl) !== '') {
    const ttl = Number(fields.ttl);
    if (!Number.isFinite(ttl) || !Number.isInteger(ttl) || ttl < 0) {
      return 'the turn ttl must be a non-negative integer';
    }
  }
  return null;
}

/**
 * Validate a working-block remove form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateWorkingRemove(fields) {
  if (!asText(fields.blockId)) return 'a block id is required to remove a working block';
  return null;
}

/**
 * Validate an eviction-plan form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateEviction(fields) {
  if (!asText(fields.sessionId)) return 'a session id is required to plan an eviction';
  if (!asText(fields.agentId)) return 'an agent id is required to plan an eviction';
  const required = Number(fields.requiredTokens);
  if (!Number.isFinite(required) || !Number.isInteger(required) || required < 0) {
    return 'required tokens must be a non-negative integer';
  }
  return null;
}

// ---- working blocks family: input builders (wire shapes follow memory-domain) ----

/**
 * Build the `memory.list_working_blocks` input (MAPI-04).
 *
 * @param {string|null} cursor
 * @param {number} [limit]
 * @param {object} scope `{ sessionId, agentId }`
 * @returns {object}
 */
export function workingListInput(cursor, limit = ASSET_PAGE_SIZE, scope = {}) {
  return {
    session_id: asText(scope.sessionId),
    agent_id: asText(scope.agentId),
    page: { cursor: cursor ?? null, limit },
  };
}

/**
 * Build the `memory.put_working_block` input (MAPI-03). The request is a
 * wrapped struct (`PutWorkingBlock { input, automatic }`).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function workingPutInput(fields) {
  return {
    input: {
      input: {
        session_id: asText(fields.sessionId),
        agent_id: asText(fields.agentId),
        block_type: asText(fields.blockType),
        content: asText(fields.content),
        language: asText(fields.language),
        priority: Number(fields.priority),
        protected: fields.protected === true,
        expires_after_turns: asText(fields.ttl) === '' ? null : Number(fields.ttl),
      },
      automatic: false,
    },
    idempotencyKey: idempotencyKey(
      'memory',
      'put_working_block',
      `${asText(fields.sessionId)}/${asText(fields.agentId)}`,
    ),
  };
}

/**
 * Build the `memory.remove_working_block` input (MAPI-05). The block is a
 * `Ref { id, kind, revision }` and the caller etag is the observed revision.
 *
 * @param {object} fields
 * @param {{id?: string, revision?: string}} block the selected block's reference
 * @returns {{input: object, idempotencyKey: string}}
 */
export function workingRemoveInput(fields, block) {
  return {
    input: {
      block: {
        id: asText(block.id),
        kind: 'working',
        revision: asText(block.revision),
      },
      expected_etag: asText(block.revision),
    },
    idempotencyKey: idempotencyKey('memory', 'remove_working_block', asText(block.id)),
  };
}

/**
 * Build the `memory.evaluate_eviction` input (MAPI-24). The deterministic
 * policy is the default; `dry_run` plans without applying.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function evaluateEvictionInput(fields) {
  return {
    input: {
      agent_id: asText(fields.agentId),
      session_id: asText(fields.sessionId),
      policy_id: 'deterministic-v1',
      dry_run: fields.dryRun !== false,
      required_tokens: Number(fields.requiredTokens),
    },
    idempotencyKey: idempotencyKey(
      'memory',
      'evaluate_eviction',
      `${asText(fields.sessionId)}/${asText(fields.agentId)}`,
    ),
  };
}

// ---- working blocks family: appliers ----

/**
 * Apply a `memory.list_working_blocks` page to the working console.
 *
 * @param {object} state
 * @param {{items?: unknown[], next_cursor?: string|null}} page
 * @returns {object} a new state
 */
export function applyWorkingList(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return {
    ...state,
    assets: {
      ...state.assets,
      workingBlocks: {
        items,
        cursor: page?.next_cursor ?? null,
      },
    },
  };
}

/**
 * Apply a `memory.put_working_block` result: the new block is a `Ref`. It is
 * prepended as a minimal row (the list re-reads for full detail).
 *
 * @param {object} state
 * @param {{id?: string, kind?: string, revision?: string}} ref
 * @returns {object} a new state
 */
export function applyWorkingPut(state, ref) {
  if (!ref || typeof ref.id !== 'string') return state;
  const row = {
    reference: { id: ref.id, kind: 'working', etag: ref.revision ?? '' },
    kind: 'working',
    summary: '(newly written)',
    version: ref.revision ?? '',
    trust: null,
    token_count: null,
  };
  return {
    ...state,
    assets: {
      ...state.assets,
      workingBlocks: {
        ...state.assets.workingBlocks,
        items: [row, ...state.assets.workingBlocks.items],
      },
    },
  };
}

/**
 * Apply a `memory.remove_working_block` receipt: the block leaves the list.
 *
 * @param {object} state
 * @param {{memory?: {id?: string}}} receipt
 * @returns {object} a new state
 */
export function applyWorkingRemove(state, receipt) {
  const id = receipt?.memory?.id;
  if (!id) return state;
  return {
    ...state,
    assets: {
      ...state.assets,
      workingBlocks: {
        ...state.assets.workingBlocks,
        items: state.assets.workingBlocks.items.filter((item) => item?.reference?.id !== id),
      },
    },
  };
}

/**
 * Apply an `memory.evaluate_eviction` plan to the console (shown inline; the
 * operator sees which candidates the policy would evict before removing).
 *
 * @param {object} state
 * @param {object} plan `EvictionPlan`
 * @returns {object} a new state
 */
export function applyEvictionPlan(state, plan) {
  return {
    ...state,
    assets: {
      ...state.assets,
      workingEviction: plan ?? null,
    },
  };
}

// ---------------------------------------------------------------------------
// Privacy rules (P2 — T2.3)
//
// Privacy catalog + masking (memory-domain privacy module, MAPI-38..41).
// Flat wire request structs (deny_unknown_fields).
//
//   memory.privacy_get      { key, raw }            read  (memory:read)
//   memory.privacy_scan     { text }               read  (memory:read)
//   memory.privacy_upsert   { category, field, value }  write (memory:write)
//   memory.privacy_activate { enabled, config? }   write (memory:write)
//
// Per-operation gates cross-checked with the Rust `required_scopes` (V-4):
// get/scan = memory:read; upsert/activate = memory:write *alone* (the service
// does not require read for the write operations). There is no bulk list and
// no delete in the registry — honesty, not a bug (I-4): the console never
// renders a delete control.

/** Category tokens `memory.privacy_upsert` accepts. */
export const PRIVACY_CATEGORIES = [
  'email',
  'phone',
  'card',
  'iban',
  'secret',
  'national_id',
  'custom',
];

/**
 * Honest note under the privacy console: the registry has no bulk list and no
 * delete. `privacy_get` reads one entry by key; `privacy_upsert` can disable a
 * catalogue entry by re-cataloguing it (there is no separate remove op).
 */
export const PRIVACY_HONESTY_NOTE =
  'The privacy registry has no bulk list and no delete: look up one entry by its key (privacy_get) or catalogue a value (privacy_upsert). There is intentionally no delete button — the API has none (I-4 honesty).';

// ---- privacy family: scope gates (delegated to the permission layer) ----

/** Read a catalog entry or scan text: `memory:read`. */
export function canReadPrivacy(scopes) {
  return capabilities(scopes).canReadPrivacy;
}

/** Upsert a value or toggle masking: `memory:write` (alone, per the service). */
export function canWritePrivacy(scopes) {
  return capabilities(scopes).canWritePrivacy;
}

// ---- privacy family: validation ----

/**
 * Validate a `memory.privacy_get` form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validatePrivacyGet(fields) {
  if (!asText(fields.key)) return 'a catalog key is required to read an entry';
  return null;
}

/**
 * Validate a `memory.privacy_scan` form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validatePrivacyScan(fields) {
  if (!asText(fields.text)) return 'the text to scan is required';
  return null;
}

/**
 * Validate a `memory.privacy_upsert` form.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validatePrivacyUpsert(fields) {
  const category = asText(fields.category);
  if (!category) return 'a category is required to catalogue a value';
  if (!PRIVACY_CATEGORIES.includes(category)) {
    return `category must be one of ${PRIVACY_CATEGORIES.join(', ')}`;
  }
  if (!asText(fields.field)) return 'the field the value appears in is required';
  if (!asText(fields.value)) return 'the value to catalogue is required';
  return null;
}

/**
 * Validate a `memory.privacy_activate` form. `enabled` is a boolean, so any
 * value passes; the form always supplies one.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validatePrivacyActivate() {
  return null;
}

// ---- privacy family: input builders (wire shapes follow memory-domain) ----

/**
 * Build the `memory.privacy_get` input (MAPI-39). `raw` is sent only when set
 * (the wire default is `false`); a catalog read is not a secret dump.
 *
 * @param {string} key
 * @param {boolean} raw
 * @returns {object}
 */
export function privacyGetInput(key, raw) {
  const input = { key: asText(key) };
  if (raw) input.raw = true;
  return input;
}

/**
 * Build the `memory.privacy_scan` input (MAPI-41). Read-only: it reports
 * *where* sensitive values are (offsets), never the values.
 *
 * @param {string} text
 * @returns {object}
 */
export function privacyScanInput(text) {
  return { text: asText(text) };
}

/**
 * Build the `memory.privacy_upsert` input (MAPI-38). Flat request struct.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function privacyUpsertInput(fields) {
  return {
    input: {
      category: asText(fields.category),
      field: asText(fields.field),
      value: asText(fields.value),
    },
    idempotencyKey: idempotencyKey(
      'memory',
      'privacy_upsert',
      `${asText(fields.category)}/${asText(fields.field)}`,
    ),
  };
}

/**
 * Build the `memory.privacy_activate` input (MAPI-40). `config` is an optional
 * policy patch; the studio offers the toggle only (fields left unset keep their
 * current value server-side).
 *
 * @param {boolean} enabled
 * @returns {{input: object, idempotencyKey: string}}
 */
export function privacyActivateInput(enabled) {
  return {
    input: { enabled: enabled === true },
    idempotencyKey: idempotencyKey(
      'memory',
      'privacy_activate',
      enabled ? 'on' : 'off',
    ),
  };
}

// ---- privacy family: appliers ----

/**
 * Apply a `memory.privacy_get` entry to the console (shown inline).
 *
 * @param {object} state
 * @param {object} entry `PrivacyEntry`
 * @returns {object} a new state
 */
export function applyPrivacyGet(state, entry) {
  return {
    ...state,
    assets: {
      ...state.assets,
      privacyEntry: entry ?? null,
    },
  };
}

/**
 * Apply a `memory.privacy_scan` result to the console (shown inline: offsets
 * only, never the values).
 *
 * @param {object} state
 * @param {{detections?: unknown[], count?: number}} result `PrivacyScanResult`
 * @returns {object} a new state
 */
export function applyPrivacyScan(state, result) {
  return {
    ...state,
    assets: {
      ...state.assets,
      privacyScan: Array.isArray(result?.detections) ? result.detections : [],
      privacyScanCount:
        typeof result?.count === 'number' ? result.count : null,
    },
  };
}

/**
 * Apply a `memory.privacy_upsert` entry (the placeholder) to the console.
 *
 * @param {object} state
 * @param {object} entry `PrivacyEntryView`
 * @returns {object} a new state
 */
export function applyPrivacyUpsert(state, entry) {
  return {
    ...state,
    assets: {
      ...state.assets,
      privacyUpsert: entry ?? null,
    },
  };
}

/**
 * Apply a `memory.privacy_activate` state to the console.
 *
 * @param {object} state
 * @param {object} view `PrivacyStateView`
 * @returns {object} a new state
 */
export function applyPrivacyActivate(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      privacyState: view ?? null,
    },
  };
}

// ---- rules & recall policy (admin surface, design §5.7) ----
//
// Three ops: `memory.rule_search` (read), `memory.rule_compile` and
// `memory.recall_policy_set` (the write zone). The service is the authority on
// the section-level gate: `rule_search` needs `memory:read`; `rule_compile`
// and `recall_policy_set` need `memory:manage` *alone* (a manage-only
// principal may compile a rule or set the recall policy — it does not also
// need read). The registry has no bulk list and no delete, so the console
// never renders a delete control (I-4 honesty). Wire shapes follow
// memory-domain (flat request structs; `rule_search` nests its `query`).

/** Field tokens a rule clause reads (`RuleField`, snake_case on the wire). */
export const RULE_FIELDS = ['kind', 'language', 'summary', 'content', 'id', 'trust'];

/** Operators a rule clause uses (`RuleOp`; the tokens appear in the expression). */
export const RULE_OPS = ['==', '!=', '>=', '<=', 'contains'];

/** Recall mode tokens (`RecallMode`, snake_case on the wire). */
export const RECALL_MODES = ['exact_identity', 'relevance'];

/**
 * Expression hint under the rule-compile form: the grammar the service
 * compiles (`field op literal` clauses joined by `&&`).
 */
export const RULE_EXPRESSION_HINT =
  'Clauses are "field op literal" joined by &&; field ∈ {kind, language, summary, content, id, trust}; op ∈ {==, !=, >=, <=, contains}.';

/**
 * Honest note under the rules console: the registry has no bulk list and no
 * delete. A rule is compiled once (`rule_compile`) and searched
 * (`rule_search`); there is no remove op, so no delete control is rendered.
 */
export const RULE_HONESTY_NOTE =
  'The rule registry has no bulk list and no delete: compile a rule (rule_compile) and search the compiled rules (rule_search). There is intentionally no delete control — the API has none (I-4 honesty).';

// ---- rules family: scope gates (delegated to the permission layer) ----

/** Search the compiled rules: `memory:read`. */
export function canSearchRules(scopes) {
  return capabilities(scopes).canSearchRules;
}

/** Compile a rule or set the recall policy: `memory:manage` (alone). */
export function canManageRules(scopes) {
  return capabilities(scopes).canManageRules;
}

// ---- rules family: validation ----

/**
 * Validate a `memory.rule_search` form. At least one query field must be
 * present (an empty query matches nothing: every clause is undecidable),
 * `max_results` at least 1, and `threshold` a probability in [0, 1].
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateRuleSearch(fields) {
  const hasQuery =
    asText(fields.kind) ||
    asText(fields.summary) ||
    asText(fields.content) ||
    asText(fields.text) ||
    asText(fields.id);
  if (!hasQuery) return 'supply at least one query field (kind, summary, content, id, or text)';
  // A blank field means "use the service default", so only a supplied value
  // is validated.
  const maxResultsText = asText(fields.max_results) || null;
  const maxResults = maxResultsText == null ? 10 : Number(maxResultsText);
  if (!Number.isInteger(maxResults) || maxResults < 1) {
    return 'max_results must be a whole number of at least 1';
  }
  const thresholdText = asText(fields.threshold) || null;
  const threshold = thresholdText == null ? 0.65 : Number(thresholdText);
  if (!Number.isFinite(threshold) || threshold < 0 || threshold > 1) {
    return 'threshold must be a probability in [0, 1]';
  }
  return null;
}

/**
 * Validate a `memory.rule_compile` form. The service compiles the expression
 * and names the failing field or clause; the client only requires the three
 * non-empty fields.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateRuleCompile(fields) {
  if (!asText(fields.name)) return 'a name is required to compile a rule';
  if (!asText(fields.expression)) return 'an expression is required to compile a rule';
  if (!asText(fields.action)) return 'an action token is required to compile a rule';
  return null;
}

/**
 * Validate a `memory.recall_policy_set` form. `mode` must be a known token;
 * `fallback_allowed` is an optional checkbox.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateRecallPolicySet(fields) {
  const mode = asText(fields.mode);
  if (!RECALL_MODES.includes(mode)) {
    return `mode must be one of ${RECALL_MODES.join(', ')}`;
  }
  return null;
}

// ---- rules family: input builders (wire shapes follow memory-domain) ----

/**
 * Build the `memory.rule_search` input. The `query` carries only the fields
 * that are set (all optional on the wire); `max_results` and `threshold` use
 * the service defaults when blank.
 *
 * @param {object} fields
 * @returns {object} raw input
 */
export function ruleSearchInput(fields) {
  const query = {};
  for (const key of ['kind', 'language', 'summary', 'content', 'id', 'trust', 'text']) {
    const value = asText(fields[key]);
    if (value) query[key] = key === 'trust' ? Number(value) : value;
  }
  const maxResults = Number(fields.max_results) || 10;
  const threshold = fields.threshold === '' || fields.threshold == null
    ? 0.65
    : Number(fields.threshold);
  return { query, max_results: maxResults, threshold };
}

/**
 * Build the `memory.rule_compile` input. Flat request struct; `skill_ref` is
 * sent only when set (the referenced skill must already be registered).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function ruleCompileInput(fields) {
  const input = {
    name: asText(fields.name),
    expression: asText(fields.expression),
    action: asText(fields.action),
  };
  const skillRef = asText(fields.skill_ref);
  if (skillRef) input.skill_ref = skillRef;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'rule_compile', asText(fields.name)),
  };
}

/**
 * Build the `memory.recall_policy_set` input. Flat request struct;
 * `fallback_allowed` is sent only when true (absent defaults to false).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function recallPolicySetInput(fields) {
  const input = { mode: asText(fields.mode) };
  if (fields.fallback_allowed) input.fallback_allowed = true;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'recall_policy_set', asText(fields.mode)),
  };
}

// ---- rules family: appliers ----

/**
 * Apply a `memory.rule_search` result to the console (shown inline: the hits
 * carry provenance — the rule id, the compiled version, the matched
 * conditions).
 *
 * @param {object} state
 * @param {object} result `RuleSearchResult`
 * @returns {object} a new state
 */
export function applyRuleSearch(state, result) {
  return {
    ...state,
    assets: {
      ...state.assets,
      ruleSearch: result ?? null,
    },
  };
}

/**
 * Apply a `memory.rule_compile` result (the `RuleView`) to the console.
 *
 * @param {object} state
 * @param {object} view `RuleView`
 * @returns {object} a new state
 */
export function applyRuleCompile(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      ruleCompiled: view ?? null,
    },
  };
}

/**
 * Apply a `memory.recall_policy_set` result to the console.
 *
 * @param {object} state
 * @param {object} result `RecallPolicySetResult`
 * @returns {object} a new state
 */
export function applyRecallPolicySet(state, result) {
  return {
    ...state,
    assets: {
      ...state.assets,
      recallPolicy: result ?? null,
    },
  };
}

// ---------------------------------------------------------------------------
// Procedures (P2 — T2.5)
//
// The procedure lifecycle (memory-domain, MAPI-20..22). Write-only: the
// registry has no list and no delete — a candidate's state is observed from
// the operation responses (I-4 honesty).
//
//   memory.register_procedure_candidate  { draft }                     write (memory:procedure_write)
//   memory.review_procedure             { procedure, decision, evidence_ids, expected_etag }  write (memory:procedure_review)
//   memory.record_procedure_outcome     { procedure, success, evidence, expected_etag }      write (memory:procedure_write)
//
// Per-operation gates cross-checked with the Rust `required_scopes` (V-4):
// register + outcome = memory:procedure_write (a write-only principal may
// register and record runs without the review scope); review =
// memory:procedure_review (a review-only principal may decide without the
// write scope). `review_procedure` and `record_procedure_outcome` are
// RevisionCas: they carry the caller's observed etag and refuse a mismatch.

/** Lifecycle tokens `ProcedureView.state` reports (`ProcedureState`, snake_case). */
export const PROCEDURE_STATES = [
  'learn',
  'candidate',
  'consolidated',
  'active',
  'refining',
  'disabled',
];

/** Decision tokens `memory.review_procedure` accepts (`ProcedureDecision`). */
export const PROCEDURE_DECISIONS = ['activate', 'refine', 'disable'];

/**
 * Lifecycle hint under the procedures console: the state machine the service
 * advances a candidate through (spec §27 / §34).
 */
export const PROCEDURE_LIFECYCLE_HINT =
  'A learned candidate is consolidated, then activated for application, then refined or disabled by policy (LEARN → CONSOLIDATE → APPLY → REFINE / DISABLE).';

/**
 * Honest note under the procedures console: the registry has no list and no
 * delete. A candidate is registered (register_procedure_candidate), reviewed
 * (review_procedure) and its runs recorded (record_procedure_outcome); the
 * state is read from those responses, and there is no remove op — so no delete
 * control is rendered.
 */
export const PROCEDURE_HONESTY_NOTE =
  'The procedure registry has no bulk list and no delete: register a candidate (register_procedure_candidate), decide it (review_procedure), and record its runs (record_procedure_outcome). State is read from those responses; there is intentionally no delete control — the API has none (I-4 honesty).';

// ---- procedures family: scope gates (delegated to the permission layer) ----

/** Register a candidate or record a run: `memory:procedure_write`. */
export function canManageProcedure(scopes) {
  return capabilities(scopes).canManageProcedures;
}

/** Review a candidate (activate / refine / disable): `memory:procedure_review`. */
export function canReviewProcedure(scopes) {
  return capabilities(scopes).canReviewProcedures;
}

// ---- procedures family: validation ----

/**
 * Validate a `memory.register_procedure_candidate` form. A candidate needs a
 * name, a BCP-47 language, at least one step, and at least one piece of
 * evidence (the `evidence_supplied` precondition).
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateProcedureRegister(fields) {
  if (!asText(fields.name)) return 'a name is required to register a candidate';
  if (!asText(fields.language)) {
    return 'a BCP-47 language tag is required to register a candidate';
  }
  if (parseProcedureLines(fields.steps).length === 0) {
    return 'at least one step is required to register a candidate';
  }
  if (parseProcedureEpisodes(fields.source_episodes).length === 0) {
    return 'at least one source episode is required to register a candidate (the procedure must name the episodes it was learned from)';
  }
  if (!asText(fields.evidence_id)) {
    return 'at least one evidence id is required to register a candidate (evidence_supplied)';
  }
  if (!asText(fields.evidence_source_ref)) {
    return 'the evidence source ref is required to register a candidate (evidence_supplied)';
  }
  const confidence = Number(fields.evidence_confidence);
  if (!Number.isFinite(confidence) || confidence < 0 || confidence > 1) {
    return 'the evidence confidence must be in [0, 1]';
  }
  return null;
}

/**
 * Validate a `memory.review_procedure` form. The decision must be a known
 * token; the procedure id and the observed etag are required (RevisionCas).
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateProcedureReview(fields) {
  if (!asText(fields.procedureId)) {
    return 'a procedure id is required to review a candidate';
  }
  const decision = asText(fields.decision);
  if (!PROCEDURE_DECISIONS.includes(decision)) {
    return `decision must be one of ${PROCEDURE_DECISIONS.join(', ')}`;
  }
  if (!asText(fields.etag)) {
    return 'the observed etag is required to review a candidate (etag must match)';
  }
  return null;
}

/**
 * Validate a `memory.record_procedure_outcome` form. The procedure id and the
 * observed etag are required (RevisionCas); `success` is a boolean checkbox.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateProcedureOutcome(fields) {
  if (!asText(fields.procedureId)) {
    return 'a procedure id is required to record a run';
  }
  if (!asText(fields.etag)) {
    return 'the observed etag is required to record a run (etag must match)';
  }
  return null;
}

// ---- procedures family: input builders (wire shapes follow memory-domain) ----

/**
 * Build the `memory.register_procedure_candidate` input. The request is a
 * wrapped struct (`RegisterProcedure { draft }`); the draft carries the steps,
 * preconditions, permissions and one evidence entry, and the language.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function procedureRegisterInput(fields) {
  const input = {
    draft: {
      name: asText(fields.name),
      preconditions: parseProcedureLines(fields.preconditions),
      steps: parseProcedureLines(fields.steps),
      evidence: [
        {
          evidence_id: asText(fields.evidence_id),
          source_ref: asText(fields.evidence_source_ref),
          confidence: Number(fields.evidence_confidence),
          source_group: asText(fields.evidence_source_group),
        },
      ],
      permissions: parseProcedureCsv(fields.permissions),
      source_episodes: parseProcedureEpisodes(fields.source_episodes),
      language: asText(fields.language),
    },
  };
  return {
    input,
    idempotencyKey: idempotencyKey(
      'memory',
      'register_procedure_candidate',
      asText(fields.name),
    ),
  };
}

/**
 * Build the `memory.review_procedure` input. Flat request struct; the target
 * is a `Ref { id, kind: procedural, revision }` and the caller etag is the
 * observed revision (RevisionCas).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function procedureReviewInput(fields) {
  const input = {
    procedure: {
      id: asText(fields.procedureId),
      kind: 'procedural',
      revision: asText(fields.etag),
    },
    decision: asText(fields.decision),
    evidence_ids: parseProcedureCsv(fields.evidence_ids),
    expected_etag: asText(fields.etag),
  };
  return {
    input,
    idempotencyKey: idempotencyKey(
      'memory',
      'review_procedure',
      `${asText(fields.procedureId)}/${asText(fields.decision)}`,
    ),
  };
}

/**
 * Build the `memory.record_procedure_outcome` input. Flat request struct; the
 * target is a `Ref`, `success` is the observed outcome, and the etag is the
 * observed revision (RevisionCas).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function procedureOutcomeInput(fields) {
  const input = {
    procedure: {
      id: asText(fields.procedureId),
      kind: 'procedural',
      revision: asText(fields.etag),
    },
    success: fields.success === true,
    evidence: [],
    expected_etag: asText(fields.etag),
  };
  return {
    input,
    idempotencyKey: idempotencyKey(
      'memory',
      'record_procedure_outcome',
      `${asText(fields.procedureId)}/${fields.success ? 'ok' : 'fail'}`,
    ),
  };
}

// ---- procedures family: appliers ----

/**
 * Apply a `memory.register_procedure_candidate` result (the `ProcedureView`) to
 * the console.
 *
 * @param {object} state
 * @param {object} view `ProcedureView`
 * @returns {object} a new state
 */
export function applyProcedureRegister(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      procedureRegistered: view ?? null,
    },
  };
}

/**
 * Apply a `memory.review_procedure` result (the `ProcedureView`) to the
 * console.
 *
 * @param {object} state
 * @param {object} view `ProcedureView`
 * @returns {object} a new state
 */
export function applyProcedureReview(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      procedureReviewed: view ?? null,
    },
  };
}

/**
 * Apply a `memory.record_procedure_outcome` receipt (the `ChangeReceipt`) to
 * the console.
 *
 * @param {object} state
 * @param {object} receipt `ChangeReceipt`
 * @returns {object} a new state
 */
export function applyProcedureOutcome(state, receipt) {
  return {
    ...state,
    assets: {
      ...state.assets,
      procedureOutcome: receipt ?? null,
    },
  };
}

// ---- procedures family: local parsing helpers ----

/**
 * Split a newline-delimited field into trimmed, non-empty entries (steps /
 * preconditions).
 *
 * @param {unknown} raw
 * @returns {string[]}
 */
function parseProcedureLines(raw) {
  return asText(raw)
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter(Boolean);
}

/**
 * Split a comma-delimited field into trimmed, non-empty entries (permissions /
 * evidence ids).
 *
 * @param {unknown} raw
 * @returns {string[]}
 */
function parseProcedureCsv(raw) {
  return asText(raw)
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean);
}

/**
 * Split a comma-delimited field of source-episode ids into wire `MemoryRef`
 * entries. An entry is a bare id, or `id@revision` when the operator observed
 * a revision. The wire shape requires all three fields; the kind is `episodic`
 * and the revision defaults to `1` (the form label discloses both — the
 * service currently reads only the id).
 *
 * @param {unknown} raw
 * @returns {{id: string, kind: string, revision: string}[]}
 */
function parseProcedureEpisodes(raw) {
  return parseProcedureCsv(raw).map((entry) => {
    const at = entry.lastIndexOf('@');
    if (at > 0) {
      return { id: entry.slice(0, at), kind: 'episodic', revision: entry.slice(at + 1) };
    }
    return { id: entry, kind: 'episodic', revision: '1' };
  });
}

// ---- consolidation family (admin surface, design §5.9) ----
//
// Five ops, three scope gates:
//   - `memory.get_consolidation_job` / `memory.get_budget` (read, `memory:read`)
//   - `memory.consolidate` (trigger, `memory:consolidate`)
//   - `memory.begin_reconsolidation` / `memory.commit_reconsolidation`
//     (window, `memory:write`)
//
// Consolidation is an *asynchronous background Job*: the console triggers it
// and checks a job by id (no polling, no list — I-4 honesty). Verification /
// Promotion Gates are enforced server-side and cannot be skipped. The
// reconsolidation window is an optimistic-concurrency write (RevisionCas):
// `begin` opens a window (precondition: no window already open), `commit`
// appends a patch inside it (precondition: a window is open). The window's
// `state` mirrors the Rust `WindowState` (open/committed/cancelled/expired).
// Wire shapes follow memory-domain (flat request structs).

/** Reconsolidation window states (memory-domain `WindowState`, snake_case). */
export const WINDOW_STATES = ['open', 'committed', 'cancelled', 'expired'];

/**
 * Honest note under the consolidation section: consolidation is an
 * asynchronous background Job — the console triggers it and checks a job by
 * id (no polling, no list). Verification / Promotion Gates are enforced
 * server-side and cannot be skipped.
 */
export const CONSOLIDATION_HONESTY_NOTE =
  'Consolidation is an asynchronous background Job: the console triggers it and checks a job by id (no polling, no list). Verification / Promotion Gates are enforced server-side and cannot be skipped.';

// ---- consolidation family: scope gates (delegated to the permission layer) ----

/** Trigger a consolidation job: `memory:consolidate`. */
export function canTriggerConsolidation(scopes) {
  return capabilities(scopes).canTriggerConsolidation;
}

/** Open / commit a reconsolidation window: `memory:write`. */
export function canReconsolidate(scopes) {
  return capabilities(scopes).canReconsolidate;
}

/** Read a job view / budget: `memory:read`. */
export function canReadConsolidation(scopes) {
  return capabilities(scopes).canReadConsolidation;
}

// ---- consolidation family: validation ----

/**
 * Validate a `memory.consolidate` form. At least one episode id (CSV) and a
 * non-empty policy id are required. The service is asynchronous-only, so the
 * builder always sends `asynchronous: true`.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateConsolidate(fields) {
  if (parseConsolidationCsv(fields.episode_ids).length === 0) {
    return 'at least one episode id is required to trigger a consolidation';
  }
  if (!asText(fields.policy_id)) {
    return 'a policy id is required to trigger a consolidation';
  }
  return null;
}

/**
 * Validate a `memory.get_consolidation_job` form (read). The job id is
 * required — an explicit "check again" read, never polled.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateGetConsolidationJob(fields) {
  if (!asText(fields.job_id)) {
    return 'a job id is required to check a consolidation job';
  }
  return null;
}

/**
 * Validate a `memory.get_budget` form (read). The agent id and the session id
 * are required.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateGetBudget(fields) {
  if (!asText(fields.agent_id)) {
    return 'an agent id is required to read the budget';
  }
  if (!asText(fields.session_id)) {
    return 'a session id is required to read the budget';
  }
  return null;
}

/**
 * Validate a `memory.begin_reconsolidation` form (RevisionCas). The fact id
 * and the observed etag are required; `window_hours`, if set, must be in
 * [1, 12] (the service clamps to 1..=12 and defaults to 4).
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateBeginReconsolidation(fields) {
  if (!asText(fields.fact_id)) {
    return 'a fact id is required to open a reconsolidation window';
  }
  if (!asText(fields.etag)) {
    return 'the observed etag is required to open a window (etag must match)';
  }
  if (asText(fields.window_hours) !== '') {
    const hours = Number(fields.window_hours);
    if (!Number.isFinite(hours) || hours < 1 || hours > 12) {
      return 'the window length must be in [1, 12] hours';
    }
  }
  return null;
}

/**
 * Validate a `memory.commit_reconsolidation` form (RevisionCas). The window
 * id, the observed etag, and at least one patch field are required (an empty
 * `MemoryPatch` changes nothing).
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateCommitReconsolidation(fields) {
  if (!asText(fields.window_id)) {
    return 'a window id is required to commit a reconsolidation';
  }
  if (!asText(fields.etag)) {
    return 'the observed etag is required to commit (etag must match)';
  }
  if (!asText(fields.summary) && !asText(fields.content)) {
    return 'at least one patch field (summary or content) is required to commit';
  }
  return null;
}

// ---- consolidation family: input builders (wire shapes follow memory-domain) ----

/**
 * Build the `memory.consolidate` input. Flat request struct; the episode refs
 * are `Ref { id, kind: episodic, revision }` built from a CSV of ids, and the
 * job is always asynchronous (the service rejects a synchronous call).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function consolidateInput(fields) {
  const ids = parseConsolidationCsv(fields.episode_ids);
  const input = {
    episode_refs: ids.map((id) => ({ id, kind: 'episodic', revision: '' })),
    policy_id: asText(fields.policy_id),
    asynchronous: true,
  };
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'consolidate', ids.join('+')),
  };
}

/**
 * Build the `memory.get_consolidation_job` input. Flat request struct (read —
 * no idempotency key).
 *
 * @param {object} fields
 * @returns {{input: object}}
 */
export function getConsolidationJobInput(fields) {
  return { input: { job_id: asText(fields.job_id) } };
}

/**
 * Build the `memory.get_budget` input. Flat request struct (read — no
 * idempotency key).
 *
 * @param {object} fields
 * @returns {{input: object}}
 */
export function getBudgetInput(fields) {
  return {
    input: {
      agent_id: asText(fields.agent_id),
      session_id: asText(fields.session_id),
    },
  };
}

/**
 * Build the `memory.begin_reconsolidation` input. Flat request struct; the
 * target is a `Ref { id, kind: semantic, revision }` (the revision is the
 * observed etag), and the caller etag is the observed revision (RevisionCas).
 * `window_hours` is only sent when set.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function beginReconsolidationInput(fields) {
  const input = {
    fact: {
      id: asText(fields.fact_id),
      kind: 'semantic',
      revision: asText(fields.etag),
    },
    expected_etag: asText(fields.etag),
  };
  if (asText(fields.window_hours) !== '') {
    input.window_hours = Number(fields.window_hours);
  }
  return {
    input,
    idempotencyKey: idempotencyKey(
      'memory',
      'begin_reconsolidation',
      asText(fields.fact_id),
    ),
  };
}

/**
 * Build the `memory.commit_reconsolidation` input. Flat request struct; the
 * patch is a `MemoryPatch` carrying only the set fields (summary / content),
 * `evidence` is empty, and the caller etag is the observed revision
 * (RevisionCas).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function commitReconsolidationInput(fields) {
  const patch = {};
  if (asText(fields.summary)) patch.summary = asText(fields.summary);
  if (asText(fields.content)) patch.content = asText(fields.content);
  const input = {
    window_id: asText(fields.window_id),
    patch,
    evidence: [],
    expected_etag: asText(fields.etag),
  };
  return {
    input,
    idempotencyKey: idempotencyKey(
      'memory',
      'commit_reconsolidation',
      asText(fields.window_id),
    ),
  };
}

// ---- consolidation family: appliers ----

/**
 * Apply a `memory.get_consolidation_job` result (the `JobView`) to the
 * console (shown inline).
 *
 * @param {object} state
 * @param {object} view `JobView`
 * @returns {object} a new state
 */
export function applyConsolidationJob(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      consolidationJob: view ?? null,
    },
  };
}

/**
 * Apply a `memory.consolidate` result (the `JobHandle`) to the console.
 *
 * @param {object} state
 * @param {object} handle `JobHandle`
 * @returns {object} a new state
 */
export function applyConsolidationTrigger(state, handle) {
  return {
    ...state,
    assets: {
      ...state.assets,
      consolidationTrigger: handle ?? null,
    },
  };
}

/**
 * Apply a `memory.get_budget` result (the `BudgetView`) to the console.
 *
 * @param {object} state
 * @param {object} view `BudgetView`
 * @returns {object} a new state
 */
export function applyBudget(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      budget: view ?? null,
    },
  };
}

/**
 * Apply a `memory.begin_reconsolidation` result (the `ReconsolidationWindow`)
 * to the console.
 *
 * @param {object} state
 * @param {object} view `ReconsolidationWindow`
 * @returns {object} a new state
 */
export function applyReconsolidationWindow(state, view) {
  return {
    ...state,
    assets: {
      ...state.assets,
      reconsolidationWindow: view ?? null,
    },
  };
}

/**
 * Apply a `memory.commit_reconsolidation` result (the `ChangeReceipt`) to the
 * console.
 *
 * @param {object} state
 * @param {object} receipt `ChangeReceipt`
 * @returns {object} a new state
 */
export function applyReconsolidationReceipt(state, receipt) {
  return {
    ...state,
    assets: {
      ...state.assets,
      reconsolidationReceipt: receipt ?? null,
    },
  };
}

// ---- consolidation family: local parsing helpers ----

/**
 * Split a comma-delimited field into trimmed, non-empty entries (episode ids).
 *
 * @param {unknown} raw
 * @returns {string[]}
 */
function parseConsolidationCsv(raw) {
  return asText(raw)
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean);
}

// ---- requirements family (admin surface, design §5.11) ----
//
// The `document.requirements` ops (list / extract / review) decode the
// envelope `input` directly into the request struct. `list` and `extract`
// are read-shaped (they read the index and filter candidates) and take a
// `page` sub-struct; `review` is `Idempotency::Required` +
// `Concurrency::Optimistic` (a RevisionCas — `expected_etag` is inlined).

/** Extractor profile the document-intelligence service accepts (a mismatch is a hard `ModelUnavailable` error). */
export const REQUIREMENTS_EXTRACTOR_PROFILE = 'normative-keyword/1';

/** `RequirementStatus` wire tokens (snake_case). */
export const REQUIREMENT_STATUSES = ['candidate', 'approved', 'rejected', 'superseded'];

/** `NormativeStrength` wire tokens (snake_case). */
export const NORMATIVE_STRENGTHS = ['must', 'should', 'may', 'unknown'];

/** `ValidationState` wire tokens (snake_case). */
export const VERIFICATION_STATES = ['unverified', 'verified', 'rejected'];

/** `ReviewDecision` wire tokens (snake_case). */
export const REQUIREMENT_DECISIONS = ['approve', 'reject'];

/** The registry has no cross-document bulk list — the console lists by `document_id` (I-4 honesty). */
export const REQUIREMENTS_HONESTY_NOTE =
  'Listed by document_id (no cross-document bulk list); extract reads the index (extractor profile fixed to ' +
  REQUIREMENTS_EXTRACTOR_PROFILE +
  '); a review is a RevisionCas (expected_etag) that must hold — approve → (approved, verified), reject → (rejected, rejected).';

/** `document.list_requirements`: `document:read`. */
export function canListRequirements(scopes) {
  return capabilities(scopes).canListRequirements;
}

/** `document.extract_requirements`: `document:analyze`. */
export function canExtractRequirements(scopes) {
  return capabilities(scopes).canAnalyzeDocuments;
}

/** `document.review_requirement`: `document:review`. */
export function canReviewRequirements(scopes) {
  return capabilities(scopes).canReviewRequirements;
}

/**
 * Validate a requirements-list form.
 *
 * @param {{document_id?: unknown}} fields
 * @returns {string|null}
 */
export function validateRequirementsList(fields) {
  return asText(fields.document_id) ? null : 'a document id is required';
}

/**
 * Validate an extract-requirements form (the extractor profile must match the service constant).
 *
 * @param {{document_id?: unknown, extractor_profile?: unknown}} fields
 * @returns {string|null}
 */
export function validateRequirementsExtract(fields) {
  if (!asText(fields.document_id)) return 'a document id is required';
  const profile = asText(fields.extractor_profile) || REQUIREMENTS_EXTRACTOR_PROFILE;
  return profile === REQUIREMENTS_EXTRACTOR_PROFILE
    ? null
    : 'the extractor profile must be ' + REQUIREMENTS_EXTRACTOR_PROFILE;
}

/**
 * Validate a review-requirement form (a decision, a non-empty rationale, ≥1 evidence id,
 * and an expected etag for the RevisionCas).
 *
 * @param {{candidate_id?: unknown, decision?: unknown, rationale?: unknown, evidence_ids?: unknown, etag?: unknown}} fields
 * @returns {string|null}
 */
export function validateRequirementReview(fields) {
  if (!asText(fields.candidate_id)) return 'a candidate id is required';
  if (!REQUIREMENT_DECISIONS.includes(asText(fields.decision))) {
    return 'a decision of "approve" or "reject" is required';
  }
  if (!asText(fields.rationale).trim()) return 'a rationale is required';
  const evidenceIds = asText(fields.evidence_ids)
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean);
  if (evidenceIds.length === 0) return 'at least one evidence id is required';
  return asText(fields.etag) ? null : 'an expected etag is required';
}

/**
 * Build the `document.list_requirements` input (a read: a `page` sub-struct, no idempotency key).
 *
 * @param {string|null} [cursor]
 * @param {string} documentId
 * @param {string[]} [statuses]
 * @returns {object}
 */
export function requirementsListInput(cursor = null, documentId, statuses = []) {
  const page = { limit: ASSET_PAGE_SIZE };
  if (cursor) page.cursor = cursor;
  const input = { document_id: documentId, page };
  if (statuses.length) input.statuses = statuses;
  return input;
}

/**
 * Build the `document.extract_requirements` input (a read: a `page` sub-struct, no idempotency key).
 *
 * @param {string} documentId
 * @param {string[]} [sectionRefs]
 * @param {string} [extractorProfile]
 * @returns {object}
 */
export function requirementsExtractInput(
  documentId,
  sectionRefs = [],
  extractorProfile = REQUIREMENTS_EXTRACTOR_PROFILE,
) {
  const input = {
    document_id: documentId,
    extractor_profile: extractorProfile || REQUIREMENTS_EXTRACTOR_PROFILE,
    page: { limit: ASSET_PAGE_SIZE },
  };
  if (sectionRefs.length) input.section_refs = sectionRefs;
  return input;
}

/**
 * Build the `document.review_requirement` prepared request (a flat RevisionCas —
 * `expected_etag` is inlined) with its idempotency key.
 *
 * @param {{candidate_id: string, decision: string, rationale: string, evidence_ids: string, etag: string}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function requirementReviewInput(fields) {
  const evidenceIds = asText(fields.evidence_ids)
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean);
  return {
    input: {
      candidate_id: fields.candidate_id,
      decision: fields.decision,
      rationale: asText(fields.rationale).trim(),
      evidence_ids: evidenceIds,
      expected_etag: fields.etag,
    },
    idempotencyKey: idempotencyKey('document', 'review_requirement', fields.candidate_id),
  };
}

/**
 * Apply a `Page<RequirementCandidate>` to the requirements list.
 *
 * @param {object} state
 * @param {object|null} page
 * @returns {object} a new state
 */
export function applyRequirementsList(state, page) {
  if (!state) return state;
  const items = Array.isArray(page?.items) ? page.items : [];
  const requirements = {
    ...state.assets.requirements,
    items,
    cursor: page?.next_cursor ?? null,
  };
  if (items.length > 0 && !requirements.selectedRequirementId) {
    requirements.selectedRequirementId = items[0].id ?? null;
  }
  return {
    ...state,
    assets: { ...state.assets, requirements },
  };
}

/**
 * Apply a `RequirementReviewResult` to the selected candidate and store the receipt.
 *
 * @param {object} state
 * @param {object|null} result
 * @returns {object} a new state
 */
export function applyRequirementReview(state, result) {
  if (!state || !result || !result.requirement) return state;
  const reviewed = result.requirement;
  const requirements = state.assets.requirements;
  const index = requirements.items.findIndex((entry) => entry.id === reviewed.id);
  let items;
  if (index >= 0) {
    items = requirements.items.slice();
    items[index] = reviewed;
  } else if (reviewed.id) {
    items = [...requirements.items, reviewed];
  } else {
    items = requirements.items;
  }
  return {
    ...state,
    assets: {
      ...state.assets,
      requirements: {
        ...requirements,
        items,
        selectedRequirementId: reviewed.id ?? null,
        reviewReceipt: result.receipt ?? null,
      },
    },
  };
}

// ---- documents family (admin surface, design §5.3) ----
//
// The `document.*` ops decode the envelope `input` *directly* into the flat
// request struct (no `{ input: { … } }` wrap), and every document write is
// `Idempotency::Required` + `Concurrency::NotApplicable` — no `expected_etag`
// anywhere in this family.

/** Wire tokens for `document.reindex` mode (`ReindexMode`, lowercase on the wire). */
export const REINDEX_MODES = ['semantic', 'vector', 'full'];

/** Media types `document.ingest` accepts (`MediaFormat`; no OCR in this build). */
export const DOC_MEDIA_TYPES = [
  'text/markdown',
  'text/x-markdown',
  'text/plain',
  'application/pdf',
  'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  'text/html',
  'application/xhtml+xml',
];

/** Gateway bounds (document-intelligence S09/S10); the studio pre-checks so a form never sends doomed input. */
export const DOC_MAX_TAGS = 32;
export const DOC_MAX_BATCH_ENTRIES = 50;
export const DOC_MAX_ATTR_VALUE_BYTES = 4 * 1024;
export const DOC_RESERVED_PREFIX = 'ukma.';

/**
 * `sha256:` of the artifact bytes. The studio does not hash a remote
 * artifact, so it sends a placeholder; the ingest service treats the value
 * as informational (the dedup key is
 * tenant|project|artifact_ref|revision|parser_profile, not the hash).
 */
export const DOC_CONTENT_HASH_PLACEHOLDER = 'sha256:placeholder';

/**
 * Honest note under the remove action: `document.remove_source` is a
 * tombstone with derived cleanup (design §7.3) — indexed blocks and derived
 * layers are cleared, the source artifact itself is never physically
 * deleted, and a blocked deletion is reported as-is, never retried.
 */
export const DOC_REMOVE_TOMBSTONE_NOTE =
  'Removing a source clears its indexed blocks and derived layers; the source artifact itself is never physically deleted, and a blocked deletion is reported as-is, never retried.';

/**
 * Parse a comma-separated tag list: trim each entry, drop the empty ones.
 *
 * @param {unknown} raw
 * @returns {string[]}
 */
function parseTagList(raw) {
  return asText(raw)
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean);
}

/**
 * Validate a tag list against the S09 rules (1..=32, each non-empty, no
 * reserved prefix).
 *
 * @param {string[]} tags
 * @returns {string|null}
 */
function checkTagList(tags) {
  if (tags.length === 0) return 'at least one tag is required';
  if (tags.length > DOC_MAX_TAGS) {
    return `at most ${DOC_MAX_TAGS} tags are allowed`;
  }
  for (const tag of tags) {
    if (tag.startsWith(DOC_RESERVED_PREFIX)) {
      return `a tag may not use the reserved ${DOC_RESERVED_PREFIX} prefix`;
    }
  }
  return null;
}

/**
 * Validate an ingest form: exactly one of `url` / `sourceRef`, a supported
 * media type, a non-empty parser profile; `schedule` and `revision` are
 * optional (a schedule is `document.watch`'s concern, not the ingest wire's).
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateDocIngest(fields) {
  const url = asText(fields.url);
  const sourceRef = asText(fields.sourceRef);
  if (!url && !sourceRef) return 'exactly one of url / source_ref is required';
  if (url && sourceRef) return 'exactly one of url / source_ref is required, not both';
  const mediaType = asText(fields.mediaType);
  if (!mediaType) return 'a media type is required';
  if (!DOC_MEDIA_TYPES.includes(mediaType)) {
    return `media type must be one of ${DOC_MEDIA_TYPES.join(', ')}`;
  }
  if (!asText(fields.parserProfile)) return 'a parser profile is required';
  if (
    fields.schedule != null &&
    asText(fields.schedule) !== '' &&
    (!Number.isFinite(Number(fields.schedule)) || Number(fields.schedule) <= 0)
  ) {
    return 'a schedule (seconds) must be a positive number when set';
  }
  if (
    fields.maxCharacters != null &&
    asText(fields.maxCharacters) !== '' &&
    (!Number.isInteger(Number(fields.maxCharacters)) || Number(fields.maxCharacters) <= 0)
  ) {
    return 'a character limit must be a positive whole number when set';
  }
  return null;
}

/**
 * Build the `document.ingest` input (the flat `DocumentIngest` struct) plus
 * its idempotency key. `asynchronous` is always `true` (a synchronous
 * contract would hide job state) and `include_images` is `false` (ADR-048:
 * no OCR in this build — images stay unparsed).
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docIngestInput(fields) {
  const sourceRef = asText(fields.sourceRef);
  const url = asText(fields.url);
  const source = {
    source_uri: url || '',
    media_type: asText(fields.mediaType),
    content_hash: DOC_CONTENT_HASH_PLACEHOLDER,
    revision: asText(fields.revision) || 'v1',
    artifact_ref: sourceRef || url,
  };
  const languageHint = asText(fields.languageHint);
  if (languageHint) source.language_hint = languageHint;
  const input = {
    source,
    parser_profile: asText(fields.parserProfile),
    include_images: false,
    asynchronous: true,
  };
  if (
    fields.maxCharacters != null &&
    asText(fields.maxCharacters) !== '' &&
    Number.isInteger(Number(fields.maxCharacters))
  ) {
    input.max_characters = Number(fields.maxCharacters);
  }
  return {
    input,
    idempotencyKey: idempotencyKey('document', 'ingest', sourceRef || url),
  };
}

/**
 * Build the `document.list_doc_sources` input (`ListDocSources`, flat).
 * No idempotency key: the registry marks it `Idempotency::NotRequired`.
 *
 * @param {string|null} [cursor]
 * @param {number} [limit]
 * @returns {object}
 */
export function docListInput(cursor = null, limit = ASSET_PAGE_SIZE) {
  const page = { limit };
  if (cursor) page.cursor = cursor;
  return { page };
}

/**
 * Validate a set-tags form (comma list; S09 rules).
 *
 * @param {{documentId?: unknown, tags?: unknown}} fields
 * @returns {string|null}
 */
export function validateDocTags(fields) {
  if (!asText(fields.documentId)) return 'a document id is required';
  return checkTagList(parseTagList(fields.tags));
}

/**
 * Build the `document.set_tags` input (`SetDocTags`, flat; replace
 * semantics) plus its idempotency key.
 *
 * @param {{documentId?: unknown, tags?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docSetTagsInput(fields) {
  const input = {
    document_id: asText(fields.documentId),
    tags: parseTagList(fields.tags),
  };
  return {
    input,
    idempotencyKey: idempotencyKey('document', 'set_tags', asText(fields.documentId)),
  };
}

/**
 * Validate a batch-set-tags form: lines of `document_id=tag1,tag2` (1..=50
 * entries, each entry's tags follow the S09 rules).
 *
 * @param {unknown} raw
 * @returns {string|null}
 */
export function validateDocBatchTags(raw) {
  const entries = parseBatchTagLines(raw);
  if (entries.error) return entries.error;
  if (entries.entries.length === 0) return 'at least one document_id=tags line is required';
  if (entries.entries.length > DOC_MAX_BATCH_ENTRIES) {
    return `at most ${DOC_MAX_BATCH_ENTRIES} entries are allowed per batch`;
  }
  return null;
}

/**
 * Parse `document_id=tag1,tag2` lines into batch entries (the parse is shared
 * with the validator; a malformed line is a named error, not a silent drop).
 *
 * @param {unknown} raw
 * @returns {{entries: {documentId: string, tags: string[]}[], error: string|null}}
 */
function parseBatchTagLines(raw) {
  const entries = [];
  for (const line of asText(raw).split(/\r?\n|;/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const separator = trimmed.indexOf('=');
    if (separator <= 0) return { entries: [], error: 'each line must be document_id=tag1,tag2' };
    const documentId = trimmed.slice(0, separator).trim();
    if (!documentId) return { entries: [], error: 'each line needs a non-empty document id' };
    const tags = parseTagList(trimmed.slice(separator + 1));
    const tagError = checkTagList(tags);
    if (tagError) return { entries: [], error: `${documentId}: ${tagError}` };
    entries.push({ documentId, tags });
  }
  return { entries, error: null };
}

/**
 * Build the `document.batch_set_tags` input (`BatchSetDocTags`, flat) plus
 * its idempotency key.
 *
 * @param {unknown} raw lines of `document_id=tag1,tag2`
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docBatchSetTagsInput(raw) {
  const { entries } = parseBatchTagLines(raw);
  return {
    input: {
      entries: entries.map((entry) => ({
        document_id: entry.documentId,
        tags: entry.tags,
      })),
    },
    idempotencyKey: idempotencyKey('document', 'batch_set_tags'),
  };
}

/**
 * Validate a set-attrs form: lines of `key=value` (key non-empty, no
 * reserved prefix, value ≤ 4 KiB); an empty list is valid (the service
 * accepts an empty map).
 *
 * @param {{documentId?: unknown, attrs?: unknown}} fields
 * @returns {string|null}
 */
export function validateDocAttrs(fields) {
  if (!asText(fields.documentId)) return 'a document id is required';
  for (const { key, value } of parseAttrLines(fields.attrs)) {
    if (key.startsWith(DOC_RESERVED_PREFIX)) {
      return `an attribute key may not use the reserved ${DOC_RESERVED_PREFIX} prefix`;
    }
    if (byteLength(value) > DOC_MAX_ATTR_VALUE_BYTES) {
      return `attribute \`${key}\` is ${byteLength(value)} bytes, the limit is ${DOC_MAX_ATTR_VALUE_BYTES}`;
    }
  }
  return null;
}

/**
 * Parse `key=value` lines into attribute pairs (last occurrence of a key
 * wins, as in the gateway's BTreeMap).
 *
 * @param {unknown} raw
 * @returns {{key: string, value: string}[]}
 */
function parseAttrLines(raw) {
  const seen = new Map();
  for (const line of asText(raw).split(/\r?\n|;/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const separator = trimmed.indexOf('=');
    if (separator <= 0) continue; // a malformed line is not a valid pair; the service sees only pairs
    const key = trimmed.slice(0, separator).trim();
    const value = trimmed.slice(separator + 1);
    if (!key) continue;
    seen.set(key, value);
  }
  return [...seen.entries()].map(([key, value]) => ({ key, value }));
}

/**
 * The byte length of a string (the service caps values in bytes).
 *
 * @param {string} value
 * @returns {number}
 */
function byteLength(value) {
  if (typeof globalThis.TextEncoder === 'function') {
    return new globalThis.TextEncoder().encode(value).length;
  }
  return value.length;
}

/**
 * Build the `document.set_attrs` input (`SetDocAttrs`, flat) plus its
 * idempotency key.
 *
 * @param {{documentId?: unknown, attrs?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docSetAttrsInput(fields) {
  const attrs = {};
  for (const { key, value } of parseAttrLines(fields.attrs)) attrs[key] = value;
  return {
    input: {
      document_id: asText(fields.documentId),
      attrs,
    },
    idempotencyKey: idempotencyKey('document', 'set_attrs', asText(fields.documentId)),
  };
}

/**
 * Validate a reindex form: a document id and one of the wire modes.
 *
 * @param {{documentId?: unknown, mode?: unknown}} fields
 * @returns {string|null}
 */
export function validateDocReindex(fields) {
  if (!asText(fields.documentId)) return 'a document id is required';
  const mode = asText(fields.mode);
  if (!REINDEX_MODES.includes(mode)) {
    return `a reindex mode must be one of ${REINDEX_MODES.join(', ')}`;
  }
  return null;
}

/**
 * Build the `document.reindex` input (`ReindexDocument`, flat) plus its
 * idempotency key.
 *
 * @param {{documentId?: unknown, mode?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docReindexInput(fields) {
  return {
    input: {
      document_id: asText(fields.documentId),
      mode: asText(fields.mode),
    },
    idempotencyKey: idempotencyKey('document', 'reindex', asText(fields.documentId)),
  };
}

/**
 * Validate a remove form: a non-empty document id (the typed-id
 * confirmation itself is enforced by the two-step armed flow in the DOM
 * layer; `typedIdConfirm` is the pure comparison it uses).
 *
 * @param {{documentId?: unknown}} fields
 * @returns {string|null}
 */
export function validateDocRemove(fields) {
  return asText(fields.documentId) ? null : 'a document id is required';
}

/**
 * The typed-id comparison: the operator must type the id verbatim
 * (case-sensitive, trimmed) before an armed removal sends.
 *
 * @param {unknown} typed
 * @param {unknown} expected
 * @returns {boolean}
 */
export function typedIdConfirm(typed, expected) {
  return asText(typed) === asText(expected) && asText(expected) !== '';
}

/**
 * Build the `document.remove_source` input (`RemoveDocSource`, flat) plus
 * its idempotency key.
 *
 * @param {{documentId?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function docRemoveInput(fields) {
  const documentId = asText(fields.documentId);
  return {
    input: { document_id: documentId },
    idempotencyKey: idempotencyKey('document', 'remove_source', documentId),
  };
}

/**
 * Validate a parse-preview form: exactly one of `url` / `sourceRef`, a
 * supported media type, a non-empty parser profile; `maxBytes` optional
 * positive.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateDocParsePreview(fields) {
  const url = asText(fields.url);
  const sourceRef = asText(fields.sourceRef);
  if (!url && !sourceRef) return 'exactly one of url / source_ref is required';
  if (url && sourceRef) return 'exactly one of url / source_ref is required, not both';
  const mediaType = asText(fields.mediaType);
  if (!DOC_MEDIA_TYPES.includes(mediaType)) {
    return `media type must be one of ${DOC_MEDIA_TYPES.join(', ')}`;
  }
  if (!asText(fields.parserProfile)) return 'a parser profile is required';
  if (
    fields.maxBytes != null &&
    asText(fields.maxBytes) !== '' &&
    (!Number.isFinite(Number(fields.maxBytes)) || Number(fields.maxBytes) <= 0)
  ) {
    return 'a byte limit must be a positive number when set';
  }
  return null;
}

/**
 * Build the `document.parse_preview` input (`ParsePreview`, flat). No
 * idempotency key: the registry marks it `Idempotency::NotRequired`.
 *
 * @param {object} fields
 * @returns {{input: object}}
 */
export function docParsePreviewInput(fields) {
  const sourceRef = asText(fields.sourceRef);
  const url = asText(fields.url);
  const source = {
    source_uri: url || '',
    media_type: asText(fields.mediaType),
    content_hash: DOC_CONTENT_HASH_PLACEHOLDER,
    revision: asText(fields.revision) || 'v1',
    artifact_ref: sourceRef || url,
  };
  const input = {
    source,
    parser_profile: asText(fields.parserProfile),
    max_bytes:
      fields.maxBytes != null && asText(fields.maxBytes) !== ''
        ? Number(fields.maxBytes)
        : 256 * 1024,
  };
  return { input };
}

/**
 * Validate a search form: at least one whitespace-separated query term
 * (the service refuses a term-less query), optional ref / language lists.
 *
 * @param {{query?: unknown, documentRefs?: unknown, languages?: unknown}} fields
 * @returns {string|null}
 */
export function validateDocSearch(fields) {
  if (!asText(fields.query).split(/\s+/).some(Boolean)) {
    return 'a search needs at least one query term';
  }
  return null;
}

/**
 * Build the `document.search` input (`SearchDocument`, flat). The tenant and
 * project travel **inside the input** (the service refuses a mismatch with
 * the context scope as `CROSS_SCOPE_DENIED`), so the caller's scope is
 * passed in.
 *
 * @param {{query?: unknown, documentRefs?: unknown, languages?: unknown}} fields
 * @param {{tenantId: string, projectId: string}} scope
 * @returns {{input: object}}
 */
export function docSearchInput(fields, scope) {
  const input = {
    tenant_id: asText(scope.tenantId),
    project_id: asText(scope.projectId),
    query: asText(fields.query),
    document_refs: parseTagList(fields.documentRefs),
    languages: parseTagList(fields.languages),
    block_kinds: [],
    page: { limit: ASSET_PAGE_SIZE },
  };
  return { input };
}

/**
 * Build the `document.get_ingest_job` input (`GetJob`, flat). No
 * idempotency key: `Idempotency::NotRequired` — the job "check again" is a
 * read, and the console never polls for it.
 *
 * @param {{jobId?: unknown}} fields
 * @returns {{input: object}}
 */
export function getIngestJobInput(fields) {
  return { input: { job_id: asText(fields.jobId) } };
}

/**
 * Apply a `document.list_doc_sources` page. The domain's `Page` carries no
 * `total` (unlike `memory.list`), so the applier only ever reads `items`.
 *
 * @param {object} state
 * @param {object} page
 * @returns {object} a new state
 */
export function applyDocList(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, documents: items, error: null };
}

// ---- skills family (admin surface, design §5.4) ----
//
// Two create surfaces, shown side by side, each with its honest note (Q1):
// `skill.create` is the direct store (and the *sole mutation entry* — the
// pure policy's W-4.5 gate refuses `skill.update` / `skill.remove`: a skill
// is immutable once added, replaced by adding a new version);
// `memory.skill_register` enters the procedure pipeline.

/** Maximum hits of `memory.skill_find` (`SKILL_FIND_MAX_RESULTS`). */
export const SKILL_FIND_MAX = 50;

/**
 * Honest note (W-4.5, named refusal): `skill.update` / `skill.remove` are
 * refused by the sole-mutation-entry policy — a skill is immutable once
 * added and is replaced by adding a new version. The console therefore does
 * not offer update or remove buttons: a button that is refused by policy
 * would fail on every click.
 */
export const SKILL_IMMUTABLE_NOTE =
  'A skill is immutable once added: skill.update and skill.remove are refused by the sole-mutation-entry policy (W-4.5) — a replacement is a new version, added through create or register.';

/**
 * Honest note (Q1) under the direct `skill.create` surface: it stores the
 * skill in the in-process development store, which is immediately
 * retrievable and does not survive a restart — stated plainly, not hidden.
 */
export const SKILL_DIRECT_STORE_NOTE =
  'skill.create stores the skill directly: it is immediately retrievable, and this build holds the store in-process — it does not survive a restart.';

/**
 * Honest note (Q1) under the `memory.skill_register` surface: the skill
 * enters the procedure pipeline (memory:procedure_write), not the direct
 * skill store.
 */
export const SKILL_REGISTER_PIPELINE_NOTE =
  'memory.skill_register enters the procedure pipeline: the skill is stored through the procedure path, not the direct skill store.';

/**
 * Validate a direct `skill.create` form: a name and a non-empty body
 * (`content`); `skillId` and `source` are optional.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateSkillCreate(fields) {
  if (!asText(fields.name)) return 'a skill name is required';
  if (!asText(fields.content)) return 'a skill body (SKILL.md) is required';
  return null;
}

/**
 * Build the `skill.create` input (`SkillCreateRequest`, flat; `source` is
 * optional on the wire — sent as `null` when absent) plus its
 * idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function skillCreateInput(fields) {
  const skillId = asText(fields.skillId) || `skill-${Date.now().toString(36)}`;
  const input = {
    skill_id: skillId,
    name: asText(fields.name),
    content: asText(fields.content),
  };
  const source = asText(fields.source);
  if (source) input.source = source;
  return {
    input,
    idempotencyKey: idempotencyKey('skill', 'create', skillId),
  };
}

/**
 * Validate a `memory.skill_register` form: a name, a one-line description
 * and a non-empty body; `requires` is an optional capability-token list.
 *
 * @param {object} fields
 * @returns {string|null}
 */
export function validateSkillRegister(fields) {
  if (!asText(fields.name)) return 'a skill name is required';
  if (!asText(fields.description)) return 'a one-line description is required';
  if (!asText(fields.body)) return 'a skill body (SKILL.md) is required';
  return null;
}

/**
 * Build the `memory.skill_register` input (`RegisterSkill`, flat) plus its
 * idempotency key.
 *
 * @param {object} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function skillRegisterInput(fields) {
  const requires = parseTagList(fields.requires);
  const input = {
    name: asText(fields.name),
    description: asText(fields.description),
    body: asText(fields.body),
  };
  if (requires.length) input.requires = requires;
  return {
    input,
    idempotencyKey: idempotencyKey('memory', 'skill_register', asText(fields.name)),
  };
}

/**
 * Validate a `memory.skill_validate` form: a non-empty `SKILL.md` body.
 *
 * @param {{body?: unknown}} fields
 * @returns {string|null}
 */
export function validateSkillValidate(fields) {
  return asText(fields.body) ? null : 'a SKILL.md body is required';
}

/**
 * Build the `memory.skill_validate` input (`SkillValidate`, flat). No
 * idempotency key: `Idempotency::NotRequired`.
 *
 * @param {{body?: unknown}} fields
 * @returns {{input: object}}
 */
export function skillValidateInput(fields) {
  return { input: { body: asText(fields.body) } };
}

/**
 * Validate a `memory.skill_audit` form: a non-empty skill name.
 *
 * @param {{name?: unknown}} fields
 * @returns {string|null}
 */
export function validateSkillAudit(fields) {
  return asText(fields.name) ? null : 'a skill name is required';
}

/**
 * Build the `memory.skill_audit` input (`SkillAudit`, flat). No
 * idempotency key: `Idempotency::NotRequired`.
 *
 * @param {{name?: unknown}} fields
 * @returns {{input: object}}
 */
export function skillAuditInput(fields) {
  return { input: { name: asText(fields.name) } };
}

/**
 * Validate a `memory.skill_find` form: a non-empty query; `maxResults`
 * optional in [1, 50] (the service clamps the same way).
 *
 * @param {{query?: unknown, maxResults?: unknown}} fields
 * @returns {string|null}
 */
export function validateSkillFind(fields) {
  if (!asText(fields.query)) return 'a query is required';
  if (
    fields.maxResults != null &&
    asText(fields.maxResults) !== '' &&
    (!Number.isInteger(Number(fields.maxResults)) ||
      Number(fields.maxResults) < 1 ||
      Number(fields.maxResults) > SKILL_FIND_MAX)
  ) {
    return `a result limit must be a whole number in [1, ${SKILL_FIND_MAX}] when set`;
  }
  return null;
}

/**
 * Build the `memory.skill_find` input (`SkillFind`, flat;
 * `deny_unknown_fields` — only `query` and `max_results`). No idempotency
 * key: `Idempotency::NotRequired`.
 *
 * @param {{query?: unknown, maxResults?: unknown}} fields
 * @returns {{input: object}}
 */
export function skillFindInput(fields) {
  const input = { query: asText(fields.query) };
  if (
    fields.maxResults != null &&
    asText(fields.maxResults) !== '' &&
    Number.isInteger(Number(fields.maxResults))
  ) {
    input.max_results = Number(fields.maxResults);
  }
  return { input };
}

/**
 * Build the `memory.skill_list` input (`ListSkills`, flat;
 * `deny_unknown_fields` — only `page`). No idempotency key:
 * `Idempotency::NotRequired`.
 *
 * @param {string|null} [cursor]
 * @param {number} [limit]
 * @returns {object}
 */
export function skillListInput(cursor = null, limit = ASSET_PAGE_SIZE) {
  const page = { limit };
  if (cursor) page.cursor = cursor;
  return { page };
}

/**
 * Apply a `memory.skill_list` page (the domain's `Page` has no `total`, so
 * only `items` is read).
 *
 * @param {object} state
 * @param {object} page
 * @returns {object} a new state
 */
export function applySkillList(state, page) {
  const items = Array.isArray(page?.items) ? page.items : [];
  return { ...state, skills: items, error: null };
}

// ---- scope gates (delegated to the permission layer) ----

/** Ingesting / reindexing / tagging / attributing documents: `document:index`. */
export function canIngestDocuments(scopes) {
  return capabilities(scopes).canIngestDocuments;
}

/** Removing a source: `document:index_admin` (action-level, independent of `document:index`). */
export function canRemoveSources(scopes) {
  return capabilities(scopes).canRemoveSources;
}

/** `document.parse_preview`: `document:analyze`. */
export function canAnalyzeDocuments(scopes) {
  return capabilities(scopes).canAnalyzeDocuments;
}

/** The direct `skill.create` surface: `skill:write`. */
export function canManageSkills(scopes) {
  return capabilities(scopes).canManageSkills;
}

/** `memory.skill_register` (the procedure pipeline): `memory:procedure_write`. */
export function canRegisterSkill(scopes) {
  return capabilities(scopes).canRegisterSkill;
}

// ---- templates family (admin surface, design §5.14) ----
//
// The `system.*` template ops are per-kind: a deployment default -> an account
// override (publish) -> restore (delete). All four are gated by
// `system:key_admin` (section-level); list/get are reads, publish/delete are
// idempotent writes. There is no bulk create or bulk list (I-4 honesty) —
// the console lists by `account_id` and edits one `kind` at a time.

/** The template kinds the deployment ships (the `kind` vocabulary). */
export const TEMPLATE_KINDS = ['working', 'episodic', 'semantic', 'procedural'];

/** I-4 honesty: per-kind tri-state, publish is a write, delete restores the default. */
export const TEMPLATES_HONESTY_NOTE =
  'Per-kind tri-state (deployment default -> account override -> restore). ' +
  'list/get are reads; publish and delete are writes (system:key_admin). ' +
  'No bulk create or bulk list — one kind at a time.';

/** `system.template_list` / `template_get` / `template_publish` / `template_delete`: `system:key_admin`. */
export function canManageTemplates(scopes) {
  return capabilities(scopes).canManageTemplates;
}

/**
 * Validate a template-list form (an account id).
 *
 * @param {{account_id?: unknown}} fields
 * @returns {string|null}
 */
export function validateTemplateList(fields) {
  return asText(fields.account_id) ? null : 'an account id is required';
}

/**
 * Validate a template-get form (an account id and a kind).
 *
 * @param {{account_id?: unknown, kind?: unknown}} fields
 * @returns {string|null}
 */
export function validateTemplateGet(fields) {
  if (!asText(fields.account_id)) return 'an account id is required';
  return asText(fields.kind) ? null : 'a template kind is required';
}

/**
 * Validate a template-delete form (an account id and a kind).
 *
 * @param {{account_id?: unknown, kind?: unknown}} fields
 * @returns {string|null}
 */
export function validateTemplateDelete(fields) {
  if (!asText(fields.account_id)) return 'an account id is required';
  return asText(fields.kind) ? null : 'a template kind is required';
}

/**
 * Validate a template-publish form (an account id, a kind, a 0-100 default trust,
 * an optional ttl, and a consolidate flag).
 *
 * @param {{account_id?: unknown, kind?: unknown, default_trust?: unknown, ttl_hours?: unknown, consolidate?: unknown}} fields
 * @returns {string|null}
 */
export function validateTemplatePublish(fields) {
  if (!asText(fields.account_id)) return 'an account id is required';
  if (!asText(fields.kind)) return 'a template kind is required';
  const trustText = asText(fields.default_trust);
  const trust = Number.parseInt(trustText, 10);
  if (!trustText || Number.isNaN(trust) || trust < 0 || trust > 100) {
    return 'a default trust of 0-100 is required';
  }
  const ttlText = asText(fields.ttl_hours);
  if (ttlText) {
    const ttl = Number.parseInt(ttlText, 10);
    if (Number.isNaN(ttl) || ttl < 0) {
      return 'a ttl hours value of 0 or more is required';
    }
  }
  return null;
}

/**
 * Build the `system.template_list` input (a read: no idempotency key).
 *
 * @param {string} accountId
 * @returns {object}
 */
export function templateListInput(accountId) {
  return { account_id: accountId };
}

/**
 * Build the `system.template_get` input (a read: no idempotency key).
 *
 * @param {string} accountId
 * @param {string} kind
 * @returns {object}
 */
export function templateGetInput(accountId, kind) {
  return { account_id: accountId, kind };
}

/**
 * Build the `system.template_delete` prepared request with its idempotency key.
 *
 * @param {{account_id: string, kind: string}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function templateDeleteInput(fields) {
  return {
    input: { account_id: fields.account_id, kind: fields.kind },
    idempotencyKey: idempotencyKey('template', 'delete', fields.kind),
  };
}

/**
 * Build the `system.template_publish` prepared request with its idempotency key.
 * The `template` is a `ukma_security::Template` (default_trust 0-100,
 * ttl_hours null = no expiry, consolidate bool).
 *
 * @param {{account_id: string, kind: string, default_trust: string, ttl_hours: string, consolidate: string}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function templatePublishInput(fields) {
  const ttlText = asText(fields.ttl_hours);
  const template = {
    default_trust: Number.parseInt(asText(fields.default_trust), 10),
    ttl_hours: ttlText ? Number.parseInt(ttlText, 10) : null,
    consolidate: fields.consolidate === 'true',
  };
  return {
    input: { account_id: fields.account_id, kind: fields.kind, template },
    idempotencyKey: idempotencyKey('template', 'publish', fields.kind),
  };
}

/**
 * Apply the `{ templates: [...] }` listing to the templates state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applyTemplateList(state, data) {
  if (!state) return state;
  const items = Array.isArray(data?.templates) ? data.templates : [];
  const templates = { ...state.assets.templates, items };
  if (items.length > 0 && !templates.selectedTemplateId) {
    templates.selectedTemplateId = items[0].kind ?? null;
  }
  return { ...state, assets: { ...state.assets, templates } };
}

/**
 * Apply a `template_get` result (the single kind detail) to the templates state.
 *
 * @param {object} state
 * @param {object|null} detail
 * @returns {object} a new state
 */
export function applyTemplateGet(state, detail) {
  if (!state || !detail) return state;
  const templates = {
    ...state.assets.templates,
    detail,
    selectedTemplateId: detail.kind ?? state.assets.templates.selectedTemplateId,
  };
  return { ...state, assets: { ...state.assets, templates } };
}

/**
 * Apply a `template_publish` / `template_delete` result (the per-kind receipt) and
 * refresh the selected kind's `source`.
 *
 * @param {object} state
 * @param {object|null} receipt
 * @returns {object} a new state
 */
export function applyTemplateMutation(state, receipt) {
  if (!state || !receipt || !receipt.kind) return state;
  const templates = state.assets.templates;
  const index = templates.items.findIndex((entry) => entry.kind === receipt.kind);
  let items = templates.items;
  if (index >= 0) {
    items = templates.items.slice();
    items[index] = { ...items[index], source: receipt.source };
  }
  return {
    ...state,
    assets: {
      ...state.assets,
      templates: {
        ...templates,
        items,
        selectedTemplateId: receipt.kind,
        receipt: { ...receipt },
      },
    },
  };
}

// ---- snapshots family (system:snapshot, section gate) ----

/**
 * I-4 honesty: the snapshot chain is append-only and content-addressed
 * (idempotent by content). log/versions/show/diff/diff_paths are reads;
 * commit, restore and ignore_rules are writes (system:snapshot). restore is
 * a cross-version three-way write-back (armed, typed snapshot id) that may
 * fail-closed (SNAPSHOT_RESTORE_INCOMPLETE) and is reported as-is (V-8).
 */
export const SNAPSHOT_HONESTY_NOTE =
  'The snapshot chain is append-only and content-addressed (idempotent by content). ' +
  'log / versions / show / diff / diff_paths are reads; commit, restore and ' +
  'ignore_rules are writes (system:snapshot). restore is a cross-version ' +
  'three-way write-back (armed, typed snapshot id) that may fail-closed ' +
  '(SNAPSHOT_RESTORE_INCOMPLETE) and is reported as-is.';

/** `system.snapshot_*`: `system:snapshot`. */
export function canManageSnapshots(scopes) {
  return capabilities(scopes).canManageSnapshots;
}

/** A 1..max positive integer field; `null` when absent, `'out-of-range'` when invalid. */
const optionalLimit = (value, max = 500) => {
  const text = asText(value);
  if (!text) return null;
  const n = Number.parseInt(text, 10);
  if (Number.isNaN(n) || n < 1 || n > max) return 'out-of-range';
  return n;
};

/**
 * Parse a changes textarea: one `<uri>::<content>` per line; an empty content
 * after `::` is a tombstone (`content: null`). Returns `{ changes, error }`.
 *
 * @param {unknown} text
 * @returns {{changes: object[], error: string|null}}
 */
export function parseSnapshotChanges(text) {
  const lines = String(text ?? '')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean);
  const changes = [];
  for (const line of lines) {
    const idx = line.indexOf('::');
    if (idx < 0) {
      return {
        changes,
        error: 'each change line must use "<uri>::<content>" (or "<uri>::" to tombstone)',
      };
    }
    const uri = line.slice(0, idx).trim();
    const content = line.slice(idx + 2);
    if (!uri) {
      return { changes, error: 'a change line needs a non-empty uri before "::"' };
    }
    changes.push({ uri, content: content === '' ? null : content });
  }
  return { changes, error: null };
}

/**
 * Parse a one-per-line list (compact revision ids / ignore patterns).
 *
 * @param {unknown} text
 * @returns {string[]}
 */
export function parseSnapshotCompact(text) {
  return String(text ?? '')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean);
}

/**
 * Validate a snapshot-log form (an optional limit, 1..500).
 *
 * @param {{limit?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotLog(fields) {
  const limit = optionalLimit(fields.limit);
  return limit === 'out-of-range' ? 'a limit of 1-500 is required' : null;
}

/**
 * Validate a snapshot-versions form (a required uri, an optional limit).
 *
 * @param {{uri?: unknown, limit?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotVersions(fields) {
  if (!asText(fields.uri)) return 'a uri is required';
  const limit = optionalLimit(fields.limit);
  return limit === 'out-of-range' ? 'a limit of 1-500 is required' : null;
}

/**
 * Validate a snapshot-show form (a required snapshot id, an optional uri).
 *
 * @param {{snapshot_id?: unknown, uri?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotShow(fields) {
  return asText(fields.snapshot_id) ? null : 'a snapshot id is required';
}

/**
 * Validate a snapshot-diff form (required base and target manifest ids).
 *
 * @param {{base_manifest?: unknown, target_manifest?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotDiff(fields) {
  if (!asText(fields.base_manifest)) return 'a base manifest id is required';
  return asText(fields.target_manifest) ? null : 'a target manifest id is required';
}

/**
 * Validate a snapshot-diff-paths form (base/target required; offset/limit optional).
 *
 * @param {{base_manifest?: unknown, target_manifest?: unknown, offset?: unknown, limit?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotDiffPaths(fields) {
  if (!asText(fields.base_manifest)) return 'a base manifest id is required';
  if (!asText(fields.target_manifest)) return 'a target manifest id is required';
  const offsetText = asText(fields.offset);
  if (offsetText) {
    const offset = Number.parseInt(offsetText, 10);
    if (Number.isNaN(offset) || offset < 0) return 'an offset of 0 or more is required';
  }
  const limit = optionalLimit(fields.limit);
  return limit === 'out-of-range' ? 'a limit of 1-500 is required' : null;
}

/**
 * Validate a snapshot-commit form (a changes textarea; an optional compact list).
 *
 * @param {{changes?: unknown, compact?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotCommit(fields) {
  return parseSnapshotChanges(fields.changes ?? '').error ?? null;
}

/**
 * Validate a snapshot-restore form (a required snapshot id).
 *
 * @param {{snapshot_id?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotRestore(fields) {
  return asText(fields.snapshot_id) ? null : 'a snapshot id is required';
}

/**
 * Validate a snapshot-ignore-rules form (action get/set/clear).
 *
 * @param {{action?: unknown, patterns?: unknown}} fields
 * @returns {string|null}
 */
export function validateSnapshotIgnoreRules(fields) {
  const action = asText(fields.action) || 'get';
  return action === 'get' || action === 'set' || action === 'clear'
    ? null
    : 'an action of get, set or clear is required';
}

/**
 * Build the `system.snapshot_log` input (a read: no idempotency key).
 *
 * @param {{limit?: unknown}} fields
 * @returns {object}
 */
export function snapshotLogInput(fields) {
  const input = {};
  const limit = optionalLimit(fields.limit);
  if (typeof limit === 'number') input.limit = limit;
  return input;
}

/**
 * Build the `system.snapshot_versions` input (a read: no idempotency key).
 *
 * @param {{uri?: unknown, limit?: unknown}} fields
 * @returns {object}
 */
export function snapshotVersionsInput(fields) {
  const input = { uri: asText(fields.uri) };
  const limit = optionalLimit(fields.limit);
  if (typeof limit === 'number') input.limit = limit;
  return input;
}

/**
 * Build the `system.snapshot_show` input (a read: no idempotency key).
 *
 * @param {{snapshot_id?: unknown, uri?: unknown}} fields
 * @returns {object}
 */
export function snapshotShowInput(fields) {
  const input = { snapshot_id: asText(fields.snapshot_id) };
  const uri = asText(fields.uri);
  if (uri) input.uri = uri;
  return input;
}

/**
 * Build the `system.snapshot_diff` input (a read: no idempotency key).
 *
 * @param {{base_manifest?: unknown, target_manifest?: unknown}} fields
 * @returns {object}
 */
export function snapshotDiffInput(fields) {
  return {
    base_manifest: asText(fields.base_manifest),
    target_manifest: asText(fields.target_manifest),
  };
}

/**
 * Build the `system.snapshot_diff_paths` input (a read; paged, no idempotency key).
 *
 * @param {{base_manifest?: unknown, target_manifest?: unknown, offset?: unknown, limit?: unknown}} fields
 * @returns {object}
 */
export function snapshotDiffPathsInput(fields) {
  const input = {
    base_manifest: asText(fields.base_manifest),
    target_manifest: asText(fields.target_manifest),
  };
  const offsetText = asText(fields.offset);
  input.offset = offsetText ? Number.parseInt(offsetText, 10) : 0;
  const limit = optionalLimit(fields.limit);
  input.limit = typeof limit === 'number' ? limit : 50;
  return input;
}

/**
 * Build the `system.snapshot_commit` prepared request with its idempotency key
 * (a write). `changes` is a list of `{ uri, content }` (content null = tombstone);
 * `compact` is a list of revision ids.
 *
 * @param {{changes?: unknown, compact?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function snapshotCommitInput(fields) {
  const { changes } = parseSnapshotChanges(fields.changes ?? '');
  const compact = parseSnapshotCompact(fields.compact ?? '');
  return {
    input: { changes, compact },
    idempotencyKey: idempotencyKey('snapshot', 'commit'),
  };
}

/**
 * Build the `system.snapshot_restore` prepared request with its idempotency key
 * (a write).
 *
 * @param {{snapshot_id?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function snapshotRestoreInput(fields) {
  return {
    input: { snapshot_id: asText(fields.snapshot_id) },
    idempotencyKey: idempotencyKey('snapshot', 'restore', asText(fields.snapshot_id)),
  };
}

/**
 * Build the `system.snapshot_ignore_rules` prepared request with its
 * idempotency key (a write). `action` is get/set/clear; `patterns` is only
 * carried for `set` (a full replace).
 *
 * @param {{action?: unknown, patterns?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function snapshotIgnoreRulesInput(fields) {
  const action = asText(fields.action) || 'get';
  const patterns = action === 'set' ? parseSnapshotCompact(fields.patterns ?? '') : [];
  return {
    input: { action, patterns },
    idempotencyKey: idempotencyKey('snapshot', 'ignore_rules'),
  };
}

/**
 * Apply a `snapshot_log` result (the manifest chain, newest first) to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotLog(state, data) {
  if (!state) return state;
  const snapshots = {
    ...state.assets.snapshots,
    chain: Array.isArray(data?.entries) ? data.entries : [],
    chainTotal: data?.total ?? 0,
    chainHasMore: data?.has_more ?? false,
  };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_versions` result (the per-URI history) to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @param {string} [uri]
 * @returns {object} a new state
 */
export function applySnapshotVersions(state, data, uri) {
  if (!state) return state;
  const snapshots = {
    ...state.assets.snapshots,
    versions: Array.isArray(data?.entries) ? data.entries : [],
    versionsUri: data?.uri ?? uri ?? null,
    versionsTotal: data?.total ?? 0,
    versionsHasMore: data?.has_more ?? false,
  };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_show` result to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotShow(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, show: data };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_diff` report to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotDiff(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, diff: data };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_diff_paths` result to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotDiffPaths(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, diffPaths: data };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_commit` receipt to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotCommit(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, commit: { ...data } };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_restore` receipt to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotRestore(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, restore: { ...data } };
  return { ...state, assets: { ...state.assets, snapshots } };
}

/**
 * Apply a `snapshot_ignore_rules` result to the state.
 *
 * @param {object} state
 * @param {object|null} data
 * @returns {object} a new state
 */
export function applySnapshotIgnoreRules(state, data) {
  if (!state || !data) return state;
  const snapshots = { ...state.assets.snapshots, ignoreRules: { ...data } };
  return { ...state, assets: { ...state.assets, snapshots } };
}

// ---- Kanban console (Track F, design §5.17) --------------------------------

/**
 * Parse a newline-separated goal list into `{ list, error }`.
 *
 * @param {string} text
 * @returns {{list: string[], error: string|null}}
 */
function parseKanbanGoal(text) {
  const list = asText(text)
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter((s) => s);
  return { list, error: null };
}

/**
 * Build the `kanban.board_list` input (a read: no idempotency key).
 *
 * @returns {object}
 */
export function kanbanBoardListInput() {
  return {};
}

/**
 * Build the `kanban.card_get` input (a read: no idempotency key).
 *
 * @param {{board_id?: unknown, card_id?: unknown}} fields
 * @returns {object}
 */
export function kanbanCardGetInput(fields) {
  return { board_id: asText(fields.board_id), card_id: asText(fields.card_id) };
}

/**
 * Build the `kanban.board_create` prepared request (a write, idempotent).
 *
 * @param {{board_id?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function kanbanBoardCreateInput(fields) {
  const boardId = asText(fields.board_id);
  return {
    input: { board_id: boardId },
    idempotencyKey: idempotencyKey('kanban', 'board_create', boardId),
  };
}

/**
 * Build the `kanban.card_create` prepared request (a write, idempotent).
 * `goal` is a newline-separated list; `status` is optional.
 *
 * @param {{board_id?: unknown, card_id?: unknown, title?: unknown, status?: unknown, goal?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function kanbanCardCreateInput(fields) {
  const cardId = asText(fields.card_id);
  const input = {
    board_id: asText(fields.board_id),
    card_id: cardId,
    title: asText(fields.title),
  };
  const status = asText(fields.status);
  if (status) input.status = status;
  const { list: goal } = parseKanbanGoal(fields.goal ?? '');
  if (goal.length) input.goal = goal;
  return { input, idempotencyKey: idempotencyKey('kanban', 'card_create', cardId) };
}

/**
 * Build the `kanban.card_transition` prepared request (a write, idempotent).
 * The `transition` verb is free-text: the API has no states-list op, so the
 * state machine is validated by the server (shown as-is on failure, V-8).
 *
 * @param {{board_id?: unknown, card_id?: unknown, transition?: unknown, agent_id?: unknown, note?: unknown}} fields
 * @returns {{input: object, idempotencyKey: string}}
 */
export function kanbanCardTransitionInput(fields) {
  const cardId = asText(fields.card_id);
  const input = {
    board_id: asText(fields.board_id),
    card_id: cardId,
    transition: asText(fields.transition),
  };
  const agentId = asText(fields.agent_id);
  if (agentId) input.agent_id = agentId;
  const note = asText(fields.note);
  if (note) input.note = note;
  return { input, idempotencyKey: idempotencyKey('kanban', 'card_transition', cardId) };
}

/**
 * Validate a kanban board-list form (no required fields).
 *
 * @returns {string|null}
 */
export function validateKanbanBoardList() {
  return null;
}

/**
 * Validate a kanban card-get form (required board + card id).
 *
 * @param {{board_id?: unknown, card_id?: unknown}} fields
 * @returns {string|null}
 */
export function validateKanbanCardGet(fields) {
  if (!asText(fields.board_id)) return 'a board id is required';
  return asText(fields.card_id) ? null : 'a card id is required';
}

/**
 * Validate a kanban board-create form (required board id).
 *
 * @param {{board_id?: unknown}} fields
 * @returns {string|null}
 */
export function validateKanbanBoardCreate(fields) {
  return asText(fields.board_id) ? null : 'a board id is required';
}

/**
 * Validate a kanban card-create form (required board + card id + title).
 *
 * @param {{board_id?: unknown, card_id?: unknown, title?: unknown}} fields
 * @returns {string|null}
 */
export function validateKanbanCardCreate(fields) {
  if (!asText(fields.board_id)) return 'a board id is required';
  if (!asText(fields.card_id)) return 'a card id is required';
  return asText(fields.title) ? null : 'a title is required';
}

/**
 * Validate a kanban card-transition form (required board + card id + verb).
 *
 * @param {{board_id?: unknown, card_id?: unknown, transition?: unknown}} fields
 * @returns {string|null}
 */
export function validateKanbanCardTransition(fields) {
  if (!asText(fields.board_id)) return 'a board id is required';
  if (!asText(fields.card_id)) return 'a card id is required';
  return asText(fields.transition) ? null : 'a transition is required';
}
