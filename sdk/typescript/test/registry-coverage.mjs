// Registry coverage guard for the generated operation table (ADR-058).
//
// ukma-operations.ts is generated from contracts/api/operation-registry.yaml
// by scripts/gen_contracts.py; this test pins it against
// contracts/mcp/tool-manifest.json (the 1:1 MCP projection), the same guard
// the Go (TestOperationCountMatchesRegistry) and Python
// (test_operation_count_matches_registry) SDKs carry, so a stale generated
// file fails instead of silently lagging the registry.
//
// Run: node test/registry-coverage.mjs   (or: npm test)

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import assert from 'node:assert/strict'

const here = dirname(fileURLToPath(import.meta.url))
const sdkRoot = join(here, '..')
const repoRoot = join(sdkRoot, '..', '..')

const manifest = JSON.parse(
  readFileSync(join(repoRoot, 'contracts', 'mcp', 'tool-manifest.json'), 'utf8')
)
const manifestIds = manifest.tools.map((t) => t.operation_id)
assert.ok(manifestIds.length > 0, 'tool-manifest.json lists no tools')

const ts = readFileSync(join(sdkRoot, 'ukma-operations.ts'), 'utf8')

// OperationId union entries: one `| '<id>'` per line.
const unionIds = [...ts.matchAll(/^\s*\|\s*'([^']+)'(?:\s*\||\s*;)/gm)].map((m) => m[1])
// OPERATIONS array entries: `{ id: '<id>', uri: ... }`.
const specIds = [...ts.matchAll(/\{\s*id: '([^']+)', uri:/g)].map((m) => m[1])

assert.equal(
  unionIds.length,
  manifestIds.length,
  `OperationId union has ${unionIds.length} ids, manifest has ${manifestIds.length}`
)
assert.equal(
  specIds.length,
  manifestIds.length,
  `OPERATIONS has ${specIds.length} entries, manifest has ${manifestIds.length}`
)
assert.deepEqual(
  unionIds,
  manifestIds,
  'OperationId union diverges from the manifest (run python scripts/gen_contracts.py)'
)
assert.deepEqual(
  specIds,
  manifestIds,
  'OPERATIONS diverges from the manifest (run python scripts/gen_contracts.py)'
)

const duplicated = [...unionIds].filter((id, i, all) => all.indexOf(id) !== i)
assert.equal(
  duplicated.length,
  0,
  `duplicated operation ids: ${[...new Set(duplicated)].join(', ')}`
)

console.log(`ok: ${manifestIds.length} operation ids in ukma-operations.ts match tool-manifest.json`)
