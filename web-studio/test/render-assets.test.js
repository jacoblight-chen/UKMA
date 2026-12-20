// T0.8: the memory-asset console rendering — hostile values stay escaped
// (MC-UI-06), a section is a placeholder when its scope is missing, a gated
// action is simply absent, and the armed two-step confirm shows its label.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  renderAssetNav,
  renderDocuments,
  renderMemoryAssets,
  renderSessions,
  renderSkills,
  renderTemplatesConsole,
  renderSnapshotsConsole,
} from '../src/render.js';
import { createState } from '../src/state.js';

const READ = ['memory:read'];
const READ_WRITE = ['memory:read', 'memory:write'];
const ALL = ['memory:read', 'memory:write', 'memory:review', 'memory:forget'];
const DOC_ALL = [
  'document:read',
  'document:index',
  'document:index_admin',
  'document:analyze',
];
const SKILL_ALL = ['memory:read', 'skill:write', 'memory:procedure_write'];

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
  const html = renderAssetNav(stateWith([]));
  assert.ok(!html.includes('href="#asset-memory"'));
  assert.ok(!html.includes('href="#asset-templates"'));
  assert.ok(html.includes('read-only'));
});

test('the asset nav offers the requirements link to a document reviewer', () => {
  const html = renderAssetNav(stateWith(['document:review']));
  assert.ok(html.includes('href="#asset-requirements"'));
  assert.ok(html.includes('Requirements review'));
});

test('the asset nav omits the requirements link when no gate is held', () => {
  const html = renderAssetNav(stateWith(['memory:read']));
  assert.ok(!html.includes('href="#asset-requirements"'));
});

test('the asset nav badges the pending requirements queue', () => {
  const html = renderAssetNav(
    stateWith(['document:review'], {
      assets: {
        requirements: {
          items: [
            { id: 'r1', status: 'candidate' },
            { id: 'r2', status: 'candidate' },
            { id: 'r3', status: 'approved' },
          ],
        },
      },
    }),
  );
  assert.ok(html.includes('badge--warn">2'));
});

test('the asset nav shows no badge when the queue has no candidates', () => {
  const html = renderAssetNav(
    stateWith(['document:review'], {
      assets: {
        requirements: {
          items: [{ id: 'r1', status: 'approved' }],
        },
      },
    }),
  );
  assert.ok(!html.includes('badge--warn'));
});

test('the asset nav offers the watches link to a document reader', () => {
  const html = renderAssetNav(stateWith(['document:read']));
  assert.ok(html.includes('href="#asset-watches"'));
  assert.ok(html.includes('Watches'));
});

test('the asset nav omits the watches link without document read', () => {
  const html = renderAssetNav(stateWith(['memory:read']));
  assert.ok(!html.includes('href="#asset-watches"'));
});

test('the asset nav offers the templates link to a key admin', () => {
  const html = renderAssetNav(stateWith(['system:key_admin']));
  assert.ok(html.includes('href="#asset-templates"'));
  assert.ok(html.includes('Templates'));
});

test('the asset nav omits the templates link when no gate is held', () => {
  const html = renderAssetNav(stateWith(['memory:read']));
  assert.ok(!html.includes('href="#asset-templates"'));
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
      // Wire shape: no `reference.etag`; the etag is `version` (mirrored
      // into reference.revision).
      reference: { id: 'mem-1', kind: 'episodic', revision: 'etag-1' },
      kind: 'episodic',
      version: 'etag-1',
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

// ---- T1.4: the documents / skills console rendering ----

const docDoc = (id) => ({
  document_id: id,
  source_uri: `https://example.com/${id}.md`,
  media_type: 'text/markdown',
  block_count: 2,
  revision: 'v1',
});

// ---- documents: gating ----

test('a full-scope principal sees every document form and no placeholders', () => {
  const html = renderDocuments(stateWith(DOC_ALL, { documents: [docDoc('d1')] }));
  assert.ok(html.includes('data-form="doc-ingest"'));
  assert.ok(html.includes('data-form="doc-reindex"'));
  assert.ok(html.includes('data-form="doc-tags"'));
  assert.ok(html.includes('data-form="doc-tags-batch"'));
  assert.ok(html.includes('data-form="doc-attrs"'));
  assert.ok(html.includes('data-form="doc-remove"'));
  assert.ok(html.includes('data-form="doc-parse-preview"'));
  assert.ok(html.includes('data-form="doc-search"'));
  assert.ok(html.includes('never physically deleted'), 'the tombstone note is stated');
  assert.ok(!html.includes('is unavailable'));
});

test('without document:index the write forms are absent and said so', () => {
  const html = renderDocuments(stateWith(['document:read'], { documents: [docDoc('d1')] }));
  assert.ok(html.includes('data-form="doc-search"'), 'the read-side search stays');
  assert.ok(!html.includes('data-form="doc-ingest"'));
  assert.ok(!html.includes('data-form="doc-reindex"'));
  assert.ok(!html.includes('data-form="doc-remove"'));
  assert.ok(html.includes('<code>document:index</code>, so ingesting is unavailable.'));
});

test('remove needs document:index_admin independently of document:index', () => {
  const indexOnly = renderDocuments(stateWith(['document:read', 'document:index']));
  assert.ok(!indexOnly.includes('data-form="doc-remove"'));
  assert.ok(indexOnly.includes('<code>document:index_admin</code>, so removing a source is unavailable.'));
  const adminOnly = renderDocuments(stateWith(['document:read', 'document:index_admin']));
  assert.ok(adminOnly.includes('data-form="doc-remove"'));
  assert.ok(!adminOnly.includes('data-form="doc-ingest"'), 'admin alone does not grant ingest');
});

test('without document:analyze the preview is absent and said so', () => {
  const html = renderDocuments(stateWith(['document:read']));
  assert.ok(html.includes('<code>document:analyze</code>, so a parse preview is unavailable.'));
  assert.ok(!html.includes('data-form="doc-parse-preview"'));
});

test('the armed remove renders the typed-id confirm button', () => {
  const state = stateWith(DOC_ALL, {
    assets: { ...stateWith(DOC_ALL).assets, docRemoveArmed: { id: 'd1', until: Date.now() + 30000 } },
  });
  const html = renderDocuments(state);
  assert.ok(html.includes('data-armed="true"'));
  assert.ok(html.includes('confirm? d1'));
  const idle = renderDocuments(stateWith(DOC_ALL));
  assert.ok(idle.includes('data-armed="false"'));
});

test('an accepted ingest job shows the manual check button (no polling)', () => {
  const state = stateWith(DOC_ALL, {
    assets: {
      ...stateWith(DOC_ALL).assets,
      docIngestJob: { jobId: 'job-9', stage: 'running', canonicalCommitted: false },
    },
  });
  const html = renderDocuments(state);
  assert.ok(html.includes('data-action="doc-ingest-job" data-id="job-9"'));
  assert.ok(html.includes('check again'));
});

test('a hostile document id stays escaped', () => {
  const hostile = '<script>alert(1)</script>';
  const state = stateWith(DOC_ALL, { documents: [docDoc(hostile)] });
  const html = renderDocuments(state);
  assert.ok(!html.includes('<script>alert(1)</script>'));
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
});

// ---- skills: gating ----

test('a full-scope principal sees both create surfaces and the read ops', () => {
  const html = renderSkills(stateWith(SKILL_ALL, { skills: [{ name: 's1', description: 'd', version: 1, uri: 'ukma://x' }] }));
  assert.ok(html.includes('data-form="skill-create"'));
  assert.ok(html.includes('data-form="skill-register"'));
  assert.ok(html.includes('data-form="skill-validate"'));
  assert.ok(html.includes('data-form="skill-audit"'));
  assert.ok(html.includes('data-form="skill-find"'));
  assert.ok(html.includes('immediately retrievable'), 'the direct-store honesty note');
  assert.ok(html.includes('procedure pipeline'), 'the pipeline honesty note');
  assert.ok(html.includes('immutable once added'), 'the W-4.5 honesty note');
  assert.ok(!html.includes('data-form="skill-update"'), 'no update control (W-4.5 refusal)');
  assert.ok(!html.includes('data-form="skill-remove"'), 'no remove control (W-4.5 refusal)');
});

test('a skill:read principal sees direct-store skills without memory scopes', () => {
  const directSkill = {
    skill_id: 'sk-direct',
    name: 'Direct skill',
    source_kind: 'data',
    content: '# Direct skill body',
  };
  const html = renderSkills(
    stateWith(['skill:read'], {
      directSkills: [directSkill],
      selectedDirectSkill: directSkill,
    }),
  );
  assert.ok(html.includes('Direct store (1)'));
  assert.ok(html.includes('data-action="select-direct-skill" data-id="sk-direct"'));
  assert.ok(html.includes('Direct skill body'));
  assert.ok(!html.includes('data-form="skill-find"'), 'memory search stays gated by memory:read');
});

test('without skill:write the direct create is absent and said so', () => {
  const html = renderSkills(stateWith(['memory:read', 'memory:procedure_write']));
  assert.ok(!html.includes('data-form="skill-create"'));
  assert.ok(html.includes('<code>skill:write</code>, so the direct create is unavailable.'));
  assert.ok(html.includes('data-form="skill-register"'), 'the pipeline surface stays');
});

test('without memory:procedure_write the register is absent and said so', () => {
  const html = renderSkills(stateWith(['memory:read', 'skill:write']));
  assert.ok(!html.includes('data-form="skill-register"'));
  assert.ok(html.includes('<code>memory:procedure_write</code>, so the pipeline register is unavailable.'));
  assert.ok(html.includes('data-form="skill-create"'), 'the direct surface stays');
});

test('without memory:read the section is a placeholder with no read ops', () => {
  const html = renderSkills(stateWith(['skill:write']));
  assert.ok(html.includes('<code>memory:read</code>, so nothing is shown.'));
  assert.ok(!html.includes('data-form="skill-validate"'));
  assert.ok(!html.includes('data-form="skill-audit"'));
  assert.ok(!html.includes('data-form="skill-find"'));
});

test('a hostile skill name stays escaped in rows and detail', () => {
  const hostile = '<script>alert(1)</script>';
  const state = stateWith(SKILL_ALL, {
    skills: [{ name: hostile, description: 'd', version: 1, uri: 'ukma://x' }],
    selectedSkill: { name: hostile, version: 1, digest: 'd', body: '<img src=x onerror=alert(1)>' },
  });
  const html = renderSkills(state);
  const raw = '<script>alert(1)</script>';
  assert.ok(!html.includes(raw), 'the name is escaped in the row');
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
  assert.ok(!html.includes('<img src=x onerror=alert(1)>'));
});

test('skill find results are capped at twenty and escaped', () => {
  const hits = Array.from({ length: 30 }, (_, i) => ({ name: `h${i}`, version: 1 }));
  hits[5].name = '<b>hostile</b>';
  const state = stateWith(SKILL_ALL, { assets: { ...stateWith(SKILL_ALL).assets, skillFind: hits } });
  const html = renderSkills(state);
  assert.ok(html.includes('h19'));
  assert.ok(!html.includes('h20'), 'the list is capped at twenty');
  assert.ok(!html.includes('<b>hostile</b>'));
  assert.ok(html.includes('&lt;b&gt;hostile&lt;/b&gt;'));
});

// ---- T2.1: the sessions console ----

const SESSION_WRITE = ['memory:read', 'memory:write'];
const SESSION_ALL = ['memory:read', 'memory:write', 'memory:session_manage'];
const selectedState = (scopes, overrides = {}) =>
  stateWith(scopes, {
    selectedSessionId: 's-1',
    selectedSession: {
      session_id: 's-1',
      state: 'active',
      turn_count: 3,
      etag: 'e1',
      updated_at: 't0',
      turns: [],
      ...overrides,
    },
    ...overrides,
  });

test('the V-4 case: write without session_manage offers append/commit but no delete', () => {
  const html = renderSessions(selectedState(SESSION_WRITE), {});
  assert.ok(html.includes('data-form="session-append"'), 'the append form is offered');
  assert.ok(html.includes('data-form="session-commit"'), 'the commit form is offered');
  assert.ok(!html.includes('data-form="session-delete"'), 'the delete form is simply absent');
});

test('a session_manage principal gets all three forms', () => {
  const html = renderSessions(selectedState(SESSION_ALL), {});
  assert.ok(html.includes('data-form="session-append"'));
  assert.ok(html.includes('data-form="session-commit"'));
  assert.ok(html.includes('data-form="session-delete"'));
  assert.ok(html.includes('tombstone'), 'the honest note is under the delete form');
});

test('the forms require a selected session', () => {
  const html = renderSessions(stateWith(SESSION_ALL), {});
  assert.ok(!html.includes('data-form="session-append"'));
  assert.ok(!html.includes('data-form="session-delete"'));
});

test('a reader sees a not-offered placeholder instead of the write zone', () => {
  const html = renderSessions(selectedState(READ), {});
  assert.ok(!html.includes('data-form="session-append"'));
  assert.ok(html.includes('so appending and committing are unavailable'));
});

test('the armed delete shows the typed-id confirm field', () => {
  const state = selectedState(SESSION_ALL, {
    assets: { ...stateWith(SESSION_ALL).assets, sessionDeleteArmed: { id: 's-1', until: 1 } },
  });
  const html = renderSessions(state, {});
  assert.ok(html.includes('data-armed="true"'));
  assert.ok(html.includes('name="confirmId"'));
  const idle = renderSessions(selectedState(SESSION_ALL), {});
  assert.ok(idle.includes('data-armed="false"'));
  assert.ok(!idle.includes('name="confirmId"'));
});

test('a hostile session id stays escaped in the confirm label', () => {
  const hostile = 's-1<script>alert(1)</script>';
  const state = selectedState(SESSION_ALL, {
    selectedSessionId: hostile,
    assets: { ...stateWith(SESSION_ALL).assets, sessionDeleteArmed: { id: hostile, until: 1 } },
  });
  state.selectedSession.session_id = hostile;
  const html = renderSessions(state, {});
  assert.ok(!html.includes('<script>alert(1)</script>'));
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
});

test('the sessions console renders its audit line', () => {
  const state = selectedState(SESSION_ALL, {
    assets: { ...stateWith(SESSION_ALL).assets, sessionLastAction: { op: 'memory.session_delete', message: 'tombstoned' } },
  });
  const html = renderSessions(state, {});
  assert.ok(html.includes('memory.session_delete'));
  assert.ok(html.includes('tombstoned'));
});

// ---- templates console ----

test('the templates console is a placeholder without system:key_admin', () => {
  const html = renderTemplatesConsole(stateWith(['memory:read']));
  assert.ok(html.includes('so the templates console is not offered'));
  assert.ok(!html.includes('data-form="template-list"'));
  assert.ok(!html.includes('data-form="template-publish"'));
  assert.ok(!html.includes('data-form="template-delete"'));
});

test('with system:key_admin all four template forms are offered', () => {
  const html = renderTemplatesConsole(stateWith(['system:key_admin']));
  assert.ok(html.includes('data-form="template-list"'));
  assert.ok(html.includes('data-form="template-get"'));
  assert.ok(html.includes('data-form="template-publish"'));
  assert.ok(html.includes('data-form="template-delete"'));
});

test('the templates console renders the per-kind listing, the kind detail, and the receipt', () => {
  const state = stateWith(['system:key_admin'], {
    assets: {
      templates: {
        items: [
          { kind: 'working', default: { default_trust: 50, ttl_hours: 24, consolidate: false }, effective: { default_trust: 50, ttl_hours: 24, consolidate: false }, source: 'default' },
          { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 75, ttl_hours: null, consolidate: true }, source: 'override' },
        ],
        selectedTemplateId: 'semantic',
        detail: { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 75, ttl_hours: null, consolidate: true }, source: 'override' },
        receipt: { account_id: 'acct-1', kind: 'semantic', source: 'override' },
      },
    },
  });
  const html = renderTemplatesConsole(state);
  assert.ok(html.includes('Templates (2)'));
  assert.ok(html.includes('<code>working</code>'));
  assert.ok(html.includes('trust 50.00'));
  assert.ok(html.includes('ttl 24.00h'));
  assert.ok(html.includes('∞'));
  assert.ok(html.includes('consolidate yes'));
  assert.ok(html.includes('consolidate no'));
  assert.ok(html.includes('Kind detail'));
  assert.ok(html.includes('Last mutation receipt'));
});

test('the templates console renders the audit line', () => {
  const state = stateWith(['system:key_admin'], {
    assets: {
      ...stateWith(['system:key_admin']).assets,
      templatesLastAction: { op: 'system.template_publish', message: 'template published' },
    },
  });
  const html = renderTemplatesConsole(state);
  assert.ok(html.includes('system.template_publish'));
  assert.ok(html.includes('template published'));
});

test('hostile template values stay escaped in the templates console (MC-UI-06)', () => {
  const hostile = '<script>alert(1)</script>';
  const state = stateWith(['system:key_admin'], {
    assets: {
      templates: {
        items: [{ kind: hostile, default: null, effective: null, source: hostile }],
        selectedTemplateId: null,
        detail: null,
        receipt: null,
      },
    },
  });
  const html = renderTemplatesConsole(state);
  assert.ok(!html.includes('<script>alert(1)</script>'));
  assert.ok(html.includes('&lt;script&gt;'));
});

// ---- snapshots console ----

test('the asset nav offers the snapshots link to a snapshot manager', () => {
  const html = renderAssetNav(stateWith(['system:snapshot']));
  assert.ok(html.includes('href="#asset-snapshots"'));
  assert.ok(html.includes('>Snapshots<'));
});

test('the asset nav omits the snapshots link when the scope is missing', () => {
  const html = renderAssetNav(stateWith(['system:read']));
  assert.ok(!html.includes('href="#asset-snapshots"'));
});

test('the snapshots console is a placeholder without system:snapshot', () => {
  const html = renderSnapshotsConsole(stateWith(['system:read']));
  assert.ok(html.includes('the snapshots console is unavailable'));
  assert.ok(!html.includes('data-form="snapshot-log"'));
  assert.ok(!html.includes('data-form="snapshot-commit"'));
  assert.ok(!html.includes('data-form="snapshot-restore"'));
});

test('with system:snapshot all eight snapshot forms are offered', () => {
  const html = renderSnapshotsConsole(stateWith(['system:snapshot']));
  assert.ok(html.includes('data-form="snapshot-log"'));
  assert.ok(html.includes('data-form="snapshot-versions"'));
  assert.ok(html.includes('data-form="snapshot-show"'));
  assert.ok(html.includes('data-form="snapshot-diff"'));
  assert.ok(html.includes('data-form="snapshot-diff-paths"'));
  assert.ok(html.includes('data-form="snapshot-commit"'));
  assert.ok(html.includes('data-form="snapshot-restore"'));
  assert.ok(html.includes('data-form="snapshot-ignore-rules"'));
});

test('the snapshots console renders the manifest chain and the read receipts', () => {
  const state = stateWith(['system:snapshot'], {
    assets: {
      ...stateWith(['system:snapshot']).assets,
      snapshots: {
        chain: [
          { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
        ],
        chainTotal: 1,
        chainHasMore: false,
        versions: [
          { manifest_id: 'snap-2', created_at: 't2', revision_id: 'rev-2', present: true },
          { manifest_id: 'snap-1', created_at: 't1', revision_id: 'rev-1', present: false },
        ],
        versionsUri: 'a/x',
        versionsTotal: 2,
        versionsHasMore: false,
        show: {
          manifest: { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
          uri_status: { uri: 'a/x', in_manifest: true, pinned_revision: 'rev-2', pinned_present: true, current_live: true, current_revision: 'rev-2' },
        },
        diff: { added: ['a/new'], changed: ['a/changed'], removed: ['a/gone'] },
        diffPaths: { entries: [{ uri: 'a/changed', kind: 'changed' }], offset: 0, limit: 50, total: 1, has_more: false },
        commit: { manifest: { id: 'snap-3' }, created: true, applied: 2 },
        restore: null,
        ignoreRules: null,
      },
    },
  });
  const html = renderSnapshotsConsole(state);
  assert.ok(html.includes('Manifest chain (1 of 1)'));
  assert.ok(html.includes('<code>snap-2</code>'));
  assert.ok(html.includes('Revision history for <code>a/x</code>'));
  assert.ok(html.includes('tombstone'), 'the present=false rendering');
  assert.ok(html.includes('added 1'));
  assert.ok(html.includes('changed 1'));
  assert.ok(html.includes('removed 1'));
  assert.ok(html.includes('Last commit receipt'));
  assert.ok(html.includes('applied 2'));
});

test('the snapshots console renders the restore outcome and the ignore rules', () => {
  const state = stateWith(['system:snapshot'], {
    assets: {
      ...stateWith(['system:snapshot']).assets,
      snapshots: {
        chain: [], chainTotal: 0, chainHasMore: false,
        versions: [], versionsUri: null, versionsTotal: 0, versionsHasMore: false,
        show: null, diff: null, diffPaths: null,
        commit: null,
        restore: {
          outcome: {
            rolled_back: ['rev-3'],
            reapplied: ['rev-2'],
            tombstoned: ['a/gone'],
            manifest: { id: 'snap-1' },
            no_op: false,
          },
        },
        ignoreRules: { patterns: ['a/*'], version: 2, bumped: true },
      },
    },
  });
  const html = renderSnapshotsConsole(state);
  assert.ok(html.includes('Last restore outcome'));
  assert.ok(html.includes('rolled back 1'));
  assert.ok(html.includes('Ignore rules'));
  assert.ok(html.includes('version 2'));
});

test('the snapshots restore arm switches its button label and requires the confirm field', () => {
  const unarmed = renderSnapshotsConsole(stateWith(['system:snapshot']));
  assert.ok(unarmed.includes('Arm restore'));
  assert.ok(!unarmed.includes('Confirm restore (armed)'));

  const state = stateWith(['system:snapshot'], {
    assets: {
      ...stateWith(['system:snapshot']).assets,
      snapshotRestoreArmed: { id: 'snap-1', until: 9999999999 },
    },
  });
  const armed = renderSnapshotsConsole(state);
  assert.ok(armed.includes('Confirm restore (armed)'));
});

test('the snapshots console renders its audit line', () => {
  const state = stateWith(['system:snapshot'], {
    assets: {
      ...stateWith(['system:snapshot']).assets,
      snapshotsLastAction: { op: 'system.snapshot_commit', message: 'captured' },
    },
  });
  const html = renderSnapshotsConsole(state);
  assert.ok(html.includes('system.snapshot_commit'));
  assert.ok(html.includes('captured'));
});

test('hostile snapshot values stay escaped in the snapshots console (MC-UI-06)', () => {
  const hostile = '<script>alert(1)</script>';
  const state = stateWith(['system:snapshot'], {
    assets: {
      ...stateWith(['system:snapshot']).assets,
      snapshots: {
        chain: [{ id: hostile, created_at: 't', parent_id: null, entity_count: 1, ignore_rules_version: 0, restored_from: null }],
        chainTotal: 1,
        chainHasMore: false,
        versions: [], versionsUri: null, versionsTotal: 0, versionsHasMore: false,
        show: null, diff: null, diffPaths: null,
        commit: null, restore: null, ignoreRules: null,
      },
    },
  });
  const html = renderSnapshotsConsole(state);
  assert.ok(!html.includes('<script>alert(1)</script>'));
  assert.ok(html.includes('&lt;script&gt;'));
});
