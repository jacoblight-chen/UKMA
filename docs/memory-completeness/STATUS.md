# Phase 9 status: M9-S00 through M9-S18 complete

**Last updated:** 2026-12-03
**Plan:** `docs/PHASE9_MEMORY_COMPLETENESS_PLAN.md` · **Tracker:** `docs/memory-completeness/plan.yaml`

## Slice status

| Slice | Title | Status | Evidence |
|---|---|---|---|
| M9-S00 | Baseline adjudication + registry skeleton | **verified** | `ledger/mc-s00.yaml`, `evidence/s00/` |
| M9-S01 | Persistence runtime wiring | **done** | `ledger/mc-s01.yaml`, `evidence/s01/` |
| M9-S02 | Retrieval v2 | **implemented** | `ledger/mc-s02.yaml`, `evidence/s02/` |
| M9-S03 | Session sub-domain | **implemented** | `ledger/mc-s03.yaml`, `evidence/s03/` |
| M9-S04 | Extraction activation | **implemented** | `ledger/mc-s04.yaml`, `evidence/s04/` |
| M9-S05 | Worker + durable job queue | **implemented** | `ledger/mc-s05.yaml`, `evidence/s05/` |
| M9-S06 | Progressive disclosure + `ukma://` | **implemented** | `ledger/mc-s06.yaml`, `evidence/s06/` |
| M9-S07 | Identity / ACL | **implemented** | `ledger/mc-s07.yaml`, `evidence/s07/` |
| M9-S08 | Privacy + at-rest encryption | **implemented** | `ledger/mc-s08.yaml`, `evidence/s08/` |
| M9-S09 | Pack / backup | **implemented** | `ledger/mc-s09.yaml`, `evidence/s09/` |
| M9-S10 | Query planning + rerank | **implemented** | `ledger/mc-s10.yaml`, `evidence/s10/` |
| M9-S11 | Observability | **implemented** | `ledger/mc-s11.yaml`, `evidence/s11/` | — |
| M9-S12 | Web Studio / VS Code | **implemented** | `ledger/mc-s12.yaml`, `evidence/s12/` |
| M9-S13 | Agent hook lifecycle | **implemented** | `ledger/mc-s13.yaml`, `evidence/s13/` |
| M9-S14 | Skill / Rule | **implemented** | `ledger/mc-s14.yaml`, `evidence/s14/` |
| M9-S15 | Media ingestion | **implemented** | `ledger/mc-s15.yaml`, `evidence/s15/` |
| M9-S16 | Compilation + eval | **implemented** | `ledger/mc-s16.yaml`, `evidence/s16/` |
| M9-S17 | HTTP runtime hardening | **implemented** | `ledger/mc-s17.yaml`, `evidence/s17/` |
| M9-S18 | Architecture debt | **implemented** | `ledger/mc-s18.yaml`, `evidence/s18/` |

## Registry

| Metric | Value |
|---|---|
| `spec_version` | 1.3.0 |
| operations | **160** (138 domain + 22 system) |
| scopes | 26 |
| errors | 43 |
| events | 44 |
| contract-closure checks | **11923 passed / 0 failed** |

## What landed

### M9-S00
- 12 ADRs accepted: `ADR-064` … `ADR-075`.
- Baseline adjudicated in `ledger/mc-s00.yaml` (27 files: land / rework / deferred).
- `scripts/check_phase9_ledger.py` + `.github/workflows/phase9-gates.yml`.

### M9-S01
- New crate `crates/ukma-composition` (the only crate that knows adapters):
  `memory` and `sqlite` profiles; `postgres` fails closed.
- Persistence bridge is real: every canonical map is serde-serialised and restored
  (the previous stub restored only counters).
- Gateway post-commit hook flushes the memory domain after every successful
  mutating operation on MCP, HTTP and CLI alike.
- `system.storage_status` (SYS-06) registered end-to-end.

### M9-S02 — retrieval v2
- `crates/memory-domain/src/index.rs`: `MemoryIndex` — incremental postings +
  document frequencies + per-kind HNSW, partition-scoped candidates, one
  generation per rebuild, oversized match sets reported instead of truncated.
- `retrieval_engine::Bm25Stats`: corpus-free BM25 with a parity test against the
  legacy `Bm25Index::score`, so a search never re-scores the corpus.
- `memory.search` now embeds **the query only**; the corpus is embedded once, at
  index time. Additive optional fields `rerank` and `namespaces` are honoured.
- Measured: 100k episodes → p95 10.9 ms; **1M episodes → p50 112.8 ms, p95
  163.3 ms, p99 271.6 ms, 0 failures, RSS 5.7 GB** (`evidence/s02/bench-*.json`).

### M9-S03 — session sub-domain
- `crates/memory-domain/src/session.rs`: `SessionRecord`, `TurnRecord`,
  `RetentionPolicy`, `SessionState` with the ADR-064 invariants.
- Five operations `memory.session_{append,get,list,commit,delete}`
  (MAPI-29..33, registry 126 → 131) and the `memory:session_manage` scope.
- Defects found while verifying and fixed: retention cutoff archived one turn
  too many; appending into a sealed range returned `LINK_STATE_CONFLICT` instead
  of `POLICY_DENIED`; `commit` no longer destroys raw bodies — `scrub_archived`
  is a separate step owned by whoever writes the archive artifact.

### M9-S04 ? extraction activation and layering fix
- `intelligence-core` had **no dependents** and depended on `memory-domain`.
  It is now port-only (`agent_hook`, `llm_provider`, `structured_log`) and the
  inverted edge is gone; the six extraction modules moved unchanged to the new
  `crates/memory-extraction`, which sits *above* the domain.
- Three operations: `memory.extract` (MAPI-34, records inert proposals),
  `memory.review_extraction` (MAPI-35, accepts/rejects, promoting through the
  ordinary revision machinery) and `memory.diff` (MAPI-36, a prediction that
  never writes). Registry 131 ? 134; `EXTRACTION_FAILED` error added.
- The seven built-in memory types of ?21.1 are registered, and
  `extraction_service_from_env` fails closed (`MODEL_UNAVAILABLE`) rather than
  substituting a fake provider.
- **Data-integrity fix:** S03's session records were never written to storage.
  Persistence now carries `sessions`, `extractions` and `extraction_requests`.

### M9-S05 ? worker and durable job queue

- New `crates/ukma-worker`: `JobStore` makes the queue durable, `Worker` claims
  (and immediately persists the lease), runs and completes or fails each job, and
  every pass re-reads the queue so two workers cannot run the same job.
- `system.list_jobs` (SYS-07) and `system.run_job` (SYS-08); registry 134 ? 136.
- **Honesty gate:** five of the nine registered job kinds have no algorithm in
  this build and report `CAPABILITY_UNAVAILABLE` naming M9-S16 instead of
  succeeding with no work done.
- Entry points: `ukma worker --once|--loop`, `ukma daemon start --worker` and
  `ukma-server serve --worker`. Periodic jobs are keyed on a time bucket, not a
  process counter, so a restart neither re-runs nor stalls.
- Seven of the nine job kinds run. `consolidation` needs an extraction port (the
  domain never calls a model) and `translation_cache_warm` needs a translation
  cache port; both report `CAPABILITY_UNAVAILABLE` with that reason.
- Remaining: the outbox drain that would publish the registered events.

### M9-S06 ? progressive disclosure and the `ukma://` namespace
- `crates/memory-domain/src/summary.rs`: deterministic L0 abstract and L1
  overview with a coverage block. No model, so a refresh cannot change an
  answer; a truncated body is reported, never passed off as complete.
- `DetailLevel::{Abstract, Overview}` are answered from the sidecar, and
  `memory.refresh_summary` (MAPI-37) materialises it for callers that need the
  stored copy plus its coverage.
- `crates/ukma-mcp/src/namespace.rs` plus `system.namespace_{ls,tree,stat,grep}`
  (SYS-09..12): one address grammar for records and sessions. A foreign
  tenant/project is `CROSS_SCOPE_DENIED` ? a namespace can never widen
  visibility.
- `MemoryView` now exposes `key_facts`, which is what lets `namespace_grep` see
  an episode: an episode keeps its substance in the facts, not the body.

### M9-S07 ? identity, roles and ACL
- `ukma-security` was an empty skeleton with no dependents. It now carries
  `Principal`, `Account`, `User`, `Role{Root,Admin,User}`, `ApiKey`, `AclGrant`
  and a `Directory` that owns them.
- Eight administrative operations (`SYS-13..20`): account create/list, user
  create/list, acl grant/revoke, key issue/revoke.
- Invariants: a key is stored only as a sha256 digest and shown once at issue
  time; revocation is idempotent; **a role header cannot escalate** because
  resolution reads only the key; root is created once from `UKMA_ROOT_API_KEY`
  and `create_user` refuses `role: root`.
- An ACL prefix covers its node and descendants, never a sibling
  (`.../memory` does not cover `.../memoryx`).

### M9-S09 ? pack, backup and cutover
- New crate `crates/ukma-pack`: `PackDocument{manifest, entries, sealed}` with a
  `spec_version`, a SHA-256 digest over a canonical rendering, `verify()` before
  any write, resumable import (`cursor` / `resume_after`) and a
  `skip | overwrite | rename` conflict policy.
- Two operations (`SYS-21..22`): `system.pack_export` / `system.pack_import`,
  both `system:manage`, both reporting the revision they touched. The event
  `system.pack.completed` carries a closed payload schema.
- `BackupScheduler` (interval + retention, seals with `UKMA_ENCRYPTION_KEY`) is
  driven by `ukma worker` (`--backup-interval`, `--backup-retention`).
  `Cutover` writes the pre-cutover pack *before* applying a target, so a rollback
  is possible even when applying the target fails.
- `persisted_to_state` now **replaces** each canonical map instead of merging: a
  snapshot describes a whole scope, so a record it does not mention must not
  survive a restore. Without that, a rollback kept post-cutover records.

### M9-S12 ? Web Studio and VS Code memory browser
- `web-studio/`: eight ES modules with no build step, served by `ukma-server` at
  `/studio` from an embedded allow-list (ADR-076). Browse, edit under the read
  etag, diff a draft against what was read, and review an extraction.
- `vscode-extension/`: the existing MCP-server provider is kept and extended with
  the `ukmaMemory` tree, a context preview that reports what it dropped for
  budget, and a review panel. Read-only by default (`ukma.scopes` =
  `["memory:read"]`).
- Four safety properties, each with a test: edits carry `expected_etag` and a
  mismatch becomes a visible conflict instead of a lost update; one module per
  surface writes markup and escapes every value; capabilities follow the scopes;
  both surfaces ship a CSP that forbids inline script.
- A static route is a closed allow-list: `../..`, `package.json` and unknown
  module names are 404.

### M9-S13 ? agent hook lifecycle
- New crate `crates/ukma-hooks`: one JSON protocol for the four lifecycle points
  (`session_start` / `turn_end` / `session_end` / `error`), a runner that maps each
  onto the domain, and an idempotent installer for three runtimes.
- `ukma hook --event <kind>` reads one event from stdin and prints one outcome.
  **It exits 0 even when the hook degrades** ? a hook that can stop an agent is a
  hook nobody leaves enabled. `ukma hook install --hook-target <id>` merges its own
  keys into `.claude/settings.json` / `.vscode/mcp.json` / `.codex/mcp.json` and
  reports `noop: true` on a re-run.
- `session_start` injects at most `top_k` records inside a character budget;
  `turn_end` appends user then assistant (order is the transcript) and records only
  proposals the caller supplied; `session_end` commits and publishes an archive
  artifact.
- Honest boundary: only Claude Code exposes a lifecycle callback, so Copilot and
  Codex get an MCP server and `hooks_supported: false`.

### M9-S14 — skill and rule artifacts
- `crates/memory-domain/src/skill.rs`: `Skill` with a body digest and
  `(name, digest)` idempotency, and a rule grammar of `field op literal` clauses
  joined by `&&` (`kind` / `language` / `summary` / `content` / `id` / `trust`,
  `eq` / `ne` / `gte` / `lte` / `contains`) that compiles or fails — recall never
  sees an uncompilable rule.
- `memory.skill_register` (MAPI-42) stores a `SKILL.md` at
  `ukma://{tenant}/{project}/skills/{name}/SKILL.md`; re-registering identical
  content is a no-op, changed content bumps one version, and the name is validated
  as a single path segment. `memory.skill_list` (MAPI-43) pages name-ordered.
  `memory.rule_compile` (MAPI-44) keeps the version when the expression is
  unchanged.
- A skill also gets an L0/L1 sidecar, so progressive disclosure reaches it without
  a second disclosure path. `rules_matching` evaluates every rule against one record
  the caller already holds — recall is on demand, not an injection into every
  prompt.
- Skills and rules are canonical state: they persist, they ride in a pack
  (`CANONICAL_GROUPS` 20 — 22), and they survive a snapshot/apply round trip.
- Registry 155 — 158 operations; the 24-argument positional
  `MemoryPersistence::save` was collapsed into `save(port, &PersistedState)` after
  it was edited wrong once during this slice.

### M9-S15 — media ingestion
- `crates/document-intelligence/src/media.rs`: `MediaCapability` (ocr /
  transcription / description) with a per-capability media allow-list,
  `MAX_MEDIA_BYTES` (64 MiB) and a default cost ceiling, the `MediaProvider` port
  and the `DerivedArtifactPort` port with an in-memory implementation.
- `document.describe_media` (DAPI-18) checks in contract order — capability token,
  allow-list, provider presence, then the bytes — so a deployment never touches
  bytes it cannot describe. No provider is `CAPABILITY_UNAVAILABLE`, never an empty
  document, and blank text is `SOURCE_PARSE_FAILED`.
- A derivation is written to the artifact port and indexed as markdown with
  `MediaProvenance` (capability / provider / model / source hash / artifact ref /
  produced at) attached, so "did the OCR text become searchable?" has an answer and
  derived text can never be mistaken for the original.
- The same bytes, capability and model land on the same `derived:` reference, so a
  re-run or an import does not accumulate artifacts.
- Honest boundary: the port ships, no engine does. A concrete OCR/transcription/VLM
  adapter is a deployment decision (an uninstalled binary or a licensed service),
  and shipping one silently would be a capability claim this build cannot keep.

### M9-S16 — context compilation and memory evaluation
- `crates/memory-domain/src/compile.rs`: three shapes (wiki / knowledge graph /
  daily report) compiled **deterministically** from canonical state. Every section
  carries `source_ids` and every cited id is in `sources` with its revision, so a
  compilation is auditable line by line. No clock, no model, no map order: the same
  store and request produce the same markdown, digest and URI.
- The knowledge graph draws an edge only for a key fact two records share (the one
  relation the store already holds for every record), and emits **no** section for
  an empty store — an empty `Nodes` section would be a section citing nothing.
- `memory.compile_context` (MAPI-45) needs only `memory:read`; `max_items` is
  clamped to 2000 and `skipped` says how many records the budget did not reach.
- `tools/memory-eval`: LoCoMo and LongMemEval adapters, `hit@k` / `MRR` /
  token-overlap `answer_f1`, one fresh store per sample, and a `disclosure` block in
  every report naming the reader as `none (retrieval-only)` and listing what is not
  measured. Reports carry no timestamp, so two runs are byte-identical.
- `benchmark/` holds two small hand-written fixtures (the published corpora are
  third-party artefacts and are not vendored); `scripts/run_memory_eval.ps1` runs
  both twice and fails on a diff.
- Registry reaches **160 operations** — G-MC8's target.

### M9-S17 — HTTP runtime hardening
- `apps/ukma-server/src/pool.rs`: a fixed worker pool over a bounded queue, with
  keep-alive budget and idle timeout. A full queue hands the socket **back** so the
  accept loop can answer 503, and `close()` leaves queued work servable, so a
  shutdown loses no accepted connection.
- `apps/ukma-server/src/ratelimit.rs`: a token bucket per principal, capped at 4096
  tracked principals by evicting the least-recently-seen. A refusal carries
  `retry-after`, because a 429 without one invites a hot loop.
- The budget is checked **before** the body is parsed or the route resolved, and an
  oversized body is `413 SOURCE_TOO_LARGE` that costs no token — a giant body must
  not be able to exhaust a principal's budget by never being read.
- `GET /api/v1/jobs/{id}/stream` emits NDJSON: one complete object per line, a `done`
  line naming its reason, an early end at a terminal stage, and a 64-line ceiling so
  a stream cannot follow a job that never finishes.
- `apps/ukma-server/src/tls.rs` (feature `tls`, off by default): rustls termination
  from a PEM chain and key. There is no self-signed default — a self-signed
  certificate presented as "TLS" teaches a client to ignore a certificate error —
  and a misconfiguration refuses to start rather than serve plaintext.
- `RATE_LIMITED` registered (42 — 43 errors, G-MC8's target). It is declared on no
  operation on purpose: the refusal happens in the HTTP layer, before an envelope
  exists.
- New CI jobs `G-MC10` (runtime + TLS feature build/clippy) and `G-MC11` (evaluation
  reports reproducible), plus `scripts/check_memory_eval_reproducible.sh`.

### M9-S18 — architecture debt cleanup
- `crates/memory-domain/src/service.rs` (5 461 lines) is now
  `service/{mod,search_ops,sessions,skills,governance,knowledge,lifecycle}.rs`,
  split along the operation families the file already grouped itself by, with no
  signature change. A child module may read its parent's private names, so the
  imports became `pub(crate) use` and nothing became more public.
- `search.rs::CandidateIndex` — a second inverted index whose only references
  were its own tests — is deleted; `index::MemoryIndex` is the only candidate
  index.
- `intelligence-core` no longer depends on `memory-domain`: no source file used it
  and the crate's own doc said it must not.
- `crates/memory-domain/tests/architecture.rs` turns all four claims into tests:
  a 2 000-line ceiling with a **bounded allow-list** (six files still over, each
  with its measured ceiling, so the remaining debt fails when it grows), one
  candidate index, no pure domain crate reaching into the adapter layer, and a
  golden search-top-1 property that the split did not change behaviour.

### Closure pass (2026-12-03) — the genuine gaps left open by the slice work

The slice table above was `implemented` with several plan-mandated gaps still open.
This pass closed them, each with re-runnable evidence:

- **Event emission end-to-end (the outbox drain).** The five `memory.*` events
  (`session.committed/archived/deleted`, `summary.refreshed`, `privacy.updated`)
  and `system.pack.completed` are now registered **and actually emitted**:
  `MemoryService::record_event` enqueues into a durable `OutboxPort` under the
  request scope, and the worker's `OutboxDrain` projects each enqueued event to
  its consumers with at-least-once delivery, dedup on `(event_id, consumer_id)`
  and a dead-letter on projector failure. `pack_export` / `pack_import` emit
  `system.pack.completed`. (Honesty: `memory.extraction.completed/failed` are **not**
  registered — the extraction path emits the baseline `proposed/reviewed`.)
- **`system:key_admin` scope, fully wired.** ADR-068's administrative scope is
  registered (`26`th scope), granted to the eight identity operations
  (`system.account_/user_/acl_/key_*`, replacing the read-list ops' `system:read`),
  enforced at runtime via `require_key_admin`, and tested: a `system:manage`-only
  principal is `FORBIDDEN` on the identity surface while a `key_admin` principal
  can write and list. Pack ops keep `system:manage`.
- **S03-T6 — archived turn bodies are written to a durable artifact *before*
  scrub.** `session_commit` writes the archived turns to the `ArtifactPort`
  (immutable, `KEEP_FOREVER`) and only then scrubs the live bodies. Without an
  artifact store the bodies are never scrubbed (no durable copy → no data loss).
  Wired into the composition root's `memory_service_on` / `shared`.
- **S05-T7/T8 — `ConsolidationPort` / `TranslationCachePort`.** Honest port
  boundaries: the `consolidation` and `translation_cache_warm` jobs are available
  only when a port is wired; otherwise they report `CAPABILITY_UNAVAILABLE` naming
  the missing port (the domain never calls a model, ADR-065). A wired port makes
  the job available and the run touches the candidate set.
- **S06-T6 — `ukma://` browse is ACL-filtered, bounded and leak-free.** `ls`
  caps at 200, `tree` at depth 4; `stat` no longer answers `exists: true` for an
  unknown domain or a path deeper than a record, and a missing record/session is
  `NOT_FOUND` — a namespace never confirms a node the caller cannot see.
- **S10-T7 — `LlmPlanner` in `memory-extraction`.** The model-backed planner
  implements the domain's `QueryPlanner` port and honours "a plan is never worth
  an error": an unavailable provider, a transport failure, or an answer that does
  not validate all fall back to the deterministic `HeuristicPlanner`.
- **S10-T8 — a calibrated score threshold.** `MemoryService::with_score_floor`
  sets a floor that is a *fraction of the best merged score* (not an absolute
  constant, because the RRF scale is per-query); `0.0` (default) is v1 behaviour.
  A unit floor keeps only the best record.

## Known non-green (pre-existing, documented)

- `ukma-integration --test release_evidence`: 2 failures
  (`the_sbom_digest_matches_the_file`, `a_present_sbom_signature_must_match_the_current_sbom`).
  The Ed25519 signing key is not in the repository, so the committed signature
  cannot be refreshed here.

Everything else is green: `cargo test --workspace` — 156 targets, 1617 passed,
only the 2 known failures above; `cargo fmt`/`check`/`clippy -D warnings` clean
(with and without the `tls` feature); `contract-check` 11923/0;
`ukma-wire-schema --check` clean; `scripts/check_phase9_ledger.py` OK;
`scripts/run_memory_eval.ps1` and `scripts/check_memory_eval_reproducible.sh`
reproducible.

A full-suite run once failed with `LNK1102: out of memory` while linking
`ukma-integration --test port_parity`; the run is green when repeated with `-j 3`.
That is a machine limit, not a code defect.

One load-sensitive flake, not a regression: `ukma-cli --test daemon
a_client_that_sends_late_is_not_dropped` failed once in a full-suite run under
parallel load and passes on re-run (see `evidence/s15/daemon-rerun.txt`).

## Tracked deferrals (do not lose)

| Id | What | Lands in |
|---|---|---|
| M9-S01-T3 | scope-partitioned lazy load | M9-S05 |
| M9-S02-T7 | persisted index warm start | M9-S05 |
| M9-S07-T5 | persist the directory | identity slice follow-up |
| M9-S07-T6 | resolve keys at admission | M9-S17 |
| M9-S07-T7 | enforce sub-tenant ACL prefixes on namespace reads | M9-S17 |
| M9-S08-T7 | API-configurable `never_mask` / `custom_rules` | privacy follow-up |
| M9-S08-T8 | mask episode summaries and skill bodies | M9-S14 |
| M9-S08-T9 | seal persisted values at the `MetadataPort` boundary | storage follow-up |
| M9-S09-T6 | persist the cutover record | pack follow-up |
| M9-S09-T7 | build the gateway's pack store from the composition root | M9-S17 |
| M9-S09-T8 | length-prefixed framing for very large packs | pack follow-up |
| M9-S10-T5 | re-run the 1M-episode bench for G-MC2 | bench follow-up |
| M9-S10-T6 | fold the per-query search into one pass | M9-S18 |
| M9-S11-T3 | OTLP spans across gateway and adapters | observability follow-up |
| M9-S11-T6 | a duration histogram with percentiles | observability follow-up |
| M9-S11-T7 | an FSRS retention histogram | needs stored FSRS state |
| M9-S12-T6 | a tree with live paging (`memory.list` cursor) | UI follow-up |
| M9-S12-T7 | write from the VS Code tree | UI follow-up |
| M9-S12-T8 | headless-browser tests for the studio | CI dependency decision |
| M9-S12-T9 | session browsing in the studio | UI follow-up |
| M9-S12-T10 | inject the studio identity from the server | M9-S17 (needs `Directory::resolve`) |
| M9-S13-T5 | enforce the hook timeout in-process | needs the HTTP runtime (S17) |
| M9-S13-T6 | a one-proposal-per-turn extractor behind a queue | extraction follow-up |
| M9-S13-T7 | Codex / Copilot lifecycle callbacks | waiting on those runtimes |
| M9-S13-T8 | pin the session across CLI invocations | configure a profile |
| M9-S14-T5 | `ArtifactStore`-backed skill bodies | pack/storage follow-up |
| M9-S14-T6 | index a skill body for `memory.search` | M9-S16 |
| M9-S14-T7 | a rule action referencing a skill | procedure follow-up |
| M9-S14-T8 | rule evaluation over a result set | M9-S16 |
| M9-S15-T5 | a concrete OCR adapter | deployment decision |
| M9-S15-T6 | transcription / VLM adapters | deployment decision |
| M9-S15-T7 | a derivation character budget | provider follow-up |
| M9-S15-T8 | `document.ingest` accepting media in one step | document follow-up |
| M9-S16-T5 | a model-authored compilation behind a flag | compilation follow-up |
| M9-S16-T6 | score against dataset evidence indices | eval follow-up |
| M9-S16-T7 | a reader-model adapter | eval follow-up |
| M9-S16-T8 | run the published LoCoMo / LongMemEval corpora in CI | licensing decision |
| M9-S17-T7 | resolve keys at admission (`Directory::resolve`) | identity follow-up |
| M9-S17-T8 | enforce the sub-tenant ACL on namespace reads | identity follow-up |
| M9-S17-T9 | build the gateway pack store from the composition root | composition follow-up |
| M9-S17-T10 | rate-limit by connection as well as principal | needs authenticated principals |
| M9-S17-T11 | a real TLS handshake in the tests | needs a test certificate |
| M9-S18-T5 | split the six remaining oversized files | architecture follow-up |
| M9-S18-T6 | retire the corpus-mode search oracle | needs the parity test moved |
| M9-S18-T7 | give `intelligence-core` a consumer or retire it | needs its own decision |

## Next

**Contract closure is green** — the registry is complete and consistent at
160 ops / 26 scopes / 43 errors / 44 events (G-MC8: `contract-check` 11923/0,
`wire-schema --check` clean), and every slice's core is implemented. The
`SCHEMA_CLOSURE_IN_PROGRESS` label is intentionally left in place because the
follow-up work below is not yet done.

Open follow-ups (tracked in the deferral table): the 1M-episode bench re-run
(M9-S10-T5) and the per-query search fold (M9-S10-T6, whose value is only
measurable with that bench), the observability extensions (M9-S11-T3/T6/T7),
the Web Studio / VS Code follow-ups (M9-S12-T6..T10), the agent-hook
follow-ups (M9-S13-T5..T8), plus the S14–S18 follow-ups. None of these extend
the registry, so the schema-closure gate is not blocked by them.
