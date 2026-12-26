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
  'database:read',
  'database:connect',
  'database:query',
];

const capsFor = (scopes) => stateCapabilities(createState({ scopes }));

test('the_menu_is_one_direct_page_and_eight_domain_groups', () => {
  assert.equal(NAV.length, 9);
  const direct = NAV.filter((e) => !e.pages);
  const groups = NAV.filter((e) => e.pages);
  assert.deepEqual(
    direct.map((e) => e.id),
    ['dashboard'],
  );
  assert.deepEqual(
    groups.map((g) => g.id),
    ['memory', 'memory-governance', 'documents-skills', 'system', 'access', 'code', 'traceability', 'database'],
  );
  for (const group of groups) {
    assert.ok(group.pages.length > 0, `group ${group.id} has pages`);
  }
});

test('every_page_id_is_unique_and_findable', () => {
  const pages = allPages();
  assert.equal(pages.length, 41);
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
  assert.equal(offered.length, 41);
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
  // The selection is produced by setView (the real navigation path): the
  // selected page is highlighted, and its group's toggle follows (the group
  // is selected when the selected page lives inside it).
  const state = setView(createState({ scopes: ['memory:read'] }), 'tree');
  const nav = renderNav(state, 'tree');
  assert.equal(state.navSelected, 'tree');
  assert.match(nav, /class="nav-link nav-link--active"[^>]*data-view="tree"/);
  assert.match(nav, /nav-toggle--active/);
});

test('every_group_toggle_is_a_real_toggle_with_exclusive_open_state', () => {
  // The sidebar accordion: each group's toggle is a button with
  // data-action="nav-toggle" + data-group (app.js flips state.navOpen), and
  // the single navOpen field makes "at most one submenu open" structural.
  const nav = renderNav({ ...createState({ scopes: ['memory:read'] }) }, 'dashboard');
  const renderedIds = [...nav.matchAll(/id="nav-([a-z-]+)"/g)].map((m) => m[1]);
  assert.ok(renderedIds.length > 0, 'some groups rendered');
  for (const id of renderedIds) {
    assert.match(
      nav,
      new RegExp(`data-action="nav-toggle" data-group="${id}"[\\s\\S]*?aria-expanded="false"`),
      `group ${id} has a collapsed toggle button`,
    );
  }
  assert.equal(nav.includes('nav-group--open'), false, 'all groups start collapsed');
  assert.equal(nav.includes('href="#nav-'), false, 'the toggle is not a fragment anchor');
});

test('opening_a_group_marks_it_open_and_leaves_the_others_collapsed', () => {
  const state = { ...createState({ scopes: ['memory:read'] }), navOpen: 'memory' };
  const nav = renderNav(state, 'dashboard');
  assert.match(
    nav,
    /class="nav-group nav-group--open" id="nav-memory"[\s\S]*?aria-expanded="true"/,
    'the opened group carries --open and aria-expanded=true',
  );
  // Every other rendered group stays collapsed: exactly one --open in total.
  const openCount = (nav.match(/nav-group--open/g) ?? []).length;
  assert.equal(openCount, 1, 'at most one submenu is open');
});

test('clicking_a_group_toggle_moves_the_selected_highlight_to_it', () => {
  // A toggle click selects the group's first offered page (the app.js
  // nav-toggle branch): the group's toggle is the only one selected, and
  // aria-current marks it for assistive tech.
  const state = { ...createState({ scopes: ['memory:read'] }), navSelected: 'browser' };
  const nav = renderNav(state, 'dashboard');
  const selectedCount = (nav.match(/nav-toggle--active/g) ?? []).length;
  assert.equal(selectedCount, 1, 'exactly one toggle is selected');
  assert.match(
    nav,
    /class="nav-toggle nav-toggle--active"[^>]*data-group="memory"[^>]*aria-current="true"/,
    'the selected group carries the highlight and aria-current',
  );
  // Exactly one toggle and exactly one page item carry the selection; the
  // page item is the group's first offered page (what the toggle selected).
  assert.equal(
    (nav.match(/nav-toggle--active/g) ?? []).length,
    1,
    'exactly one toggle is selected',
  );
  assert.equal(
    (nav.match(/nav-link--active/g) ?? []).length,
    1,
    'exactly one page item is selected',
  );
  assert.match(
    nav,
    /class="nav-link nav-link--active"[^>]*data-view="browser"/,
    'the selected page is the first offered page of the group',
  );
});

test('navigating_into_a_page_selects_its_group', () => {
  // setView keeps the menu's selection in sync with the page on screen: the
  // selection is the page id, and a group's toggle highlights when the
  // selected page lives inside it.
  const base = createState({ scopes: ['memory:read'] });
  const inGroup = setView(base, 'tree');
  assert.equal(inGroup.view, 'tree');
  assert.equal(inGroup.navSelected, 'tree', 'the selection is the page id');
  const direct = setView(inGroup, 'dashboard');
  assert.equal(direct.navSelected, 'dashboard', 'the dashboard selects itself');
  // And the rendered menu reflects it: the Memory toggle is highlighted.
  assert.match(
    renderNav(inGroup, 'tree'),
    /class="nav-toggle nav-toggle--active"[^>]*data-group="memory"/,
  );
});

test('the_dashboard_is_not_selected_until_it_is_chosen', () => {
  // The dashboard is the default view, so keying its highlight on the
  // rendered page lit it on every page. The highlight follows the selection:
  // nothing is selected on a fresh state, and only choosing Dashboard (or
  // navigating to it) selects it.
  const fresh = renderNav(createState({ scopes: ['memory:read'] }), 'dashboard');
  assert.equal(fresh.includes('nav-link--active'), false, 'nothing selected on a fresh state');
  const chosen = setView(createState({ scopes: ['memory:read'] }), 'dashboard');
  assert.match(
    renderNav(chosen, 'dashboard'),
    /class="nav-link nav-link--active"[^>]*data-view="dashboard"[^>]*aria-current="true"/,
    'choosing Dashboard selects it',
  );
  // Selecting another option moves the selection away from Dashboard.
  const elsewhere = setView(chosen, 'tree');
  assert.equal(renderNav(elsewhere, 'tree').includes('data-view="dashboard" class'), false);
  assert.match(
    renderNav(elsewhere, 'tree'),
    /class="nav-link"[^>]*data-view="dashboard"[^>]*aria-current="false"/,
    'Dashboard is no longer selected',
  );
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
