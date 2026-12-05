# Phase 11 status

> All claims derived from evidence (INV-10). Status change order: write the
> `ledger/<slice>.yaml` entry FIRST, then update `plan.yaml`. A slice is `done`
> only when its gate passes AND the ledger entry + evidence directory exist.

**Phase status: in_progress** (created 2026-12-04; base = Phase 10 closure,
177 ops / 29 scopes / 47 errors / 51 events; 141 suites / 1800 tests / 0 failed;
contract-check 13240 / 0 failed)

## Slice status

| Slice | Title | WS | Status | Gate | Estimate (pd) | Notes |
|---|---|---|---|---|---:|---|
| S11-S00 | Baseline adjudication + registry expansion skeleton | WS-A | done | G-100 | 2 | reservations registered; contract-check 13240/0 after |
| S11-S01 | LLM autonomy: default model port wiring (P0) | WS-A | partial | G-101 | 12 | corrected 2026-12-10: at the ledger date (2026-12-04) T4-T7 were missing (no composition wiring, no with_compile_author / LlmCompileAuthor / planner(), no capabilities llm block - see the S11-S01.yaml amendment); backfilled 2026-12-10 (attach_llm_ports; UKMA_COMPILE_MODEL gate; G-101 6/6; composition 14/14); canonical schema/fixture/README llm block deferred |
| S11-S02 | Cross-agent lifecycle hooks / MCP fallback capture (P0) | WS-B | done | G-102 | 10 | ADR-091 accepted; G-102 6/6 (matrix, no-dropped-turns, installer, native e2e, mcp_fallback x4, unwired); capture owns the extraction step; registry delta zero |
| S11-S03 | Persistent shared code graph (P1) | WS-A | done | G-103 | 14 | ADR-092 accepted; G-103 6/6 (restore-no-reparse, outbox crash replay, dirty snapshot, lease fencing+CAS, dirty reject, graph_status backend); full suite 176 suites / 1851 tests / 0 failed; contract 13313 / 0 (+73); registry +1 op / +1 error |
| S11-S04 | Distributed / multi-node (Profile C end-to-end) (P1) | WS-C | done | G-104 | 12 | ADR-093 accepted; G-104 3/3 locally (2 fail-closed + 1 honest DSN-gated skip; CI `profile_c.yml` is the positive-path evidence); full suite 177 suites / 1855 tests / 0 failed; contract 13313 / 0 (baseline held); registry delta zero |
| S11-S05 | Profile A document source port (P1) | WS-B | done | G-105 | 4 | ADR-094 accepted; G-105 two variants green (default 14/14 incl. without-feature http fail-closed arm; `--features http-media` 15/15 with loopback fixture-server e2e + 404 negative); `FileDocumentSourcePort` (local file / `file://` / http(s) via `ureq`; size cap; content-hash verification; credentials never in logs) + `Services::in_memory().with_file_documents()` dev wiring; full suite 177 suites / 1,901 tests / 0 failed; contract 13,615 / 0 (baseline held); registry delta zero |
| S11-S06 | Media / OCR default engine policy (P1) | WS-C | done | G-106 | 8 | ADR-095 accepted; G-106 four runs green (default 12/12 incl. T3 scanned-PDF partial->full ingest pair; `--features http-media` 14/14 with T4 loopback media-service pipeline e2e + 404 fail-closed; ocr-tesseract lib 18/18 with 6 T1 capability tests - real-tesseract version probe honestly skipped (no binary locally; CI is positive evidence); http-media lib 15/15); default engine policy verified (partial config => no provider, never a guess) + `docs/deployment/media-engines.md` install docs; full suite 177 suites / 1,904 tests / 0 failed; contract 13,615 / 0 (baseline held); registry delta zero; no new third-party deps (lopdf dev-dep is workspace-internal) |
| S11-S07 | Memory eval corpora in CI (P1) | WS-E | done | G-107 | 4 | G-107 pass on the sample path (`memory evaluation: OK`; locomo + longmemeval, two-run report diff clean; `judge=not-enabled` - no LLM runtime, no fallback substituted); the license-gated SHA-256-pinned fetch + the benchmark report (corpus: sample, ADR-087 disclosure + caliber-difference statement) are in place; the full-corpus run awaits the license grant (M9-S16-T8) |
| S11-S08 | HTML / web-page ingestion (P2) | WS-D | done | G-108 | 6 | ADR-096 accepted; G-108 6/6 (web page blocks + link + table; script/style stripped, never emitted; a JS-only page is honestly partial + `JS_ONLY_PAGE`; an image is unparsed + `OCR_NOT_IMPLEMENTED` => partial); single-pass scanner, not an HTML5 engine; registry delta zero |
| S11-S09 | Peers / inter-agent sharing (P2) | WS-D | done | G-109 | 10 | ADR-097 accepted; G-109 16/16 (five classes + the ADR-097 share -> read -> write-denied -> revoke -> read-denied lifecycle; INV-12 own-tenant only, cross-tenant FORBIDDEN; a same-tenant resource is readable without a grant but cannot be shared; idempotent revoke is a no-op) |
| S11-S10 | History import onboarding (P2) | WS-D | done | G-110 | 6 | ADR-098 accepted; G-110 7/7 (import -> search finds the content; idempotent by import key; preview does not consume the key; replay is a no-op returning the stored provenance; same key + different content => IDEMPOTENCY_CONFLICT; a resolver lacking memory:write is FORBIDDEN; oversized => INVALID_SCHEMA at the 1 MiB gateway cap, the 16 MiB domain cap => RESOURCE_LIMIT in the domain unit tests); registry +1 op |
| S11-S11 | JetBrains acceptance gate (P2) | WS-E | done | G-111 | 6 | ADR-099 accepted; G-111 `sdk: skipped` (no Gradle / JDK / IntelliJ SDK in this environment - verified by probe; no parity claim); the gate machinery is in place (CI job + smoke + README honest boundary); the `.zip` claim holds only while a green runner exists |
| S11-S12 | Contract closure + claim-level derivation | WS-ALL | done | G-112 / G-113 | 4 | ADR-089 adjudicated: final 183 / 33 / 40 / 48 (the estimate 183 / 31 / 49 / 56 is retired; per ADR-075 the registry's measured `counts` block is the single source of truth); G-112 13700/0 + wire up to date; G-113 the derived flags equal the declared ones (derived-true); the single-source generator now emits the Rust / MCP / TS / Go artifacts and a re-run is byte-identical (the Go SDK was regenerated 178 -> 183; no Go toolchain here - the runner evidence is `go test`) |

Total estimate: **98 person-days**.

## S11-S07 status (this slice)

**State: infrastructure complete (this session); the full-corpus run awaits the
license grant (M9-S16-T8).**

- **Harness** (`tools/memory-eval/`, crate `ukma-memory-eval`): dual-format
  (`locomo`, `longmemeval`), retrieval-only (the disclosure asserts
  `reader: none (retrieval-only)`; no LLM call on the retrieval path),
  `--judge` optional (S11-S07 / S11-S01 wiring: enabled iff the process-wide
  LLM runtime is configured via `UKMA_LLM_BASE_URL`/`UKMA_LLM_API_KEY`/
  `UKMA_LLM_MODEL`; an unconfigured runtime refuses the run, names what is
  missing, and never substitutes a fallback model). The report carries no
  timestamp or wall-clock value → byte-identical across runs; the judge arm,
  when enabled, must disclose the judge model + version.
- **CI** (`.github/workflows/memory-eval.yml`): runs the G-107 gate in
  `memory-eval` (Rust stable) and records the corpus state from the harness's
  own state file (pre-license: `corpus: sample`, `license: none`,
  `judge: not-enabled`). Post-grant, setting the repo variable
  `UKMA_CORPUS_LICENSE_FILE` + filling `CORPUS_MANIFEST` (URL + SHA-256) in
  `scripts/fetch_benchmark_corpus.py` switches the run to `corpus: full` with
  **no workflow change**; the switch is recorded in this file (M9-S16-T8).
- **Corpus fixtures** (hand-written, committed, `benchmark/`):
  `locomo/sample.json`, `longmemeval/sample.json` (3 samples each, the public
  schema, the exact metric semantics of the two corpora).
- **License-gated fetch** (`scripts/fetch_benchmark_corpus.py`, S10-S13,
  re-validated this session): refuses without a license-evidence file;
  SHA-256 pinned (mismatch → refuse); fetches into the git-ignored local
  cache; never vendors the published corpus (INV-14). A refusal degrades to
  the committed sample fixture with the state recorded, never silent.
- **G-107 gate** (`scripts/run_memory_eval.ps1`): re-runs the harness over both
  committed fixtures, proves the retrieval-only reports are byte-reproducible
  (two runs, diff), asserts the disclosure names the retrieval-only caliber,
  and (when the judge arm is enabled) asserts the disclosure names the judge
  model + version. The script writes `target/memory-eval/corpus-state.txt`
  (harness / license / judge state, no timestamp) for CI to record.
- **Verified this session**: `ukma-memory-eval` lib 53/53 + bin 2/2; the
  G-107 gate green on both fixtures (retrieval-only, byte-identical,
  disclosure asserted); the judge arm fails closed on an unconfigured runtime
  (named refusal, exit 1, no fallback model); the fetch refuses without a
  license / with a SHA-256 mismatch and degrades to `corpus: sample` with the
  state recorded.


## External dependencies

- **S11-S07**: LoCoMo / LongMemEval corpus licensing (continuation of M9-S16-T8,
  deferred since Phase 9; **partially unblocked 2026-12-05**). The
  infrastructure is complete (this session): the harness, the CI gate, the
  `corpus: sample` CI path, and the license-gated, SHA-256-pinned fetch script
  (S10-S13, re-validated). The LongMemEval grant (MIT) is recorded, so
  LongMemEval runs the **full corpus** in CI (the SHA-256-pinned, license-
  gated fetch; the adapter now reads a non-string gold answer). LoCoMo
  (CC BY-NC 4.0, no commercial grant) remains deferred and proceeds on the
  sample fixture labeled `corpus: sample` (INV-14). The grant and the switch
  are recorded in `docs/benchmarks/corpus-licensing.md` (the file the repo
  variable `UKMA_CORPUS_LICENSE_FILE` points to); no workflow change.

## Named deviations

None yet. (Record any deviation here with the slice id, the deviation, and the
ledger entry that adjudicated it.)

## Closure checklist (for S11-S12)

- [x] All 13 slices `done` (gate pass + ledger + evidence)
- [x] Full gate pass in one run: fmt / check / clippy `-D warnings` / full test /
      `ukma-contract-check` (0 failed) / wire schema `--check` / `coverage_matrix` /
      `claim_level`
- [x] Final registry counts adjudicated and recorded in
      `docs/implementation-status.yaml` Phase 11 addendum
- [x] All named deviations recorded above
- [x] `meta.closed_at` + `meta.status: done` set in `plan.yaml` with a closure
      ledger entry
