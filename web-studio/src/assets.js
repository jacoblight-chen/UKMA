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
  const input = {
    session_id: asText(fields.sessionId),
    agent_id: asText(fields.agentId) || 'web-studio',
    agent_depth: 0,
    episode_type: asText(fields.episodeType),
    summary: asText(fields.summary),
    key_facts: [],
    source_refs: [],
    importance_score: 0.5,
    language: 'en',
  };
  if (fields.outcome != null && asText(fields.outcome) !== '') {
    input.outcome = asText(fields.outcome);
  }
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
 * @returns {object}
 */
export function memoryListInput(cursor, kinds = []) {
  const input = {
    kinds: [...kinds],
    page: { limit: ASSET_PAGE_SIZE },
  };
  if (cursor) input.page.cursor = cursor;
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
