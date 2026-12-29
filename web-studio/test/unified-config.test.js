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
  assert.match(html, /data-form="settings-config-file-set"/);
  // The honest boundaries are stated: masked credential + merge + restart.
  assert.match(html, /environment-variable names/);
  assert.match(html, /keep their current values/);
  assert.match(html, /next gateway boot/);
});

test('the_unified_config_write_is_hidden_without_system_manage', () => {
  const state = setView(createState({ scopes: ['system:read'] }), 'settings');
  const html = render(state);
  // The read is still offered (system:read); the write is not.
  assert.match(html, /data-op="system\.config_get"/);
  assert.ok(!html.includes('data-form="settings-config-file-set"'), 'a write form leaked without system:manage');
});

test('the_settings_page_refuses_without_any_system_scope', () => {
  const state = setView(createState({ scopes: ['memory:read'] }), 'settings');
  const html = render(state);
  assert.match(html, /badge--warn/);
  assert.ok(!html.includes('data-op="system.config_get"'), 'a read form leaked without system:read');
  assert.ok(!html.includes('data-form="settings-config-file-set"'), 'a write form leaked without system:manage');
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
