//! The structured op forms: every generic panel renders one input control
//! per template field (no JSON textarea for the request body), closed value
//! sets are dropdowns, and the invoke path rebuilds the request body from
//! the template with the right types. Also pins the db-config connection
//! rows and the typed runtime-key value form.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buildGenericInput,
  collectDbConnRows,
  coerceOpValue,
  parseConfigValue,
  templateLookup,
} from '../src/assets.js';
import { createState, setView } from '../src/state.js';
import { renderStudio } from '../src/render.js';

const WHO = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: [
    'memory:read',
    'memory:write',
    'system:read',
    'system:manage',
    'database:read',
    'database:connect',
    'database:query',
    'code:read',
  ],
};

// ---- body rebuild (pure) ----

test('buildGenericInput_keeps_template_defaults_and_types', () => {
  const template = {
    repository_id: 'default',
    revision: '@cwd',
    'page': { limit: 20 },
    max_rows: null,
    refresh: false,
    edge_kinds: [],
  };
  const entries = [
    ['repository_id', 'repo-1'],
    ['page.limit', '5'],
    ['refresh', 'true'],
    ['edge_kinds', 'imports, calls'],
  ];
  assert.deepEqual(buildGenericInput(template, entries), {
    repository_id: 'repo-1',
    revision: '@cwd',
    page: { limit: 5 },
    max_rows: null,
    refresh: true,
    edge_kinds: ['imports', 'calls'],
  });
});

test('buildGenericInput_null_template_sends_null_without_reading_fields', () => {
  assert.equal(buildGenericInput(null, [['anything', 'x']]), null);
});

test('buildGenericInput_record_lists_are_json_and_invalid_values_throw', () => {
  const template = { episode_refs: [{ id: '...' }] };
  assert.deepEqual(
    buildGenericInput(template, [['episode_refs', '[{"id": "mem-1"}]']]),
    { episode_refs: [{ id: 'mem-1' }] },
  );
  assert.throws(() => buildGenericInput(template, [['episode_refs', 'not json']]));
  assert.throws(() => buildGenericInput(template, [['episode_refs', '{"id": 1}']]));
  assert.throws(() => buildGenericInput({ n: 1 }, [['n', 'abc']]));
});

test('coerceOpValue_treats_empty_null_fields_as_null', () => {
  assert.equal(coerceOpValue(null, ''), null);
  assert.equal(coerceOpValue(null, '  '), null);
  assert.equal(coerceOpValue(null, 'x'), 'x');
  assert.equal(coerceOpValue(undefined, 'x'), 'x');
  assert.equal(coerceOpValue(3, ''), null);
  assert.equal(coerceOpValue(true, 'false'), false);
});

test('templateLookup_walks_dotted_paths', () => {
  const t = { page: { limit: 20 }, s: null };
  assert.equal(templateLookup(t, 'page.limit'), 20);
  assert.equal(templateLookup(t, 's'), null);
  assert.equal(templateLookup(t, 'nope.deep'), undefined);
});

// ---- db-config connection rows (pure) ----

test('collectDbConnRows_groups_rows_by_index_and_drops_empty_credential_env', () => {
  const rows = collectDbConnRows([
    ['dbconn1_engine', 'postgres'],
    ['dbconn1_endpoint', 'db:5432'],
    ['dbconn0_engine', 'sqlite'],
    ['dbconn0_endpoint', 'data/app.db'],
    ['dbconn0_database', ''],
    ['tenant_id', 'acme'],
  ]);
  assert.deepEqual(rows, [
    { engine: 'sqlite', endpoint: 'data/app.db', database: '' },
    { engine: 'postgres', endpoint: 'db:5432', database: '' },
  ]);
  const withEnv = collectDbConnRows([
    ['dbconn0_engine', 'mysql'],
    ['dbconn0_endpoint', 'h:3306'],
    ['dbconn0_credential_env', 'MY_DB_PW'],
  ]);
  assert.deepEqual(withEnv, [
    { engine: 'mysql', endpoint: 'h:3306', database: '', credential_env: 'MY_DB_PW' },
  ]);
});

// ---- typed runtime-key value (pure) ----

test('parseConfigValue_covers_the_four_types', () => {
  assert.equal(parseConfigValue('string', 'hello', ''), 'hello');
  assert.equal(parseConfigValue('number', '42', ''), 42);
  assert.equal(parseConfigValue('boolean', 'true', ''), true);
  assert.deepEqual(parseConfigValue('json', '', '{"a": 1}'), { a: 1 });
  assert.throws(() => parseConfigValue('number', 'abc', ''));
  assert.throws(() => parseConfigValue('json', '', 'not json'));
});

// ---- rendered forms ----

test('every_generic_panel_renders_typed_fields_instead_of_a_json_body', () => {
  const state = setView(
    { ...createState({ scopes: WHO.scopes }), dbConnections: [] },
    'database-ops',
  );
  const html = renderStudio(state, { who: WHO, health: null });
  // The connect panel: engine is a dropdown of the compiled drivers, the
  // body textarea is gone, and the template travels on the form (escaped).
  assert.match(html, /data-op="database.connect"[^>]*data-template="[^"]*engine[^"]*sqlite/);
  assert.match(
    html,
    /name="engine"[\s\S]*?<option value="sqlite" selected>sqlite<\/option>[\s\S]*?<option value="postgres">postgres<\/option>[\s\S]*?<option value="mysql">mysql<\/option>/,
  );
  // No panel asks for a hand-written JSON request body anymore.
  assert.equal(html.includes('Input (JSON)'), false, 'no JSON body textarea remains');
  assert.equal(html.includes('name="input"'), false, 'no raw input field remains');
});

test('nested_template_objects_render_as_fieldsets_and_numbers_as_number_inputs', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'code-impact');
  const html = renderStudio(state, { who: WHO, health: null });
  assert.match(html, /<legend>page<\/legend>[\s\S]*?name="page.limit"[^>]*type="number"[\s\S]*?value="20"/);
  assert.match(html, /name="direction"[\s\S]*?<option value="in" selected>in<\/option>[\s\S]*?<option value="out">out<\/option>/);
});

test('the_db_config_form_renders_connection_rows_with_an_engine_dropdown', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = renderStudio(state, { who: WHO, health: null });
  assert.match(html, /name="dbconn0_engine"[\s\S]*?<option value="sqlite" selected>sqlite<\/option>/);
  assert.match(html, /name="dbconn0_endpoint"[^>]*required/);
  assert.match(html, /name="dbconn0_credential_env"/);
  assert.match(html, /data-action="db-conn-add"/);
  assert.match(html, /data-action="db-conn-remove" data-index="0"/);
  assert.equal(html.includes('connections (JSON array)'), false, 'the JSON array textarea is gone');
});

test('stored_connection_rows_survive_the_render', () => {
  const state = setView(
    {
      ...createState({ scopes: WHO.scopes }),
      settings: {
        capabilities: null,
        lastAction: null,
        dbConnRows: [
          { engine: 'postgres', endpoint: 'db:5432', database: 'app', credential_env: 'PG_PW' },
        ],
      },
    },
    'settings',
  );
  const html = renderStudio(state, { who: WHO, health: null });
  assert.match(html, /<option value="postgres" selected>postgres<\/option>/);
  assert.match(html, /name="dbconn0_endpoint" value="db:5432"/);
  assert.match(html, /name="dbconn0_credential_env" value="PG_PW"/);
});

test('the_runtime_key_value_form_is_typed_with_a_json_escape', () => {
  const state = setView(createState({ scopes: WHO.scopes }), 'settings');
  const html = renderStudio(state, { who: WHO, health: null });
  assert.match(html, /name="value_type"[\s\S]*?<option value="string" selected>string<\/option>[\s\S]*?<option value="json">json/);
  assert.match(html, /id="settings-config-value-json"[^>]*hidden/);
  assert.equal(html.includes('value (JSON)'), false, 'the bare JSON value textarea is gone');
});

// ---- record-row tables (the Fold form and every record-list field) ----

test('buildGenericInput_rebuilds_record_rows_from_indexed_fields', () => {
  const template = {
    input: {
      episode_refs: [{ id: '...', kind: 'episodic', revision: '1' }],
      max_tokens: 4096,
    },
  };
  const entries = [
    ['input.episode_refs.0.id', 'mem-1'],
    ['input.episode_refs.0.kind', 'semantic'],
    ['input.episode_refs.0.revision', '2'],
    // A second row (added by the operator): beyond the template's length,
    // its cells still coerce against the template record's field types.
    ['input.episode_refs.1.id', 'mem-2'],
    ['input.episode_refs.1.kind', 'episodic'],
    ['input.episode_refs.1.revision', ''],
    ['input.max_tokens', '2048'],
  ];
  assert.deepEqual(buildGenericInput(template, entries), {
    input: {
      episode_refs: [
        { id: 'mem-1', kind: 'semantic', revision: '2' },
        { id: 'mem-2', kind: 'episodic', revision: '' },
      ],
      max_tokens: 2048,
    },
  });
});

test('buildGenericInput_drops_fully_empty_rows_and_replaces_the_template_default', () => {
  const template = { refs: [{ id: '...', kind: 'episodic' }] };
  const entries = [
    // Row 0 was cleared by the operator; row 1 carries one field. A row the
    // form never mentions (the template default) must not survive.
    ['refs.0.id', ''],
    ['refs.0.kind', ''],
    ['refs.1.id', 'mem-9'],
    ['refs.1.kind', 'episodic'],
  ];
  assert.deepEqual(buildGenericInput(template, entries), {
    refs: [{ id: 'mem-9', kind: 'episodic' }],
  });
});

test('buildGenericInput_keeps_the_json_path_for_a_mixed_array_field', () => {
  // A mixed array (records and scalars) has no row table: its plain-path
  // entry still parses as JSON (the pre-table fallback is intact).
  const template = { mixed: [{ id: '...' }, 2] };
  assert.deepEqual(
    buildGenericInput(template, [['mixed', '[{"id": "mem-1"}]']]),
    { mixed: [{ id: 'mem-1' }] },
  );
});

test('the_fold_panel_renders_episode_refs_as_a_row_table', () => {
  const state = setView(
    { ...createState({ scopes: [...WHO.scopes, 'memory:fold'] }) },
    'memory-assets',
  );
  const html = renderStudio(state, { who: WHO, health: null });
  // The table: a data attribute the handler finds, one column header per
  // template record field, one indexed input per cell.
  assert.match(html, /data-op-rows="input\.episode_refs"/);
  assert.match(html, /<th scope="col">id<\/th>/);
  assert.match(html, /<th scope="col">kind<\/th>/);
  assert.match(html, /<th scope="col">revision<\/th>/);
  assert.match(
    html,
    /name="input\.episode_refs\.0\.id"[\s\S]*?name="input\.episode_refs\.0\.kind"[\s\S]*?name="input\.episode_refs\.0\.revision"/,
  );
  // The kind cell gets a datalist input (suggested set), not free text alone.
  assert.match(html, /name="input\.episode_refs\.0\.kind"[^>]*list="[^"]*-dl-kind"/);
  // Row add/remove buttons and the shared datalist.
  assert.match(html, /data-action="op-row-add" data-path="input\.episode_refs"/);
  assert.match(html, /data-action="op-row-remove" data-path="input\.episode_refs"/);
  assert.match(html, /<datalist id="[^"]*-dl-kind">/);
  // The Fold panel no longer asks for a JSON array of records.
  assert.equal(
    html.includes('input.episode_refs" rows'),
    false,
    'the record-list JSON textarea is gone from the Fold panel',
  );
});

test('an_empty_list_field_renders_as_a_comma_input_not_a_table', () => {
  const state = setView(
    { ...createState({ scopes: [...WHO.scopes, 'memory:fold'] }) },
    'memory-assets',
  );
  const html = renderStudio(state, { who: WHO, health: null });
  // `memory.extract`'s `proposals` template is an empty list: no record shape
  // to derive columns from. The pre-existing behaviour stands — an empty list
  // is a comma-separated input (an empty comma list sends `[]`), never a
  // one-row table with invented columns.
  assert.match(html, /name="proposals"[^>]*placeholder="a, b, c"/);
  assert.equal(html.includes('data-op-rows="proposals"'), false);
});