// The function-menu model: a top-level page or a domain group (submenu),
// per-scope offering (I-4: not offered = not shown), the known-view
// resolution, and the active-page switch.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  NAV,
  allPages,
  findPage,
  isKnownView,
  offeredPages,
} from '../src/nav.js';
import { createState, setView } from '../src/state.js';
import { stateCapabilities } from '../src/state.js';
import { renderNav, resolveActiveView } from '../src/render.js';

// The broadest principal: every scope the studio reasons about, so every
// page is offered.
const ALL_SCOPES = [
  'memory:read',
  'memory:write',
  'memory:review',
  'memory:forget',
  'memory:manage',
  'system:manage',
  'system:read',
  'system:key_admin',
  'system:snapshot',
  'document:read',
  'document:index',
  'document:review',
  'document:analyze',
  'memory:session_manage',
  'kanban:read',
  'kanban:write',
  'namespace:read',
  'namespace:write',
  'gateway:read',
  'gateway:write',
  'gateway:admin',
  'memory:procedure_write',
  'memory:procedure_review',
  'memory:consolidate',
  'skill:write',
  'code:read',
  'code:index',
  'code:index_admin',
  'trace:read',
  'trace:write',
  'trace:verify',
  'trace:approve',
  'trace:admin',
];

const capsFor = (scopes) => stateCapabilities(createState({ scopes }));

test('the_menu_is_one_direct_page_and_seven_domain_groups', () => {
  assert.equal(NAV.length, 8);
  const direct = NAV.filter((e) => !e.pages);
  const groups = NAV.filter((e) => e.pages);
  assert.deepEqual(
    direct.map((e) => e.id),
    ['dashboard'],
  );
  assert.deepEqual(
    groups.map((g) => g.id),
    ['memory', 'memory-governance', 'documents-skills', 'system', 'access', 'code', 'traceability'],
  );
  for (const group of groups) {
    assert.ok(group.pages.length > 0, `group ${group.id} has pages`);
  }
});

test('every_page_id_is_unique_and_findable', () => {
  const pages = allPages();
  assert.equal(pages.length, 38);
  const ids = pages.map((p) => p.id);
  assert.equal(new Set(ids).size, ids.length, 'ids are unique');
  for (const page of pages) {
    assert.ok(page.offered, `page ${page.id} has an offered predicate`);
    assert.equal(findPage(page.id).id, page.id);
    assert.ok(isKnownView(page.id));
  }
  assert.equal(findPage('no-such-page'), null);
  assert.equal(isKnownView('no-such-page'), false);
});

test('the_broadest_principal_sees_every_page', () => {
  const offered = offeredPages(capsFor(ALL_SCOPES));
  assert.deepEqual(
    offered.map((p) => p.id),
    allPages().map((p) => p.id),
  );
  assert.equal(offered.length, 38);
});

test('a_read_only_principal_sees_only_the_pages_read_can_back', () => {
  const ids = offeredPages(capsFor(['memory:read']))
    .map((p) => p.id)
    .sort();
  assert.deepEqual(ids, [
    'browser',
    'chat',
    'compile',
    'dashboard',
    'editor',
    'memory-assets',
    'oauth',
    'privacy',
    'rules',
    'consolidation',
    'sessions',
    'skills',
    'tree',
    'working',
  ].sort());
});

test('a_principal_with_no_scopes_sees_only_the_dashboard', () => {
  assert.deepEqual(
    offeredPages(capsFor([])).map((p) => p.id),
    ['dashboard'],
  );
});

test('the_menu_marks_the_active_page', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    view: 'tree',
  };
  const nav = renderNav(state, 'tree');
  assert.match(nav, /class="nav-link nav-link--active"[^>]*data-view="tree"/);
  // The group whose active page it is gets the toggle highlight.
  assert.match(nav, /nav-toggle--active/);
});

test('the_menu_hides_groups_whose_pages_are_all_unoffered', () => {
  // No scopes: only the dashboard is offered, so every group is hidden.
  const nav = renderNav(createState({ scopes: [] }), 'dashboard');
  assert.equal(nav.includes('nav-group'), false, 'no group is shown');
  assert.match(nav, /data-view="dashboard"/);
});

test('the_requirements_item_shows_the_pending_candidate_badge', () => {
  const base = {
    ...createState({ scopes: ['document:read'] }),
    assets: {
      requirements: {
        items: [
          { status: 'candidate' },
          { status: 'candidate' },
          { status: 'approved' },
        ],
      },
    },
  };
  assert.match(renderNav(base, 'requirements'), /badge--warn">2/);
  const zero = {
    ...createState({ scopes: ['document:read'] }),
    assets: { requirements: { items: [{ status: 'approved' }] } },
  };
  assert.equal(renderNav(zero, 'requirements').includes('badge--warn'), false);
});

test('resolveActiveView_returns_a_known_page_even_when_unoffered', () => {
  // I-4: a known page always renders; its console self-gates with an honest
  // notice. Only an unknown id falls back.
  assert.equal(
    resolveActiveView({ view: 'documents' }, stateCapabilities(createState({ scopes: [] }))),
    'documents',
  );
  assert.equal(
    resolveActiveView({ view: 'jobs' }, stateCapabilities(createState({ scopes: [] }))),
    'jobs',
  );
  assert.equal(
    resolveActiveView({ view: 'not-a-page' }, capsFor(ALL_SCOPES)),
    'dashboard',
  );
  assert.equal(
    resolveActiveView({ view: 'dashboard' }, stateCapabilities(createState({ scopes: [] }))),
    'dashboard',
  );
});

test('setView_switches_the_active_page_and_preserves_state', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    query: 'memory',
  };
  const next = setView(state, 'tree');
  assert.equal(next.view, 'tree');
  assert.equal(next.query, 'memory');
  assert.equal(state.view, 'dashboard', 'the original state is not mutated');
});
