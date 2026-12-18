// T0.8: the memory-asset console rendering — hostile values stay escaped
// (MC-UI-06), a section is a placeholder when its scope is missing, a gated
// action is simply absent, and the armed two-step confirm shows its label.
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderAssetNav, renderMemoryAssets } from '../src/render.js';
import { createState } from '../src/state.js';

const READ = ['memory:read'];
const READ_WRITE = ['memory:read', 'memory:write'];
const ALL = ['memory:read', 'memory:write', 'memory:review', 'memory:forget'];

function stateWith(scopes, overrides = {}) {
  return { ...createState({ scopes }), ...overrides };
}

const treeItem = (id, kind = 'episodic') => ({
  reference: { id, kind, etag: `etag-${id}` },
  kind,
  summary: `summary of ${id}`,
  version: 3,
  trust: 0.9,
});

// ---- nav ----

test('the asset nav offers the memory link to a reader', () => {
  const html = renderAssetNav(stateWith(READ));
  assert.ok(html.includes('href="#asset-memory"'));
  assert.ok(html.includes('Memory assets'));
});

test('the asset nav is read-only when nothing is offered', () => {
  const html = renderAssetNav(stateWith(['system:key_admin']));
  assert.ok(!html.includes('href="#asset-memory"'));
  assert.ok(html.includes('read-only'));
});

// ---- section: list ----

test('the memory section lists the records from the tree store', () => {
  const state = stateWith(READ, {
    treeItems: [treeItem('mem-1'), treeItem('mem-2', 'working')],
    treeTotal: 2,
  });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('data-action="select" data-id="mem-1"'));
  assert.ok(html.includes('data-action="select" data-id="mem-2"'));
  assert.ok(html.includes('2 of 2 shown'));
  assert.ok(html.includes('data-form="memory-kind-filter"'));
  assert.ok(html.includes('<option value="working">working</option>'));
});

test('the memory section offers load more while a cursor is left', () => {
  const state = stateWith(READ, { treeItems: [treeItem('mem-1')], treeCursor: 'cur-2' });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('data-action="memory-load-more" data-cursor="cur-2"'));
});

// ---- section: gating ----

test('without memory:read the section is a placeholder with no rows or forms', () => {
  const state = stateWith(['system:key_admin'], {
    treeItems: [treeItem('mem-1')],
    treeCursor: 'cur-2',
  });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('so nothing is shown.'));
  assert.ok(!html.includes('data-id="mem-1"'));
  assert.ok(!html.includes('data-action="memory-load-more"'));
  assert.ok(!html.includes('data-form="memory-kind-filter"'));
  assert.ok(!html.includes('data-form="memory-episode-create"'));
});

test('without memory:write the write forms are absent and said so', () => {
  const html = renderMemoryAssets(stateWith(READ, { treeItems: [treeItem('mem-1')] }));
  assert.ok(html.includes('so creating is unavailable.'));
  assert.ok(!html.includes('data-form="memory-episode-create"'));
  assert.ok(!html.includes('data-form="memory-fact-create"'));
  assert.ok(!html.includes('data-form="memory-code-link"'));
});

test('with memory:write the episode and fact forms are offered', () => {
  const html = renderMemoryAssets(stateWith(READ_WRITE, { treeItems: [] }));
  assert.ok(html.includes('data-form="memory-episode-create"'));
  assert.ok(html.includes('data-form="memory-fact-create"'));
  assert.ok(html.includes('data-form="memory-code-link"'));
  assert.ok(html.includes('A proposed fact is not stored'));
});

test('the validity form is offered only with memory:review', () => {
  assert.ok(
    !renderMemoryAssets(stateWith(READ_WRITE, { treeItems: [] })).includes(
      'data-form="memory-validity-set"',
    ),
  );
  const html = renderMemoryAssets(stateWith(ALL, { treeItems: [] }));
  assert.ok(html.includes('data-form="memory-validity-set"'));
});

// ---- forget: armed two-step confirm ----

test('without memory:forget the forget form is not rendered at all', () => {
  const html = renderMemoryAssets(stateWith(READ_WRITE, { treeItems: [] }));
  assert.ok(!html.includes('data-form="memory-forget"'));
  assert.ok(!html.includes('confirm?'));
  assert.ok(!html.includes('code-unlink'));
});

test('with memory:forget an un-armed forget button is offered', () => {
  const state = stateWith(ALL, { treeItems: [], selectedId: 'mem-1' });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('data-form="memory-forget"'));
  assert.ok(html.includes('data-armed="false"'));
  assert.ok(html.includes('value="mem-1"'));
  assert.ok(html.includes('tombstone'));
});

test('an armed forget shows its confirm label with the record id', () => {
  const state = stateWith(ALL, {
    treeItems: [],
    selectedId: 'mem-1',
    assets: {
      ...stateWith(ALL).assets,
      forgetArmed: { id: 'mem-1', until: Date.now() + 30000 },
    },
  });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('data-armed="true"'));
  assert.ok(html.includes('confirm? mem-1'));
  assert.ok(!html.includes('data-armed="false"'));
});

test('the code-unlink form is offered only with memory:forget', () => {
  assert.ok(!renderMemoryAssets(stateWith(READ_WRITE, {})).includes('data-form="memory-code-unlink"'));
  assert.ok(renderMemoryAssets(stateWith(ALL, {})).includes('data-form="memory-code-unlink"'));
});

// ---- detail ----

test('the detail block shows the selected record and its etag', () => {
  const state = stateWith(READ, {
    selectedId: 'mem-1',
    selected: {
      reference: { id: 'mem-1', kind: 'episodic', etag: 'etag-1' },
      kind: 'episodic',
    },
  });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('<h3>mem-1</h3>'));
  assert.ok(html.includes('etag <code>etag-1</code>'));
});

// ---- audit line ----

test('the audit line shows the last asset action', () => {
  const state = stateWith(READ, {
    assets: {
      ...stateWith(READ).assets,
      lastAction: { op: 'memory.store_episode', message: 'episode stored' },
    },
  });
  const html = renderMemoryAssets(state);
  assert.ok(html.includes('Last action: <code>memory.store_episode</code> — episode stored'));
});

test('without a last action there is no audit line', () => {
  const html = renderMemoryAssets(stateWith(READ, { treeItems: [] }));
  assert.ok(!html.includes('Last action'));
});

// ---- escaping (MC-UI-06) ----

test('hostile values in the list, detail, and audit line stay escaped', () => {
  const hostile = '<script>alert(1)</script>';
  const state = stateWith(READ, {
    treeItems: [{ reference: { id: hostile, kind: 'episodic', etag: 'e' }, kind: 'episodic', summary: hostile, version: 1, trust: 1 }],
    selectedId: hostile,
    selected: {
      reference: { id: hostile, kind: 'episodic', etag: hostile },
      kind: 'episodic',
    },
    assets: {
      ...stateWith(READ).assets,
      lastAction: { op: 'memory.store_episode', message: hostile },
    },
  });
  const html = renderMemoryAssets(state);
  assert.ok(!html.includes('<script>alert(1)</script>'));
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
});

test('a hostile kind value in a tree row stays escaped', () => {
  const state = stateWith(READ, {
    treeItems: [{ reference: { id: 'mem-1', kind: 'x', etag: 'e' }, kind: '<img src=x onerror=alert(1)>', summary: 's', version: 1, trust: 1 }],
  });
  const html = renderMemoryAssets(state);
  assert.ok(!html.includes('<img src=x onerror=alert(1)>'));
});
