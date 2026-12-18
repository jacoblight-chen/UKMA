// S12-A domain views: documents, skills, jobs and the `ukma://` namespace
// console. Pure state transitions, testable without a browser.
import assert from 'node:assert/strict';
import test from 'node:test';

import { createState } from '../src/state.js';
import {
  applyDocuments,
  applyJobs,
  applyJobRun,
  applyNamespaceGrep,
  applyNamespaceLs,
  applyNamespaceTree,
  applyNamespaceWrite,
  applySkills,
  JOB_KINDS,
  namespaceRefFromUri,
  namespaceUri,
  selectDocument,
  selectJob,
  selectSkill,
  validateGrepPattern,
  validateJobRun,
  validateNamespaceResourceUri,
  validateNamespaceUri,
} from '../src/domains.js';

const state = () => createState({ scopes: [] });

// -- documents ---------------------------------------------------------------

test('apply_documents_keeps_the_rows_and_clears_the_error', () => {
  const next = applyDocuments(state(), {
    items: [
      {
        document_id: 'doc-1',
        source_uri: 'https://example.com/whitepaper.pdf',
        media_type: 'application/pdf',
        block_count: 42,
        revision: 'r1',
        stale: false,
      },
    ],
  });
  assert.equal(next.documents.length, 1);
  assert.equal(next.documents[0].document_id, 'doc-1');
  assert.equal(next.error, null);
});

test('apply_documents_on_a_broken_page_yields_no_rows', () => {
  const next = applyDocuments(state(), { items: 'nope' });
  assert.deepEqual(next.documents, []);
  const empty = applyDocuments(state(), null);
  assert.deepEqual(empty.documents, []);
});

test('select_document_replaces_the_open_view', () => {
  let next = selectDocument(state(), { document_id: 'doc-1', blocks: { items: [] } });
  assert.equal(next.selectedDocument.document_id, 'doc-1');
  next = selectDocument(next, null);
  assert.equal(next.selectedDocument, null);
});

// -- skills ------------------------------------------------------------------

test('apply_skills_keeps_the_rows', () => {
  const next = applySkills(state(), {
    items: [
      {
        name: 'rotate-keys',
        version: 3,
        description: 'rotate deploy keys',
        uri: 'ukma://acme/prod/skills/rotate-keys/SKILL.md',
      },
    ],
  });
  assert.equal(next.skills.length, 1);
  assert.equal(next.skills[0].name, 'rotate-keys');
});

test('select_skill_replaces_the_open_view', () => {
  const next = selectSkill(state(), { name: 'rotate-keys', body: '# body' });
  assert.equal(next.selectedSkill.name, 'rotate-keys');
});

// -- jobs --------------------------------------------------------------------

test('apply_jobs_keeps_the_rows', () => {
  const next = applyJobs(state(), {
    jobs: [
      { job_id: 'job-1', kind: 'index', stage: 'running', diagnostics: [] },
      { job_id: 'job-2', kind: 'fold', stage: 'succeeded', diagnostics: [] },
    ],
    total: 2,
  });
  assert.equal(next.jobs.length, 2);
  assert.equal(next.jobs[0].job_id, 'job-1');
});

test('select_job_replaces_the_open_view', () => {
  const next = selectJob(state(), { job_id: 'job-1', stage: 'running' });
  assert.equal(next.selectedJob.job_id, 'job-1');
  assert.equal(selectJob(next, null).selectedJob, null);
});

// -- namespace ---------------------------------------------------------------

test('namespace_uri_builds_the_callers_own_address', () => {
  assert.equal(namespaceUri('acme', 'prod'), 'ukma://acme/prod');
  assert.equal(
    namespaceUri('acme', 'prod', ['memory', 'episodic']),
    'ukma://acme/prod/memory/episodic',
  );
});

test('namespace_uri_strips_segments_the_grammar_rejects', () => {
  assert.equal(namespaceUri('ac me', 'pr/od'), 'ukma://acme/prod');
});

test('validate_namespace_uri_rejects_foreign_grammars', () => {
  assert.equal(validateNamespaceUri(''), 'a namespace URI must start with ukma://');
  assert.equal(
    validateNamespaceUri('https://acme/prod'),
    'a namespace URI must start with ukma://',
  );
  assert.equal(validateNamespaceUri('ukma://acme'), 'a namespace URI needs a project after the tenant');
  assert.equal(validateNamespaceUri('ukma://acme/prod'), null);
  assert.equal(validateNamespaceUri('ukma://acme/prod/memory'), null);
});

test('validate_grep_pattern_requires_text', () => {
  assert.equal(validateGrepPattern('  '), 'a grep pattern is required');
  assert.equal(validateGrepPattern('deploy key'), null);
});

test('apply_namespace_ls_records_the_children', () => {
  const next = applyNamespaceLs(state(), {
    uri: 'ukma://acme/prod',
    children: [
      { uri: 'ukma://acme/prod/memory', name: 'memory', kind: 'domain' },
      { uri: 'ukma://acme/prod/session', name: 'session', kind: 'domain' },
    ],
  });
  assert.equal(next.namespace.children.length, 2);
  assert.equal(next.namespace.lastOp, 'ls ukma://acme/prod');
  assert.deepEqual(next.namespace.treeEntries, []);
  assert.deepEqual(next.namespace.matches, []);
});

test('apply_namespace_tree_records_the_entries', () => {
  const next = applyNamespaceTree(state(), {
    uri: 'ukma://acme/prod',
    entries: [{ uri: 'ukma://acme/prod/memory', kind: 'node', depth: 1 }],
  });
  assert.equal(next.namespace.treeEntries.length, 1);
  assert.deepEqual(next.namespace.children, []);
});

test('apply_namespace_grep_records_the_matches', () => {
  const next = applyNamespaceGrep(state(), {
    uri: 'ukma://acme/prod/memory',
    matches: [{ uri: 'ukma://acme/prod/memory/episodic/mem-1', text: 'deploy key' }],
  });
  assert.equal(next.namespace.matches.length, 1);
  assert.deepEqual(next.namespace.treeEntries, []);
});

// -- T3.4: namespace write helpers --------------------------------------------

test('namespace_ref_from_uri_builds_path_domain_and_entity', () => {
  const ref = namespaceRefFromUri('ukma://acme/prod/memory/entity-1');
  assert.equal(ref.path, 'ukma://acme/prod/memory/entity-1');
  assert.equal(ref.domain, 'memory');
  assert.equal(ref.entity_id, 'entity-1');
});

test('namespace_ref_from_uri_joins_nested_entities', () => {
  const ref = namespaceRefFromUri('ukma://acme/prod/document/whitepaper/v2');
  assert.equal(ref.domain, 'document');
  assert.equal(ref.entity_id, 'whitepaper/v2');
});

test('namespace_ref_from_uri_is_empty_for_a_bare_uri', () => {
  const ref = namespaceRefFromUri('ukma://acme/prod');
  assert.equal(ref.domain, '');
  assert.equal(ref.entity_id, '');
});

test('validate_namespace_resource_uri_rejects_a_bare_uri', () => {
  assert.match(validateNamespaceResourceUri('ukma://acme/prod'), /domain and an entity/);
});

test('validate_namespace_resource_uri_rejects_a_non_ukma_uri', () => {
  assert.match(validateNamespaceResourceUri('https://acme/prod/memory/e1'), /must start with ukma/);
});

test('validate_namespace_resource_uri_accepts_a_full_resource_uri', () => {
  assert.equal(validateNamespaceResourceUri('ukma://acme/prod/memory/entity-1'), null);
});

test('apply_namespace_write_records_the_receipt_and_last_op', () => {
  const next = applyNamespaceWrite(state(), { data: { uri: 'ukma://acme/prod/memory/entity-1', etag: 'e2' } }, 'write');
  assert.equal(next.namespace.lastOp, 'write ukma://acme/prod/memory/entity-1');
  assert.equal(next.namespace.lastWrite.op, 'write');
  assert.equal(next.namespace.lastWrite.data.etag, 'e2');
});

test('apply_namespace_write_handles_an_empty_receipt', () => {
  const next = applyNamespaceWrite(state(), {}, 'remove');
  assert.equal(next.namespace.lastWrite.op, 'remove');
  assert.deepEqual(next.namespace.lastWrite.data, {});
});

// -- jobs --------------------------------------------------------------------

test('job_kinds_lists_the_ten_maintenance_kinds_with_no_duplicates', () => {
  assert.equal(JOB_KINDS.length, 10);
  assert.equal(new Set(JOB_KINDS).size, 10);
});

test('validate_job_run_accepts_a_known_kind', () => {
  assert.equal(validateJobRun({ kind: 'consolidation' }), null);
});

test('validate_job_run_rejects_an_empty_kind', () => {
  const message = validateJobRun({ kind: '   ' });
  assert.equal(message, 'a job kind is required');
});

test('validate_job_run_rejects_an_unknown_kind', () => {
  const message = validateJobRun({ kind: 'not_a_kind' });
  assert.equal(message, 'pick one of the available job kinds');
});

test('apply_job_run_stores_the_receipt_and_clears_the_error', () => {
  const next = applyJobRun(state(), {
    data: { job_id: 'job-9', kind: 'ttl_sweep', status: 'succeeded', summary: 'swept 3', touched: 3, checkpoint: 12 },
  });
  assert.equal(next.jobRunResult.job_id, 'job-9');
  assert.equal(next.jobRunResult.kind, 'ttl_sweep');
  assert.equal(next.error, null);
});

test('apply_job_run_handles_an_empty_receipt', () => {
  const next = applyJobRun(state(), {});
  assert.deepEqual(next.jobRunResult, {});
});
