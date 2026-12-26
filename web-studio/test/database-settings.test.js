// Database Intelligence + Models & configuration in the studio: the new pages
// appear only for a scope that can back them (I-4), the typed forms carry the
// wire shapes of DBAPI-01..06, hostile values stay escaped (MC-UI-06), and
// the settings page states the file-config boundary honestly instead of
// pretending to manage `~/.ukma/*.json` over the wire.
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderStudio } from '../src/render.js';
import { createState, setView } from '../src/state.js';
import { capabilities, DEFAULT_DEV_SCOPES } from '../src/permissions.js';
import { NAV, findPage } from '../src/nav.js';

const DB_SCOPES = ['database:read', 'database:connect', 'database:query'];

const WHO = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: [...DB_SCOPES, 'system:read', 'system:manage'],
};

const options = () => ({ who: WHO, health: null });

const render = (state, who = WHO) => renderStudio(state, options(who));

// ---- scopes & capabilities ----

test('the_dev_scope_union_includes_every_database_scope', () => {
  for (const scope of DB_SCOPES) {
    assert.ok(DEFAULT_DEV_SCOPES.includes(scope), `${scope} is missing from DEFAULT_DEV_SCOPES`);
  }
});

test('database_capabilities_mirror_the_registry_scopes', () => {
  // Each gate is a single registry scope, never derived.
  const readOnly = capabilities(['database:read']);
  assert.equal(readOnly.canReadDatabase, true);
  assert.equal(readOnly.canConnectDatabase, false);
  assert.equal(readOnly.canQueryDatabase, false);

  const full = capabilities(DB_SCOPES);
  assert.equal(full.canReadDatabase, true);
  assert.equal(full.canConnectDatabase, true);
  assert.equal(full.canQueryDatabase, true);

  assert.equal(capabilities(['system:manage']).canManageConfig, true);
  assert.equal(capabilities(['system:read']).canManageConfig, false);
});

// ---- navigation ----

test('the_database_group_offers_its_pages_only_with_a_database_scope', () => {
  const group = NAV.find((entry) => entry.id === 'database');
  assert.ok(group, 'the database group is in the nav');
  assert.deepEqual(
    group.pages.map((page) => page.id),
    ['database', 'database-ops'],
  );

  const none = capabilities(['memory:read']);
  for (const page of group.pages) {
    assert.equal(page.offered(none), false, `${page.id} is offered without any database scope`);
  }
  const withDb = capabilities(DB_SCOPES);
  for (const page of group.pages) {
    assert.equal(page.offered(withDb), true, `${page.id} is not offered with the database scopes`);
  }

  assert.ok(findPage('settings'), 'the settings page is a known page');
  assert.equal(findPage('settings').offered(capabilities(['memory:read'])), false);
  assert.equal(findPage('settings').offered(capabilities(['system:read'])), true);
});

// ---- state slots ----

test('the_state_declares_the_database_and_settings_slots', () => {
  const state = createState({ scopes: DB_SCOPES });
  assert.deepEqual(state.dbConnections, []);
  assert.equal(state.dbResult, null);
  assert.equal(state.dbOps, null);
  assert.deepEqual(state.settings, { capabilities: null, lastAction: null });
  assert.equal(state.assets.dbLastAction, null);
});

// ---- database console ----

test('the_database_console_renders_the_typed_forms_and_the_connection_list', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      dbConnections: [
        {
          connection_id: 'analytics',
          engine: 'postgres',
          endpoint: 'db.example.com:5432',
          database: 'metrics',
          profile_built: true,
          last_probe: 'ok',
        },
      ],
    },
    'database',
  );
  const html = render(state);
  // The six typed forms, each gated by its scope.
  assert.match(html, /data-form="db-connections-list"/);
  assert.match(html, /data-form="db-connect"/);
  assert.match(html, /data-form="db-disconnect"/);
  assert.match(html, /data-form="db-profile"/);
  assert.match(html, /data-form="db-query"/);
  assert.match(html, /data-form="db-generate"/);
  // The connection appears in the list and in every selector.
  assert.match(html, /analytics/);
  assert.match(html, /db\.example\.com:5432/);
  assert.match(html, /<select[^>]*name="disconnect"/);
  assert.match(html, /<select[^>]*name="profile"/);
  assert.match(html, /<select[^>]*name="connection"/);
  // The credential is a password field with the wire-only note.
  assert.match(html, /name="credential" type="password"/);
  assert.match(html, /ukma db-setup/);
});

test('the_database_console_escapes_hostile_connection_values', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      dbConnections: [
        {
          connection_id: '"><script>alert(1)</script>',
          engine: '<img src=x onerror=alert(2)>',
          endpoint: "'; DROP TABLE t;--",
          database: '<b>db</b>',
          profile_built: false,
          last_probe: null,
        },
      ],
    },
    'database',
  );
  const html = render(state);
  // The injection lives in inert escaped text: no raw tag may appear. (The
  // `onerror=…` substring alone is not a leak — with `<` escaped it cannot
  // reach an attribute position, so the check is for raw tags, not words.)
  assert.ok(!html.includes('<script>'), 'a raw <script> tag leaked into the console');
  assert.ok(!html.includes('<img'), 'a raw <img> tag leaked into the console');
  assert.match(html, /&lt;script&gt;/);
  assert.match(html, /&lt;img/);
});

test('the_database_console_refuses_without_any_database_scope', () => {
  const state = setView(createState({ scopes: ['memory:read'] }), 'database');
  const html = render(state);
  assert.match(html, /badge--warn/);
  assert.ok(!html.includes('data-form="db-connect"'), 'a connect form was offered without database:connect');
});

test('the_database_console_offers_only_the_forms_its_scopes_back', () => {
  const state = setView(createState({ scopes: ['database:read'] }), 'database');
  const html = render(state);
  assert.match(html, /data-form="db-connections-list"/);
  assert.match(html, /data-form="db-profile"/);
  assert.ok(!html.includes('data-form="db-connect"'), 'a connect form leaked to a read-only principal');
  assert.ok(!html.includes('data-form="db-query"'), 'a query form leaked to a read-only principal');
});

test('the_database_console_renders_a_query_result_as_a_typed_table', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      dbResult: {
        plan: { row_limit: 100, sql: 'SELECT id, name FROM users', strategy: 'passthrough', tables: ['users'] },
        result: { columns: ['id', 'name'], rows: [[1, 'ada'], [2, null]], truncated: true },
      },
    },
    'database',
  );
  const html = render(state);
  assert.match(html, /SELECT id, name FROM users/);
  assert.match(html, /passthrough/);
  assert.match(html, /NULL/);
  assert.match(html, /truncated/);
});

// ---- database ops ----

test('the_database_ops_page_offers_all_six_operations_gated_by_scope', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'database-ops');
  const html = render(state);
  for (const op of [
    'database.connections',
    'database.connect',
    'database.disconnect',
    'database.profile',
    'database.query',
    'database.generate',
  ]) {
    assert.ok(html.includes(`data-op="${op}"`), `${op} has no generic panel`);
  }

  const readOnly = setView(createState({ scopes: ['database:read'] }), 'database-ops');
  const readHtml = render(readOnly);
  assert.ok(readHtml.includes('data-op="database.connections"'));
  assert.ok(!readHtml.includes('data-op="database.connect"'), 'a connect panel leaked to a read-only principal');
  assert.ok(!readHtml.includes('data-op="database.query"'), 'a query panel leaked to a read-only principal');
});

// ---- settings ----

test('the_settings_page_shows_the_model_wiring_and_offers_the_config_keys', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      settings: {
        capabilities: {
          llm: { status: 'wired', provider: 'openai', model: 'gpt-test', timeout_secs: 30 },
          adapters: [
            {
              adapter_id: 'file',
              adapter_version: '1',
              backend_kind: 'filesystem',
              supported_ports: ['MetadataStore'],
            },
          ],
          domains: { database: 6, memory: 40 },
        },
        lastAction: null,
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /data-form="settings-capabilities"/);
  assert.match(html, /wired/);
  assert.match(html, /openai/);
  assert.match(html, /gpt-test/);
  assert.match(html, /data-form="settings-config-set"/);
  assert.match(html, /system\.update_configuration/);
  // The honest boundary: file writes take effect at the next boot, and the
  // CLI wizards manage the same files from the host shell.
  assert.match(html, /llm-setup/);
  assert.match(html, /next gateway boot/);
});

test('the_settings_page_reports_the_unwired_model_state_with_its_note', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      settings: {
        capabilities: { llm: { status: 'unwired', note: 'missing UKMA_LLM_API_KEY, UKMA_LLM_MODEL' } },
        lastAction: null,
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /unwired/);
  assert.match(html, /missing UKMA_LLM_API_KEY/);
});

test('the_settings_page_refuses_without_system_scopes', () => {
  const state = setView(createState({ scopes: ['memory:read'] }), 'settings');
  const html = render(state);
  assert.match(html, /badge--warn/);
  assert.ok(!html.includes('data-form="settings-config-set"'));
});

// ---- the host config-file surface (SYS-49..52) ----

test('the_settings_page_offers_the_config_file_reads_and_writes', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = render(state);
  // The reads are generic data-op forms writing into the declared slots.
  assert.match(html, /data-op="system\.llm_config_get"[^>]*data-result="llmConfigFile"/);
  assert.match(html, /data-op="system\.db_config_get"[^>]*data-result="dbConfigFile"/);
  // The writes are dedicated forms.
  assert.match(html, /data-form="settings-llm-config-set"/);
  assert.match(html, /data-form="settings-db-config-set"/);
  // The honest boundaries are stated: restart_required + masked key + the
  // credential_env rule.
  assert.match(html, /next gateway boot/);
  assert.match(html, /never echoed back/);
  assert.match(html, /credential_env/);
});

test('the_settings_page_hides_the_config_file_writes_without_manage', () => {
  const state = setView(createState({ scopes: ['system:read'] }), 'settings');
  const html = render(state);
  assert.match(html, /data-op="system\.llm_config_get"/);
  assert.match(html, /data-op="system\.db_config_get"/);
  assert.ok(!html.includes('data-form="settings-llm-config-set"'), 'a write form leaked without system:manage');
  assert.ok(!html.includes('data-form="settings-db-config-set"'), 'a write form leaked without system:manage');
});

test('the_llm_file_view_shows_the_mask_never_a_secret', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      llmConfigFile: {
        configured: true,
        path: '/home/dev/.ukma/llm.json',
        base_url: 'https://api.openai.com/v1',
        model: 'gpt-4o-mini',
        timeout_secs: 120,
        api_key_set: true,
        api_key_masked: '***',
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /configured/);
  assert.match(html, /gpt-4o-mini/);
  assert.match(html, /\*\*\*/);
  assert.match(html, /never shown in full/);
});

test('the_db_file_view_renders_the_credential_free_connection_table', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      dbConfigFile: {
        configured: true,
        path: '/home/dev/.ukma/db.json',
        tenant_id: 'tenant-dev',
        project_id: 'project-dev',
        connections: [
          {
            connection_id: null,
            engine: 'postgres',
            endpoint: 'db.internal:5432',
            database: 'app',
            credential_env: 'UKMA_DB_POSTGRES_PASSWORD',
          },
        ],
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /db\.internal:5432/);
  assert.match(html, /UKMA_DB_POSTGRES_PASSWORD/);
  assert.match(html, /\(derived\)/);
});