// MC-UI-06: a memory is user-controlled text and must never become markup.
import assert from 'node:assert/strict';
import test from 'node:test';

import { attributeValue, escapeHtml, namespaceSegment } from '../src/escape.js';
import { renderBrowser, renderEditor, memoryUri, renderReview } from '../src/render.js';
import { createState, selectMemory } from '../src/state.js';

const WHO = { tenantId: 'acme', projectId: 'prod', principalId: 'sam' };

test('escapeHtml neutralises every character that can start an element', () => {
  assert.equal(escapeHtml('<script>alert(1)</script>'), '&lt;script&gt;alert(1)&lt;/script&gt;');
  assert.equal(escapeHtml('a & b'), 'a &amp; b');
  assert.equal(escapeHtml('"quoted"'), '&quot;quoted&quot;');
  assert.equal(escapeHtml("it's"), 'it&#39;s');
  assert.equal(escapeHtml(null), '');
  assert.equal(escapeHtml(undefined), '');
  assert.equal(escapeHtml(0), '0');
});

test('attributeValue also strips control characters', () => {
  assert.equal(attributeValue('a"b<c'), 'a&quot;b&lt;c');
  assert.equal(attributeValue('x\u0000y'), 'xy');
});

test('namespaceSegment keeps a namespace navigable', () => {
  assert.equal(namespaceSegment('acme/prod'), 'acme-prod');
  assert.equal(namespaceSegment('acme.prod:v1'), 'acme.prod:v1');
  assert.equal(namespaceSegment(undefined), '');
});

test('a hostile summary renders as text, never as an element', () => {
  const hostile = '<img src=x onerror="alert(1)">';
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    items: [
      {
        reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' },
        kind: 'episodic',
        summary: hostile,
        trust: 0.5,
        token_count: 3,
      },
    ],
  };
  const html = renderBrowser(state, WHO);
  assert.ok(!html.includes('<img'), 'the raw tag must not survive');
  assert.ok(html.includes('&lt;img'), 'the text must be present, escaped');
  assert.ok(!html.includes('onerror="alert(1)"') || html.includes('onerror=&quot;'), 'no live handler');
});

test('a hostile id cannot break out of its attribute', () => {
  const state = {
    ...createState({ scopes: ['memory:read'] }),
    items: [
      {
        reference: { id: '"><script>x</script>', kind: 'episodic', etag: 'e' },
        kind: 'episodic',
        summary: 'ok',
        trust: 0.5,
        token_count: 1,
      },
    ],
  };
  const html = renderBrowser(state, WHO);
  assert.ok(!html.includes('<script>'), 'the id must be escaped inside the attribute');
  assert.ok(html.includes('&quot;&gt;&lt;script&gt;'));
});

test('the editor escapes the draft it is editing', () => {
  const state = selectMemory(
    createState({ scopes: ['memory:read', 'memory:write'] }),
    {
      reference: { id: 'mem-1', kind: 'episodic', etag: 'e1' },
      kind: 'episodic',
      summary: '</textarea><script>alert(1)</script>',
      content: '</textarea><b>x</b>',
      state: 'active',
      key_facts: ['<b>fact</b>'],
      trust: 0.5,
      token_count: 5,
    },
  );
  const html = renderEditor(state, WHO);
  assert.ok(!html.includes('<script>'), 'a closing textarea must not be injectable');
  assert.ok(!html.includes('<b>x</b>'));
  assert.ok(html.includes('&lt;/textarea&gt;'));
});

test('the review panel escapes the key it shows', () => {
  const model = {
    proposals: [
      {
        proposal_id: 'p1',
        key: '<script>x</script>',
        kind: 'semantic',
        change: 'create',
        after_digest: 'abc',
      },
    ],
    pending: 1,
    decided: 0,
    noop: 0,
  };
  const html = renderReview(
    createState({ scopes: ['memory:read', 'memory:review'] }),
    model,
    'ext-1',
  );
  assert.ok(!html.includes('<script>'));
  assert.ok(html.includes('&lt;script&gt;'));
});

test('a memory uri never carries a path separator out of its segment', () => {
  const uri = memoryUri('acme', 'prod', { id: '../../etc/passwd', kind: 'episodic' });
  assert.ok(!uri.slice('ukma://acme/prod/memory/episodic/'.length).includes('/'));
  assert.equal(uri, 'ukma://acme/prod/memory/episodic/..-..-etc-passwd');
});
