# Phase 12 status

> All claims derived from evidence (INV-10). Status change order: write the
> `ledger/<slice>.yaml` entry FIRST, then update `plan.yaml`. A slice is `done`
> only when its gate passes AND the ledger entry + evidence directory exist.

**Phase status: done** (started 2026-12-05; closed 2026-12-06 at S12-S17;
base = HEAD 7b01dcb, re-verified 183 ops / 33 scopes / 48 errors / 52
events; 179 suites / 1,959 tests / 0 failed; contract-check 13,700 / 0
failed pre-reservation). Final: 231 ops / 37 scopes / 53 errors / 64
events; 201 suites / 2,186 tests / 0 failed; contract-check 17,096 / 0
failed; spec 1.6.0 SCHEMA_CLOSED. 18/18 slices done.
2026-12-05 22:40: S12-S01 done — 190 ops / 37 scopes / 53 errors / 64
events; 1,972 tests / 0 failed; contract-check 14,361 / 0 failed.
2026-12-06 11:30: S12-S02 done — 195 ops / 37 scopes / 53 errors / 64
events; 1,990 tests / 0 failed; contract-check 14,712 / 0 failed.
2026-12-05 23:37: S12-S03 done — 201 ops / 37 scopes / 53 errors / 64
events; 2,023 tests / 0 failed; contract-check 15,143 / 0 failed.
2026-12-06 09:46: S12-S04 done — 201 ops / 37 scopes / 53 errors / 64
events; 2,026 tests / 0 failed (verified baseline 2,012 at be65ff8; +14);
contract-check 15,143 / 0 failed (unchanged))
2026-12-06 12:02: S12-S05/S06/S07 done — 209 ops / 37 scopes / 53 errors / 64
events; 2,064 tests / 0 failed (verified baseline 2,026 at S04; +38 = the
7-binary snapshot suite: commit 7 + log 5 + versions 4 + show 6 + diff 5 +
diff_paths 5 + restore 6); contract-check 15,600 / 0 failed (the 8
system.snapshot_* ops' registry + MCP tool surface counted; pre-existing
15,562 unchanged). Whole snapshot surface delivered (ADR-105/106):
commit/log/versions/show + diff/diff_paths/ignore + restore; content-addressed
and deterministic with the LLM unwired
2026-12-06 15:07: S12-S08 done — 211 ops / 37 scopes / 53 errors / 64
events; 2,109 tests / 0 failed (baseline 2,064 at S07; +45 = 30 tests in the
slice's new test files + 15 not individually attributable, named in the
ledger); contract-check 15,736 / 0 failed (the 2 reindex ops' registry + MCP
tool surface counted; pre-existing 15,600 unchanged). Reindex surface
delivered (ADR-107): document.reindex (synchronous, 3 modes) + system.reindex
(job-tracked cancellable pass); deterministic with the LLM unwired
2026-12-06 15:43: S12-S09 done — 214 ops / 37 scopes / 53 errors / 64
events; workspace exit 0 with 0 failed suites (the per-suite totals are not
individually attributable in the line-wrapped captured output; named in the
ledger); contract-check 15,952 / 0 failed (delta +216 vs S08: the 3 ops'
registry + MCP tool + wire + per-op schema + fixture surface). Content
metadata delivered (ADR-108): set_tags / batch_set_tags / set_attrs
(replace semantics, `document:index`-gated + own-scope), the additive
search filter, the no-op etag rule, the contained batch, the caps as
RESOURCE_LIMIT, `ukma.*` as INVALID_SCHEMA; metadata survives a reindex;
deterministic with the LLM unwired
2026-12-06 17:04: S12-S10 done — 218 ops / 37 scopes / 53 errors / 64
events; 2,128 tests / 0 failed (baseline 2,109 at S09; +19 = the G-210
suite's net-new cells + the 3 WebDAV arms; per-suite totals named in the
ledger); contract-check 16,257 / 0 failed (delta +305 vs S09: the 4 ops'
registry + MCP tool + wire + per-op schema + fixture surface). FS completion
delivered (ADR-109): copy / mkdir / set_attrs / get_attrs; the 3-part etag
(content + attrs revision, an opaque CAS string — no compatibility break);
copy two-phase vector-first with rollback (INV-12), the two trees
independent (fresh revisions on commit); mkdir structural (no vector sync —
the ADR-080 MKCOL-via-write refinement), a re-MKCOL a no-op and on a file a
named 409; set_attrs the ADR-108 mirror (the minted etag is the resource's
etag, the event only when changed); get_attrs never leaks existence
(NOT_FOUND, never FORBIDDEN); the three events emitted (namespace.copied /
dir.created / attrs.updated); WebDAV MKCOL → `namespace.mkdir`, PROPFIND
exposes attrs, LINK_STATE_CONFLICT → 409; deterministic with the LLM unwired
2026-12-06 18:05: S12-S11 done — 221 ops / 37 scopes / 53 errors / 64
events; 2,144 tests / 0 failed (baseline 2,128 at S10; +16 = the G-211
suite); contract-check 16,471 / 0 failed (delta +214 vs S10: the 3 ops'
registry + MCP tool + wire + per-op schema + fixture surface). Skill
completion delivered (ADR-110): find / validate / audit. Validate is
deterministic (never a model call) and a failing document is a 200 +
structured `violations[]`, never an error code (frontmatter + name format
`^[a-z0-9][a-z0-9-]*$` + description + the 64 KiB cap). Find is two-arm
with an honest `mode` label (semantic when the embedding profile is wired
and the corpus is embedded; lexical otherwise, including on any embed
failure), the corpus embedded in one batch, and returns the L0 line by
progressive disclosure. Audit is the append-only change history (one entry
per write, ownership = the last writer), persisted per record; the find
index is a derived projection, never canonical data
2026-12-06 18:39: S12-S12 done — 222 ops / 37 scopes / 53 errors / 64
events; 2,157 tests / 0 failed (baseline 2,144 at S11; +11 = the G-212
suite, +2 = the domain unit tests); contract-check 16,542 / 0 failed
(delta +71 vs S11: the op's registry + MCP tool + wire + per-op schema +
fixture surface). `memory.rule_search` delivered (ADR-111): deterministic
condition evaluation over the compiled conditions (a hit = every clause
holds; a clause over an unsupplied field is undecidable and keeps its
rule out of the hits — fail-closed), the hybrid arm (a `query.text` with
a wired embedder ranks the non-matching rules by similarity to the rule's
rendered conditions; a full match outranks its own fuzzy arm; offline the
deterministic arm stands alone, labeled `mode: hybrid|deterministic`), and
complete provenance on every hit (rule id, compiled version, the matched
conditions). The rule index is a derived projection, rebuilt on demand and
on every `rule_compile`, never canonical data
2026-12-06 19:03: S12-S13 done — 226 ops / 37 scopes / 53 errors / 64
events; 2,172 tests / 0 failed (baseline 2,157 at S12; +6 = the
`ukma-security` unit tests, +8 = the G-213 suite); contract-check 16,789
/ 0 failed (delta +247 vs S12: the four ops' registry + MCP tool +
per-op schemas + fixture surface). The four group operations delivered
(ADR-112): `system.group_create` / `group_list` / `group_delete` /
`group_members` (all `system:key_admin`), tenant-scoped like the users
(a cross-tenant call is a named FORBIDDEN, the list NOT_FOUND rather
than empty), with the audited lifecycle (`group.create` / `group.delete`
/ `group.member.add` / `group.member.remove`; a re-add is idempotent and
not re-audited; a non-empty delete is FORBIDDEN naming the group and its
member count; an empty delete removes the group's grants; group ids are
never reused). The ADR-112 grant order is the load-bearing semantics: an
active direct grant wins, a recorded direct revocation dominates the
group grants (it is a negative decision, not an absence), a fresh direct
grant on the same region is a newer decision, and a revoked group grant
simply stops matching — it casts no shadow. Group membership is the only
path into the grants, so removing a member revokes exactly the inherited
region and nothing else; the direct grants are untouched. The `acl_grant`
op gained the optional `group` field, and the gateway's user-level
visibility resolves through `Directory::can` so group membership
participates in namespace visibility.
2026-12-06 19:28: S12-S14 done — 231 ops / 37 scopes / 53 errors / 64
events; 2,182 tests / 0 failed (baseline 2,172 at S13; +4 = the
`ukma-security` unit tests, +6 = the G-214 suite); contract-check 17,096
/ 0 failed (delta +307 vs S13: the five ops' registry + MCP tool +
per-op schemas + fixture surface). The five operations delivered
(ADR-112, INV-20): `system.template_list` / `template_get` /
`template_publish` / `template_delete` (the per-memory-type tri-state:
the four seeded deployment defaults -> an account's published override ->
delete restores the default; the effective value is source-labelled
`override` / `default` and falls back to the default for an unknown
account) and `system.user_freeze` (the soft-lock state machine UNFROZEN
-> FROZEN -> UNFROZEN; a frozen user's write operations are USER_FROZEN,
naming the user, while their reads still pass and the data stays
intact; re-freeze / re-unfreeze are idempotent and not re-audited; the
transition is audit-trailed). All five are `system:key_admin`; a
cross-tenant write is FORBIDDEN naming the account and a cross-tenant
read is NOT_FOUND; a malformed template (trust above 100), an unknown
kind / account / user, and a delete with no override are named refusals;
an unknown action and a cross-account user are INVALID_ARGUMENT naming
them.
2026-12-06 19:42: S12-S15 done — 231 ops / 37 scopes / 53 errors / 64
events; 2,182 tests / 0 failed (unchanged from S14 — the Python SDK
adds no Rust tests); contract-check 17,096 / 0 failed (delta 0 vs
S14 — no new ops). The 4th SDK surface delivered (ADR-113,
stdlib-only, pip `ukma-sdk`): the single-source generator now emits
Rust / MCP / TS / Go / Python — one typed request / response dataclass
pair + one client method per operation (231 ops), never hand-written
(the pytest gate and the CI diff gate both assert the codegen
regeneration is byte-identical). UkmaClient is the sync, HTTP-surface
client with envelope semantics per the ADR-076 pattern (an envelope
client, not a second protocol): authentication, envelope
(de)serialization, error mapping to the closed code set (`safe_message`),
and retries that apply only to idempotency-required ops (a transient
5xx on any other op is mapped, not retried); an unregistered operation
is a named NOT_FOUND refusal. The pytest gate runs one round-trip per
op over a loopback fixture server (full 231-op coverage) and pins the
error mapping + the idempotent-only retry behaviour. The CI job marks
`sdk: skipped (no parity claim)` when Python is absent (the ADR-099
pattern).
2026-12-06 20:00: S12-S16 done — 231 ops / 37 scopes / 53 errors / 64
events; 2,186 tests / 0 failed (2,182 at S15 + 4 = the G-216 parity
suite); contract-check 17,096 / 0 failed (delta 0 vs S15 — no new
ops). The 48 operations added in Phase 12 (S01..S14; S15 adds no
ops) are aligned on every surface, proven by the surface-parity
gate: each of the 48 is asserted against three *distinct* surface
artifacts — the CLI resolves it through the CLI's own path (`ukma
call <op>` / `--run-tool <op>` via `ukma_cli::resolve_tool`); the
HTTP surface (the op's spec in the `OPERATIONS` table the gateway
consumes) declares a well-formed `POST /api/v1/<domain>/<op>` route;
and the MCP surface has the tool in the manifest with a well-formed
name, a non-empty description in `tool-manifest.json`, and the
composed on-disk input schema file. Because the three surfaces
project from the single operation registry, a miss here means a
surface lost its projection. The TS / Go codegen is byte-identical on
regeneration (the diff gate); the README status table is updated to
the Phase 12 numbers with the honest-boundary section completed
(gateway v1 non-streaming; the snapshot is not a backup; the reindex
determinism condition; the freeze soft lock; the Python SDK
stdlib-only); and the benchmark regression (the sample arm) is
reproducible (the two-run report diff is empty).
2026-12-06 20:16: S12-S17 done — 231 ops / 37 scopes / 53 errors / 64
events; 2,186 tests / 0 failed (201 suites; unchanged from S16 — the
closure adds no new ops or tests, it adjudicates the numbers and closes
the spec); contract-check 17,096 / 0 failed (delta 0). The registry is
closed at 1.6.0 SCHEMA_CLOSED with the final numbers adjudicated here
(ADR-100): 231 / 37 / 53 / 64 (per ADR-075 the registry's measured
`counts` block is the single source of truth, so the planning estimate
231/37/45/60 is retired). The spec_version 1.5.0 -> 1.6.0 bump was
applied consistently across the four contract registries, the four
runtime version constants (the MCP manifest / health / capabilities /
bench report, the desktop stub server) and their test assertions, the
status-file meta and the regenerated tool-manifest. The change is
additive-only: api_major stays 1, the closed sets stay closed, and the
wire envelope's api_version label stays at its v1.2.3 base (the gateway
validates major == 1 only). The wire schema is up to date (regeneration
+ `--check`); the TS / Go / Python codegen is byte-identical on
regeneration (the diff gate); the claim-level derivation (G-218) and the
coverage matrix hold. The full gate re-run in one pass re-verifies every
done claim: 2,186 / 0 across 201 suites, contract-check 17,096 / 0,
wire schema up to date. This is a reconciliation, not a feature: the
Python SDK (S15) already declared `__spec__ = "1.6.0"`; the closure
brings the registry's declared version in line with the surface that
already shipped.

## Slice status

| Slice | Title | WS | Status | Gate | Estimate (pd) | Notes |
|---|---|---|---|---|---:|---|
| S12-S00 | Baseline adjudication + registry expansion skeleton | WS-0 | done | G-200 | 2 | 2026-12-05: baseline re-verified (the registry had grown to 48 errors / 52 events; ADR-100 estimate corrected to 231/37/53/64); ADR-100..113 accepted; code landing = memory-domain crate; 4 scopes / 5 errors / 12 events reserved; README fixed |
| S12-S01 | Gateway: upstream CRUD + test + import-vlm (P0) | WS-A | done | G-201 | 8 | 2026-12-05: 7 ops implemented in the memory-domain crate (service/gateway.rs); fail-closed key storage (names UKMA_ENCRYPTION_KEY); real HTTP probe; key never renders (INV-18); 9/9 G-201 suite |
| S12-S02 | Gateway: context-profile policy + overview (P0) | WS-A | done | G-202 | 6 | 2026-12-06: 5 ops implemented (profile ×4 + overview); fail-closed validation (ghost upstream / cycle / zero budget); budget executor (BUDGET_EXCEEDED hard-refuse; missing profile GATEWAY_UNAVAILABLE); overview names every deployment gap (INV-06); 11/11 G-202 suite |
| S12-S03 | Gateway: keys + capture + logs + data purge (P0) | WS-A | done | G-203 | 8 | 2026-12-05: 6 ops implemented (key ×3 + capture-reset + logs + data-purge); secret sealed at rest, rendered exactly once (a replay returns null; a differing payload IDEMPOTENCY_CONFLICT); fail-closed naming UKMA_ENCRYPTION_KEY; captured bodies privacy-redacted (M9-S08) before the log; admin-only reset/purge; 11/11 G-203 suite |
| S12-S04 | Gateway: proxy data plane (P0) | WS-A | done | G-204 | 10 | 2026-12-06: proxy data plane implemented in memory-domain (service/gateway.rs, 3,136 lines under the 3,200 cap); Bearer fail-closed (one message, no tenant leak); budget-before-routing (BUDGET_EXCEEDED); primary + deduped fallback chain (401/403/connect-failure advances; exhausted = UPSTREAM_UNREACHABLE naming the chain); usage + masked log; streaming honestly refused (not-supported-v1); UKMA_LLM_VIA_GATEWAY loopback arm; 8/8 G-204 suite; 0 registry ops |
| S12-S05 | Snapshot: commit / log / versions / show (P1) | WS-B | done | G-205 | 8 | 2026-12-06 12:02: 4 ops (commit/log/versions/show) + the ignore type; content-addressed (id = sha256(manifest), ADR-105), append-only immutable manifests, commit idempotent (re-commit of the same revision graph = no-op); cross-domain (namespace+document+memory) in the manifest; 7+5+4+6 = 22 tests |
| S12-S06 | Snapshot: diff / diff-paths / ignore (P1) | WS-B | done | G-206 | 6 | 2026-12-06 12:02: 3 ops (diff / diff_paths / ignore_rules get\|set\|clear) + pagination; three-way delta (added/changed/removed/tombstoned) over the content-addressed revision graph + deletion ledger; anchored-glob ignore (set = full replacement, clear = empty) increments ignore_rules_version on the next commit; 5+5 = 10 tests |
| S12-S07 | Snapshot: restore (P1) | WS-B | done | G-207 | 10 | 2026-12-06 12:02: restore op (ADR-106); three-way delta + apply; rollback arm (partial failure -> full rollback -> retry succeeds); idempotent replay; restored_from marker (the restore commits, parent = pre-restore HEAD); revives a URI tombstoned during B but present in A; SNAPSHOT_RESTORE_INCOMPLETE fail-closed; 6 tests |
| S12-S08 | reindex (document + system scope) (P1) | WS-C | done | G-208 | 6 | 2026-12-06 15:07: 2 ops implemented (document.reindex synchronous 3-mode; system.reindex job-tracked cancellable pass with per-doc containment, checkpoint, per-URI reporting); source-404 fail-closed leaves the index untouched; determinism arm holds (LLM unwired, byte-identical); 15/0 G-208 suite + 15/0 the crate test binary |
| S12-S09 | Content metadata: set_tags / batch / attrs + the search filter (P2) | WS-D | done | G-209 | 6 | 2026-12-06 15:43: 3 ops implemented (set_tags / batch_set_tags / set_attrs, replace semantics, `document:index`-gated + own-scope); the additive search filter (all tags AND all key=value; empty = no-op); a re-set of the same set is an honest no-op (changed = false, etag unchanged) and the minted etag of a changed write is the document's etag from then on; a batch's per-URI failure is contained and renamed; schema-level failures reject the whole batch; caps (32 tags / 4 KiB / 50 URIs) are RESOURCE_LIMIT; `ukma.*` is INVALID_SCHEMA; metadata survives a reindex (its etag re-mints the metadata revision); 9/0 G-209 suite; contract-check 15,952/0 |
| S12-S10 | FS completion: copy / mkdir / attrs (P2) | WS-E | done | G-210 | 8 | 2026-12-06 17:04: 4 ops implemented (copy / mkdir / set_attrs / get_attrs); the 3-part etag (content + attrs revision, opaque CAS — no compatibility break); copy two-phase vector-first + rollback (INV-12), trees independent (fresh revisions); mkdir structural (no vector sync — the ADR-080 MKCOL-via-write refinement), re-MKCOL a no-op and on a file a named 409; set_attrs the ADR-108 mirror (minted etag = the resource's etag, event only when changed); get_attrs never leaks existence; the 3 events emitted; WebDAV MKCOL→`namespace.mkdir`, PROPFIND exposes attrs, LINK_STATE_CONFLICT→409; 25/0 G-210 suite; 11/0 WebDAV (9+3); contract-check 16,257/0 |
| S12-S11 | Skill completion: find / validate / audit (P2) | WS-F | done | G-211 | 6 | 2026-12-06 18:05: 3 ops (find / validate / audit); validate deterministic (no model call; a failing document is 200 + `violations[]`, never an error code); find two-arm with the honest `mode` label (semantic when the embedder is wired + corpus embedded; lexical otherwise, incl. on embed failure), one-batch embed, L0 by progressive disclosure; audit append-only (one entry per write, owner = last writer), persisted per record, the find index derived (never canonical); 16/0 G-211 suite; contract-check 16,471/0 |
| S12-S12 | rule_search (P2) | WS-G | done | G-212 | 4 | 2026-12-06 18:39: 1 op implemented (`memory.rule_search`); the T1 evaluator total over 6 fields × 5 operators (60 pinned unit cases; a clause over an unsupplied field is undecidable — fail-closed, INV-06); the op + the provenance type (rule id, compiled version, the structured matched conditions); the hybrid arm (query.text + wired embedder; a full match outranks its own fuzzy arm; offline falls back to the deterministic arm, honestly labeled `mode: hybrid|deterministic` — usable without an LLM); the rule index is derived, never canonical; 11/0 G-212 suite; contract-check 16,542/0 |
| S12-S13 | Admin completion: groups (P2) | WS-H | done | G-213 | 6 | 2026-12-06 19:03: 4 ops delivered (`system.group_create` / `group_list` / `group_delete` / `group_members`, all `system:key_admin`); ADR-112 grant order implemented (an active direct grant wins; a recorded direct revocation dominates the group grants; a fresh direct grant is a newer decision; a revoked group grant stops matching, casting no shadow); the audited lifecycle (a non-empty delete FORBIDDEN naming the group + count; ids never reused); the `acl_grant` `group` field; the gateway's user-level visibility through `Directory::can`; 8/0 G-213 suite; 2,172/0 workspace; contract-check 16,789/0 |
| S12-S14 | Admin completion: memory-templates + user freeze (P2) | WS-H | done | G-214 | 6 | 2026-12-06 19:28: 5 ops delivered (`system.template_list` / `template_get` / `template_publish` / `template_delete` the per-memory-type tri-state + `system.user_freeze` the soft-lock state machine, all `system:key_admin`); the effective value is source-labelled `override` / `default`; a frozen user's writes are USER_FROZEN (reads still pass, the data stays intact); the transition is audit-trailed, idempotent; 6/0 G-214 suite; 2,182/0 workspace; contract-check 17,096/0 |
| S12-S15 | Python SDK: codegen + core + the pytest gate (P1) | WS-I | done | G-215 | 12 | 2026-12-06 19:42: the 4th SDK surface (ADR-113, stdlib-only, pip `ukma-sdk`); the single-source generator now emits Rust / MCP / TS / Go / Python (one typed request / response dataclass pair + one client method per op, 231 ops, never hand-written — the pytest gate + the CI diff gate assert the codegen regeneration is byte-identical); UkmaClient (sync HTTP surface, envelope per the ADR-076 pattern, error mapping to the closed code set, retries only for idempotency-required ops, unregistered op -> a named NOT_FOUND); 6/0 G-215 suite (231-op round trip over the loopback fixture + codegen byte-identical + error mapping + idempotent-only retry); 2,182/0 workspace (unchanged); contract-check 17,096/0 (delta 0) |
| S12-S16 | Full surface closure + e2e + the benchmark regression | WS-J | done | G-216 | 8 | 2026-12-06 20:00: the 48 Phase 12 ops (S01..S14) aligned on every surface — CLI (`ukma call <op>` / `--run-tool <op>` through the CLI's own `resolve_tool`), HTTP (the op's spec declares a well-formed `POST /api/v1/<domain>/<op>` route), MCP (tool in the manifest + a non-empty `tool-manifest.json` description + the on-disk input schema file); TS / Go codegen byte-identical on regeneration (the diff gate); the README status table + honest boundary updated to the Phase 12 numbers (231 / 37 / 53 / 64; 17,096; 2,182/200); the benchmark regression (the sample arm) reproducible (the two-run report diff empty); 4/0 G-216 suite; 2,186/0 workspace (201 suites); contract-check 17,096/0 (delta 0) |
| S12-S17 | Contract closure + claim-level derivation | WS-ALL | done | G-217 / G-218 | 4 | 2026-12-06 20:16: registry closed at 1.6.0 SCHEMA_CLOSED; the final numbers adjudicated here (ADR-100) at 231 / 37 / 53 / 64 (the planning estimate 231/37/45/60 retired per ADR-075 — the registry's measured `counts` block is the single source of truth); the spec_version 1.5.0 -> 1.6.0 bump applied additively-only across the four registries, the runtime constants, the test assertions, the status-file meta and the regenerated tool-manifest (api_major stays 1, closed sets unchanged in count, the wire envelope's api_version label stays at its v1.2.3 base); wire schema up to date; TS / Go / Python codegen byte-identical; claim-level derivation (G-218) + coverage matrix hold; 2,186/0 workspace (201 suites, unchanged); contract-check 17,096/0 (delta 0) |

Total estimate: **124 person-days**.

## Named deviations

- **S12-S00 baseline re-verification (2026-12-05):** the plan draft's baseline
  (40 errors / 48 events) was stale; the live registries at HEAD 7b01dcb
  carry 48 error codes / 52 event types. ADR-100's estimate was corrected
  from 231/37/45/60 to **231/37/53/64** (ops/scopes unchanged). No slice
  scope changed.
- **S12-S00 code-landing adjudication:** the plan left "a new in-workspace
  zero-third-party-dep crate vs ukma-composition" open. Decided: **the
  memory-domain crate** (`service/gateway.rs`, `service/snapshot.rs`),
  following the established `live` (ADR-081) and `peers` (ADR-097) pattern;
  `ukma-composition` stays dedicated to the LLM composition adapter
  (ADR-090). No new crate, SBOM-neutral (INV-15).
- **S12-S06 ignore op name:** the plan's `new_ops` listed `system.snapshot_ignore`;
  the implemented (and registered) op is `system.snapshot_ignore_rules` (the
  manifest field is `ignore_rules_version`). The `_rules` suffix was adopted
  because the op operates on the ignore-rule *set* (get | set-as-full-replacement
  | clear); the plan name is treated as a shorthand. The 8 registered
  `system.snapshot_*` ops are commit / log / versions / show / diff / diff_paths /
  ignore_rules / restore.

## Open items (carried, do not block this phase)

- M9-S16-T8: published corpora licensing (deferred since Phase 9); the
  S12-S16 benchmark regression proceeds on the `corpus: sample` arm.
- S11-S01 (Phase 11, `partial`): the canonical schema/fixture/README llm block
  is backfilled 2026-12-10; no Phase 12 dependency on it.
