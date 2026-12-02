/**
 * The context preview (MC-UI-01).
 *
 * "What would the agent actually be handed?" is the question an operator asks
 * before trusting an injected memory. The preview answers it by rendering the
 * same view list an injection would use — summaries, key facts, and the oldest
 * record dropped when the budget runs out — so the answer is visible rather than
 * inferred.
 */

/** The subset of a view the preview reads. */
export interface PreviewItem {
    reference?: { id?: unknown; kind?: unknown };
    kind?: unknown;
    summary?: unknown;
    abstract_line?: unknown;
    key_facts?: unknown;
}

/** One rendered section. */
export interface PreviewSection {
    /** `kind/id`. */
    id: string;
    /** Kind token. */
    kind: string;
    /** Heading line. */
    heading: string;
    /** Body lines. */
    lines: string[];
}

/** A rendered preview. */
export interface ContextPreview {
    /** Sections in injection order. */
    sections: PreviewSection[];
    /** Approximate token count (4 characters per token). */
    tokens: number;
    /** Ids dropped because the budget ran out. */
    omitted: string[];
    /** The document text, ready to show. */
    text: string;
}

/**
 * Approximate token count of a string.
 *
 * Deliberately crude and deterministic: the preview must not disagree with itself
 * between two renders, and the exact tokenizer belongs to the model, not here.
 */
export function estimateTokens(text: string): number {
    return Math.ceil(String(text ?? "").length / 4);
}

/**
 * Build a context preview.
 *
 * `budget` is a token ceiling; sections that do not fit are dropped from the end
 * and reported in `omitted`, because a silently truncated context is how an agent
 * ends up confidently wrong.
 */
export function buildContextPreview(
    page: { items?: PreviewItem[] } | null | undefined,
    budget = 8000,
    limit = 10,
): ContextPreview {
    const items = Array.isArray(page?.items) ? page!.items!.slice(0, Math.max(0, limit)) : [];
    const sections: PreviewSection[] = [];
    const omitted: string[] = [];
    let tokens = 0;
    for (const item of items) {
        const id = typeof item?.reference?.id === "string" ? item.reference.id : "";
        if (id.length === 0) {
            continue;
        }
        const kind = String(item.kind ?? item.reference?.kind ?? "unknown");
        const summary = String(item.summary ?? item.abstract_line ?? "");
        const facts = Array.isArray(item.key_facts)
            ? item.key_facts.filter((fact): fact is string => typeof fact === "string")
            : [];
        const lines = [summary, ...facts.map((fact) => `- ${fact}`)].filter(
            (line) => line.length > 0,
        );
        const heading = `## ${kind} ${id}`;
        const cost = estimateTokens([heading, ...lines].join("\n"));
        if (tokens + cost > budget) {
            omitted.push(id);
            continue;
        }
        tokens += cost;
        sections.push({ id, kind, heading, lines });
    }
    const text = sections
        .map((section) => [section.heading, ...section.lines].join("\n"))
        .join("\n\n");
    return { sections, tokens, omitted, text };
}
