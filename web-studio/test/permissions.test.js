// MC-UI-05: the studio never offers an action the principal cannot perform.
import assert from 'node:assert/strict';
import test from 'node:test';

import { allowedNamespaces, capabilities, visibleItems } from '../src/permissions.js';

test('no scopes means nothing is offered', () => {
  const caps = capabilities([]);
  assert.equal(caps.canBrowse, false);
  assert.equal(caps.canEdit, false);
  assert.equal(caps.canReview, false);
  assert.equal(caps.canDelete, false);
  assert.equal(caps.canExport, false);
});

test('read alone is browse-only', () => {
  const caps = capabilities(['memory:read']);
  assert.equal(caps.canBrowse, true);
  assert.equal(caps.canEdit, false, 'writing also needs memory:write');
  assert.equal(caps.canReview, false);
});

test('editing needs both read and write', () => {
  assert.equal(capabilities(['memory:write']).canEdit, false, 'write without read cannot show an editor');
  assert.equal(capabilities(['memory:read', 'memory:write']).canEdit, true);
});

test('review and delete need their own scopes', () => {
  const caps = capabilities(['memory:read', 'memory:review', 'memory:forget']);
  assert.equal(caps.canReview, true);
  assert.equal(caps.canDelete, true);
});

test('exporting a pack needs system:manage, not memory:manage', () => {
  assert.equal(capabilities(['memory:read', 'memory:manage']).canExport, false);
  assert.equal(capabilities(['system:manage']).canExport, true);
});

test('gateway key management is a gateway:write capability (Track C)', () => {
  assert.equal(capabilities([]).canGatewayWrite, false);
  assert.equal(capabilities(['gateway:read']).canGatewayWrite, false, 'read does not issue or revoke');
  assert.equal(capabilities(['gateway:write']).canGatewayWrite, true);
});

test('without memory:read the result list is empty even if the server sent rows', () => {
  const page = { items: [{ reference: { id: 'a' } }, { reference: { id: 'b' } }] };
  assert.deepEqual(visibleItems([], page), []);
  assert.deepEqual(visibleItems(['memory:write'], page), []);
  assert.equal(visibleItems(['memory:read'], page).length, 2);
});

test('a malformed row is dropped rather than rendered', () => {
  const page = {
    items: [{ reference: { id: 'a' } }, { reference: {} }, { reference: { id: '' } }, null, {}],
  };
  const visible = visibleItems(['memory:read'], page);
  assert.deepEqual(
    visible.map((item) => item.reference.id),
    ['a'],
  );
});

test('namespaces outside the caller tenant are not offered', () => {
  const offered = allowedNamespaces('acme', ['acme', 'acme/prod', 'other', 'other/prod']);
  assert.deepEqual(offered, ['acme', 'acme/prod']);
});

test('a namespace that only starts with the tenant name is not the tenant', () => {
  assert.deepEqual(allowedNamespaces('acme', ['acmex']), []);
});
