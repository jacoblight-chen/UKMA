// The unified configuration console (ADR-105, SYS-53/54) on the settings
// page: the page is offered only to a principal the registry can back
// (I-4), the read is the generic `data-op` form writing the declared
// `configFile` slot, the write is a JSON editor gated on `system:manage`,
// the resolved view shows every section with masked credentials, hostile
// values stay escaped (MC-UI-06), and the runtime-only / restart
// boundaries are stated honestly instead of being implied.
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderStudio } from '../src/render.js';
import { createState, setView } from '../src/state.js';
import { capabilities, DEFAULT_DEV_SCOPES } from '../src/permissions.js';
import { findPage } from '../src/nav.js';

const SYS_SCOPES = ['system:read', 'system:manage'];

const WHO = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: [...SYS_SCOPES],
};

const options = () => ({ who: WHO, health: null });

const render = (state, who = WHO) => renderStudio(state, options(who));

// A resolved `system.config_get` view: one of each value shape (scalar,
// boolean, masked credential, nested object, null) across the sections.
const CONFIG_VIEW = {
  path: '/proj/.ukma/ukma.json',
  user_path: '/home/dev/.ukma/ukma.json',
  report: {
    project: { path: '/proj/.ukma/ukma.json', loaded: true },
    user: null,
    warnings: ['deprecated UKMA_LLM_API_KEY is still set'],
  },
  profile: {
    kind: 'sqlite',
    db_path: null,
    tenant_id: 'tenant-dev',
    project_id: 'project-dev',
    postgres_url: null,
    qdrant_url: null,
    mysql_url: null,
    neo4j_url: null,
  },
  encryption: { key_env: 'UKMA_ENCRYPTION_KEY', key_id: null, required: false, key_set: false },
  llm: {
    base_url: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    timeout_secs: 120,
    via_gateway: null,
    gateway_port: 8080,
    api_key_set: true,
    api_key_masked: '***',
    gateway_key_set: false,
  },
  vlm: { base_url: null, model: 'gpt-4o-mini', api_key_set: false },
  embedding: {
    base_url: null,
    model: null,
    dimension: null,
    onnx_model_path: null,
    onnx_tokenizer_path: null,
    onnx_models_dir: null,
    api_key_set: false,
  },
  rerank: { model_dir: null, model: null },
  db: {
    tenant_id: 'tenant-dev',
    project_id: 'project-dev',
    connections: [
      { connection_id: null, engine: 'sqlite', endpoint: 'data.db', database: '', credential_env: null },
    ],
  },
  gateway: { url: null, port: 8080, key_set: false },
  hooks: { scopes: null, tenant_id: 'acme', project_id: 'prod', agent_id: null, session_id: null },
  daemon: { poll_secs: 30, idle_secs: 3600 },
  extraction: { compile_model: null },
  media: { tesseract_bin: 'tesseract', base_url: null, model: null, api_key_set: false },
  security: { root_api_key_set: false },
};

// ---- scopes & capabilities ----

test('the_dev_scope_union_includes_the_system_config_scopes', () => {
  for (const scope of SYS_SCOPES) {
    assert.ok(DEFAULT_DEV_SCOPES.includes(scope), `${scope} is missing from DEFAULT_DEV_SCOPES`);
  }
});

test('the_config_gates_mirror_the_registry_scopes', () => {
  // The read gate is `system:read`; the write gate is `system:manage`.
  assert.equal(capabilities(['system:read']).canReadSystem, true);
  assert.equal(capabilities(['system:read']).canManageConfig, false);
  assert.equal(capabilities(['system:manage']).canReadSystem, false);
  assert.equal(capabilities(['system:manage']).canManageConfig, true);
});

// ---- navigation ----

test('the_settings_page_is_offered_by_either_system_scope', () => {
  assert.ok(findPage('settings'), 'the settings page is a known page');
  assert.equal(findPage('settings').offered(capabilities(['memory:read'])), false);
  assert.equal(findPage('settings').offered(capabilities(['system:read'])), true);
  assert.equal(findPage('settings').offered(capabilities(['system:manage'])), true);
});

// ---- state slots ----

test('the_state_declares_the_unified_config_slot', () => {
  const state = createState({ scopes: SYS_SCOPES });
  assert.equal(state.configFile, null);
});

// ---- the unified config read ----

test('the_settings_page_offers_the_unified_config_read_for_system_read', () => {
  const state = setView(createState({ scopes: SYS_SCOPES }), 'settings');
  const html = render(state);
  assert.match(html, /data-op="system\.config_get"[^>]*data-result="configFile"/);
  assert.match(html, /data-form="settings-config-form-set"/);
  // The honest boundaries are stated: masked credential + merge + restart.
  assert.match(html, /environment-variable names/);
  assert.match(html, /blank fields keep their current values/i);
  assert.match(html, /next gateway boot/);
});

test('the_unified_config_write_is_hidden_without_system_manage', () => {
  const state = setView(createState({ scopes: ['system:read'] }), 'settings');
  const html = render(state);
  // The read is still offered (system:read); the write is not.
  assert.match(html, /data-op="system\.config_get"/);
  assert.ok(!html.includes('data-form="settings-config-form-set"'), 'a write form leaked without system:manage');
});

test('the_settings_page_refuses_without_any_system_scope', () => {
  const state = setView(createState({ scopes: ['memory:read'] }), 'settings');
  const html = render(state);
  assert.match(html, /badge--warn/);
  assert.ok(!html.includes('data-op="system.config_get"'), 'a read form leaked without system:read');
  assert.ok(!html.includes('data-form="settings-config-form-set"'), 'a write form leaked without system:manage');
});

test('the_unified_config_form_covers_every_writable_section', () => {
  const state = setView(createState({ scopes: SYS_SCOPES }), 'settings');
  const html = render(state);
  // Every section the form writes gets a collapsible group; `profile` and
  // `db.connections` keep their dedicated editors, so the typed form covers
  // the other eleven plus db's scalar fields.
  for (const section of ['encryption', 'llm', 'vlm', 'embedding', 'rerank', 'db', 'gateway', 'hooks', 'daemon', 'extraction', 'media', 'security']) {
    assert.match(html, new RegExp(`<summary><code>${section}</code></summary>`), `the ${section} group is missing`);
  }
  // Field names are `section.field` so the handler can group them.
  assert.match(html, /name="llm\.base_url"/);
  assert.match(html, /name="daemon\.poll_secs"/);
  assert.match(html, /name="encryption\.required"/);
  // Numeric fields render as number inputs; the boolean as a tri-state
  // select (keep / true / false).
  assert.match(html, /name="daemon\.poll_secs"[^>]*type="number"/);
  assert.match(html, /keep the current value/);
  // No JSON editor remains on the write path.
  assert.ok(!html.includes('config_file_json'), 'the JSON textarea leaked back into the write form');
});

// ---- the resolved view ----

test('the_unified_config_view_renders_every_section_and_the_load_report', () => {
  const state = setView({ ...createState({ scopes: WHO.scopes }), configFile: CONFIG_VIEW }, 'settings');
  const html = render(state);
  // The file paths and the load report.
  assert.match(html, /\/proj\/\.ukma\/ukma\.json/);
  assert.match(html, /\/home\/dev\/\.ukma\/ukma\.json/);
  assert.match(html, /Layer load report/);
  assert.match(html, /loaded/);
  // Sections of every value shape.
  assert.match(html, /<h3>llm<\/h3>/);
  assert.match(html, /<h3>encryption<\/h3>/);
  assert.match(html, /<h3>security<\/h3>/);
  // A nested object renders as JSON (quotes HTML-escaped); a boolean as an
  // on/off badge.
  assert.match(html, /sqlite/);
  assert.match(html, /&quot;engine&quot;:&quot;sqlite&quot;/);
  assert.match(html, /on/);
  assert.match(html, /off/);
  // The warning is surfaced.
  assert.match(html, /deprecated UKMA_LLM_API_KEY is still set/);
});

test('the_unified_config_view_shows_the_mask_never_a_secret', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      // The wire only ever carries the mask; a set credential shows `***`
      // and the `*_set` flag, never a raw key.
      configFile: { ...CONFIG_VIEW, llm: { ...CONFIG_VIEW.llm, api_key_set: true, api_key_masked: '***' } },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /\*\*\*/);
  // The mask is a fixed token, not a secret: no raw key material appears.
  assert.ok(!html.includes('sk-'), 'raw credential material leaked into the resolved view');
});

test('the_unified_config_view_escapes_hostile_values', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        llm: { ...CONFIG_VIEW.llm, model: '<script>alert(1)</script>' },
        gateway: { ...CONFIG_VIEW.gateway, url: "'; DROP TABLE t;--" },
        profile: { ...CONFIG_VIEW.profile, kind: '<img src=x onerror=alert(2)>' },
      },
    },
    'settings',
  );
  const html = render(state);
  // No raw tag may reach an attribute position; injections stay inert text.
  assert.ok(!html.includes('<script>'), 'a raw <script> tag leaked into the console');
  assert.ok(!html.includes('<img'), 'a raw <img> tag leaked into the console');
  assert.match(html, /&lt;script&gt;/);
  assert.match(html, /&lt;img/);
});

// ---- the runtime-only boundary ----

test('the_runtime_key_form_is_labeled_runtime_only_and_non_persistent', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = render(state);
  assert.match(html, /data-form="settings-config-set"/);
  assert.match(html, /system\.update_configuration/);
  // The honest boundary: this changes the running process only, not the file.
  assert.match(html, /runtime-only/);
  assert.match(html, /not persisted/);
});

// ---- the mysql_url field on the wire ----

test('the_resolved_view_renders_the_mysql_url_field', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: { ...CONFIG_VIEW.profile, kind: 'mysql', mysql_url: 'mysql://root@127.0.0.1:3306/ukma_test' },
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /mysql_url/);
  assert.match(html, /mysql:\/\/root@127\.0\.0\.1:3306\/ukma_test/);
});

test('the_profile_editor_offers_the_neo4j_graph_add_on_field', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: {
          ...CONFIG_VIEW.profile,
          kind: 'postgres',
          neo4j_url: 'http://127.0.0.1:7474',
        },
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /name="neo4j_url"/);
  assert.match(html, /http:\/\/127\.0\.0\.1:7474/);
  assert.match(
    html,
    /neo4jprofile/,
    'the add-on field names the build feature that serves it',
  );
});

test('the_profile_editor_offers_the_shared_mode_block_for_sqlite', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: { ...CONFIG_VIEW.profile, kind: 'sqlite' },
      },
    },
    'settings',
  );
  const html = render(state);
  // The block is visible under kind=sqlite and names the recommended shape.
  assert.match(html, /Same-host small-team sharing/);
  assert.match(html, /data-shared-dir/);
  assert.match(html, /ukma-team\.sqlite/);
  // With no resolved db_path the preview shows the derived placeholder.
  assert.match(html, /&lt;dir&gt;\/ukma-team\.sqlite/);
  // The honest boundaries: the factory default stays project-local, the
  // parent directory must exist, and `.ukma/` is not a safe home.
  assert.match(html, /&lt;cwd&gt;\/\.ukma\/ukma\.sqlite/);
  assert.match(html, /never a silent mkdir/);
  assert.match(html, /ukma uninit/);
});

test('the_shared_mode_block_is_hidden_for_other_kinds', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: { ...CONFIG_VIEW.profile, kind: 'postgres' },
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(
    html,
    /<fieldset data-kind-for="sqlite" hidden>\s*<legend>Same-host small-team sharing/,
    'the shared block carries the sqlite kind gate and stays hidden elsewhere',
  );
});

// ---- the typed storage-profile editor ----

test('the_profile_editor_is_offered_with_the_kind_dropdown_and_honest_boundaries', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = render(state);
  assert.match(html, /data-form="settings-config-profile-set"/);
  assert.match(html, /name="profile_kind"/);
  // All five L1 backends are offered.
  for (const kind of ['memory', 'embedded', 'sqlite', 'postgres', 'mysql']) {
    assert.match(html, new RegExp(`<option value="${kind}"`), `the ${kind} option is missing`);
  }
  // The honest boundaries: field-level merge + restart.
  assert.match(html, /Blank fields keep their current values/);
  assert.match(html, /next gateway boot/);
});

test('the_profile_editor_is_hidden_without_system_manage', () => {
  const state = setView(createState({ scopes: ['system:read'] }), 'settings');
  const html = render(state);
  assert.ok(!html.includes('data-form="settings-config-profile-set"'), 'the profile editor leaked without system:manage');
});

test('the_profile_editor_shows_only_the_fieldset_matching_the_current_kind', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: { ...CONFIG_VIEW, profile: { ...CONFIG_VIEW.profile, kind: 'postgres' } },
    },
    'settings',
  );
  const html = render(state);
  // The postgres fieldset is visible; the others are hidden by kind.
  assert.match(html, /data-kind-for="postgres"(?![^>]*hidden)/);
  assert.match(html, /data-kind-for="mysql"[^>]*hidden/);
  // The storage-file fieldset is shared by sqlite and embedded; both are
  // hidden when the resolved kind is postgres.
  assert.match(html, /data-kind-for="sqlite embedded"[^>]*hidden/);
  // The selected option follows the resolved kind.
  assert.match(html, /value="postgres" selected/);
});

test('the_profile_editor_prefills_from_the_resolved_profile', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: {
          ...CONFIG_VIEW.profile,
          kind: 'mysql',
          tenant_id: 'tenant-dev',
          mysql_url: 'mysql://root@127.0.0.1:33306/ukma_test',
        },
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /value="mysql" selected/);
  assert.match(html, /data-kind-for="mysql"(?![^>]*hidden)/);
  assert.match(html, /name="mysql_url" value="mysql:\/\/root@127\.0\.0\.1:33306\/ukma_test"/);
  assert.match(html, /name="tenant_id" value="tenant-dev"/);
});

test('the_profile_editor_escapes_a_hostile_prefilled_url', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        profile: {
          ...CONFIG_VIEW.profile,
          kind: 'mysql',
          mysql_url: '"><script>alert(1)</script>',
        },
      },
    },
    'settings',
  );
  const html = render(state);
  assert.ok(!html.includes('<script>'), 'a raw <script> tag leaked into the profile editor');
  assert.match(html, /&lt;script&gt;/);
});

// ---- the redesigned page: status block, collapsed groups, prefill ----

test('the_status_block_shows_the_storage_profile_and_its_durability', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      settings: {
        capabilities: { llm: { status: 'wired', provider: 'openai', model: 'gpt-test', timeout_secs: 30 } },
        storageStatus: { profile: 'sqlite', durable: true, adapters: ['sqlite'], warnings: [] },
        lastAction: null,
      },
    },
    'settings',
  );
  const html = render(state);
  assert.match(html, /<h3>Status<\/h3>/);
  assert.match(html, /storage sqlite/);
  assert.match(html, /durable/);
  // A non-durable profile is labeled honestly, not dressed up.
  const memory = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      settings: {
        capabilities: null,
        storageStatus: { profile: 'memory', durable: false, adapters: ['in-memory'], warnings: ['memory profile is not durable (tests/benchmarks only)'] },
        lastAction: null,
      },
    },
    'settings',
  );
  const memoryHtml = render(memory);
  assert.match(memoryHtml, /badge--warn">storage memory/);
  assert.match(memoryHtml, /not durable \(tests\/benchmarks only\)/);
});

test('the_refresh_pulls_the_status_block_via_the_capabilities_form', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = render(state);
  // The status form is still the capabilities form (the handler also pulls
  // system.storage_status into the same snapshot).
  assert.match(html, /data-form="settings-capabilities"/);
  assert.match(html, /Refresh status/);
  // Before any snapshot, the block says so honestly.
  assert.match(html, /No snapshot yet/);
});

test('the_section_groups_are_collapsed_details_prefilled_from_the_read', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      configFile: {
        ...CONFIG_VIEW,
        llm: { ...CONFIG_VIEW.llm, model: 'gpt-4o-mini', timeout_secs: 120 },
      },
    },
    'settings',
  );
  const html = render(state);
  // Every section group is a <details> without `open` — collapsed by
  // default, one section at a time.
  const detailsCount = (html.match(/<details class="op-fields">/g) ?? []).length;
  assert.ok(detailsCount >= 12, `expected at least 12 section groups, got ${detailsCount}`);
  assert.ok(!html.includes('<details class="op-fields" open'), 'a section group leaked open');
  // The resolved values prefill the fields: text as a value, numbers as a
  // value, booleans as the selected option.
  assert.match(html, /id="settings-cfg-llm-model"[^>]*value="gpt-4o-mini"/);
  assert.match(html, /id="settings-cfg-llm-timeout_secs"[^>]*value="120"/);
  assert.match(html, /<option value="false" selected>false<\/option>/);
});
