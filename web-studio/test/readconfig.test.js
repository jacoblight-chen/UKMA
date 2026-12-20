// A standalone local open (no injection, no `?scopes=`) acts as the full
// console: the development gateway trusts the envelope's scopes, so the scopes
// the studio declares are the granted ones. An explicit injection or a
// non-empty `?scopes=` still wins, and an empty server echo must not clobber
// the default.
import assert from 'node:assert/strict';
import test from 'node:test';

import { readConfig, loadConfig } from '../src/app.js';
import { DEFAULT_DEV_SCOPES } from '../src/permissions.js';

test('a bare open (no injection, no query) defaults to the full console', () => {
  const config = readConfig({ location: { search: '' } });
  assert.deepEqual(config.scopes, DEFAULT_DEV_SCOPES);
});

test('a non-empty ?scopes= wins over the default', () => {
  const config = readConfig({ location: { search: '?scopes=memory:read,code:read' } });
  assert.deepEqual(config.scopes, ['memory:read', 'code:read']);
});

test('an empty ?scopes= (present but blank) falls back to the default', () => {
  const config = readConfig({ location: { search: '?scopes=' } });
  assert.deepEqual(config.scopes, DEFAULT_DEV_SCOPES);
});

test('an explicit injection — even an empty one — wins over the default', () => {
  const empty = readConfig({ UKMA_STUDIO: { scopes: [] }, location: { search: '' } });
  assert.deepEqual(empty.scopes, []);
  const nonEmpty = readConfig({
    UKMA_STUDIO: { scopes: ['memory:read'] },
    location: { search: '?scopes=code:read' },
  });
  assert.deepEqual(nonEmpty.scopes, ['memory:read'], 'injection beats the query');
});

test('an empty server echo keeps the standalone default', async () => {
  const win = { location: { search: '' } };
  const config = await loadConfig(win, {
    fetchImpl: () =>
      Promise.resolve({ ok: true, json: () => Promise.resolve({ scopes: [] }) }),
  });
  assert.deepEqual(config.scopes, DEFAULT_DEV_SCOPES);
});

test('a non-empty server echo wins over the default', async () => {
  const win = { location: { search: '' } };
  const config = await loadConfig(win, {
    fetchImpl: () =>
      Promise.resolve({ ok: true, json: () => Promise.resolve({ scopes: ['memory:read'] }) }),
  });
  assert.deepEqual(config.scopes, ['memory:read']);
});

test('an unreachable config endpoint keeps the standalone default', async () => {
  const win = { location: { search: '' } };
  const config = await loadConfig(win, {
    fetchImpl: () => Promise.reject(new Error('no server')),
  });
  assert.deepEqual(config.scopes, DEFAULT_DEV_SCOPES);
});
