// T0.7: the memory-asset family's pure logic — vocabulary, idempotency keys,
// scope gates, validation, envelope inputs, and list paging.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  ASSET_PAGE_SIZE,
  DOC_MEDIA_TYPES,
  DOC_REMOVE_TOMBSTONE_NOTE,
  DOC_RESERVED_PREFIX,
  EPISODE_OUTCOMES,
  EPISODE_TYPES,
  MEMORY_FORGET_TOMBSTONE_NOTE,
  MEMORY_FACT_REVIEW_NOTE,
  MEMORY_KINDS,
  PRIVACY_CATEGORIES,
  PRIVACY_HONESTY_NOTE,
  RECALL_MODES,
  REINDEX_MODES,
  RULE_EXPRESSION_HINT,
  RULE_FIELDS,
  RULE_HONESTY_NOTE,
  RULE_OPS,
  SESSION_DELETE_TOMBSTONE_NOTE,
  SESSION_TURN_ROLES,
  SKILL_DIRECT_STORE_NOTE,
  SKILL_FIND_MAX,
  SKILL_IMMUTABLE_NOTE,
  SKILL_REGISTER_PIPELINE_NOTE,
  WORKING_BUDGET_NOTE,
  WORKING_BLOCK_TYPES,
  applyDocList,
  applyEvictionPlan,
  applyMemoryList,
  applyPrivacyActivate,
  applyPrivacyGet,
  applyPrivacyScan,
  applyPrivacyUpsert,
  applySessionCommit,
  applySessionDeletion,
  applySkillList,
  applyTurnReceipt,
  applyWorkingList,
  applyWorkingPut,
  applyWorkingRemove,
  applyRecallPolicySet,
  applyRuleCompile,
  applyRuleSearch,
  canAnalyzeDocuments,
  canDeleteSessions,
  canEvaluateEviction,
  canForgetMemory,
  canIngestDocuments,
  canManageSessions,
  canManageSkills,
  canManageRules,
  canManageWorking,
  canReadPrivacy,
  canRegisterSkill,
  canSearchRules,
  canRemoveSources,
  canReviewMemory,
  canUseMemoryForms,
  canWritePrivacy,
  chatTurnKey,
  docBatchSetTagsInput,
  docIngestInput,
  docListInput,
  docParsePreviewInput,
  docRemoveInput,
  docReindexInput,
  docSearchInput,
  docSetAttrsInput,
  docSetTagsInput,
  evaluateEvictionInput,
  genericInvokeKey,
  getIngestJobInput,
  idempotencyKey,
  memoryCodeLinkInput,
  memoryCodeUnlinkInput,
  memoryEpisodeInput,
  memoryFactInput,
  memoryForgetInput,
  memoryListInput,
  memoryValidityInput,
  privacyActivateInput,
  privacyGetInput,
  privacyScanInput,
  privacyUpsertInput,
  recallPolicySetInput,
  ruleCompileInput,
  ruleSearchInput,
  sessionAppendInput,
  sessionCommitInput,
  sessionDeleteInput,
  skillAuditInput,
  skillCreateInput,
  skillFindInput,
  skillListInput,
  skillRegisterInput,
  skillValidateInput,
  typedIdConfirm,
  workingListInput,
  workingPutInput,
  workingRemoveInput,
  validateDocAttrs,
  validateDocBatchTags,
  validateDocIngest,
  validateDocParsePreview,
  validateDocRemove,
  validateDocReindex,
  validateDocSearch,
  validateDocTags,
  validateEviction,
  validateMemoryCodeLink,
  validateMemoryCodeUnlink,
  validateMemoryEpisode,
  validateMemoryFact,
  validateMemoryValidity,
  validatePrivacyActivate,
  validatePrivacyGet,
  validatePrivacyScan,
  validatePrivacyUpsert,
  validateRecallPolicySet,
  validateRuleCompile,
  validateRuleSearch,
  validateSessionAppend,
  validateSessionCommit,
  validateSessionDelete,
  validateSkillAudit,
  validateSkillCreate,
  validateSkillFind,
  validateSkillRegister,
  validateSkillValidate,
  validateWorkingPut,
  validateWorkingRemove,
  // T2.5: procedures
  applyProcedureOutcome,
  applyProcedureRegister,
  applyProcedureReview,
  canManageProcedure,
  canReviewProcedure,
  procedureOutcomeInput,
  procedureRegisterInput,
  procedureReviewInput,
  PROCEDURE_DECISIONS,
  PROCEDURE_HONESTY_NOTE,
  PROCEDURE_LIFECYCLE_HINT,
  PROCEDURE_STATES,
  validateProcedureOutcome,
  validateProcedureRegister,
  validateProcedureReview,
  // T2.6: consolidation / budget / reconsolidation
  applyBudget,
  applyConsolidationJob,
  applyConsolidationTrigger,
  applyReconsolidationReceipt,
  applyReconsolidationWindow,
  beginReconsolidationInput,
  canReadConsolidation,
  canReconsolidate,
  canTriggerConsolidation,
  commitReconsolidationInput,
  CONSOLIDATION_HONESTY_NOTE,
  consolidateInput,
  getBudgetInput,
  getConsolidationJobInput,
  WINDOW_STATES,
  validateBeginReconsolidation,
  validateCommitReconsolidation,
  validateConsolidate,
  validateGetConsolidationJob,
  // T2.7: requirements
  applyRequirementReview,
  applyRequirementsList,
  canExtractRequirements,
  canListRequirements,
  canReviewRequirements,
  NORMATIVE_STRENGTHS,
  requirementReviewInput,
  REQUIREMENT_DECISIONS,
  REQUIREMENT_STATUSES,
  requirementsExtractInput,
  requirementsListInput,
  REQUIREMENTS_EXTRACTOR_PROFILE,
  REQUIREMENTS_HONESTY_NOTE,
  VERIFICATION_STATES,
  validateRequirementReview,
  validateRequirementsExtract,
  validateRequirementsList,
  applyTemplateGet,
  applyTemplateList,
  applyTemplateMutation,
  canManageTemplates,
  TEMPLATE_KINDS,
  templateDeleteInput,
  templateGetInput,
  templateListInput,
  templatePublishInput,
  validateTemplateDelete,
  validateTemplateGet,
  validateTemplateList,
  validateTemplatePublish,
  SNAPSHOT_HONESTY_NOTE,
  canManageSnapshots,
  parseSnapshotChanges,
  parseSnapshotCompact,
  applySnapshotLog,
  applySnapshotVersions,
  applySnapshotShow,
  applySnapshotDiff,
  applySnapshotDiffPaths,
  applySnapshotCommit,
  applySnapshotRestore,
  applySnapshotIgnoreRules,
  snapshotLogInput,
  snapshotVersionsInput,
  snapshotShowInput,
  snapshotDiffInput,
  snapshotDiffPathsInput,
  snapshotCommitInput,
  snapshotRestoreInput,
  snapshotIgnoreRulesInput,
  validateSnapshotLog,
  validateSnapshotVersions,
  validateSnapshotShow,
  validateSnapshotDiff,
  validateSnapshotDiffPaths,
  validateSnapshotCommit,
  validateSnapshotRestore,
  validateSnapshotIgnoreRules,
} from '../src/assets.js';

// ---- shared vocabulary ----

test('the memory kinds are the four domain wire tokens', () => {
  assert.deepEqual(MEMORY_KINDS, ['working', 'episodic', 'semantic', 'procedural']);
});

test('the episode types are the four domain wire tokens', () => {
  assert.deepEqual(EPISODE_TYPES, [
    'conversation_turn',
    'tool_execution',
    'reflection',
    'folded_subagent',
  ]);
});

test('the episode outcomes are the three domain wire tokens', () => {
  assert.deepEqual(EPISODE_OUTCOMES, ['success', 'partial', 'failure']);
});

test('the honest notes are non-empty', () => {
  assert.ok(MEMORY_FACT_REVIEW_NOTE.length > 0);
  assert.ok(MEMORY_FORGET_TOMBSTONE_NOTE.length > 0);
});

// ---- idempotency keys ----

test('an idempotency key without a target is prefixed and time-suffixed', () => {
  const key = idempotencyKey('memory', 'store_episode');
  assert.match(key, /^studio-admin-memory-store_episode-t\d+$/);
});

test('an idempotency key with a target is stable for the same target', () => {
  assert.equal(
    idempotencyKey('memory', 'forget', 'mem-1'),
    idempotencyKey('memory', 'forget', 'mem-1'),
  );
  assert.equal(idempotencyKey('memory', 'forget', 'mem-1'), 'studio-admin-memory-forget-mem-1');
  assert.notEqual(idempotencyKey('memory', 'forget', 'mem-1'), idempotencyKey('memory', 'forget', 'mem-2'));
});

// ---- scope gates ----

test('the write forms need memory:write AND memory:read', () => {
  assert.equal(canUseMemoryForms(['memory:write']), false, 'write alone is not enough');
  assert.equal(canUseMemoryForms(['memory:read']), false, 'read alone is not enough');
  assert.equal(canUseMemoryForms(['memory:read', 'memory:write']), true);
});

test('forgetting needs memory:forget AND memory:read', () => {
  assert.equal(canForgetMemory(['memory:forget']), false);
  assert.equal(canForgetMemory(['memory:read']), false);
  assert.equal(canForgetMemory(['memory:read', 'memory:forget']), true);
});

test('reviewing needs memory:review AND memory:read', () => {
  assert.equal(canReviewMemory(['memory:review']), false);
  assert.equal(canReviewMemory(['memory:read', 'memory:review']), true);
});

// ---- validateMemoryEpisode ----

const episodeFields = {
  sessionId: 'studio-1',
  episodeType: 'tool_execution',
  summary: 'rotated the deploy key',
  outcome: 'success',
};

test('a complete episode form passes', () => {
  assert.equal(validateMemoryEpisode(episodeFields), null);
});

test('an empty outcome is allowed (it is optional)', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: '' }), null);
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: null }), null);
});

test('an episode form fails on a missing session id', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, sessionId: '' }), 'a session id is required');
});

test('an episode form fails on a bad episode type', () => {
  assert.match(
    validateMemoryEpisode({ ...episodeFields, episodeType: 'nope' }),
    /^episode type must be one of/,
  );
});

test('an episode form fails on a missing summary', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, summary: '' }), 'a summary is required');
});

test('an episode form fails on a bad outcome', () => {
  assert.equal(validateMemoryEpisode({ ...episodeFields, outcome: 'meh' }), 'outcome must be success, partial, or failure');
});

// ---- validateMemoryFact ----

const factFields = {
  subjectId: 'svc-deploy',
  predicate: 'rotates',
  object: 'weekly',
  confidence: '0.8',
};

test('a complete fact form passes', () => {
  assert.equal(validateMemoryFact(factFields), null);
});

test('a fact form fails on missing subject, predicate, or object', () => {
  assert.equal(validateMemoryFact({ ...factFields, subjectId: '' }), 'a subject id is required');
  assert.equal(validateMemoryFact({ ...factFields, predicate: '' }), 'a predicate is required');
  assert.equal(validateMemoryFact({ ...factFields, object: '' }), 'an object is required');
});

test('a fact form fails on a missing or out-of-range confidence', () => {
  assert.equal(validateMemoryFact({ ...factFields, confidence: '' }), 'a confidence in [0,1] is required');
  assert.equal(validateMemoryFact({ ...factFields, confidence: '1.5' }), 'confidence must be a number in [0,1]');
  assert.equal(validateMemoryFact({ ...factFields, confidence: 'abc' }), 'confidence must be a number in [0,1]');
});

// ---- validateMemoryValidity ----

test('a complete validity form passes', () => {
  assert.equal(validateMemoryValidity({ id: 'mem-1', applicable: false, reason: 'stale' }), null);
});

test('a validity form fails on a missing id', () => {
  assert.equal(validateMemoryValidity({ id: '', applicable: true }), 'a record id is required');
});

test('a validity form fails when applicable is not a boolean', () => {
  assert.equal(validateMemoryValidity({ id: 'mem-1', applicable: 'true' }), 'an applicable state is required');
});

// ---- validateMemoryCodeLink ----

test('a complete code-link form passes', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'apps/svc/src/main.rs', kind: 'implements' }),
    null,
  );
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'apps/svc', kind: 'references' }),
    null,
  );
});

test('a code-link form fails on a bad kind', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: 'x', kind: 'uses' }),
    'a link kind (implements or references) is required',
  );
});

test('a code-link form fails on a missing ref', () => {
  assert.equal(
    validateMemoryCodeLink({ memoryRef: '', codeRef: 'x', kind: 'implements' }),
    'a memory ref is required',
  );
  assert.equal(
    validateMemoryCodeLink({ memoryRef: 'mem-1', codeRef: '', kind: 'implements' }),
    'a code ref is required',
  );
});

// ---- validateMemoryCodeUnlink ----

test('a complete code-unlink form passes', () => {
  assert.equal(validateMemoryCodeUnlink({ linkId: 'link-1' }), null);
});

test('a code-unlink form fails on a missing link id', () => {
  assert.equal(validateMemoryCodeUnlink({ linkId: '' }), 'a link id is required');
});

// ---- memoryEpisodeInput ----

test('the episode input wraps the episode in `input` (StoreEpisode struct)', () => {
  const prepared = memoryEpisodeInput({ ...episodeFields, outcome: '' });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-store_episode-t\d+$/);
  assert.deepEqual(Object.keys(prepared.input), ['input']);
  const inner = prepared.input.input;
  assert.equal(inner.session_id, 'studio-1');
  assert.equal(inner.agent_id, 'web-studio');
  assert.equal(inner.agent_depth, 0);
  assert.equal(inner.episode_type, 'tool_execution');
  assert.equal(inner.summary, 'rotated the deploy key');
  // `EpisodeInput.outcome` is required on the wire (the `EpisodeOutcome` enum
  // has no "none" variant), so an unspecified outcome maps to the neutral
  // `success` default rather than being omitted.
  assert.equal(inner.outcome, 'success', 'an empty outcome maps to the neutral success default');
  assert.deepEqual(inner.key_facts, []);
  assert.deepEqual(inner.source_refs, []);
  assert.equal(inner.importance_score, 0.5);
  assert.equal(inner.language, 'en');
});

test('the episode input carries a given outcome', () => {
  const prepared = memoryEpisodeInput(episodeFields);
  assert.equal(prepared.input.input.outcome, 'success');
});

// ---- memoryFactInput ----

test('the fact input wraps a Ref subject in `input` (ProposeFact struct)', () => {
  const prepared = memoryFactInput(factFields);
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-propose_fact-t\d+$/);
  const inner = prepared.input.input;
  assert.deepEqual(inner.subject, { id: 'svc-deploy', kind: 'semantic', revision: 'v1' });
  assert.equal(inner.predicate, 'rotates');
  assert.equal(inner.object, 'weekly');
  assert.equal(inner.confidence, 0.8);
  assert.deepEqual(inner.evidence, []);
  assert.equal(inner.language, 'en');
});

// ---- memoryValidityInput ----

test('the validity input is a flat ValiditySet struct', () => {
  const prepared = memoryValidityInput({ id: 'mem-1', applicable: 'true', reason: '' });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-validity_set-mem-1');
  assert.equal(prepared.input.memory_ref, 'mem-1');
  assert.equal(prepared.input.applicable, true, 'coerced to a boolean');
  assert.ok(!('reason' in prepared.input), 'an empty reason is omitted');
});

test('the validity input carries a given reason', () => {
  const prepared = memoryValidityInput({ id: 'mem-1', applicable: false, reason: 'stale' });
  assert.equal(prepared.input.reason, 'stale');
});

// ---- memoryForgetInput ----

test('the forget input is a flat ForgetMemory struct carrying expected_etag', () => {
  const prepared = memoryForgetInput(
    { id: 'mem-1', reason: '' },
    { id: 'mem-1', kind: 'episodic', etag: 'etag-1' },
  );
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-forget-mem-1');
  assert.deepEqual(prepared.input.memory, { id: 'mem-1', kind: 'episodic', revision: 'etag-1' });
  assert.equal(prepared.input.reason, 'removed from the studio', 'a default reason is used');
  assert.equal(prepared.input.expected_etag, 'etag-1');
});

test('the forget input falls back to the record when the form id is empty', () => {
  const prepared = memoryForgetInput(
    { id: '', reason: 'gone' },
    { id: 'mem-9', kind: 'semantic', etag: 'etag-9' },
  );
  assert.equal(prepared.input.memory.id, 'mem-9');
  assert.equal(prepared.input.reason, 'gone');
});

// ---- memoryCodeLinkInput ----

test('the code-link input is a flat MemoryCodeLink struct', () => {
  const prepared = memoryCodeLinkInput({
    memoryRef: 'mem-1',
    codeRef: 'apps/svc/src/main.rs',
    kind: 'implements',
    confidence: '0.9',
  });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-code_link-mem-1');
  assert.equal(prepared.input.memory_ref, 'mem-1');
  assert.equal(prepared.input.code_ref, 'apps/svc/src/main.rs');
  assert.equal(prepared.input.kind, 'implements');
  assert.equal(prepared.input.confidence, 0.9);
});

test('the code-link input omits an empty confidence', () => {
  const prepared = memoryCodeLinkInput({
    memoryRef: 'mem-1',
    codeRef: 'apps/svc',
    kind: 'references',
    confidence: '',
  });
  assert.ok(!('confidence' in prepared.input));
});

// ---- memoryCodeUnlinkInput ----

test('the code-unlink input is a flat MemoryCodeUnlink struct', () => {
  const prepared = memoryCodeUnlinkInput({ linkId: 'link-1', reason: '' });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-code_unlink-link-1');
  assert.equal(prepared.input.link_id, 'link-1');
  assert.ok(!('reason' in prepared.input), 'an empty reason is omitted');
  const withReason = memoryCodeUnlinkInput({ linkId: 'link-1', reason: 'obsolete' });
  assert.equal(withReason.input.reason, 'obsolete');
});

// ---- memoryListInput ----

test('the list input defaults to all kinds and the asset page size', () => {
  assert.equal(ASSET_PAGE_SIZE, 50);
  const input = memoryListInput(null);
  assert.deepEqual(input.kinds, []);
  assert.deepEqual(input.page, { limit: 50 });
  assert.ok(!('cursor' in input.page), 'no cursor on the first page');
});

test('the list input carries a cursor and the kind filter', () => {
  const input = memoryListInput('cur-1', ['working']);
  assert.deepEqual(input.kinds, ['working']);
  assert.deepEqual(input.page, { limit: 50, cursor: 'cur-1' });
});

test('the list input copies the kinds and does not mutate the caller array', () => {
  const kinds = ['working'];
  memoryListInput(null, kinds);
  assert.deepEqual(kinds, ['working']);
});

// ---- applyMemoryList ----

test('applyMemoryList resets the tree store with reset semantics', () => {
  const state = { treeItems: [{ id: 'old' }], treeCursor: 'cur-0', treeTotal: 99 };
  const next = applyMemoryList(state, {
    items: [{ id: 'a' }, { id: 'b' }],
    next_cursor: 'cur-2',
    total: 120,
  });
  assert.deepEqual(next.treeItems, [{ id: 'a' }, { id: 'b' }]);
  assert.equal(next.treeCursor, 'cur-2');
  assert.equal(next.treeTotal, 120);
});

test('applyMemoryList tolerates a malformed page', () => {
  const next = applyMemoryList({}, undefined);
  assert.deepEqual(next.treeItems, []);
  assert.equal(next.treeCursor, null);
  assert.equal(next.treeTotal, 0);
});

// ---- T1.4: the documents / skills family truth tables ----

test('the reindex modes and media types are the domain wire tokens', () => {
  assert.deepEqual(REINDEX_MODES, ['semantic', 'vector', 'full']);
  assert.equal(DOC_MEDIA_TYPES.length, 7);
  assert.ok(DOC_MEDIA_TYPES.includes('text/markdown'));
  assert.ok(DOC_MEDIA_TYPES.includes('application/pdf'));
});

test('the p1 honest notes are non-empty and the find cap is 50', () => {
  assert.ok(DOC_REMOVE_TOMBSTONE_NOTE.length > 0);
  assert.ok(SKILL_IMMUTABLE_NOTE.length > 0);
  assert.ok(SKILL_DIRECT_STORE_NOTE.length > 0);
  assert.ok(SKILL_REGISTER_PIPELINE_NOTE.length > 0);
  assert.equal(SKILL_FIND_MAX, 50);
  assert.match(SKILL_IMMUTABLE_NOTE, /immutable once added/);
});

// ---- doc ingest ----

test('validateDocIngest needs exactly one of url / source_ref', () => {
  assert.match(validateDocIngest({}), /exactly one of url \/ source_ref is required/);
  assert.match(
    validateDocIngest({ url: 'http://x/a.md', sourceRef: 'r-1' }),
    /exactly one of url \/ source_ref is required, not both/,
  );
  assert.equal(
    validateDocIngest({ url: 'http://x/a.md', mediaType: 'text/markdown', parserProfile: 'md' }),
    null,
  );
  assert.equal(
    validateDocIngest({ sourceRef: 'r-1', mediaType: 'application/pdf', parserProfile: 'pdf' }),
    null,
  );
});

test('validateDocIngest refuses an unsupported media type and a missing profile', () => {
  assert.match(
    validateDocIngest({ url: 'u', mediaType: 'image/png', parserProfile: 'p' }),
    /media type must be one of/,
  );
  assert.match(
    validateDocIngest({ url: 'u', mediaType: 'text/markdown' }),
    /parser profile is required/,
  );
});

test('validateDocIngest checks the optional schedule and character limit', () => {
  assert.match(
    validateDocIngest({ url: 'u', mediaType: 'text/markdown', parserProfile: 'p', schedule: '0' }),
    /schedule \(seconds\) must be a positive number/,
  );
  assert.match(
    validateDocIngest({ url: 'u', mediaType: 'text/markdown', parserProfile: 'p', schedule: 'abc' }),
    /schedule \(seconds\) must be a positive number/,
  );
  assert.match(
    validateDocIngest({
      url: 'u',
      mediaType: 'text/markdown',
      parserProfile: 'p',
      maxCharacters: '3.5',
    }),
    /character limit must be a positive whole number/,
  );
  assert.equal(
    validateDocIngest({ url: 'u', mediaType: 'text/markdown', parserProfile: 'p', schedule: '30' }),
    null,
  );
});

test('docIngestInput is flat and asynchronous with a placeholder hash', () => {
  const { input, idempotencyKey: key } = docIngestInput({
    url: 'http://x/a.md',
    mediaType: 'text/markdown',
    parserProfile: 'md',
  });
  assert.equal(input.asynchronous, true);
  assert.equal(input.include_images, false);
  assert.equal(input.source.content_hash, 'sha256:placeholder');
  assert.equal(input.source.revision, 'v1', 'the revision defaults to v1');
  assert.equal(input.source.artifact_ref, 'http://x/a.md');
  assert.ok(key.startsWith('studio-admin-document-ingest-'));
  assert.ok(!('max_characters' in input), 'an unset limit is omitted');
  const withLimit = docIngestInput({
    sourceRef: 'r-1',
    mediaType: 'text/markdown',
    parserProfile: 'md',
    maxCharacters: '1000',
  });
  assert.equal(withLimit.input.max_characters, 1000);
  assert.equal(withLimit.input.source.artifact_ref, 'r-1', 'the source ref wins the artifact_ref');
});

// ---- doc tags / attrs / reindex ----

test('validateDocTags applies the S09 tag rules (1..=32, no reserved prefix)', () => {
  assert.match(validateDocTags({ tags: 'a,b' }), /document id is required/);
  assert.match(validateDocTags({ documentId: 'd1' }), /at least one tag is required/);
  const tooMany = Array.from({ length: 33 }, (_, i) => `t${i}`).join(',');
  assert.match(validateDocTags({ documentId: 'd1', tags: tooMany }), /at most 32 tags/);
  assert.match(
    validateDocTags({ documentId: 'd1', tags: 'ok, ukma.reserved' }),
    /reserved ukma\. prefix/,
  );
  assert.equal(validateDocTags({ documentId: 'd1', tags: ' a , b ,,c ' }), null);
  const { input } = docSetTagsInput({ documentId: 'd1', tags: ' a , b ,,c ' });
  assert.deepEqual(input.tags, ['a', 'b', 'c'], 'whitespace is trimmed and empty items dropped');
});

test('validateDocBatchTags needs well-formed lines within 1..=50', () => {
  assert.match(validateDocBatchTags('no separator here'), /each line must be document_id=tag1,tag2/);
  assert.match(validateDocBatchTags(''), /at least one document_id=tags line is required/);
  assert.equal(validateDocBatchTags('d1=a,b\nd2=c'), null);
  const lines = Array.from({ length: 51 }, (_, i) => `d${i}=t`).join('\n');
  assert.match(validateDocBatchTags(lines), /at most 50 entries/);
  const { input } = docBatchSetTagsInput('d1=a, b\nd2=c');
  assert.equal(input.entries.length, 2);
  assert.deepEqual(input.entries[0], { document_id: 'd1', tags: ['a', 'b'] });
});

test('validateDocAttrs refuses the reserved prefix and oversized values', () => {
  assert.match(validateDocAttrs({ documentId: 'd1', attrs: 'ukma.x=1' }), /reserved ukma\. prefix/);
  assert.match(
    validateDocAttrs({ documentId: 'd1', attrs: `k=${'x'.repeat(4097)}` }),
    /the limit is 4096/,
  );
  assert.equal(validateDocAttrs({ documentId: 'd1', attrs: 'k=v' }), null);
  const { input } = docSetAttrsInput({ documentId: 'd1', attrs: 'a=1\nb=2\na=3' });
  assert.deepEqual(input.attrs, { a: '3', b: '2' }, 'the last occurrence of a key wins');
});

test('validateDocReindex needs a document id and a wire mode', () => {
  assert.match(validateDocReindex({ mode: 'full' }), /document id is required/);
  assert.match(validateDocReindex({ documentId: 'd1' }), /reindex mode must be one of/);
  for (const mode of REINDEX_MODES) {
    assert.equal(validateDocReindex({ documentId: 'd1', mode }), null);
  }
  const { input } = docReindexInput({ documentId: 'd1', mode: 'vector' });
  assert.deepEqual(input, { document_id: 'd1', mode: 'vector' });
});

// ---- doc remove (armed typed-id) ----

test('validateDocRemove needs an id and typedIdConfirm is an exact match', () => {
  assert.match(validateDocRemove({}), /document id is required/);
  assert.equal(validateDocRemove({ documentId: 'd1' }), null);
  assert.equal(typedIdConfirm('d1', 'd1'), true);
  assert.equal(typedIdConfirm('  d1 ', 'd1'), true, 'the typed value is trimmed');
  assert.equal(typedIdConfirm('D1', 'd1'), false, 'the match is case-sensitive');
  assert.equal(typedIdConfirm('x', 'd1'), false);
  assert.equal(typedIdConfirm('', 'd1'), false);
  const { input, idempotencyKey: key } = docRemoveInput({ documentId: 'd1' });
  assert.deepEqual(input, { document_id: 'd1' });
  assert.equal(key, 'studio-admin-document-remove_source-d1');
});

// ---- doc parse preview / search ----

test('validateDocParsePreview needs exactly one source, a media type, a profile', () => {
  assert.match(validateDocParsePreview({ mediaType: 'text/markdown' }), /exactly one of/);
  assert.match(
    validateDocParsePreview({ url: 'u', sourceRef: 'r', mediaType: 'text/markdown' }),
    /not both/,
  );
  assert.match(validateDocParsePreview({ url: 'u' }), /media type must be one of/);
  assert.match(
    validateDocParsePreview({ url: 'u', mediaType: 'text/markdown', parserProfile: 'p', maxBytes: '-1' }),
    /byte limit must be a positive number/,
  );
  assert.equal(
    validateDocParsePreview({ url: 'u', mediaType: 'text/markdown', parserProfile: 'p' }),
    null,
  );
  const { input } = docParsePreviewInput({
    url: 'u',
    mediaType: 'text/markdown',
    parserProfile: 'p',
  });
  assert.equal(input.max_bytes, 262144, 'the default byte cap is 256 KiB');
  assert.equal(input.source.content_hash, 'sha256:placeholder');
});

test('validateDocSearch needs at least one query term', () => {
  assert.match(validateDocSearch({}), /at least one query term/);
  assert.match(validateDocSearch({ query: '   ' }), /at least one query term/);
  assert.equal(validateDocSearch({ query: 'a b' }), null);
});

test('docSearchInput embeds the caller scope (CROSS_SCOPE_DENIED check)', () => {
  const { input } = docSearchInput(
    { query: 'key rotation', documentRefs: 'ref-1, ref-2' },
    { tenantId: 'acme', projectId: 'prod' },
  );
  assert.equal(input.tenant_id, 'acme');
  assert.equal(input.project_id, 'prod');
  assert.deepEqual(input.document_refs, ['ref-1', 'ref-2']);
  assert.deepEqual(input.block_kinds, []);
  assert.equal(input.page.limit, ASSET_PAGE_SIZE);
});

test('getIngestJobInput and docListInput are flat reads', () => {
  assert.deepEqual(getIngestJobInput({ jobId: 'job-1' }).input, { job_id: 'job-1' });
  assert.deepEqual(docListInput('cur-2', 5), { page: { limit: 5, cursor: 'cur-2' } });
});

test('applyDocList and applySkillList read items and tolerate malformed pages', () => {
  assert.deepEqual(
    applyDocList({}, { items: [{ document_id: 'd1' }], next_cursor: 'c' }),
    { documents: [{ document_id: 'd1' }], error: null },
  );
  assert.deepEqual(applyDocList({}, undefined), { documents: [], error: null });
  assert.deepEqual(applySkillList({}, { items: [{ name: 's1' }] }), { skills: [{ name: 's1' }], error: null });
  assert.deepEqual(applySkillList({}, { items: 'nope' }), { skills: [], error: null });
});

// ---- skills: the two create surfaces + read ops ----

test('validateSkillCreate needs a name and a body (no description field)', () => {
  assert.match(validateSkillCreate({}), /skill name is required/);
  assert.match(validateSkillCreate({ name: 's' }), /skill body/);
  assert.equal(validateSkillCreate({ name: 's', content: '# S' }), null);
  const { input, idempotencyKey: key } = skillCreateInput({
    skillId: 'sk-1',
    name: 's',
    content: '# S',
  });
  assert.deepEqual(input, { skill_id: 'sk-1', name: 's', content: '# S' });
  assert.equal(key, 'studio-admin-skill-create-sk-1');
  const noId = skillCreateInput({ name: 's', content: '# S' });
  assert.match(noId.input.skill_id, /^skill-/);
  assert.ok(!('source' in noId.input), 'an empty source is omitted');
});

test('validateSkillRegister needs a name, a description, and a body', () => {
  assert.match(validateSkillRegister({}), /skill name is required/);
  assert.match(validateSkillRegister({ name: 's' }), /one-line description is required/);
  assert.match(validateSkillRegister({ name: 's', description: 'd' }), /skill body/);
  assert.equal(validateSkillRegister({ name: 's', description: 'd', body: '# S' }), null);
  const { input } = skillRegisterInput({
    name: 's',
    description: 'd',
    body: '# S',
    requires: 'token-a, token-b',
  });
  assert.deepEqual(input, {
    name: 's',
    description: 'd',
    body: '# S',
    requires: ['token-a', 'token-b'],
  });
  assert.ok(!('requires' in skillRegisterInput({ name: 's', description: 'd', body: 'x' }).input));
});

test('validateSkillValidate needs a body and is keyless', () => {
  assert.match(validateSkillValidate({}), /SKILL.md body is required/);
  assert.equal(validateSkillValidate({ body: '# S' }), null);
  assert.deepEqual(skillValidateInput({ body: '# S' }), { input: { body: '# S' } });
});

test('validateSkillAudit needs a name and is keyless', () => {
  assert.match(validateSkillAudit({}), /skill name is required/);
  assert.deepEqual(skillAuditInput({ name: 's' }), { input: { name: 's' } });
});

test('validateSkillFind checks the query and the 1..=50 result limit', () => {
  assert.match(validateSkillFind({}), /query is required/);
  assert.match(validateSkillFind({ query: 'q', maxResults: '0' }), /result limit/);
  assert.match(validateSkillFind({ query: 'q', maxResults: '51' }), /result limit/);
  assert.match(validateSkillFind({ query: 'q', maxResults: '2.5' }), /result limit/);
  assert.equal(validateSkillFind({ query: 'q', maxResults: '50' }), null);
  const { input } = skillFindInput({ query: 'q' });
  assert.deepEqual(input, { query: 'q' });
  assert.ok(!('max_results' in input), 'an unset limit is omitted');
  assert.deepEqual(skillFindInput({ query: 'q', maxResults: '5' }).input, { query: 'q', max_results: 5 });
});

test('skillListInput mirrors the doc list shape (page only, no total)', () => {
  assert.deepEqual(skillListInput(), { page: { limit: ASSET_PAGE_SIZE } });
  assert.deepEqual(skillListInput('c', 3), { page: { limit: 3, cursor: 'c' } });
});

// ---- scope gates (delegated) ----

test('the p1 scope gates delegate to the permission flags', () => {
  assert.equal(canIngestDocuments(['document:index']), true);
  assert.equal(canIngestDocuments(['document:read']), false);
  assert.equal(canRemoveSources(['document:index_admin']), true);
  assert.equal(canRemoveSources(['document:index']), false, 'index alone does not grant remove');
  assert.equal(canAnalyzeDocuments(['document:analyze']), true);
  assert.equal(canAnalyzeDocuments(['document:read']), false);
  assert.equal(canManageSkills(['skill:write']), true);
  assert.equal(canManageSkills(['document:read']), false);
  assert.equal(canRegisterSkill(['memory:procedure_write']), true);
  assert.equal(canRegisterSkill(['skill:write']), false);
});

// ---- T2.1: the sessions family ----

test('the session gates split write from session_manage', () => {
  assert.equal(canManageSessions(['memory:write', 'memory:read']), true);
  assert.equal(canManageSessions(['memory:write']), false, 'write without read does not grant the forms');
  assert.equal(canDeleteSessions(['memory:session_manage', 'memory:read']), true);
  assert.equal(canDeleteSessions(['memory:write', 'memory:read']), false, 'write does not grant delete');
  assert.equal(canDeleteSessions(['memory:session_manage']), false, 'session_manage without read does not grant delete');
  assert.deepEqual(
    [canManageSessions(['memory:write', 'memory:read']), canDeleteSessions(['memory:write', 'memory:read'])],
    [true, false],
    'the V-4 case: write without session_manage gets the forms but no delete',
  );
});

test('append validation requires a role token and a body', () => {
  assert.equal(validateSessionAppend({ sessionId: 's-1', role: 'user', content: 'hi' }), null);
  for (const role of SESSION_TURN_ROLES) {
    assert.equal(validateSessionAppend({ sessionId: 's-1', role, content: 'hi' }), null);
  }
  assert.match(validateSessionAppend({ sessionId: '', role: 'user', content: 'hi' }), /session/);
  assert.match(validateSessionAppend({ sessionId: 's-1', role: 'operator', content: 'hi' }), /role must be one of/);
  assert.match(validateSessionAppend({ sessionId: 's-1', role: 'user', content: '' }), /turn body/);
});

test('commit validation accepts an empty or non-negative integer retain', () => {
  assert.equal(validateSessionCommit({ sessionId: 's-1', retainRecentTurns: '', extract: false }), null);
  assert.equal(validateSessionCommit({ sessionId: 's-1', retainRecentTurns: '3', extract: true }), null);
  assert.match(validateSessionCommit({ sessionId: '', retainRecentTurns: '', extract: false }), /session/);
  assert.match(validateSessionCommit({ sessionId: 's-1', retainRecentTurns: 'x', extract: false }), /non-negative integer/);
  assert.match(validateSessionCommit({ sessionId: 's-1', retainRecentTurns: '-1', extract: false }), /non-negative integer/);
  assert.match(validateSessionCommit({ sessionId: 's-1', retainRecentTurns: '1.5', extract: false }), /non-negative integer/);
});

test('delete validation requires a session and a ledger reason', () => {
  assert.equal(validateSessionDelete({ sessionId: 's-1', reason: 'superseded' }), null);
  assert.match(validateSessionDelete({ sessionId: '', reason: 'x' }), /session/);
  assert.match(validateSessionDelete({ sessionId: 's-1', reason: '' }), /reason/);
});

test('the append input is flat with a null index', () => {
  const prepared = sessionAppendInput({ sessionId: 's-1', role: 'tool', content: 'ping' });
  assert.deepEqual(prepared.input, { session_id: 's-1', role: 'tool', text: 'ping', index: null });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-session_append-s-1');
});

test('the commit input maps retain and extract', () => {
  const empty = sessionCommitInput({ sessionId: 's-1', retainRecentTurns: '', extract: false });
  assert.deepEqual(empty.input, { session_id: 's-1', retain_recent_turns: null, extract: false });
  const full = sessionCommitInput({ sessionId: 's-1', retainRecentTurns: '4', extract: true });
  assert.deepEqual(full.input, { session_id: 's-1', retain_recent_turns: 4, extract: true });
  assert.equal(full.idempotencyKey, 'studio-admin-memory-session_commit-s-1');
});

test('the delete input is flat with the ledger reason', () => {
  const prepared = sessionDeleteInput({ sessionId: 's-1', reason: 'superseded' });
  assert.deepEqual(prepared.input, { session_id: 's-1', reason: 'superseded' });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-session_delete-s-1');
});

test('the append applier bumps the count only on a fresh turn', () => {
  const state = {
    selectedSession: { session_id: 's-1', turn_count: 3, etag: 'e1' },
    selected: null,
  };
  const appended = applyTurnReceipt(state, { session_id: 's-1', index: 3, etag: 'e2', appended: true });
  assert.equal(appended.selectedSession.turn_count, 4);
  assert.equal(appended.selectedSession.etag, 'e2');
  const retry = applyTurnReceipt(state, { session_id: 's-1', index: 3, etag: 'e2', appended: false });
  assert.equal(retry.selectedSession.turn_count, 3, 'an idempotent retry does not bump');
  const other = applyTurnReceipt(state, { session_id: 's-2', index: 0, etag: 'e9', appended: true });
  assert.equal(other, state, 'a foreign session is a no-op');
});

test('the commit applier lands the archive facts', () => {
  const state = { selectedSession: { session_id: 's-1', etag: 'e1', archives: [] } };
  const applied = applySessionCommit(state, { session_id: 's-1', archived_through: 3, archive_uri: 'ukma://a-1', etag: 'e2' });
  assert.equal(applied.selectedSession.archived_through, 3);
  assert.deepEqual(applied.selectedSession.archives, ['ukma://a-1']);
  assert.equal(applied.selectedSession.etag, 'e2');
  const noArchive = applySessionCommit(state, { session_id: 's-1', archived_through: null, archive_uri: null, etag: 'e3' });
  assert.equal(noArchive.selectedSession.archived_through, null);
  assert.deepEqual(noArchive.selectedSession.archives, []);
});

test('the deletion applier tombstones the view and the list row', () => {
  const state = {
    selectedSession: { session_id: 's-1', state: 'active', updated_at: 't0' },
    sessions: [
      { session_id: 's-1', state: 'active' },
      { session_id: 's-2', state: 'active' },
    ],
  };
  const applied = applySessionDeletion(state, {
    session_id: 's-1',
    tombstoned_at: 't1',
    deletion_ledger_ref: 'ledger-1',
  });
  assert.equal(applied.selectedSession.state, 'deleted');
  assert.equal(applied.selectedSession.deletion_ledger_ref, 'ledger-1');
  assert.equal(applied.selectedSession.updated_at, 't1');
  assert.equal(applied.sessions[0].state, 'deleted');
  assert.equal(applied.sessions[1].state, 'active', 'a foreign row is untouched');
});

// ---- T2.2: the working blocks family ----

test('the working block kinds are the five domain wire tokens', () => {
  assert.deepEqual(WORKING_BLOCK_TYPES, [
    'task_state',
    'tool_output',
    'recent_message',
    'active_context',
    'folded_result',
  ]);
});

test('the budget note is non-empty', () => {
  assert.ok(WORKING_BUDGET_NOTE.length > 0);
});

test('writing or removing needs memory:write AND memory:read', () => {
  assert.ok(canManageWorking(['memory:read', 'memory:write']));
  assert.ok(!canManageWorking(['memory:write']));
  assert.ok(!canManageWorking(['memory:read']));
  assert.ok(!canManageWorking([]));
});

test('planning an eviction needs memory:manage', () => {
  assert.ok(canEvaluateEviction(['memory:manage']));
  assert.ok(!canEvaluateEviction(['memory:read', 'memory:write']));
  assert.ok(!canEvaluateEviction([]));
});

test('a complete working-put form passes', () => {
  assert.equal(
    validateWorkingPut({
      sessionId: 's-1',
      agentId: 'agent-main',
      blockType: 'task_state',
      content: 'mid-deploy',
      language: 'en',
      priority: '0.5',
      ttl: '',
    }),
    null,
  );
});

test('a working-put form fails on a missing session id', () => {
  assert.match(
    validateWorkingPut({
      sessionId: '',
      agentId: 'agent-main',
      blockType: 'task_state',
      content: 'x',
      language: 'en',
      priority: '0.5',
    }),
    /session id/,
  );
});

test('a working-put form fails on a bad block type', () => {
  assert.match(
    validateWorkingPut({
      sessionId: 's-1',
      agentId: 'agent-main',
      blockType: 'nonsense',
      content: 'x',
      language: 'en',
      priority: '0.5',
    }),
    /block type/,
  );
});

test('a working-put form fails on a priority out of range', () => {
  assert.match(
    validateWorkingPut({
      sessionId: 's-1',
      agentId: 'agent-main',
      blockType: 'task_state',
      content: 'x',
      language: 'en',
      priority: '1.5',
    }),
    /priority/,
  );
});

test('a working-put form fails on a negative turn ttl', () => {
  assert.match(
    validateWorkingPut({
      sessionId: 's-1',
      agentId: 'agent-main',
      blockType: 'task_state',
      content: 'x',
      language: 'en',
      priority: '0.5',
      ttl: '-1',
    }),
    /ttl/,
  );
});

test('a working-remove form fails on a missing block id', () => {
  assert.match(validateWorkingRemove({ blockId: '' }), /block id/);
});

test('an eviction form fails on a negative required-tokens', () => {
  assert.match(
    validateEviction({ sessionId: 's-1', agentId: 'agent-main', requiredTokens: '-1' }),
    /required tokens/,
  );
});

test('the working-list envelope scopes session and agent', () => {
  const input = workingListInput(null, 50, { sessionId: 's-1', agentId: 'agent-main' });
  assert.deepEqual(input, {
    session_id: 's-1',
    agent_id: 'agent-main',
    page: { cursor: null, limit: 50 },
  });
});

test('the working-put envelope is wrapped and keyed', () => {
  const prepared = workingPutInput({
    sessionId: 's-1',
    agentId: 'agent-main',
    blockType: 'task_state',
    content: 'mid-deploy',
    language: 'en',
    priority: '0.5',
    protected: true,
    ttl: '8',
  });
  assert.deepEqual(prepared.input, {
    input: {
      session_id: 's-1',
      agent_id: 'agent-main',
      block_type: 'task_state',
      content: 'mid-deploy',
      language: 'en',
      priority: 0.5,
      protected: true,
      expires_after_turns: 8,
    },
    automatic: false,
  });
  assert.equal(
    prepared.idempotencyKey,
    'studio-admin-memory-put_working_block-s-1/agent-main',
  );
});

test('the working-remove envelope is a conditional etag mutation', () => {
  const prepared = workingRemoveInput({ blockId: 'w-1' }, { id: 'w-1', revision: 'e1' });
  assert.deepEqual(prepared.input, {
    block: { id: 'w-1', kind: 'working', revision: 'e1' },
    expected_etag: 'e1',
  });
  assert.equal(prepared.idempotencyKey, 'studio-admin-memory-remove_working_block-w-1');
});

test('the eviction envelope is keyed and defaults to a dry run', () => {
  const prepared = evaluateEvictionInput({
    sessionId: 's-1',
    agentId: 'agent-main',
    requiredTokens: '128',
    dryRun: true,
  });
  assert.deepEqual(prepared.input, {
    agent_id: 'agent-main',
    session_id: 's-1',
    policy_id: 'deterministic-v1',
    dry_run: true,
    required_tokens: 128,
  });
  assert.equal(
    prepared.idempotencyKey,
    'studio-admin-memory-evaluate_eviction-s-1/agent-main',
  );
});

test('the working-list applier lands items and cursor', () => {
  const state = { assets: { workingBlocks: { items: [], cursor: null } } };
  const applied = applyWorkingList(state, {
    items: [{ reference: { id: 'w-1' } }],
    next_cursor: 'c-2',
  });
  assert.equal(applied.assets.workingBlocks.items.length, 1);
  assert.equal(applied.assets.workingBlocks.cursor, 'c-2');
  const empty = applyWorkingList(state, { items: null, next_cursor: null });
  assert.deepEqual(empty.assets.workingBlocks.items, []);
  assert.equal(empty.assets.workingBlocks.cursor, null);
});

test('the working-put applier prepends the new block', () => {
  const state = { assets: { workingBlocks: { items: [], cursor: null } } };
  const applied = applyWorkingPut(state, { id: 'w-2', kind: 'working', revision: 'e2' });
  assert.equal(applied.assets.workingBlocks.items.length, 1);
  assert.equal(applied.assets.workingBlocks.items[0].reference.id, 'w-2');
  const noop = applyWorkingPut(state, null);
  assert.equal(noop, state, 'a null ref is a no-op');
});

test('the working-remove applier drops the block', () => {
  const state = {
    assets: {
      workingBlocks: {
        items: [
          { reference: { id: 'w-1' } },
          { reference: { id: 'w-2' } },
        ],
        cursor: null,
      },
    },
  };
  const applied = applyWorkingRemove(state, { memory: { id: 'w-1' } });
  assert.equal(applied.assets.workingBlocks.items.length, 1);
  assert.equal(applied.assets.workingBlocks.items[0].reference.id, 'w-2');
  const noop = applyWorkingRemove(state, {});
  assert.equal(noop, state, 'a receipt without an id is a no-op');
});

test('the eviction applier stores the plan', () => {
  const state = { assets: { workingEviction: null } };
  const applied = applyEvictionPlan(state, { candidates: [{ id: 'w-1' }], decision_reason: 'within budget' });
  assert.equal(applied.assets.workingEviction.decision_reason, 'within budget');
  const cleared = applyEvictionPlan(state, null);
  assert.equal(cleared.assets.workingEviction, null);
});

// ---- T2.3: privacy rules console ----

test('the privacy vocabulary is the seven-category catalogue', () => {
  assert.deepEqual(PRIVACY_CATEGORIES, ['email', 'phone', 'card', 'iban', 'secret', 'national_id', 'custom']);
  assert.equal(typeof PRIVACY_HONESTY_NOTE, 'string');
  assert.ok(PRIVACY_HONESTY_NOTE.length > 0);
});

test('privacy gates: read zone needs read; write zone needs write alone', () => {
  assert.equal(canReadPrivacy(['memory:read']), true);
  assert.equal(canWritePrivacy(['memory:read']), false);
  assert.equal(canReadPrivacy(['memory:write']), false);
  assert.equal(canWritePrivacy(['memory:write']), true, 'a write-only principal may catalogue values and toggle masking');
  assert.equal(canReadPrivacy(['memory:read', 'memory:write']), true);
  assert.equal(canWritePrivacy(['memory:read', 'memory:write']), true);
  assert.equal(canReadPrivacy([]), false);
  assert.equal(canWritePrivacy([]), false);
});

test('a privacy-get form fails on a missing key', () => {
  assert.match(validatePrivacyGet({ key: '' }), /key/);
  assert.equal(validatePrivacyGet({ key: 'my-card' }), null);
});

test('a privacy-scan form fails on empty text', () => {
  assert.match(validatePrivacyScan({ text: '  ' }), /required/);
  assert.equal(validatePrivacyScan({ text: 'my email is a@b.co' }), null);
});

test('a privacy-upsert form fails on a missing field, value, or unknown category', () => {
  assert.match(validatePrivacyUpsert({ category: 'email', field: '', value: 'x' }), /field/);
  assert.match(validatePrivacyUpsert({ category: 'email', field: 'phone', value: '' }), /value/);
  assert.match(
    validatePrivacyUpsert({ category: 'nope', field: 'phone', value: '123' }),
    /category must be one of/,
  );
  assert.equal(validatePrivacyUpsert({ category: 'phone', field: 'phone', value: '123' }), null);
});

test('privacy-activate is always a valid toggle', () => {
  assert.equal(validatePrivacyActivate({}), null);
});

test('the privacy-get input is raw input; raw is sent only when set', () => {
  assert.deepEqual(privacyGetInput('k1'), { key: 'k1' });
  assert.deepEqual(privacyGetInput('k1', true), { key: 'k1', raw: true });
});

test('the privacy-scan input is raw input', () => {
  assert.deepEqual(privacyScanInput('hello a@b.co'), { text: 'hello a@b.co' });
});

test('the privacy-upsert envelope is wrapped and keyed', () => {
  const prepared = privacyUpsertInput({ category: 'phone', field: 'phone', value: '12345' });
  assert.deepEqual(prepared.input, { category: 'phone', field: 'phone', value: '12345' });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-privacy_upsert/);
});

test('the privacy-activate envelope wraps the toggle', () => {
  const on = privacyActivateInput(true);
  assert.deepEqual(on.input, { enabled: true });
  assert.match(on.idempotencyKey, /^studio-admin-memory-privacy_activate-on$/);
  const off = privacyActivateInput(false);
  assert.deepEqual(off.input, { enabled: false });
  assert.match(off.idempotencyKey, /^studio-admin-memory-privacy_activate-off$/);
});

test('the privacy-get applier lands the entry or clears on null', () => {
  const state = { assets: { privacyEntry: null } };
  const applied = applyPrivacyGet(state, { key: 'k1', category: 'phone', value: '123', fields: ['x'], version: 1 });
  assert.equal(applied.assets.privacyEntry.key, 'k1');
  assert.equal(applied.assets.privacyEntry.version, 1);
  const cleared = applyPrivacyGet(state, null);
  assert.equal(cleared.assets.privacyEntry, null);
});

test('the privacy-scan applier stores detections and count', () => {
  const state = { assets: { privacyScan: null, privacyScanCount: null } };
  const applied = applyPrivacyScan(state, {
    detections: [{ category: 'email', offset: 4, length: 6 }],
    count: 1,
  });
  assert.equal(applied.assets.privacyScan.length, 1);
  assert.equal(applied.assets.privacyScanCount, 1);
  const none = applyPrivacyScan(state, { detections: null, count: 0 });
  assert.deepEqual(none.assets.privacyScan, []);
  assert.equal(none.assets.privacyScanCount, 0);
});

test('the privacy-upsert applier lands the catalog entry', () => {
  const state = { assets: { privacyUpsert: null } };
  const applied = applyPrivacyUpsert(state, {
    key: 'k1',
    category: 'phone',
    placeholder: '[[phone]]',
    version: 1,
    catalog_version: 'v1',
  });
  assert.equal(applied.assets.privacyUpsert.key, 'k1');
  assert.equal(applied.assets.privacyUpsert.placeholder, '[[phone]]');
  const cleared = applyPrivacyUpsert(state, null);
  assert.equal(cleared.assets.privacyUpsert, null);
});

test('the privacy-activate applier stores the state view', () => {
  const state = { assets: { privacyState: null } };
  const applied = applyPrivacyActivate(state, {
    enabled: true,
    catalog_version: 'v1',
    entries: 3,
  });
  assert.equal(applied.assets.privacyState.enabled, true);
  assert.equal(applied.assets.privacyState.entries, 3);
  const cleared = applyPrivacyActivate(state, null);
  assert.equal(cleared.assets.privacyState, null);
});

// ---- T2.4: rules & recall policy console ----

test('the rule vocabulary is the service field/op/mode tokens', () => {
  assert.deepEqual(RULE_FIELDS, ['kind', 'language', 'summary', 'content', 'id', 'trust']);
  assert.deepEqual(RULE_OPS, ['==', '!=', '>=', '<=', 'contains']);
  assert.deepEqual(RECALL_MODES, ['exact_identity', 'relevance']);
});

test('rule gates: search needs read; the write zone is manage alone', () => {
  assert.equal(canSearchRules(['memory:read']), true);
  assert.equal(canManageRules(['memory:read']), false);
  assert.equal(
    canSearchRules(['memory:manage']),
    false,
    'a manage-only principal cannot search',
  );
  assert.equal(
    canManageRules(['memory:manage']),
    true,
    'a manage-only principal may compile rules and set the recall policy',
  );
  assert.equal(canSearchRules(['memory:read', 'memory:manage']), true);
  assert.equal(canManageRules(['memory:read', 'memory:manage']), true);
  assert.equal(canSearchRules([]), false);
  assert.equal(canManageRules([]), false);
});

test('a rule-search form fails without any query field', () => {
  assert.match(validateRuleSearch({}), /at least one query field/);
  assert.match(validateRuleSearch({ kind: '  ', text: '' }), /at least one query field/);
});

test('a rule-search form fails on a bad max_results or threshold', () => {
  assert.match(validateRuleSearch({ text: 'x', max_results: '0' }), /max_results/);
  assert.match(validateRuleSearch({ text: 'x', max_results: '2.5' }), /max_results/);
  assert.match(validateRuleSearch({ text: 'x', threshold: '1.5' }), /threshold/);
  assert.match(validateRuleSearch({ text: 'x', threshold: '-0.1' }), /threshold/);
  assert.equal(validateRuleSearch({ text: 'x' }), null);
  assert.equal(
    validateRuleSearch({ kind: 'x', max_results: '20', threshold: '0.8' }),
    null,
  );
});

test('a rule-compile form fails on a missing name, expression, or action', () => {
  assert.match(validateRuleCompile({ name: '', expression: 'e', action: 'a' }), /name/);
  assert.match(validateRuleCompile({ name: 'r', expression: '  ', action: 'a' }), /expression/);
  assert.match(validateRuleCompile({ name: 'r', expression: 'e', action: '' }), /action/);
  assert.equal(validateRuleCompile({ name: 'r', expression: 'kind == "doc"', action: 'flag' }), null);
});

test('a recall-policy-set form fails on an unknown mode', () => {
  assert.match(validateRecallPolicySet({ mode: 'nope' }), /mode must be one of/);
  assert.equal(validateRecallPolicySet({ mode: 'relevance' }), null);
  assert.equal(validateRecallPolicySet({ mode: 'exact_identity', fallback_allowed: true }), null);
});

test('the rule-search input is a nested query carrying only the set fields', () => {
  assert.deepEqual(
    ruleSearchInput({ kind: 'doc', max_results: '', threshold: '' }),
    { query: { kind: 'doc' }, max_results: 10, threshold: 0.65 },
  );
  const full = ruleSearchInput({
    kind: 'doc',
    summary: 's',
    text: 't',
    trust: '0.9',
    max_results: '20',
    threshold: '0.8',
  });
  assert.deepEqual(full, {
    query: { kind: 'doc', summary: 's', text: 't', trust: 0.9 },
    max_results: 20,
    threshold: 0.8,
  });
});

test('the rule-compile envelope is flat and keyed', () => {
  const prepared = ruleCompileInput({
    name: 'r1',
    expression: 'kind == "doc"',
    action: 'flag',
  });
  assert.deepEqual(prepared.input, {
    name: 'r1',
    expression: 'kind == "doc"',
    action: 'flag',
  });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-rule_compile-r1$/);
  const withSkill = ruleCompileInput({
    name: 'r2',
    expression: 'e',
    action: 'a',
    skill_ref: 'skill:1',
  });
  assert.equal(withSkill.input.skill_ref, 'skill:1');
});

test('the recall-policy-set envelope is flat; fallback is sent only when true', () => {
  const off = recallPolicySetInput({ mode: 'relevance', fallback_allowed: false });
  assert.deepEqual(off.input, { mode: 'relevance' });
  assert.match(off.idempotencyKey, /^studio-admin-memory-recall_policy_set-relevance$/);
  const on = recallPolicySetInput({ mode: 'exact_identity', fallback_allowed: true });
  assert.deepEqual(on.input, { mode: 'exact_identity', fallback_allowed: true });
  // The observed etag never enters the input (the wire struct has no such
  // field); it rides in the request context — pinned in the DOM test.
});

test('the rule-search applier lands the result or clears on null', () => {
  const state = { assets: { ruleSearch: null } };
  const applied = applyRuleSearch(state, {
    mode: 'hybrid',
    hits: [{ rule_id: 'r-1', version: 1, score: 0.9, matched_conditions: [] }],
  });
  assert.equal(applied.assets.ruleSearch.mode, 'hybrid');
  assert.equal(applied.assets.ruleSearch.hits.length, 1);
  const cleared = applyRuleSearch(state, null);
  assert.equal(cleared.assets.ruleSearch, null);
});

test('the rule-compile applier lands the RuleView or clears on null', () => {
  const state = { assets: { ruleCompiled: null } };
  const applied = applyRuleCompile(state, {
    rule_id: 'r-1',
    version: 1,
    expression: 'kind == "doc"',
    clauses: [{ field: 'kind', op: '==', value: 'doc' }],
    action: 'flag',
  });
  assert.equal(applied.assets.ruleCompiled.rule_id, 'r-1');
  assert.equal(applied.assets.ruleCompiled.clauses.length, 1);
  const cleared = applyRuleCompile(state, null);
  assert.equal(cleared.assets.ruleCompiled, null);
});

test('the recall-policy-set applier lands the result or clears on null', () => {
  const state = { assets: { recallPolicy: null } };
  const applied = applyRecallPolicySet(state, { mode: 'relevance', version: 3 });
  assert.equal(applied.assets.recallPolicy.version, 3);
  const cleared = applyRecallPolicySet(state, null);
  assert.equal(cleared.assets.recallPolicy, null);
});

// ---- T2.5: procedures console ----

test('the procedure vocabulary is the domain wire tokens', () => {
  assert.deepEqual(PROCEDURE_STATES, [
    'learn',
    'candidate',
    'consolidated',
    'active',
    'refining',
    'disabled',
  ]);
  assert.deepEqual(PROCEDURE_DECISIONS, ['activate', 'refine', 'disable']);
  assert.ok(PROCEDURE_LIFECYCLE_HINT.length > 0);
  assert.ok(PROCEDURE_HONESTY_NOTE.length > 0);
});

test('procedure gates: register + outcome need write alone; review needs review alone', () => {
  assert.equal(canManageProcedure(['memory:procedure_write']), true);
  assert.equal(canReviewProcedure(['memory:procedure_write']), false);
  assert.equal(
    canReviewProcedure(['memory:procedure_review']),
    true,
    'a review-only principal may decide without write scope',
  );
  assert.equal(
    canManageProcedure(['memory:procedure_review']),
    false,
    'a review-only principal cannot register or record runs',
  );
  assert.equal(canManageProcedure(['memory:procedure_write', 'memory:procedure_review']), true);
  assert.equal(canReviewProcedure(['memory:procedure_write', 'memory:procedure_review']), true);
  assert.equal(canManageProcedure([]), false);
  assert.equal(canReviewProcedure([]), false);
});

test('a register form fails on a missing name / language / steps / episodes / evidence / bad confidence', () => {
  const base = {
    name: 'r2',
    language: 'zh-TW',
    steps: 'step one\nstep two',
    source_episodes: 'mem:default:default:1',
    evidence_id: 'ev-1',
    evidence_source_ref: 'ref-1',
    evidence_confidence: '0.8',
  };
  assert.match(validateProcedureRegister({ ...base, name: '' }), /name/);
  assert.match(validateProcedureRegister({ ...base, language: '' }), /language/);
  assert.match(validateProcedureRegister({ ...base, steps: '  \n ' }), /at least one step/);
  // The service refuses an empty source list ("a procedure must name the
  // episodes it was learned from") — the form must refuse it client-side too.
  assert.match(validateProcedureRegister({ ...base, source_episodes: '' }), /source episode/);
  assert.match(validateProcedureRegister({ ...base, evidence_id: '' }), /evidence id/);
  assert.match(validateProcedureRegister({ ...base, evidence_source_ref: '' }), /source ref/);
  assert.match(validateProcedureRegister({ ...base, evidence_confidence: '1.5' }), /\[0, 1\]/);
  assert.equal(validateProcedureRegister(base), null);
});

test('a review form fails on a missing id / decision / etag', () => {
  assert.match(
    validateProcedureReview({ procedureId: '', decision: 'activate', etag: 'e1' }),
    /procedure id/,
  );
  assert.match(
    validateProcedureReview({ procedureId: 'p1', decision: 'nope', etag: 'e1' }),
    /decision must be one of/,
  );
  assert.match(
    validateProcedureReview({ procedureId: 'p1', decision: 'activate', etag: '' }),
    /etag/,
  );
  assert.equal(
    validateProcedureReview({ procedureId: 'p1', decision: 'refine', etag: 'e1' }),
    null,
  );
});

test('an outcome form fails on a missing id / etag', () => {
  assert.match(validateProcedureOutcome({ procedureId: '', etag: 'e1' }), /procedure id/);
  assert.match(validateProcedureOutcome({ procedureId: 'p1', etag: '' }), /etag/);
  assert.equal(validateProcedureOutcome({ procedureId: 'p1', etag: 'e1', success: true }), null);
});

test('the register envelope is wrapped with a draft; the evidence is a single Evidence object; source episodes are MemoryRefs', () => {
  const prepared = procedureRegisterInput({
    name: 'r2',
    language: 'zh-TW',
    steps: 'step one\nstep two',
    preconditions: 'pre one',
    permissions: 'memory:read, memory:write',
    source_episodes: 'mem:default:default:1, mem:default:default:2@"7"',
    evidence_id: 'ev-1',
    evidence_source_ref: 'ref-1',
    evidence_confidence: '0.8',
    evidence_source_group: 'g1',
  });
  assert.deepEqual(prepared.input, {
    draft: {
      name: 'r2',
      preconditions: ['pre one'],
      steps: ['step one', 'step two'],
      evidence: [
        { evidence_id: 'ev-1', source_ref: 'ref-1', confidence: 0.8, source_group: 'g1' },
      ],
      permissions: ['memory:read', 'memory:write'],
      // The wire shape is MemoryRef {id, kind, revision}; a bare id defaults
      // to revision '1', `id@revision` carries the observed revision.
      source_episodes: [
        { id: 'mem:default:default:1', kind: 'episodic', revision: '1' },
        { id: 'mem:default:default:2', kind: 'episodic', revision: '"7"' },
      ],
      language: 'zh-TW',
    },
  });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-register_procedure_candidate-r2$/);
});

test('the review envelope is flat; the procedure is a procedural Ref; evidence_ids come from a comma list', () => {
  const prepared = procedureReviewInput({
    procedureId: 'p1',
    decision: 'activate',
    evidence_ids: 'ev-1, ev-2',
    etag: 'e1',
  });
  assert.deepEqual(prepared.input, {
    procedure: { id: 'p1', kind: 'procedural', revision: 'e1' },
    decision: 'activate',
    evidence_ids: ['ev-1', 'ev-2'],
    expected_etag: 'e1',
  });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-review_procedure-p1\/activate$/);
});

test('the outcome envelope is flat; success is a boolean; evidence is empty', () => {
  const ok = procedureOutcomeInput({ procedureId: 'p1', success: true, etag: 'e1' });
  assert.deepEqual(ok.input, {
    procedure: { id: 'p1', kind: 'procedural', revision: 'e1' },
    success: true,
    evidence: [],
    expected_etag: 'e1',
  });
  assert.match(ok.idempotencyKey, /^studio-admin-memory-record_procedure_outcome-p1\/ok$/);
  const fail = procedureOutcomeInput({ procedureId: 'p1', success: false, etag: 'e1' });
  assert.equal(fail.input.success, false);
  assert.match(fail.idempotencyKey, /p1\/fail$/);
});

test('the register applier lands the ProcedureView or clears on null', () => {
  const state = { assets: { procedureRegistered: null } };
  const applied = applyProcedureRegister(state, {
    reference: { id: 'p1', kind: 'procedural', revision: 'e1' },
    state: 'candidate',
    success_rate: 0.7,
    run_count: 3,
    permissions: ['memory:read'],
    evidence: [{ evidence_id: 'ev-1', source_ref: 'ref-1', confidence: 0.8, source_group: 'g1' }],
  });
  assert.equal(applied.assets.procedureRegistered.state, 'candidate');
  assert.equal(applied.assets.procedureRegistered.reference.id, 'p1');
  const cleared = applyProcedureRegister(state, null);
  assert.equal(cleared.assets.procedureRegistered, null);
});

test('the review applier lands the ProcedureView or clears on null', () => {
  const state = { assets: { procedureReviewed: null } };
  const applied = applyProcedureReview(state, {
    reference: { id: 'p1', kind: 'procedural', revision: 'e2' },
    state: 'active',
    success_rate: 0.9,
    run_count: 5,
  });
  assert.equal(applied.assets.procedureReviewed.state, 'active');
  assert.equal(applied.assets.procedureReviewed.run_count, 5);
  const cleared = applyProcedureReview(state, null);
  assert.equal(cleared.assets.procedureReviewed, null);
});

test('the outcome applier lands the ChangeReceipt or clears on null', () => {
  const state = { assets: { procedureOutcome: null } };
  const applied = applyProcedureOutcome(state, {
    resource_id: 'p1',
    etag: 'e3',
    changed: true,
    events: [],
  });
  assert.equal(applied.assets.procedureOutcome.changed, true);
  assert.equal(applied.assets.procedureOutcome.etag, 'e3');
  const cleared = applyProcedureOutcome(state, null);
  assert.equal(cleared.assets.procedureOutcome, null);
});

// ---- T2.6: consolidation / budget / reconsolidation ----

test('consolidation vocabulary: window states and the honesty note', () => {
  assert.deepEqual(WINDOW_STATES, ['open', 'committed', 'cancelled', 'expired']);
  assert.match(CONSOLIDATION_HONESTY_NOTE, /asynchronous/i);
});

test('scope gates: read / trigger / reconsolidate map to the right scope', () => {
  assert.equal(canReadConsolidation(['memory:read']), true);
  assert.equal(canReadConsolidation([]), false);
  assert.equal(canTriggerConsolidation(['memory:consolidate']), true);
  assert.equal(canTriggerConsolidation(['memory:read']), false);
  assert.equal(canReconsolidate(['memory:write']), true);
  assert.equal(canReconsolidate(['memory:read']), false);
});

test('consolidate validation: at least one episode and a non-empty policy id', () => {
  const ok = validateConsolidate({ episode_ids: 'a, b', policy_id: 'policy:default' });
  assert.equal(ok, null);
  const noEpisodes = validateConsolidate({ episode_ids: '  ', policy_id: 'policy:default' });
  assert.match(noEpisodes, /episode/i);
  const noPolicy = validateConsolidate({ episode_ids: 'a', policy_id: '' });
  assert.match(noPolicy, /policy/i);
});

test('consolidate input: JobSubmit is flat with asynchronous=true and a policy string', () => {
  const prepared = consolidateInput({ episode_ids: 'e1, e2', policy_id: 'policy:default' });
  assert.deepEqual(prepared.input, {
    episode_refs: [
      { id: 'e1', kind: 'episodic', revision: '' },
      { id: 'e2', kind: 'episodic', revision: '' },
    ],
    policy_id: 'policy:default',
    asynchronous: true,
  });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-consolidate-e1\+e2$/);
});

test('the job-check input is flat and a read (no idempotency key)', () => {
  const ok = validateGetConsolidationJob({ job_id: 'job-1' });
  assert.equal(ok, null);
  const bad = validateGetConsolidationJob({ job_id: '' });
  assert.match(bad, /job id/i);
  const prepared = getConsolidationJobInput({ job_id: 'job-1' });
  assert.deepEqual(prepared.input, { job_id: 'job-1' });
  assert.equal('idempotencyKey' in prepared, false);
});

test('the budget input is flat and a read (no idempotency key)', () => {
  const prepared = getBudgetInput({ agent_id: 'agent-1', session_id: 'session-1' });
  assert.deepEqual(prepared.input, { agent_id: 'agent-1', session_id: 'session-1' });
  assert.equal('idempotencyKey' in prepared, false);
});

test('the begin-window input is a flat RevisionCas; window_hours is an optional number', () => {
  const prepared = beginReconsolidationInput({
    fact_id: 'f1',
    etag: 'e1',
    window_hours: '6',
  });
  assert.deepEqual(prepared.input, {
    fact: { id: 'f1', kind: 'semantic', revision: 'e1' },
    expected_etag: 'e1',
    window_hours: 6,
  });
  const noWindow = beginReconsolidationInput({ fact_id: 'f1', etag: 'e1', window_hours: '' });
  assert.equal('window_hours' in noWindow.input, false);
});

test('the commit-window input is a flat RevisionCas; an empty patch is rejected by the validator', () => {
  const prepared = commitReconsolidationInput({
    window_id: 'w1',
    etag: 'e2',
    summary: 'updated summary',
    content: '',
  });
  assert.deepEqual(prepared.input, {
    window_id: 'w1',
    patch: { summary: 'updated summary' },
    evidence: [],
    expected_etag: 'e2',
  });
  assert.match(prepared.idempotencyKey, /^studio-admin-memory-commit_reconsolidation-w1$/);
  const ok = validateCommitReconsolidation({ window_id: 'w1', etag: 'e2', summary: 's' });
  assert.equal(ok, null);
  const empty = validateCommitReconsolidation({ window_id: 'w1', etag: 'e2' });
  assert.match(empty, /patch field/i);
});

test('the window-hours validator clamps to [1,12]', () => {
  const low = validateBeginReconsolidation({ fact_id: 'f1', etag: 'e1', window_hours: '0' });
  assert.match(low, /1, 12/);
  const high = validateBeginReconsolidation({ fact_id: 'f1', etag: 'e1', window_hours: '13' });
  assert.match(high, /1, 12/);
  const ok = validateBeginReconsolidation({ fact_id: 'f1', etag: 'e1', window_hours: '4' });
  assert.equal(ok, null);
});

test('the appliers land flat fields and clear on null', () => {
  const state = {
    assets: {
      consolidationJob: null,
      consolidationTrigger: null,
      budget: null,
      reconsolidationWindow: null,
      reconsolidationReceipt: null,
    },
  };
  const job = applyConsolidationJob(state, {
    job_id: 'job-1',
    kind: 'consolidation',
    stage: 'running',
  });
  assert.equal(job.assets.consolidationJob.job_id, 'job-1');
  const clearedJob = applyConsolidationJob(state, null);
  assert.equal(clearedJob.assets.consolidationJob, null);

  const trigger = applyConsolidationTrigger(state, {
    job_id: 'job-2',
    kind: 'consolidation',
    stage: 'queued',
  });
  assert.equal(trigger.assets.consolidationTrigger.job_id, 'job-2');

  const budget = applyBudget(state, {
    model_context: 200,
    available: 100,
    agent_budget: 80,
    wm: 50,
    core: 30,
    ring: 10,
    used: 20,
  });
  assert.equal(budget.assets.budget.available, 100);
  const clearedBudget = applyBudget(state, null);
  assert.equal(clearedBudget.assets.budget, null);

  const window = applyReconsolidationWindow(state, {
    fact: { id: 'f1', kind: 'semantic', revision: 'e1' },
    window_id: 'w1',
    expires_at: '2025-01-01T00:00:00Z',
    state: 'open',
  });
  assert.equal(window.assets.reconsolidationWindow.state, 'open');

  const receipt = applyReconsolidationReceipt(state, {
    resource_id: 'f1',
    etag: 'e2',
    changed: true,
    events: [],
  });
  assert.equal(receipt.assets.reconsolidationReceipt.changed, true);
  const clearedReceipt = applyReconsolidationReceipt(state, null);
  assert.equal(clearedReceipt.assets.reconsolidationReceipt, null);
});

test('the consolidation CSV parser trims tokens and drops empties', () => {
  const prepared = consolidateInput({ episode_ids: '  e1 , ,e2  ', policy_id: 'policy:default' });
  assert.deepEqual(
    prepared.input.episode_refs.map((r) => r.id),
    ['e1', 'e2'],
  );
});

// ---- T2.7: requirements ----

test('the requirement vocabulary is the document-intelligence wire tokens', () => {
  assert.deepEqual(REQUIREMENT_STATUSES, ['candidate', 'approved', 'rejected', 'superseded']);
  assert.deepEqual(NORMATIVE_STRENGTHS, ['must', 'should', 'may', 'unknown']);
  assert.deepEqual(VERIFICATION_STATES, ['unverified', 'verified', 'rejected']);
  assert.deepEqual(REQUIREMENT_DECISIONS, ['approve', 'reject']);
  assert.equal(REQUIREMENTS_EXTRACTOR_PROFILE, 'normative-keyword/1');
  assert.ok(REQUIREMENTS_HONESTY_NOTE.length > 0);
});

test('the requirement scope gates map to their document scopes', () => {
  assert.ok(canListRequirements(['document:read']));
  assert.ok(!canListRequirements(['document:review']));
  assert.ok(canExtractRequirements(['document:analyze']));
  assert.ok(!canExtractRequirements(['document:read']));
  assert.ok(canReviewRequirements(['document:review']));
  assert.ok(!canReviewRequirements(['document:read']));
});

test('the requirements-list validator requires a document id', () => {
  assert.equal(validateRequirementsList({ document_id: 'doc-1' }), null);
  assert.equal(validateRequirementsList({ document_id: '' }), 'a document id is required');
});

test('the extract-requirements validator requires a document id and the fixed profile', () => {
  assert.equal(validateRequirementsExtract({ document_id: 'doc-1' }), null);
  assert.equal(validateRequirementsExtract({ document_id: 'doc-1', extractor_profile: 'normative-keyword/1' }), null);
  assert.equal(validateRequirementsExtract({ document_id: '' }), 'a document id is required');
  assert.match(
    validateRequirementsExtract({ document_id: 'doc-1', extractor_profile: 'other/9' }),
    /extractor profile/,
  );
});

test('the review-requirement validator requires a decision, rationale, evidence, and an etag', () => {
  const valid = {
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: 'supported by the source',
    evidence_ids: 'ev-1',
    etag: 'e1',
  };
  assert.equal(validateRequirementReview(valid), null);
  assert.equal(
    validateRequirementReview({ ...valid, candidate_id: '' }),
    'a candidate id is required',
  );
  assert.match(
    validateRequirementReview({ ...valid, decision: 'maybe' }),
    /decision/,
  );
  assert.equal(
    validateRequirementReview({ ...valid, rationale: '  ' }),
    'a rationale is required',
  );
  assert.equal(
    validateRequirementReview({ ...valid, evidence_ids: ' , ' }),
    'at least one evidence id is required',
  );
  assert.equal(
    validateRequirementReview({ ...valid, etag: '' }),
    'an expected etag is required',
  );
});

test('the requirements-list input builds a page sub-struct and omits empty statuses', () => {
  const input = requirementsListInput(null, 'doc-1');
  assert.equal(input.document_id, 'doc-1');
  assert.deepEqual(input.page, { limit: ASSET_PAGE_SIZE });
  assert.equal(input.statuses, undefined);
  const paged = requirementsListInput('cur-1', 'doc-1', ['candidate']);
  assert.equal(paged.page.cursor, 'cur-1');
  assert.deepEqual(paged.statuses, ['candidate']);
});

test('the extract-requirements input sends the fixed extractor profile and a page', () => {
  const input = requirementsExtractInput('doc-1');
  assert.equal(input.document_id, 'doc-1');
  assert.equal(input.extractor_profile, 'normative-keyword/1');
  assert.deepEqual(input.page, { limit: ASSET_PAGE_SIZE });
  assert.equal(input.section_refs, undefined);
  const sectioned = requirementsExtractInput('doc-1', ['s-1', 's-2']);
  assert.deepEqual(sectioned.section_refs, ['s-1', 's-2']);
  const defaultProfile = requirementsExtractInput('doc-1', [], '');
  assert.equal(defaultProfile.extractor_profile, 'normative-keyword/1');
});

test('the review-requirement input inlines the expected_etag and an idempotency key', () => {
  const prepared = requirementReviewInput({
    candidate_id: 'c-1',
    decision: 'approve',
    rationale: '  supported  ',
    evidence_ids: ' ev-1 , ev-2 ',
    etag: 'e1',
  });
  assert.equal(prepared.input.candidate_id, 'c-1');
  assert.equal(prepared.input.decision, 'approve');
  assert.equal(prepared.input.rationale, 'supported');
  assert.deepEqual(prepared.input.evidence_ids, ['ev-1', 'ev-2']);
  assert.equal(prepared.input.expected_etag, 'e1');
  assert.equal(
    prepared.idempotencyKey,
    idempotencyKey('document', 'review_requirement', 'c-1'),
  );
});

test('the requirements appliers fill the list and apply a review', () => {
  const state = {
    assets: {
      requirements: {
        items: [],
        cursor: null,
        selectedRequirementId: null,
        reviewReceipt: null,
      },
    },
  };
  const listed = applyRequirementsList(state, {
    items: [
      { id: 'c-1', text: 'must do X', normative_strength: 'must', confidence: 80, verification: 'unverified', status: 'candidate', revision: 'r1', etag: 'e1' },
      { id: 'c-2', text: 'should do Y', normative_strength: 'should', confidence: 60, verification: 'unverified', status: 'candidate', revision: 'r2', etag: 'e2' },
    ],
    next_cursor: 'cur-1',
  });
  assert.equal(listed.assets.requirements.items.length, 2);
  assert.equal(listed.assets.requirements.cursor, 'cur-1');
  assert.equal(listed.assets.requirements.selectedRequirementId, 'c-1');
  const cleared = applyRequirementsList(state, null);
  assert.deepEqual(cleared.assets.requirements.items, []);
  assert.equal(cleared.assets.requirements.cursor, null);

  const reviewed = applyRequirementReview(listed, {
    requirement: { id: 'c-1', text: 'must do X', normative_strength: 'must', confidence: 80, verification: 'verified', status: 'approved', revision: 'r1', etag: 'e2' },
    receipt: { resource_id: 'c-1', etag: 'e2', changed: true, events: [] },
  });
  assert.equal(reviewed.assets.requirements.items[0].status, 'approved');
  assert.equal(reviewed.assets.requirements.selectedRequirementId, 'c-1');
  assert.equal(reviewed.assets.requirements.reviewReceipt.etag, 'e2');
  const ignored = applyRequirementReview(listed, null);
  assert.equal(ignored.assets.requirements.reviewReceipt, null);
});

// ---- templates family ----

test('the template kinds are the four domain wire tokens', () => {
  assert.deepEqual(TEMPLATE_KINDS, ['working', 'episodic', 'semantic', 'procedural']);
});

test('canManageTemplates is gated by system:key_admin', () => {
  assert.ok(canManageTemplates(['system:key_admin']));
  assert.ok(!canManageTemplates(['memory:read']));
  assert.ok(!canManageTemplates([]));
});

test('the template-list validator requires an account id', () => {
  assert.equal(validateTemplateList({ account_id: 'acct-1' }), null);
  assert.equal(validateTemplateList({ account_id: '' }), 'an account id is required');
});

test('the template-get validator requires an account id and a kind', () => {
  assert.equal(validateTemplateGet({ account_id: 'acct-1', kind: 'working' }), null);
  assert.equal(validateTemplateGet({ account_id: '', kind: 'working' }), 'an account id is required');
  assert.equal(validateTemplateGet({ account_id: 'acct-1', kind: '' }), 'a template kind is required');
});

test('the template-delete validator requires an account id and a kind', () => {
  assert.equal(validateTemplateDelete({ account_id: 'acct-1', kind: 'working' }), null);
  assert.equal(validateTemplateDelete({ account_id: '', kind: 'working' }), 'an account id is required');
  assert.equal(validateTemplateDelete({ account_id: 'acct-1', kind: '' }), 'a template kind is required');
});

test('the template-publish validator requires id, kind, a 0-100 trust, and a non-negative ttl', () => {
  const valid = { account_id: 'acct-1', kind: 'working', default_trust: '50', ttl_hours: '', consolidate: '' };
  assert.equal(validateTemplatePublish(valid), null);
  assert.equal(validateTemplatePublish({ ...valid, account_id: '' }), 'an account id is required');
  assert.equal(validateTemplatePublish({ ...valid, kind: '' }), 'a template kind is required');
  assert.equal(validateTemplatePublish({ ...valid, default_trust: '101' }), 'a default trust of 0-100 is required');
  assert.equal(validateTemplatePublish({ ...valid, default_trust: '-1' }), 'a default trust of 0-100 is required');
  assert.equal(validateTemplatePublish({ ...valid, default_trust: '' }), 'a default trust of 0-100 is required');
  assert.equal(validateTemplatePublish({ ...valid, default_trust: 'abc' }), 'a default trust of 0-100 is required');
  assert.equal(validateTemplatePublish({ ...valid, ttl_hours: '24' }), null);
  assert.equal(validateTemplatePublish({ ...valid, ttl_hours: '-1' }), 'a ttl hours value of 0 or more is required');
  assert.equal(validateTemplatePublish({ ...valid, ttl_hours: 'abc' }), 'a ttl hours value of 0 or more is required');
});

test('the template-list input is the account id (a read: no idempotency key)', () => {
  assert.deepEqual(templateListInput('acct-1'), { account_id: 'acct-1' });
});

test('the template-get input is the account id and kind', () => {
  assert.deepEqual(templateGetInput('acct-1', 'working'), { account_id: 'acct-1', kind: 'working' });
});

test('the template-delete input sends the account id, kind, and an idempotency key', () => {
  const prepared = templateDeleteInput({ account_id: 'acct-1', kind: 'working' });
  assert.deepEqual(prepared.input, { account_id: 'acct-1', kind: 'working' });
  assert.equal(prepared.idempotencyKey, idempotencyKey('template', 'delete', 'working'));
});

test('the template-publish input builds the Template struct (ttl null when empty) and an idempotency key', () => {
  const prepared = templatePublishInput({ account_id: 'acct-1', kind: 'working', default_trust: '55', ttl_hours: '', consolidate: '' });
  assert.deepEqual(prepared.input.template, { default_trust: 55, ttl_hours: null, consolidate: false });
  assert.equal(prepared.input.account_id, 'acct-1');
  assert.equal(prepared.input.kind, 'working');
  assert.equal(prepared.idempotencyKey, idempotencyKey('template', 'publish', 'working'));
  const withTtl = templatePublishInput({ account_id: 'acct-1', kind: 'episodic', default_trust: '60', ttl_hours: '720', consolidate: 'true' });
  assert.deepEqual(withTtl.input.template, { default_trust: 60, ttl_hours: 720, consolidate: true });
});

test('the template appliers fill the list, apply a get, and apply a mutation', () => {
  const state = {
    assets: {
      templates: { items: [], selectedTemplateId: null, detail: null, receipt: null },
    },
  };
  const listed = applyTemplateList(state, {
    templates: [
      { kind: 'working', default: { default_trust: 50, ttl_hours: 24, consolidate: false }, effective: { default_trust: 50, ttl_hours: 24, consolidate: false }, source: 'default' },
      { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 70, ttl_hours: null, consolidate: true }, source: 'override' },
    ],
  });
  assert.equal(listed.assets.templates.items.length, 2);
  assert.equal(listed.assets.templates.selectedTemplateId, 'working');

  const cleared = applyTemplateList(state, null);
  assert.deepEqual(cleared.assets.templates.items, []);

  const fetched = applyTemplateGet(listed, { kind: 'semantic', default: { default_trust: 70, ttl_hours: null, consolidate: true }, effective: { default_trust: 75, ttl_hours: null, consolidate: true }, source: 'override' });
  assert.equal(fetched.assets.templates.detail.kind, 'semantic');
  assert.equal(fetched.assets.templates.selectedTemplateId, 'semantic');
  const ignoredGet = applyTemplateGet(listed, null);
  assert.equal(ignoredGet.assets.templates.detail, null);

  const published = applyTemplateMutation(listed, { account_id: 'acct-1', kind: 'working', source: 'override' });
  assert.equal(published.assets.templates.items[0].source, 'override');
  assert.equal(published.assets.templates.selectedTemplateId, 'working');
  assert.equal(published.assets.templates.receipt.source, 'override');

  const deleted = applyTemplateMutation(listed, { account_id: 'acct-1', kind: 'semantic', source: 'default' });
  assert.equal(deleted.assets.templates.items[1].source, 'default');
  assert.equal(deleted.assets.templates.receipt.kind, 'semantic');

  const ignored = applyTemplateMutation(listed, null);
  assert.equal(ignored.assets.templates.receipt, null);
});

// ---- snapshots (Track F) ----

test('the snapshots gate requires the system:snapshot scope', () => {
  assert.equal(canManageSnapshots(['system:snapshot']), true);
  assert.equal(canManageSnapshots(['system:read']), false);
  assert.equal(canManageSnapshots([]), false);
});

test('the snapshot honesty note is the single-source I-4 caveat', () => {
  assert.match(SNAPSHOT_HONESTY_NOTE, /append-only/);
  assert.match(SNAPSHOT_HONESTY_NOTE, /SNAPSHOT_RESTORE_INCOMPLETE/);
});

test('parseSnapshotChanges parses uri::content lines (empty content = tombstone) and flags a missing separator', () => {
  const ok = parseSnapshotChanges('a/memory/x::hello\nb/memory/y::\n');
  assert.deepEqual(ok.changes, [
    { uri: 'a/memory/x', content: 'hello' },
    { uri: 'b/memory/y', content: null },
  ]);
  assert.equal(ok.error, null);

  const bad = parseSnapshotChanges('no-separator-line');
  assert.match(bad.error, /change line/);
  assert.deepEqual(bad.changes, []);

  const badUri = parseSnapshotChanges('  ::content');
  assert.match(badUri.error, /non-empty uri/);

  const empty = parseSnapshotChanges('');
  assert.deepEqual(empty.changes, []);
  assert.equal(empty.error, null);
});

test('parseSnapshotCompact parses one revision id per line', () => {
  assert.deepEqual(parseSnapshotCompact('rev-a\nrev-b\n\n'), ['rev-a', 'rev-b']);
  assert.deepEqual(parseSnapshotCompact(''), []);
});

test('the snapshot-log validator requires a limit of 1-500 (or empty)', () => {
  assert.equal(validateSnapshotLog({ limit: '' }), null);
  assert.equal(validateSnapshotLog({ limit: '100' }), null);
  assert.equal(validateSnapshotLog({ limit: '0' }), 'a limit of 1-500 is required');
  assert.equal(validateSnapshotLog({ limit: '501' }), 'a limit of 1-500 is required');
  assert.equal(validateSnapshotLog({ limit: 'abc' }), 'a limit of 1-500 is required');
});

test('the snapshot-versions validator requires a uri and a limit of 1-500', () => {
  assert.equal(validateSnapshotVersions({ uri: 'a/x', limit: '' }), null);
  assert.equal(validateSnapshotVersions({ uri: '', limit: '' }), 'a uri is required');
  assert.equal(validateSnapshotVersions({ uri: 'a/x', limit: '0' }), 'a limit of 1-500 is required');
});

test('the snapshot-show validator requires a manifest id', () => {
  assert.equal(validateSnapshotShow({ snapshot_id: 'snap-1' }), null);
  assert.equal(validateSnapshotShow({ snapshot_id: '' }), 'a snapshot id is required');
});

test('the snapshot-diff validator requires both manifest ids', () => {
  assert.equal(validateSnapshotDiff({ base_manifest: 'a', target_manifest: 'b' }), null);
  assert.equal(validateSnapshotDiff({ base_manifest: '', target_manifest: 'b' }), 'a base manifest id is required');
  assert.equal(validateSnapshotDiff({ base_manifest: 'a', target_manifest: '' }), 'a target manifest id is required');
});

test('the snapshot-diff-paths validator requires ids, a non-negative offset, and a 1-500 limit', () => {
  assert.equal(validateSnapshotDiffPaths({ base_manifest: 'a', target_manifest: 'b', offset: '0', limit: '' }), null);
  assert.equal(validateSnapshotDiffPaths({ base_manifest: '', target_manifest: 'b', offset: '0', limit: '' }), 'a base manifest id is required');
  assert.equal(validateSnapshotDiffPaths({ base_manifest: 'a', target_manifest: '', offset: '0', limit: '' }), 'a target manifest id is required');
  assert.equal(validateSnapshotDiffPaths({ base_manifest: 'a', target_manifest: 'b', offset: '-1', limit: '' }), 'an offset of 0 or more is required');
  assert.equal(validateSnapshotDiffPaths({ base_manifest: 'a', target_manifest: 'b', offset: 'abc', limit: '' }), 'an offset of 0 or more is required');
  assert.equal(validateSnapshotDiffPaths({ base_manifest: 'a', target_manifest: 'b', offset: '0', limit: '0' }), 'a limit of 1-500 is required');
});

test('the snapshot-commit validator accepts an empty commit (pure capture) and flags a malformed change line', () => {
  assert.equal(validateSnapshotCommit({ changes: '', compact: '' }), null);
  const bad = validateSnapshotCommit({ changes: 'no-separator', compact: '' });
  assert.match(bad, /change line/);
});

test('the snapshot-restore validator requires a manifest id (the armed typed-id confirmation is enforced in the handler)', () => {
  assert.equal(validateSnapshotRestore({ snapshot_id: 'snap-1' }), null);
  assert.equal(validateSnapshotRestore({ snapshot_id: '' }), 'a snapshot id is required');
});

test('the snapshot-ignore-rules validator accepts get/set/clear and defaults an empty action to get', () => {
  assert.equal(validateSnapshotIgnoreRules({ action: 'get', patterns: '' }), null);
  assert.equal(validateSnapshotIgnoreRules({ action: 'set', patterns: 'a/*' }), null);
  assert.equal(validateSnapshotIgnoreRules({ action: 'clear', patterns: '' }), null);
  assert.equal(validateSnapshotIgnoreRules({ patterns: '' }), null);
  assert.equal(validateSnapshotIgnoreRules({ action: 'bogus', patterns: '' }), 'an action of get, set or clear is required');
});

test('the snapshot-log input is an optional limit (a read: no idempotency key)', () => {
  assert.deepEqual(snapshotLogInput({ limit: '' }), {});
  assert.deepEqual(snapshotLogInput({ limit: '100' }), { limit: 100 });
});

test('the snapshot-versions input is the uri and an optional limit (a read)', () => {
  assert.deepEqual(snapshotVersionsInput({ uri: 'a/x', limit: '' }), { uri: 'a/x' });
  assert.deepEqual(snapshotVersionsInput({ uri: 'a/x', limit: '25' }), { uri: 'a/x', limit: 25 });
});

test('the snapshot-show input is the manifest id and an optional uri (a read)', () => {
  assert.deepEqual(snapshotShowInput({ snapshot_id: 'snap-1' }), { snapshot_id: 'snap-1' });
  assert.deepEqual(snapshotShowInput({ snapshot_id: 'snap-1', uri: 'a/x' }), { snapshot_id: 'snap-1', uri: 'a/x' });
});

test('the snapshot-diff input is both manifest ids (a read)', () => {
  assert.deepEqual(snapshotDiffInput({ base_manifest: 'a', target_manifest: 'b' }), { base_manifest: 'a', target_manifest: 'b' });
});

test('the snapshot-diff-paths input is ids, an offset, and a limit (defaulting to 50) (a read)', () => {
  assert.deepEqual(snapshotDiffPathsInput({ base_manifest: 'a', target_manifest: 'b', offset: '5', limit: '' }), { base_manifest: 'a', target_manifest: 'b', offset: 5, limit: 50 });
  assert.deepEqual(snapshotDiffPathsInput({ base_manifest: 'a', target_manifest: 'b', offset: '', limit: '25' }), { base_manifest: 'a', target_manifest: 'b', offset: 0, limit: 25 });
});

test('the snapshot-commit input parses changes/compact and an idempotency key', () => {
  const prepared = snapshotCommitInput({ changes: 'a/x::hello\nb/y::', compact: 'rev-a' });
  assert.deepEqual(prepared.input, {
    changes: [
      { uri: 'a/x', content: 'hello' },
      { uri: 'b/y', content: null },
    ],
    compact: ['rev-a'],
  });
  assert.ok(prepared.idempotencyKey.startsWith('studio-admin-snapshot-commit-'));
});

test('the snapshot-restore input is the manifest id and an idempotency key', () => {
  const prepared = snapshotRestoreInput({ snapshot_id: 'snap-1' });
  assert.deepEqual(prepared.input, { snapshot_id: 'snap-1' });
  assert.equal(prepared.idempotencyKey, idempotencyKey('snapshot', 'restore', 'snap-1'));
});

test('the snapshot-ignore-rules input builds the action and patterns and an idempotency key', () => {
  const get = snapshotIgnoreRulesInput({ action: 'get', patterns: '' });
  assert.deepEqual(get.input, { action: 'get', patterns: [] });
  const set = snapshotIgnoreRulesInput({ action: 'set', patterns: 'a/*\nb/*' });
  assert.deepEqual(set.input, { action: 'set', patterns: ['a/*', 'b/*'] });
  assert.ok(set.idempotencyKey.startsWith('studio-admin-snapshot-ignore_rules-'));
});

test('the snapshot appliers fill the chain, versions, show, diff, and diff-paths', () => {
  const state = {
    assets: {
      snapshots: {
        chain: [], chainTotal: 0, chainHasMore: false,
        versions: [], versionsUri: null, versionsTotal: 0, versionsHasMore: false,
        show: null, diff: null, diffPaths: null,
        commit: null, restore: null, ignoreRules: null,
      },
    },
  };

  const chained = applySnapshotLog(state, {
    entries: [
      { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
      { id: 'snap-1', created_at: 't1', parent_id: null, entity_count: 5, ignore_rules_version: 0, restored_from: null },
    ],
    total: 2,
    has_more: false,
  });
  assert.equal(chained.assets.snapshots.chain.length, 2);
  assert.equal(chained.assets.snapshots.chainTotal, 2);
  const clearedChain = applySnapshotLog(state, null);
  assert.deepEqual(clearedChain.assets.snapshots.chain, []);

  const vers = applySnapshotVersions(state, { uri: 'a/x', entries: [{ manifest_id: 'snap-2', created_at: 't2', revision_id: 'rev-2', present: true }], total: 1, has_more: true }, 'a/x');
  assert.equal(vers.assets.snapshots.versions.length, 1);
  assert.equal(vers.assets.snapshots.versionsUri, 'a/x');
  assert.equal(vers.assets.snapshots.versionsHasMore, true);

  const shown = applySnapshotShow(chained, {
    manifest: { id: 'snap-2', created_at: 't2', parent_id: 'snap-1', entity_count: 10, ignore_rules_version: 1, restored_from: null },
    uri_status: { uri: 'a/x', in_manifest: true, pinned_revision: 'rev-2', pinned_present: true, current_live: true, current_revision: 'rev-2' },
  });
  assert.equal(shown.assets.snapshots.show.manifest.id, 'snap-2');
  assert.equal(applySnapshotShow(state, null).assets.snapshots.show, null);

  const diffed = applySnapshotDiff(state, { added: ['a/new'], changed: ['a/changed'], removed: ['a/gone'] });
  assert.equal(diffed.assets.snapshots.diff.added.length, 1);
  assert.equal(diffed.assets.snapshots.diff.changed.length, 1);
  assert.equal(applySnapshotDiff(state, null).assets.snapshots.diff, null);

  const paged = applySnapshotDiffPaths(state, { entries: [{ uri: 'a/changed', kind: 'changed' }], offset: 0, limit: 50, total: 1, has_more: false });
  assert.equal(paged.assets.snapshots.diffPaths.total, 1);
  assert.equal(applySnapshotDiffPaths(state, null).assets.snapshots.diffPaths, null);
});

test('the snapshot appliers apply a commit, a restore, and the ignore rules', () => {
  const state = {
    assets: {
      snapshots: {
        chain: [], chainTotal: 0, chainHasMore: false,
        versions: [], versionsUri: null, versionsTotal: 0, versionsHasMore: false,
        show: null, diff: null, diffPaths: null,
        commit: null, restore: null, ignoreRules: null,
      },
    },
  };
  const committed = applySnapshotCommit(state, {
    manifest: { id: 'snap-3', created_at: 't3', parent_id: 'snap-2', entity_count: 12, ignore_rules_version: 1, restored_from: null },
    created: true,
    applied: 2,
  });
  assert.equal(committed.assets.snapshots.commit.created, true);
  assert.equal(committed.assets.snapshots.commit.applied, 2);
  assert.equal(committed.assets.snapshots.commit.manifest.id, 'snap-3');
  assert.equal(applySnapshotCommit(state, null).assets.snapshots.commit, null);

  const restored = applySnapshotRestore(state, {
    outcome: {
      rolled_back: ['rev-3'],
      reapplied: ['rev-2'],
      tombstoned: ['a/gone'],
      manifest: { id: 'snap-1' },
      no_op: false,
    },
  });
  assert.equal(restored.assets.snapshots.restore.outcome.rolled_back.length, 1);
  assert.equal(restored.assets.snapshots.restore.outcome.no_op, false);
  assert.equal(applySnapshotRestore(state, null).assets.snapshots.restore, null);

  const ignored = applySnapshotIgnoreRules(state, { patterns: ['a/*'], version: 2, bumped: true });
  assert.equal(ignored.assets.snapshots.ignoreRules.version, 2);
  assert.equal(ignored.assets.snapshots.ignoreRules.bumped, true);
  assert.deepEqual(ignored.assets.snapshots.ignoreRules.patterns, ['a/*']);
  assert.equal(applySnapshotIgnoreRules(state, null).assets.snapshots.ignoreRules, null);
});

// Studio fix #2: the generic-invoke and chat paths must carry an idempotency
// key — the registry's `Idempotency::Required` ops (e.g. `memory.chat`,
// `memory.store_episode`) refuse a keyless call, and a key on a
// `not_required` op is ignored by the gateway. The key's (identity, payload)
// shape is what makes a retried call dedupe (never double-apply) while a
// changed payload stays a different key (never IDEMPOTENCY_CONFLICT).
test('the generic invoke key is stable per (operation, payload) and unique across them', () => {
  const input = { repository_id: 'default', revision: '@cwd' };
  assert.equal(genericInvokeKey('code.list_file_tree', input), genericInvokeKey('code.list_file_tree', input));
  assert.notEqual(genericInvokeKey('code.list_file_tree', input), genericInvokeKey('code.find_symbols', input));
  assert.notEqual(genericInvokeKey('code.list_file_tree', input), genericInvokeKey('code.list_file_tree', { repository_id: 'other', revision: '@cwd' }));
  // The key is over the serialized payload identity: a retried call carries
  // the same object (same key — dedupe); key order is part of that identity,
  // so a re-ordered object is a new key rather than a false dedupe.
  assert.match(genericInvokeKey('code.list_file_tree', input), /^studio-admin-code\.list_file_tree-invoke-/);
  // A missing payload is the empty object — the key exists and is stable.
  assert.equal(genericInvokeKey('memory.stats', null), genericInvokeKey('memory.stats', undefined));
});

test('the chat turn key dedupes a retried turn and separates different turns', () => {
  assert.equal(chatTurnKey('s-1', 'hello'), chatTurnKey('s-1', 'hello'));
  assert.notEqual(chatTurnKey('s-1', 'hello'), chatTurnKey('s-1', 'world'));
  assert.notEqual(chatTurnKey('s-1', 'hello'), chatTurnKey('s-2', 'hello'));
  assert.equal(chatTurnKey(null, 'hello'), chatTurnKey(undefined, 'hello'));
  assert.match(chatTurnKey('s-1', 'hello'), /^studio-admin-memory-chat-/);
});

test('the episode input carries key facts and filters blanks', () => {
  const carried = memoryEpisodeInput({
    sessionId: 's-1',
    agentId: 'web-studio',
    episodeType: 'conversation_turn',
    summary: 'a tree write',
    keyFacts: ['  the plan is set  ', '', '   ', 'next: verify'],
    outcome: 'success',
  });
  // The returned `input` is the envelope wrapper; the episode struct is its
  // `input` field.
  assert.deepEqual(carried.input.input.key_facts, ['the plan is set', 'next: verify']);
  assert.ok(carried.idempotencyKey);

  // Negative: no keyFacts field — the wire field is present and empty, never
  // undefined (the wire's `key_facts` is a required string array).
  const absent = memoryEpisodeInput({
    sessionId: 's-1',
    agentId: 'web-studio',
    episodeType: 'conversation_turn',
    summary: 'no facts',
  });
  assert.deepEqual(absent.input.input.key_facts, []);
});
