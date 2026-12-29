// S12-A domain rendering: the new views appear, hostile values stay escaped
// (MC-UI-06), and a view is offered only to a scope that can back it
// (MC-UI-05).
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderStudio } from '../src/render.js';
import { createState } from '../src/state.js';

const WHO = {
  tenantId: 'acme',
  projectId: 'prod',
  principalId: 'sam',
  scopes: ['memory:read', 'system:read', 'document:read', 'system:key_admin'],
};

const options = (state) => ({ who: WHO, health: null });

// Each domain console renders on its own page; the function menu names
// every domain page the scope can back.
test('the_studio_page_renders_every_domain_console_on_its_page', () => {
  const base = {
    ...createState({ scopes: WHO.scopes }),
    documents: [
      {
        document_id: 'doc-1',
        source_uri: 'https://example.com/whitepaper.pdf',
        media_type: 'application/pdf',
        block_count: 42,
        revision: 'r1',
      },
    ],
    skills: [
      {
        name: 'rotate-keys',
        version: 3,
        description: 'rotate deploy keys',
        uri: 'ukma://acme/prod/skills/rotate-keys/SKILL.md',
      },
    ],
    jobs: [
      {
        job_id: 'job-1',
        kind: 'index',
        stage: 'running',
        diagnostics: ['building vectors'],
      },
    ],
    namespace: {
      children: [{ uri: 'ukma://acme/prod/memory', name: 'memory', kind: 'domain' }],
      treeEntries: [],
      matches: [],
      lastOp: 'ls ukma://acme/prod',
    },
    admin: {
      accounts: [
        {
          account_id: 'acct-1',
          tenant_id: 'acme',
          name: 'Platform',
          created_at: '2026-05-01T00:00:00Z',
        },
      ],
      users: [],
      selectedAccountId: null,
    },
  };
  const opts = () => ({ who: WHO, health: null });

  const documents = renderStudio({ ...base, view: 'documents' }, opts());
  assert.ok(documents.includes('whitepaper.pdf'));
  assert.ok(documents.includes('42 blocks'));

  const skills = renderStudio({ ...base, view: 'skills' }, opts());
  assert.ok(skills.includes('rotate deploy keys'));

  const jobs = renderStudio({ ...base, view: 'jobs' }, opts());
  assert.ok(jobs.includes('job-1'));

  const namespace = renderStudio({ ...base, view: 'namespace' }, opts());
  assert.ok(namespace.includes('ukma://acme/prod/memory'));

  const identity = renderStudio({ ...base, view: 'identity' }, opts());
  assert.ok(identity.includes('Platform'));

  const callerScope = renderStudio({ ...base, view: 'namespace' }, opts());
  assert.ok(callerScope.includes('ukma://acme/prod'), 'the console defaults to the caller scope');

  const page = renderStudio(base, opts());
  assert.ok(page.includes('Documents'), 'the document page is in the menu');
  assert.ok(page.includes('Skills'), 'the skill page is in the menu');
  assert.ok(page.includes('Jobs'), 'the jobs page is in the menu');
  assert.ok(page.includes('Namespace'), 'the namespace page is in the menu');
  assert.ok(page.includes('Identity'), 'the identity page is in the menu');
});

// MC-UI-06: every value passes through escapeHtml.
test('hostile_domain_values_stay_escaped', () => {
  const state = {
    ...createState({ scopes: WHO.scopes }),
    documents: [
      {
        document_id: 'doc-<script>alert(1)</script>',
        source_uri: 'https://example.com/<img onerror=alert(1)>',
        media_type: 'text/html',
        block_count: 1,
        revision: 'r1',
      },
    ],
    selectedDocument: {
      document_id: 'doc-1',
      completeness: 'full',
      etag: 'etag-1',
      blocks: {
        items: [
          {
            kind: 'paragraph',
            text: '<script>document.write("x")</script>',
          },
        ],
      },
    },
    skills: [
      {
        name: 'on<script>',
        version: 1,
        description: '<b>bold</b>',
        uri: 'ukma://acme/prod/skills/x/SKILL.md',
      },
    ],
    selectedSkill: {
      name: 'x',
      version: 1,
      digest: 'd',
      requires: ['<script>'],
      body: '<script>body</script>',
    },
  };
  const documents = renderStudio({ ...state, view: 'documents' }, options(state));
  assert.ok(!documents.includes('<script>'), 'no raw script tag');
  assert.ok(!documents.includes('<img onerror'), 'no raw image tag');
  assert.ok(documents.includes('&lt;script&gt;'), 'the hostile value is escaped');

  const skills = renderStudio({ ...state, view: 'skills' }, options(state));
  assert.ok(!skills.includes('<script>'), 'no raw script tag');
  assert.ok(!skills.includes('<b>bold</b>'), 'no raw markup in a description');
  assert.ok(skills.includes('&lt;script&gt;'), 'the hostile value is escaped');
});

// MC-UI-05: a view is offered only to a scope that can back it.
test('a_principal_without_document_read_sees_the_honest_notice', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    view: 'documents',
    documents: [],
  };
  const html = renderStudio(state, {
    who: { ...WHO, scopes: state.scopes },
    health: null,
  });
  assert.ok(html.includes('document:read'));
  assert.ok(html.includes('not offered') || html.includes('nothing is shown'));
});

test('a_principal_without_system_read_sees_the_honest_notice_for_jobs_and_namespace', () => {
  const state = { ...createState({ scopes: ['memory:read'] }), view: 'jobs' };
  const html = renderStudio(state, {
    who: { ...WHO, scopes: state.scopes },
    health: null,
  });
  assert.ok(html.includes('You do not have <code>system:read</code>'));
});

test('the_identity_console_is_offered_only_to_key_admin', () => {
  const plain = renderStudio({ ...createState({ scopes: ['memory:read'] }), view: 'identity' }, {
    who: { ...WHO, scopes: ['memory:read'] },
    health: null,
  });
  assert.ok(plain.includes('the identity console is not offered'));

  const admin = renderStudio({ ...createState({ scopes: ['system:key_admin'] }), view: 'identity' }, {
    who: { ...WHO, scopes: ['system:key_admin'] },
    health: null,
  });
  assert.ok(admin.includes('No accounts.'), 'the console is offered');
  assert.ok(!admin.includes('is not offered'));
});

// The selected job shows its diagnostics.
test('the_selected_job_shows_its_diagnostics', () => {
  const state = {
    ...createState({ scopes: WHO.scopes }),
    view: 'jobs',
    jobs: [
      {
        job_id: 'job-1',
        kind: 'index',
        stage: 'running',
        diagnostics: ['building vectors', 'embedding 3/50'],
      },
    ],
    selectedJob: {
      job_id: 'job-1',
      kind: 'index',
      stage: 'running',
      diagnostics: ['building vectors', 'embedding 3/50'],
    },
  };
  const html = renderStudio(state, options(state));
  assert.ok(html.includes('building vectors'));
  assert.ok(html.includes('embedding 3/50'));
});

// The namespace console renders each result shape.
test('the_namespace_console_renders_ls_tree_and_grep_results', () => {
  const state = {
    ...createState({ scopes: WHO.scopes }),
    view: 'namespace',
    namespace: {
      children: [
        { uri: 'ukma://acme/prod/memory', name: 'memory', kind: 'domain' },
      ],
      treeEntries: [
        { uri: 'ukma://acme/prod/memory', kind: 'node', depth: 1 },
        { uri: 'ukma://acme/prod/memory/episodic', kind: 'node', depth: 2 },
      ],
      matches: [
        {
          uri: 'ukma://acme/prod/memory/episodic/mem-1',
          text: 'deploy key rotates on fridays',
        },
      ],
      lastOp: 'grep ukma://acme/prod/memory',
    },
  };
  const html = renderStudio(state, options(state));
  assert.ok(html.includes('grep ukma://acme/prod/memory'));
  assert.ok(html.includes('deploy key rotates on fridays'));
  assert.ok(html.includes('ukma://acme/prod/memory/episodic'));
});

// T3.4: the seven write forms are offered only to a principal that can manage
// namespace writes (namespace:write ∧ namespace:read).
test('the_namespace_write_forms_are_gated_by_namespace_write', () => {
  const writer = renderStudio(
    { ...createState({ scopes: ['namespace:read', 'namespace:write'] }), view: 'namespace' },
    {
      who: { ...WHO, scopes: ['namespace:read', 'namespace:write'] },
      health: null,
    },
  );
  assert.ok(writer.includes('data-form="ns-write"'));
  assert.ok(writer.includes('data-form="ns-remove"'));
  assert.ok(writer.includes('data-form="ns-mkdir"'));
  assert.ok(writer.includes('namespace:write ∧ namespace:read'));

  const reader = renderStudio({ ...createState({ scopes: ['namespace:read'] }), view: 'namespace' }, {
    who: { ...WHO, scopes: ['namespace:read'] },
    health: null,
  });
  assert.ok(!reader.includes('data-form="ns-write"'));
  assert.ok(reader.includes('so the write forms are hidden'));
});

// -- the workbench consoles (S12-A) -------------------------------------------

test('the_monitoring_console_shows_the_storage_and_the_metrics', () => {
  const state = {
    ...createState({ scopes: WHO.scopes }),
    view: 'monitoring',
    storage: {
      profile: 'sqlite',
      durable: true,
      encryption: 'none',
      adapters: ['memory', 'artifact'],
      warnings: ['artifact store not wired'],
    },
    metrics: {
      totalSuccess: 12,
      totalFailure: 2,
      classes: [{ class: 'read', success: 10, failure: 0 }],
      durations: [],
    },
  };
  const html = renderStudio(state, options(state));
  assert.ok(html.includes('Monitoring'));
  assert.ok(html.includes('sqlite'));
  assert.ok(html.includes('artifact store not wired'));
  assert.ok(html.includes('12 success'));
  assert.ok(html.includes('2 failure'));
});

test('a_principal_without_system_read_sees_the_honest_notice_for_monitoring', () => {
  const state = { ...createState({ scopes: ['memory:read'] }), view: 'monitoring' };
  const html = renderStudio(state, {
    who: { ...WHO, scopes: state.scopes },
    health: null,
  });
  assert.ok(html.includes('You do not have <code>system:read</code>'));
});

test('the_logs_console_renders_the_rows_and_the_gating', () => {
  const state = {
    ...createState({ scopes: ['gateway:read'] }),
    view: 'logs',
    logs: {
      rows: [
        {
          at: '2026-12-08T10:00:00Z',
          key_id: 'key-1',
          outcome: 'ok',
          model: 'gpt',
          latency_ms: 12,
          captured: true,
          body: 'redacted',
        },
      ],
      total: 1,
      limit: 50,
      offset: 0,
      lastQuery: null,
    },
  };
  const html = renderStudio(state, {
    who: { ...WHO, scopes: state.scopes },
    health: null,
  });
  assert.ok(html.includes('Request logs'));
  assert.ok(html.includes('key-1'));
  assert.ok(html.includes('12ms'));

  const plain = renderStudio({ ...createState({ scopes: ['memory:read'] }), view: 'logs' }, {
    who: { ...WHO, scopes: ['memory:read'] },
    health: null,
  });
  assert.ok(plain.includes('You do not have <code>gateway:read</code>'));
});

test('the_watches_console_gates_the_form_on_document_index', () => {
  const readonly = renderStudio(
    {
      ...createState({ scopes: ['document:read'] }),
      view: 'watches',
      watches: [
        {
          watch_id: 'watch-1',
          url: 'https://example.com/x',
          schedule_seconds: 3600,
          stale: false,
        },
      ],
    },
    { who: { ...WHO, scopes: ['document:read'] }, health: null },
  );
  assert.ok(readonly.includes('https://example.com/x'));
  assert.ok(!readonly.includes('data-action="unwatch"'), 'no unwatch without document:index');

  const manager = renderStudio(
    {
      ...createState({ scopes: ['document:read', 'document:index'] }),
      view: 'watches',
      watches: [
        {
          watch_id: 'watch-1',
          url: 'https://example.com/x',
          schedule_seconds: 3600,
          stale: true,
        },
      ],
    },
    { who: { ...WHO, scopes: ['document:read', 'document:index'] }, health: null },
  );
  assert.ok(manager.includes('data-action="unwatch"'));
  assert.ok(manager.includes('stale'));
});

test('the_compile_console_renders_the_artifact_and_escapes_it', () => {
  const state = {
    ...createState({ scopes: WHO.scopes }),
    view: 'compile',
    compile: {
      kind: 'wiki',
      uri: 'ukma://acme/prod/compile/wiki/0123456789abcdef',
      title: 'The <script>wiki</script>',
      markdown: '# heading\n<script>alert(1)</script>',
      sections: [],
    },
  };
  const html = renderStudio(state, options(state));
  assert.ok(html.includes('The &lt;script&gt;wiki&lt;/script&gt;'), 'the title is escaped');
  assert.ok(!html.includes('<script>alert(1)</script>'), 'no raw script in the body');
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
});

test('the_acl_console_is_offered_only_to_key_admin_and_tracks_its_grants', () => {
  const plain = renderStudio({ ...createState({ scopes: ['system:read'] }), view: 'acl' }, {
    who: { ...WHO, scopes: ['system:read'] },
    health: null,
  });
  assert.ok(plain.includes('the ACL console is not offered'));

  const admin = {
    ...createState({ scopes: ['system:key_admin'] }),
    view: 'acl',
    acl: {
      groups: [{ group_id: 'g-1', name: 'ops', member_count: 1 }],
      members: ['u-1'],
      selectedGroupId: 'g-1',
      grants: [
        { grantId: 'grant-1', prefix: 'ukma://acme/prod/', group: null, actions: ['read'], revoked: false },
      ],
    },
  };
  const html = renderStudio(admin, { who: { ...WHO, scopes: ['system:key_admin'] }, health: null });
  assert.ok(html.includes('ops'));
  assert.ok(html.includes('u-1'));
  assert.ok(html.includes('grant-1'));
  assert.ok(html.includes('ukma://acme/prod/'));
  assert.ok(!html.includes('the ACL console is not offered'));
});

test('the_identity_console_offers_the_mutations_to_key_admin_only', () => {
  const plain = renderStudio({ ...createState({ scopes: ['memory:read'] }), view: 'identity' }, {
    who: { ...WHO, scopes: ['memory:read'] },
    health: null,
  });
  assert.ok(plain.includes('the identity console is not offered'));
  assert.ok(!plain.includes('data-form="key-issue"'));

  const admin = {
    ...createState({ scopes: ['system:key_admin'] }),
    view: 'identity',
    admin: {
      accounts: [
        { account_id: 'acct-1', tenant_id: 'acme', name: 'Platform', created_at: 't1' },
      ],
      users: [{ user_id: 'u-1', account_id: 'acct-1', name: 'Sam', role: 'user' }],
      selectedAccountId: 'acct-1',
    },
    issuedKey: { key_id: 'key-1', api_key: 'ukma_sk_secret' },
    lastAction: { op: 'system.key_issue', message: 'key key-1 issued' },
  };
  const html = renderStudio(admin, { who: { ...WHO, scopes: ['system:key_admin'] }, health: null });
  assert.ok(html.includes('data-form="key-issue"'));
  assert.ok(html.includes('data-form="key-revoke"'));
  assert.ok(html.includes('data-form="user-create"'));
  assert.ok(html.includes('ukma_sk_secret'), 'the one-time key is shown');
  assert.ok(html.includes('key-1 issued'), 'the audit line is shown');
});

// -- the jobs console (S12-A) -------------------------------------------------

test('the_jobs_console_gates_run_and_cancel_on_system_manage', () => {
  const withJob = {
    ...createState({ scopes: ['system:read', 'system:manage'] }),
    view: 'jobs',
    jobs: [
      { job_id: 'job-1', kind: 'ttl_sweep', stage: 'succeeded', canonical_committed: true },
    ],
    selectedJob: { job_id: 'job-1', kind: 'ttl_sweep', stage: 'succeeded', canonical_committed: true },
  };
  const html = renderStudio(withJob, {
    who: { ...WHO, scopes: ['system:read', 'system:manage'] },
    health: null,
  });
  assert.ok(html.includes('data-form="job-run"'), 'the run form is offered');
  assert.ok(html.includes('data-form="job-cancel"'), 'the cancel form is offered for the selected job');

  const readOnly = {
    ...createState({ scopes: ['system:read'] }),
    view: 'jobs',
    jobs: [
      { job_id: 'job-1', kind: 'ttl_sweep', stage: 'succeeded', canonical_committed: true },
    ],
    selectedJob: { job_id: 'job-1', kind: 'ttl_sweep', stage: 'succeeded', canonical_committed: true },
  };
  const plain = renderStudio(readOnly, {
    who: { ...WHO, scopes: ['system:read'] },
    health: null,
  });
  assert.ok(!plain.includes('data-form="job-run"'), 'read-only: the run form is hidden');
  assert.ok(!plain.includes('data-form="job-cancel"'), 'read-only: the cancel form is hidden');
});

// The traceability consoles prefill the caller's own scope into their scope
// templates: the server refuses a `requirement_scope` / `scope` that is not
// the caller's context scope, so a placeholder `default/default` template
// could only ever be refused.
test('the_traceability_console_prefills_the_caller_scope_into_its_templates', () => {
  const scopes = [...WHO.scopes, 'trace:read'];
  const base = { ...createState({ scopes }) };
  const opts = () => ({ who: { ...WHO, scopes }, health: null });

  const coverage = renderStudio({ ...base, view: 'trace-coverage' }, opts());
  assert.ok(
    coverage.includes('&quot;tenant_id&quot;: &quot;acme&quot;'),
    'the coverage template carries the caller tenant',
  );
  assert.ok(
    coverage.includes('&quot;project_id&quot;: &quot;prod&quot;'),
    'the coverage template carries the caller project',
  );
  assert.ok(
    !coverage.includes('&quot;tenant_id&quot;: &quot;default&quot;'),
    'no placeholder scope that could only be refused',
  );

  const ops = renderStudio({ ...base, view: 'trace-ops' }, opts());
  assert.ok(
    ops.includes('&quot;tenant_id&quot;: &quot;acme&quot;'),
    'the design-gaps/compare templates carry the caller tenant',
  );
  assert.ok(
    !ops.includes('&quot;tenant_id&quot;: &quot;default&quot;'),
    'no placeholder scope in the ops templates',
  );
});
