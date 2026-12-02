// Line diff for revision comparison (MC-UI-03).
//
// A memory revision is immutable, so "what changed" is a comparison of two
// strings. This is a plain longest-common-subsequence diff: quadratic in the
// number of lines, which is why the caller caps the input size first.

/** Largest number of lines `diffLines` will attempt. */
export const MAX_DIFF_LINES = 2000;

/**
 * @param {string} text
 * @returns {string[]}
 */
export function toLines(text) {
  const normalized = String(text === null || text === undefined ? '' : text).replace(/\r\n/g, '\n');
  if (normalized === '') return [];
  return normalized.split('\n');
}

/**
 * Compute an LCS-based line diff.
 *
 * Returns rows in document order: `{type: 'same' | 'add' | 'del', text}`.
 * `add` is a line present only in `after`, `del` only in `before`.
 *
 * @param {string} before
 * @param {string} after
 * @returns {{type: 'same'|'add'|'del', text: string}[]}
 */
export function diffLines(before, after) {
  const left = toLines(before);
  const right = toLines(after);
  if (left.length > MAX_DIFF_LINES || right.length > MAX_DIFF_LINES) {
    throw new Error(
      `diff input exceeds ${MAX_DIFF_LINES} lines (${left.length} vs ${right.length})`,
    );
  }
  const rows = left.length;
  const cols = right.length;
  // table[i][j] = length of the LCS of left[i..] and right[j..]
  const table = Array.from({ length: rows + 1 }, () => new Uint32Array(cols + 1));
  for (let i = rows - 1; i >= 0; i -= 1) {
    for (let j = cols - 1; j >= 0; j -= 1) {
      table[i][j] =
        left[i] === right[j]
          ? table[i + 1][j + 1] + 1
          : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const out = [];
  let i = 0;
  let j = 0;
  while (i < rows && j < cols) {
    if (left[i] === right[j]) {
      out.push({ type: 'same', text: left[i] });
      i += 1;
      j += 1;
    } else if (table[i + 1][j] >= table[i][j + 1]) {
      out.push({ type: 'del', text: left[i] });
      i += 1;
    } else {
      out.push({ type: 'add', text: right[j] });
      j += 1;
    }
  }
  while (i < rows) {
    out.push({ type: 'del', text: left[i] });
    i += 1;
  }
  while (j < cols) {
    out.push({ type: 'add', text: right[j] });
    j += 1;
  }
  return out;
}

/**
 * Summary counts for a diff, for a header like `+3 −1`.
 *
 * @param {{type: string}[]} rows
 * @returns {{added: number, removed: number, unchanged: number}}
 */
export function diffStats(rows) {
  const stats = { added: 0, removed: 0, unchanged: 0 };
  for (const row of rows) {
    if (row.type === 'add') stats.added += 1;
    else if (row.type === 'del') stats.removed += 1;
    else stats.unchanged += 1;
  }
  return stats;
}

/**
 * Compare two revisions of one memory view.
 *
 * A revision carries `summary`, `content` and `key_facts`; all three are shown,
 * because a change to key facts is a change to what the record asserts.
 *
 * @param {{summary?: string, content?: string, key_facts?: string[]}} before
 * @param {{summary?: string, content?: string, key_facts?: string[]}} after
 * @returns {{field: string, rows: {type: string, text: string}[]}[]}
 */
export function diffRevisions(before, after) {
  const fields = ['summary', 'content'];
  const sections = [];
  for (const field of fields) {
    const rows = diffLines(before?.[field] ?? '', after?.[field] ?? '');
    if (rows.some((row) => row.type !== 'same')) {
      sections.push({ field, rows });
    }
  }
  const factsBefore = (before?.key_facts ?? []).join('\n');
  const factsAfter = (after?.key_facts ?? []).join('\n');
  const factRows = diffLines(factsBefore, factsAfter);
  if (factRows.some((row) => row.type !== 'same')) {
    sections.push({ field: 'key_facts', rows: factRows });
  }
  return sections;
}
