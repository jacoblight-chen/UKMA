// Extraction review (MC-UI-04).
//
// `memory.extract` produces proposals; `memory.diff` shows what applying them
// would do; a human decides. The studio must show the proposal as the server
// describes it — kind, key and the digest of the body it would write — because a
// reviewer who cannot see what will change is not reviewing anything.

/**
 * @typedef {object} DiffEntry
 * @property {string} proposal_id
 * @property {string} key
 * @property {string} kind
 * @property {string} change   `create` | `update` | `noop` | `decided`
 * @property {string|null} [before_etag]
 * @property {string} after_digest
 */

/** Changes that still need a human decision. */
const DECIDABLE_CHANGES = ['create', 'update'];

/**
 * Split a `memory.diff` response into what the review panel renders.
 *
 * @param {object|null} diff
 * @returns {{proposals: DiffEntry[], pending: number, decided: number, noop: number}}
 */
export function reviewModel(diff) {
  const entries = Array.isArray(diff?.entries) ? diff.entries : [];
  const pending = entries.filter((entry) => isDecidable(entry)).length;
  const noop = entries.filter((entry) => entry.change === 'noop').length;
  return {
    proposals: entries,
    pending,
    decided: entries.length - pending - noop,
    noop,
  };
}

/**
 * Whether an entry still needs a decision.
 *
 * `noop` means the proposal would change nothing, so asking about it wastes the
 * reviewer's attention; `decided` means it is already settled.
 *
 * @param {DiffEntry} entry
 * @returns {boolean}
 */
export function isDecidable(entry) {
  return Boolean(entry) && DECIDABLE_CHANGES.includes(entry.change);
}

/**
 * Build a `memory.review_extraction` input for one decision.
 *
 * The wire decision is `{proposal_id, accept, reason?}` — a boolean, not a verb,
 * so an unknown verb cannot be silently coerced into an acceptance.
 *
 * @param {string} extractionId
 * @param {{proposalId: string, accept: boolean, reason?: string}} decision
 * @returns {object}
 */
export function reviewInput(extractionId, decision) {
  if (typeof decision?.accept !== 'boolean') {
    throw new Error('a review decision must be an explicit accept/reject boolean');
  }
  if (!decision.proposalId) {
    throw new Error('a review decision needs a proposal id');
  }
  const entry = { proposal_id: decision.proposalId, accept: decision.accept };
  if (decision.reason) entry.reason = decision.reason;
  return { extraction_id: extractionId, decisions: [entry] };
}

/**
 * Apply a review outcome to the local entries so the panel reflects the decision
 * without a full reload. The authoritative state is still the next `memory.diff`.
 *
 * @param {DiffEntry[]} entries
 * @param {string} proposalId
 * @param {boolean} accept
 * @returns {DiffEntry[]}
 */
export function applyDecision(entries, proposalId, accept) {
  return entries.map((entry) =>
    entry.proposal_id === proposalId
      ? { ...entry, change: accept ? 'decided' : 'rejected' }
      : entry,
  );
}

/**
 * A one-line, human-readable description of what a proposal would do.
 *
 * @param {DiffEntry} entry
 * @returns {string}
 */
export function describeProposal(entry) {
  const change = String(entry?.change ?? 'unknown');
  const kind = String(entry?.kind ?? 'memory');
  const key = String(entry?.key ?? '');
  const verb =
    change === 'create'
      ? 'create'
      : change === 'update'
        ? 'update'
        : change === 'noop'
          ? 'no change to'
          : change;
  return `${verb} ${kind} \`${key}\``;
}
