/**
 * The extraction review model (MC-UI-04).
 *
 * `memory.diff` describes what applying a proposal would change. The reviewer
 * decides on exactly that, and the wire decision is an explicit
 * `{proposal_id, accept}` — a boolean, so no verb can be coerced into an
 * acceptance.
 */

/** One line of a `memory.diff` response. */
export interface DiffEntry {
    proposal_id: string;
    key: string;
    kind: string;
    /** `create` | `update` | `noop` | `decided`. */
    change: string;
    before_etag?: string | null;
    after_digest: string;
}

/** The review panel's view of a diff. */
export interface ReviewModel {
    proposals: DiffEntry[];
    pending: number;
    decided: number;
    noop: number;
}

/** Changes that still need a human decision. */
const DECIDABLE_CHANGES = ["create", "update"];

/** One review decision. */
export interface Decision {
    proposalId: string;
    accept: boolean;
    reason?: string;
}

/** A `memory.review_extraction` input. */
export interface ReviewInput {
    extraction_id: string;
    decisions: { proposal_id: string; accept: boolean; reason?: string }[];
}

/** Split a `memory.diff` response into what the panel renders. */
export function reviewModel(diff: { entries?: DiffEntry[] } | null | undefined): ReviewModel {
    const entries = Array.isArray(diff?.entries) ? diff!.entries! : [];
    const pending = entries.filter((entry) => isDecidable(entry)).length;
    const noop = entries.filter((entry) => entry.change === "noop").length;
    return { proposals: entries, pending, decided: entries.length - pending - noop, noop };
}

/**
 * Whether an entry still needs a decision.
 *
 * `noop` changes nothing, so asking about it wastes the reviewer's attention;
 * `decided` is already settled.
 */
export function isDecidable(entry: DiffEntry | null | undefined): boolean {
    return Boolean(entry) && DECIDABLE_CHANGES.includes(entry!.change);
}

/** Build a `memory.review_extraction` input for one decision. */
export function reviewInput(extractionId: string, decision: Decision): ReviewInput {
    if (typeof decision?.accept !== "boolean") {
        throw new Error("a review decision must be an explicit accept/reject boolean");
    }
    if (!decision.proposalId) {
        throw new Error("a review decision needs a proposal id");
    }
    const entry: { proposal_id: string; accept: boolean; reason?: string } = {
        proposal_id: decision.proposalId,
        accept: decision.accept,
    };
    if (decision.reason) {
        entry.reason = decision.reason;
    }
    return { extraction_id: extractionId, decisions: [entry] };
}

/** Apply a local decision so the panel does not ask again. */
export function applyDecision(entries: DiffEntry[], proposalId: string, accept: boolean): DiffEntry[] {
    return entries.map((entry) =>
        entry.proposal_id === proposalId
            ? { ...entry, change: accept ? "decided" : "rejected" }
            : entry,
    );
}

/** A one-line description of what a proposal would do. */
export function describeProposal(entry: DiffEntry | null | undefined): string {
    const change = String(entry?.change ?? "unknown");
    const kind = String(entry?.kind ?? "memory");
    const key = String(entry?.key ?? "");
    const verb =
        change === "create"
            ? "create"
            : change === "update"
              ? "update"
              : change === "noop"
                ? "no change to"
                : change;
    return `${verb} ${kind} \`${key}\``;
}
