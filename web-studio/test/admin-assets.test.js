// T5.3 (optional): deep-link an asset family + a record within it.
//
// `readConfig` reads `asset` (the family) + `id` (the record) from the boot
// config, and `resolveAssetDeepLink` decides what to do with them at boot:
// open the named family's record, or flash an honest notice (a missing id, an
// unrecognized family, or a family the current scopes do not offer — I-4).
import assert from 'node:assert/strict';
import test from 'node:test';

import { readConfig, resolveAssetDeepLink } from '../src/app.js';

const caps = (overrides = {}) => ({
  canBrowse: false,
  canBrowseDocuments: false,
  canManageSkills: false,
  canReadSystem: false,
  canManageWorking: false,
  ...overrides,
});

const dispatchFor = (family, gate) => {
  const table = {};
  table[family] = { gate, run: () => undefined };
  return table;
};

test('read_config_defaults_asset_and_id_to_empty', () => {
  const cfg = readConfig();
  assert.equal(cfg.asset, '');
  assert.equal(cfg.id, '');
});

test('read_config_reads_asset_and_id_from_injected', () => {
  const win = {
    UKMA_STUDIO: { asset: 'sessions', id: 'sess-1' },
    location: { search: '' },
  };
  const cfg = readConfig(win);
  assert.equal(cfg.asset, 'sessions');
  assert.equal(cfg.id, 'sess-1');
});

test('read_config_reads_asset_and_id_from_the_query', () => {
  const win = { location: { search: '?asset=documents&id=doc-1' } };
  const cfg = readConfig(win);
  assert.equal(cfg.asset, 'documents');
  assert.equal(cfg.id, 'doc-1');
});

test('resolve_asset_deep_link_is_a_noop_without_an_asset', () => {
  const result = resolveAssetDeepLink({ asset: '', id: '' }, caps(), {});
  assert.equal(result, null);
});

test('resolve_asset_deep_link_flags_a_missing_id', () => {
  const result = resolveAssetDeepLink(
    { asset: 'sessions', id: '' },
    caps({ canBrowse: true }),
    dispatchFor('sessions', true),
  );
  assert.equal(result.code, 'UNKNOWN');
  assert.match(result.message, /id/);
});

test('resolve_asset_deep_link_flags_an_unknown_family', () => {
  const result = resolveAssetDeepLink(
    { asset: 'not-a-family', id: 'x-1' },
    caps(),
    dispatchFor('sessions', true),
  );
  assert.equal(result.code, 'UNKNOWN');
  assert.match(result.message, /unknown asset deep link family/);
});

test('resolve_asset_deep_link_flags_a_family_the_scopes_do_not_offer', () => {
  const result = resolveAssetDeepLink(
    { asset: 'sessions', id: 'sess-1' },
    caps({ canBrowse: false }),
    dispatchFor('sessions', false),
  );
  assert.equal(result.code, 'FORBIDDEN');
  assert.match(result.message, /not offered/);
});

test('resolve_asset_deep_link_runs_the_family_when_its_gate_holds', async () => {
  let calledWith = null;
  const table = {
    sessions: { gate: true, run: (id) => { calledWith = id; } },
  };
  const result = resolveAssetDeepLink(
    { asset: 'sessions', id: 'sess-1' },
    caps({ canBrowse: true }),
    table,
  );
  assert.equal(typeof result.run, 'function');
  await result.run();
  assert.equal(calledWith, 'sess-1');
});
