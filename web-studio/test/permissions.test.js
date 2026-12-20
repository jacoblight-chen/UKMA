// MC-UI-05: the studio never offers an action the principal cannot perform.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  allowedNamespaces,
  capabilities,
  DEFAULT_DEV_SCOPES,
  visibleItems,
} from '../src/permissions.js';

test('no scopes means nothing is offered', () => {
  const caps = capabilities([]);
  assert.equal(caps.canBrowse, false);
  assert.equal(caps.canEdit, false);
  assert.equal(caps.canReview, false);
  assert.equal(caps.canDelete, false);
  assert.equal(caps.canExport, false);
});

test('a standalone local open defaults to the full console scope set', () => {
  // The development gateway (no API key) trusts the envelope's scopes
  // (EnvelopeScopes), so the scopes the studio declares are the granted
  // ones: a bare open is the full console. Every scope the studio reasons
  // about must be in the set, with no duplicates.
  for (const scope of [
    'memory:read',
    'memory:write',
    'memory:review',
    'memory:consolidate',
    'memory:delegate',
    'memory:fold',
    'document:read',
    'document:index',
    'document:analyze',
    'code:read',
    'code:index',
    'trace:read',
    'trace:verify',
    'trace:approve',
    'gateway:read',
  ]) {
    assert.ok(DEFAULT_DEV_SCOPES.includes(scope), `${scope} is in the default console`);
  }
  assert.equal(new Set(DEFAULT_DEV_SCOPES).size, DEFAULT_DEV_SCOPES.length);
});

test('the default console covers all four management domains', () => {
  const caps = capabilities(DEFAULT_DEV_SCOPES);
  // Fractal memory domain.
  assert.equal(caps.canBrowse, true);
  assert.equal(caps.canEdit, true);
  assert.equal(caps.canReview, true);
  assert.equal(caps.canTriggerConsolidation, true);
  assert.equal(caps.canDelegateMemory, true);
  assert.equal(caps.canFoldMemory, true);
  // Code Intelligence.
  assert.equal(caps.canReadCode, true);
  assert.equal(caps.canIndexCode, true);
  assert.equal(caps.canAdminCodeIndex, true);
  // Document Intelligence.
  assert.equal(caps.canBrowseDocuments, true);
  assert.equal(caps.canIngestDocuments, true);
  assert.equal(caps.canRemoveSources, true);
  assert.equal(caps.canAnalyzeDocuments, true);
  // Traceability.
  assert.equal(caps.canReadTrace, true);
  assert.equal(caps.canWriteTrace, true);
  assert.equal(caps.canVerifyTrace, true);
  assert.equal(caps.canApproveTrace, true);
});

test('delegation and folding are separate memory scopes', () => {
  assert.equal(capabilities([]).canDelegateMemory, false);
  assert.equal(capabilities([]).canFoldMemory, false);
  assert.equal(capabilities(['memory:delegate']).canDelegateMemory, true);
  assert.equal(capabilities(['memory:delegate']).canFoldMemory, false, 'delegate does not fold');
  assert.equal(capabilities(['memory:fold']).canFoldMemory, true);
  assert.equal(capabilities(['memory:fold']).canDelegateMemory, false, 'fold does not delegate');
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

test('without any scope the knowledge-asset capabilities are all absent', () => {
  const caps = capabilities([]);
  const assetFlags = [
    'canManageMemoryAssets',
    'canManageSessions',
    'canDeleteSessions',
    'canIngestDocuments',
    'canRemoveSources',
    'canManageSkills',
    'canRegisterSkill',
    'canManageWorking',
    'canManagePrivacy',
    'canSearchRules',
    'canManageRules',
    'canManageProcedures',
    'canReviewProcedures',
    'canTriggerConsolidation',
    'canReconsolidate',
    'canManageConsolidation',
    'canEvaluateEviction',
    'canManageNamespaceWrites',
    'canManageJobs',
    'canManageTemplates',
    'canManageSnapshots',
    'canManageKanban',
    'canManageGateway',
    'canPurgeGateway',
    'canAnalyzeDocuments',
  ];
  for (const flag of assetFlags) {
    assert.equal(caps[flag], false, `${flag} must be absent without scopes`);
  }
});

test('memory-asset management needs write and read, one side is not enough', () => {
  assert.equal(capabilities(['memory:write']).canManageMemoryAssets, false);
  assert.equal(capabilities(['memory:read']).canManageMemoryAssets, false);
  assert.equal(capabilities(['memory:read', 'memory:write']).canManageMemoryAssets, true);
});

test('session delete needs session_manage on top of read, not write', () => {
  assert.equal(
    capabilities(['memory:read', 'memory:write']).canDeleteSessions,
    false,
    'write does not delete sessions',
  );
  assert.equal(
    capabilities(['memory:read', 'memory:session_manage']).canDeleteSessions,
    true,
  );
  assert.equal(
    capabilities(['memory:session_manage']).canDeleteSessions,
    false,
    'session_manage without read cannot show the console',
  );
});

test('removing a source is an admin scope independent of indexing', () => {
  assert.equal(capabilities(['document:index']).canRemoveSources, false);
  assert.equal(capabilities(['document:index_admin']).canIngestDocuments, false);
  const both = capabilities(['document:index', 'document:index_admin']);
  assert.equal(both.canIngestDocuments, true);
  assert.equal(both.canRemoveSources, true);
});

test('skill CRUD is skill:write; registering is procedure_write', () => {
  assert.equal(capabilities(['skill:write']).canManageSkills, true);
  assert.equal(capabilities(['skill:read']).canReadSkills, true);
  assert.equal(capabilities(['memory:read']).canReadSkills, false);
  assert.equal(capabilities(['skill:write']).canRegisterSkill, false);
  assert.equal(capabilities(['memory:procedure_write']).canRegisterSkill, true);
});

test('rules: search needs read; the write zone is manage-level alone', () => {
  // The write zone (compile + recall) is `memory:manage` alone — a
  // manage-only principal may compile a rule or set the recall policy
  // without read (the mirror of the working eviction finding).
  assert.equal(capabilities(['memory:manage']).canManageRules, true);
  assert.equal(capabilities(['memory:read']).canManageRules, false);
  assert.equal(
    capabilities(['memory:read', 'memory:manage']).canManageRules,
    true,
  );
  // Search is `memory:read` alone; a manage-only principal cannot search.
  assert.equal(capabilities(['memory:read']).canSearchRules, true);
  assert.equal(capabilities(['memory:manage']).canSearchRules, false);
  assert.equal(
    capabilities(['memory:read', 'memory:manage']).canSearchRules,
    true,
  );
});

test('procedures split registration from review', () => {
  const caps = capabilities(['memory:procedure_write', 'memory:procedure_review']);
  assert.equal(caps.canManageProcedures, true);
  assert.equal(caps.canReviewProcedures, true);
  assert.equal(
    capabilities(['memory:procedure_review']).canManageProcedures,
    false,
  );
});

test('consolidation: trigger and begin/commit are separate scopes', () => {
  assert.equal(capabilities(['memory:consolidate']).canTriggerConsolidation, true);
  assert.equal(capabilities(['memory:consolidate']).canReconsolidate, false);
  assert.equal(capabilities(['memory:write']).canReconsolidate, true);
  assert.equal(
    capabilities(['memory:consolidate']).canManageConsolidation,
    true,
    'the section is offered when either exists',
  );
  assert.equal(capabilities(['memory:read']).canManageConsolidation, false);
  assert.equal(capabilities(['memory:manage']).canEvaluateEviction, true);
  assert.equal(capabilities(['memory:write']).canEvaluateEviction, false);
});

test('namespace writes and jobs are explicit conjunctions', () => {
  assert.equal(
    capabilities(['namespace:write']).canManageNamespaceWrites,
    false,
  );
  assert.equal(
    capabilities(['namespace:write', 'namespace:read']).canManageNamespaceWrites,
    true,
  );
  assert.equal(
    capabilities(['system:manage']).canManageJobs,
    false,
    'manage without read does not offer the console',
  );
  assert.equal(
    capabilities(['system:manage', 'system:read']).canManageJobs,
    true,
  );
});

test('templates and snapshots are their own scopes', () => {
  assert.equal(capabilities(['system:key_admin']).canManageTemplates, true);
  assert.equal(capabilities(['system:manage']).canManageTemplates, false);
  assert.equal(capabilities(['system:snapshot']).canManageSnapshots, true);
  assert.equal(capabilities(['system:read']).canManageSnapshots, false);
});

test('kanban writes need both kanban scopes', () => {
  assert.equal(capabilities(['kanban:write']).canManageKanban, false);
  assert.equal(capabilities(['kanban:read']).canManageKanban, false);
  assert.equal(capabilities(['kanban:read', 'kanban:write']).canManageKanban, true);
});

test('gateway write manages resources; purge is a separate admin scope', () => {
  assert.equal(capabilities(['gateway:write']).canManageGateway, false);
  const caps = capabilities(['gateway:read', 'gateway:write']);
  assert.equal(caps.canManageGateway, true);
  assert.equal(caps.canPurgeGateway, false, 'write does not purge');
  assert.equal(capabilities(['gateway:admin']).canPurgeGateway, true);
});

test('document analysis is its own scope', () => {
  assert.equal(capabilities(['document:analyze']).canAnalyzeDocuments, true);
  assert.equal(capabilities(['document:read']).canAnalyzeDocuments, false);
});
