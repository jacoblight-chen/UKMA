// MC-UI-03: a revision diff has to show what actually changed.
import assert from 'node:assert/strict';
import test from 'node:test';

import { MAX_DIFF_LINES, diffLines, diffRevisions, diffStats, toLines } from '../src/diff.js';

test('identical text produces only unchanged rows', () => {
  const rows = diffLines('a\nb\nc', 'a\nb\nc');
  assert.deepEqual(
    rows.map((row) => row.type),
    ['same', 'same', 'same'],
  );
  assert.deepEqual(diffStats(rows), { added: 0, removed: 0, unchanged: 3 });
});

test('a replaced line is one removal and one addition', () => {
  const rows = diffLines('the port is 8080', 'the port is 8081');
  const stats = diffStats(rows);
  assert.equal(stats.removed, 1);
  assert.equal(stats.added, 1);
  const removed = rows.filter((row) => row.type === 'del').map((row) => row.text);
  const added = rows.filter((row) => row.type === 'add').map((row) => row.text);
  assert.deepEqual(removed, ['the port is 8080']);
  assert.deepEqual(added, ['the port is 8081']);
});

test('an inserted line leaves the rest untouched', () => {
  const rows = diffLines('a\nc', 'a\nb\nc');
  assert.deepEqual(
    rows.map((row) => `${row.type}:${row.text}`),
    ['same:a', 'add:b', 'same:c'],
  );
});

test('CRLF and LF diff as equal', () => {
  assert.deepEqual(toLines('a\r\nb'), ['a', 'b']);
  assert.equal(diffStats(diffLines('a\r\nb', 'a\nb')).added, 0);
});

test('empty input is not an error', () => {
  assert.deepEqual(diffLines('', ''), []);
  assert.deepEqual(diffStats(diffLines('', 'x')), { added: 1, removed: 0, unchanged: 0 });
});

test('an oversized diff is refused rather than freezing the browser', () => {
  const huge = Array.from({ length: MAX_DIFF_LINES + 1 }, (_, i) => `line ${i}`).join('\n');
  assert.throws(() => diffLines(huge, 'a'), /exceeds/);
});

test('diffRevisions reports only the fields that changed', () => {
  const sections = diffRevisions(
    { summary: 'deploy key rotates', content: 'on fridays', key_facts: ['a'] },
    { summary: 'deploy key rotates', content: 'on mondays', key_facts: ['a', 'b'] },
  );
  assert.deepEqual(
    sections.map((section) => section.field),
    ['content', 'key_facts'],
  );
});

test('diffRevisions of an unchanged record is empty', () => {
  const view = { summary: 's', content: 'c', key_facts: ['k'] };
  assert.deepEqual(diffRevisions(view, { ...view }), []);
});
