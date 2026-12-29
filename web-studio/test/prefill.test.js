// Studio fix #3 (ratchet): a generic-panel prefill is a fixture the operator
// clicks as-is, so it must (a) parse as JSON (the panel JSON-parses it before
// sending) and (b) validate against the operation's own request schema — the
// same artifact the gateway enforces. The prefills are extracted from
// render.js's source so the test measures what the UI actually shows, and
// validated against the live schema file under contracts/mcp/tools, not a
// copied subset. If a schema gains a required field, the matching prefill
// goes red — that is the ratchet doing its job.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { createState } from '../src/state.js';
import { renderTree } from '../src/render.js';

const here = fileURLToPath(import.meta.url);
const renderSource = readFileSync(`${here}/../../src/render.js`, 'utf8');
const toolSchemas = `${here}/../../../contracts/mcp/tools`;

// One panel call: (stateKey, operationId, label, prefill, resultSlot). The
// prefill is a single-quoted string literal — or a template literal whose
// `${...}` scope expressions the test stubs with a caller identity (the
// traceability consoles prefill the live tenant/project).
const PANEL_RE = /renderGenericOpPanel\(\s*'([^']+)',\s*'([^']+)',\s*'[^']*',\s*(?:'([^']*)'|`([^`]*)`)/g;

function panelPrefills() {
  const out = [];
  for (const m of renderSource.matchAll(PANEL_RE)) {
    const prefill =
      m[3] !== undefined ? m[3] : m[4].replace(/\$\{[^}]*\}/g, 'acme');
    out.push({ op: m[2], prefill });
  }
  return out;
}

// --- a compact JSON-schema validator (the subset these request schemas use:
// type (incl. "null" and type unions), required, properties, items, $ref
// into $defs, allOf, oneOf/enum, const, additionalProperties, min/max) -----
function typeMatches(value, type) {
  switch (type) {
    case 'null':
      return value === null;
    case 'string':
      return typeof value === 'string';
    case 'boolean':
      return typeof value === 'boolean';
    case 'integer':
      return Number.isInteger(value);
    case 'number':
      return typeof value === 'number';
    case 'array':
      return Array.isArray(value);
    case 'object':
      return value !== null && typeof value === 'object' && !Array.isArray(value);
    default:
      return true;
  }
}

function checkValue(value, schema, defs, path, out) {
  if (schema.$ref) {
    // `#/$defs/Name` splits to ['#', '$defs', 'Name'] — the name is index 2.
    const name = schema.$ref.split('/')[2];
    const def = defs[name];
    if (!def) {
      out.push(`${path}: unresolved $ref ${schema.$ref}`);
      return;
    }
    checkValue(value, def, defs, path, out);
    return;
  }
  if (schema.allOf) {
    for (const sub of schema.allOf) checkValue(value, sub, defs, path, out);
  }
  if (schema.anyOf) {
    const matched = schema.anyOf.filter((sub) => {
      const probe = [];
      checkValue(value, sub, defs, path, probe);
      return probe.length === 0;
    });
    if (matched.length === 0) out.push(`${path}: anyOf no branch matches`);
  }
  if (schema.oneOf) {
    const matched = schema.oneOf.filter((sub) => {
      const probe = [];
      checkValue(value, sub, defs, path, probe);
      return probe.length === 0;
    });
    if (matched.length !== 1) out.push(`${path}: oneOf matched ${matched.length} branches`);
  }
  if (schema.const !== undefined && value !== schema.const) out.push(`${path}: const mismatch`);
  if (schema.enum && !schema.enum.includes(value)) out.push(`${path}: enum mismatch`);
  if (schema.type !== undefined) {
    const types = Array.isArray(schema.type) ? schema.type : [schema.type];
    if (!types.some((t) => typeMatches(value, t))) {
      out.push(`${path}: expected ${schema.type}, got ${value === null ? 'null' : typeof value}`);
      return;
    }
  }
  if (typeof value === 'number') {
    if (schema.minimum !== undefined && value < schema.minimum) out.push(`${path}: below minimum`);
    if (schema.maximum !== undefined && value > schema.maximum) out.push(`${path}: above maximum`);
  }
  if (value !== null && typeof value === 'object') {
    if (Array.isArray(value)) {
      if (schema.items) {
        value.forEach((item, i) => checkValue(item, schema.items, defs, `${path}[${i}]`, out));
      }
    } else {
      if (schema.required) {
        for (const key of schema.required) {
          if (!(key in value)) out.push(`${path}: missing required ${key}`);
        }
      }
      if (schema.additionalProperties === false && schema.properties) {
        for (const key of Object.keys(value)) {
          if (!(key in schema.properties)) out.push(`${path}: additional property ${key}`);
        }
      }
      if (schema.properties) {
        for (const [key, sub] of Object.entries(schema.properties)) {
          if (key in value) checkValue(value[key], sub, defs, `${path}.${key}`, out);
        }
      }
    }
  }
}

function inputDefFor(schema) {
  const ref = schema.properties.input.$ref;
  const name = ref.split('/')[2];
  return schema.$defs[name];
}

function validatePrefill(op, prefill) {
  const value = prefill === 'null' ? null : JSON.parse(prefill);
  const schema = JSON.parse(
    readFileSync(`${toolSchemas}/ukma_${op.replace(/\./g, '_')}_v1.input.schema.json`, 'utf8'),
  );
  const out = [];
  checkValue(value, inputDefFor(schema), schema.$defs, 'input', out);
  return out;
}

const prefills = panelPrefills();

test('the panel source exposes the expected generic panels (ratchet anchor)', () => {
  // A refactor that renames the call or drops a panel must show up here
  // before it shows up in the UI.
  assert.ok(prefills.length >= 34, `expected at least 34 panels, found ${prefills.length}`);
  for (const expected of [
    'code.list_file_tree',
    'traceability.list_links',
    'traceability.get_link',
    'traceability.query_coverage',
    'traceability.find_design_gaps',
    'traceability.design_verify',
    'traceability.compare_revisions',
    'traceability.derivation_record',
    'traceability.revalidate_stale',
    // `memory.store_episode` has a dedicated form, not a generic panel.
    'memory.remember',
  ]) {
    assert.ok(prefills.some((p) => p.op === expected), `missing panel for ${expected}`);
  }
});

test('every generic panel prefill parses as JSON (or null)', () => {
  for (const { op, prefill } of prefills) {
    if (prefill === 'null') continue;
    assert.doesNotThrow(
      () => JSON.parse(prefill),
      `${op}: prefill is not valid JSON: ${prefill}`,
    );
  }
});

test('every generic panel prefill validates against its request schema', () => {
  const failures = [];
  for (const { op, prefill } of prefills) {
    let errors;
    try {
      errors = validatePrefill(op, prefill);
    } catch (e) {
      errors = [`${e.message}`];
    }
    if (errors.length > 0) failures.push(`${op}: ${errors.join('; ')}`);
  }
  assert.deepEqual(failures, [], 'prefills that fail their own request schema');
});

// --- fix #1: the tree-write form -------------------------------------------
const WHO = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'memory:write'],
};

test('the tree-write form offers an episode type and a key facts field', () => {
  const state = { ...createState({ scopes: WHO.scopes }), view: 'tree' };
  const html = renderTree(state, WHO);
  assert.match(html, /<select name="episodeType" required>/);
  // Every wire `EpisodeType` value is a selectable option.
  for (const type of ['conversation_turn', 'tool_execution', 'reflection', 'folded_subagent']) {
    assert.match(html, new RegExp(`<option value="${type}">`));
  }
  assert.match(html, /<textarea name="keyFacts"/);
  // The dead free-text `kind` field and the `content` field are gone.
  assert.doesNotMatch(html, /name="kind"/);
  assert.doesNotMatch(html, /name="content"/);
});

test('the tree-write form is absent without write scope', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    view: 'tree',
  };
  const html = renderTree(state, { ...WHO, scopes: ['memory:read'] });
  assert.doesNotMatch(html, /data-form="tree-write"/);
});
