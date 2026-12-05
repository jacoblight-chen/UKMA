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
| S11-S01 | LLM autonomy: default model port wiring (P0) | WS-A | done | G-101 | 12 | ADR-090 accepted; G-101 6/6 (5 classes + e2e); registry delta zero |
| S11-S02 | Cross-agent lifecycle hooks / MCP fallback capture (P0) | WS-B | done | G-102 | 10 | ADR-091 accepted; G-102 6/6 (matrix, no-dropped-turns, installer, native e2e, mcp_fallback x4, unwired); capture owns the extraction step; registry delta zero |
| S11-S03 | Persistent shared code graph (P1) | WS-A | done | G-103 | 14 | ADR-092 accepted; G-103 6/6 (restore-no-reparse, outbox crash replay, dirty snapshot, lease fencing+CAS, dirty reject, graph_status backend); full suite 176 suites / 1851 tests / 0 failed; contract 13313 / 0 (+73); registry +1 op / +1 error |
| S11-S04 | Distributed / multi-node (Profile C end-to-end) (P1) | WS-C | done | G-104 | 12 | ADR-093 accepted; G-104 3/3 locally (2 fail-closed + 1 honest DSN-gated skip; CI `profile_c.yml` is the positive-path evidence); full suite 177 suites / 1855 tests / 0 failed; contract 13313 / 0 (baseline held); registry delta zero |
| S11-S05 | Profile A document source port (P1) | WS-B | done | G-105 | 4 | ADR-094 accepted; G-105 two variants green (default 14/14 incl. without-feature http fail-closed arm; `--features http-media` 15/15 with loopback fixture-server e2e + 404 negative); `FileDocumentSourcePort` (local file / `file://` / http(s) via `ureq`; size cap; content-hash verification; credentials never in logs) + `Services::in_memory().with_file_documents()` dev wiring; full suite 177 suites / 1,901 tests / 0 failed; contract 13,615 / 0 (baseline held); registry delta zero |
| S11-S06 | Media / OCR default engine policy (P1) | WS-C | done | G-106 | 8 | ADR-095 accepted; G-106 four runs green (default 12/12 incl. T3 scanned-PDF partial->full ingest pair; `--features http-media` 14/14 with T4 loopback media-service pipeline e2e + 404 fail-closed; ocr-tesseract lib 18/18 with 6 T1 capability tests - real-tesseract version probe honestly skipped (no binary locally; CI is positive evidence); http-media lib 15/15); default engine policy verified (partial config => no provider, never a guess) + `docs/deployment/media-engines.md` install docs; full suite 177 suites / 1,904 tests / 0 failed; contract 13,615 / 0 (baseline held); registry delta zero; no new third-party deps (lopdf dev-dep is workspace-internal) |
| S11-S07 | Memory eval corpora in CI (P1) | WS-E | proposed | G-107 | 4 | external: corpus licensing (M9-S16-T8); proceeds on `corpus: sample` |
| S11-S08 | HTML / web-page ingestion (P2) | WS-D | proposed | G-108 | 6 | — |
| S11-S09 | Peers / inter-agent sharing (P2) | WS-D | proposed | G-109 | 10 | INV-12 own-tenant only |
| S11-S10 | History import onboarding (P2) | WS-D | proposed | G-110 | 6 | — |
| S11-S11 | JetBrains acceptance gate (P2) | WS-E | proposed | G-111 | 6 | no SDK => `sdk: skipped`, no parity claim |
| S11-S12 | Contract closure + claim-level derivation | WS-ALL | proposed | G-112 / G-113 | 4 | est. final 183 / 31 / 49 / 56 |

Total estimate: **98 person-days**.

## External dependencies

- **S11-S07**: LoCoMo / LongMemEval corpus licensing (continuation of M9-S16-T8,
  deferred since Phase 9; S10-S13 built the license-gated, SHA-256-pinned fetch
  script and the `corpus: sample` CI path). Until a license grant (or a
  license-free substitute corpus in equivalent format) is recorded, S11-S07
  proceeds on sample fixtures labeled `corpus: sample` (INV-14).

## Named deviations

None yet. (Record any deviation here with the slice id, the deviation, and the
ledger entry that adjudicated it.)

## Closure checklist (for S11-S12)

- [ ] All 13 slices `done` (gate pass + ledger + evidence)
- [ ] Full gate pass in one run: fmt / check / clippy `-D warnings` / full test /
      `ukma-contract-check` (0 failed) / wire schema `--check` / `coverage_matrix` /
      `claim_level`
- [ ] Final registry counts adjudicated and recorded in
      `docs/implementation-status.yaml` Phase 11 addendum
- [ ] All named deviations recorded above
- [ ] `meta.closed_at` + `meta.status: done` set in `plan.yaml` with a closure
      ledger entry
