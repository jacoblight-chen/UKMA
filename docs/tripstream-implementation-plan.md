# UKMA Tri-Stream Integration — Implementation Plan

**Status: PLAN (nothing in this document is executed evidence).**
Governing document for porting, integrating, and optimizing the designs of
three upstreams into UKMA. Machine-readable progress state lives in
[`tripstream-state.yaml`](tripstream-state.yaml) — **that file is the single
source of truth for "where are we"**; this document is the specification of
"what done means". The codegraph-ai track's existing S0/S2 evidence
(`upstream-baseline-report.md`, `s2-status.md`, `s2-parity-report.yaml`,
`s2_coverage.rs`) is **untouched** by this program.

Honest boundary (INV-11): every status word in this program has a fixed
meaning (§7). "Identified" is not "ported". A claim without an executed
command + log path + gate result is not a claim.

---

## 1. Purpose and scope

**Goal:** UKMA becomes the single vehicle carrying the *designs* of:

| Stream | Upstream | What UKMA takes from it |
|---|---|---|
| **A** | `codegraph-ai/CodeGraph` (Apache-2.0) | code-graph core (already 38/38 ported) + residual depth (call edges, Pro tools, embedding models) |
| **B** | `colbymchenry/codegraph` (MIT) | unique code assets: 15 languages, cross-language bridging, 20+ framework routes, FTS5/SQLite/npm-API, the ~100K-line resolution engine |
| **C** | `volcengine/OpenViking` (AGPL-3.0) | context-database semantics: L0/L1/L2 layered context, `viking://` virtual-filesystem semantics, directory-scoped retrieval, session→artifact compilation, skills registry |

**In scope:** design/contract/data-model ports with golden parity, per
UKMA's existing migration discipline (ledger slice → port → golden test →
three-way gate agreement). **Out of scope:** copying AGPL code (§4, D6),
re-running Track A's 38/38, commercial Pro *subscription* features (README
honest boundary: pro-*compatible* re-implementation only).

## 2. Upstream pins (as of 2026-12-06, all locally checked out, all clean)

| Stream | Checkout | Pin | Pin date | License | Baseline state |
|---|---|---|---|---|---|
| A | `E:\memory\codegraph-ai` | `ae4b2e5` (HEAD; migration pin `590c2ca`) | 2026-11-15 / 2026-10-05 | Apache-2.0 | **EXECUTED** (S0 report, Run 4, 2026-10-25) |
| B | `E:\memory\codegraph` | `2571b3d1` | 2026-12-05 | MIT | **IDENTIFIED, NOT EXECUTED** (G0-B pending) |
| C | `E:\memory\OpenViking` | `1ba89eaff` | 2026-12-05 | AGPL-3.0 | **IDENTIFIED, NOT EXECUTED** (G0-C pending) |

All three repos are **outside** the UKMA repo (ADR-025 dual-repo rule).
Both CodeGraph repos are cross-verified independent (no shared code or
history; `upstream-registry.yaml → independence_evidence`). OpenViking is
independent of both (no CodeGraph reference observed at its pin).

### 2.1 Stream C profile (read-only inspection at pin `1ba89eaff`, 2026-12-06)

- **What it is:** "The Context Database for AI Agents" — one virtual
  filesystem `viking://` for knowledge, memory, and skills; agents navigate
  with `ls`/`tree`/`read`/`write`/`grep`; every directory carries generated
  L0 (one-sentence abstract) / L1 (overview) summaries; L2 = full content on
  demand. Sessions commit to inspectable/editable Markdown memories;
  `ov compile` (VikingBot) organizes material into wiki / knowledge graph /
  report.
- **Stack:** Python core (`openviking` package, Python ≥3.10, aiohttp /
  aiosqlite / pydantic / orjson) + C++ ABI3 engine backend (CMake) + Rust
  crates (`ov_cli`, `ragfs` = Rust reimplementation of AGFS, `ragfs-python`)
  + Python gateway (`kernel.py`, `client.py`, `cli.py`, `compaction.py`,
  `capture.py`, `billing.py`, …) + VikingBot (`bot/vikingbot/`: compile,
  session, studio, channels, sandbox, …) + SDKs (Python / Go / TypeScript) +
  `agent-plugins/` (MCP `servers/` + `skills/`) + `web-studio/` + `npm/` +
  `frontend/` + `integrations/frameworks/` + benchmarks (`LoCoMo`,
  `tau2-bench` reproduction in `./benchmark`).
- **CLI (`ov`):** `status`, `add-resource`, `task status`, `ls`, `tree`,
  `find` (semantic, URI-scoped), `grep`, `config`.
- **Requires:** an external model provider (embedding model + VLM;
  Volcengine Doubao / OpenAI / Ollama / Kimi / GLM — `openviking-server init`).
- **Divergence from UKMA's 100%-local design:** noted, handled by D8.

## 3. Track → UKMA domain mapping (target locations)

UKMA registry (231 ops, SCHEMA_CLOSED, spec 1.6.0) domain counts: code 35 /
document 25 / memory 50 / namespace 7 / live 10 / peers 4 / gateway 18 /
traceability 13 / system 40 / pro 29.

| Work package | Upstream source (at pin) | UKMA target domain |
|---|---|---|
| B1 (15 langs) | `src/extraction/` per-language extractors; kernel grammars (luau, arkts, …); README 35-language table | `code-intelligence` parsers via the Track A `LanguageSpec` contract |
| B2 (bridging) | `src/graph/` bridge-edge construction (iOS/RN/Expo, Tauri) | graph domain: new edge kinds |
| B3 (frameworks) | README "20+ frameworks"; `src/` route detection | `frameworks/mod.rs` — **data-only** `FrameworkRouteSpec` additions (18 → 20+) |
| B4 (retrieval) | `src/search/` (FTS5), `src/db/` (SQLite), npm `CodeGraph` class | optional FTS5 backend; Profile C (SQLite) parity check; `sdk/` evaluation (D5) |
| B5 (resolution) | `src/resolution/` (99,726 lines / 108 files; `name-matcher.ts` 37,272) | new `resolution` module in `code-intelligence` |
| C1 (L0/L1/L2) | `viking://` `.abstract.md` / `.overview.md` / L2 model | `memory.*` (50) + `document.*` (25) — layered-summary contract |
| C2 (virtual FS) | `ov ls/tree/read/write/grep`, `viking://` URI scheme | `namespace.*` (7) — URI + navigation semantics |
| C3 (scoped search) | `ov find --uri` directory-scoped semantic search; `search` plans retrieval from session context | `memory.*`/`document.search` — scope parameter + retrieval planner |
| C4 (compilation) | VikingBot `compile` (session→Markdown memories; wiki/KB/report) | `document.*` (compile ops) + `memory.*` (session commit) |
| C5 (skills) | `agent-plugins/skills/`; skills = "how to perform tasks" | **new `skills.*` namespace or `pro.*` extension — D7** |
| C6 (federation) | OpenViking HTTP API / SDK (Py/Go/TS) | `gateway.*` / `peers.*` (4) — optional separate-process bridge |
| A-r1 (call edges) | Track A "cross-file import and call resolution at index time" | delivered by **B5** (shared engine) — A-r1 closes when B5's golden tests show `static_exact` |
| A-r2 (Pro parity) | 27 Pro tools (17 security analyzers) | gap analysis vs 29 pro-*compatible* ops; port missing semantics |
| A-r3 (models) | 4 embedding models (bge-small / jina-code-v2 / granite-97m / static) | UKMA static-embedding = `static` mode; optional ONNX adapter |

**SCHEMA_CLOSED constraint (critical):** the operation registry is closed
schema. **Every** B/C work package that adds or extends an operation goes
through the registry change process (ADR + spec_version bump + contract
checks) — never a direct registry edit. P0.5 scaffolds this.

## 4. License policy (D6 — gates ALL of Track C)

| Option | Mechanics | Consequence | Status |
|---|---|---|---|
| **C-a: clean-room design port** (default) | port contracts/data-model/semantics into UKMA's own code; **no verbatim code copying** from the AGPL checkout; ledger records design-only provenance per package | UKMA's license unaffected | allowed by default |
| **C-b: separate-process federation** | UKMA talks to an OpenViking process via its HTTP API/SDK | AGPL obligations stay on the OpenViking process; UKMA holds no AGPL code | allowed |
| **C-c: code integration** | copy AGPL code into UKMA | combined deliverable must be AGPL-3.0 (or upstream permission) | **PROHIBITED unless the user explicitly accepts AGPL for the combined deliverable** — record in state file |

Enforcement: a **code-copy detection gate** (C6-d): before any C-track
package lands, the ported source is compared against the pinned checkout;
any verbatim block above a token threshold fails the gate and is root-caused
(never silently split). Applies to all three streams (harmless for the two
permissive ones; mandatory for C).

## 5. Phase plan

Sizes are unvalidated estimates (S ≤ M ≤ L ≤ XL). Every phase: entry gate →
work packages → exit gate. A phase is `done` only when its exit gate is
recorded green with evidence (§7).

### P0 — Infrastructure (no porting) — **S**

| ID | Item | Exit criterion (evidence) |
|---|---|---|
| P0.1 | Create `upstream-lock-openviking.yaml` + `s0-openviking-baseline.md` (skeleton, same conventions as the other two locks) | files exist; YAML parses; pin `1ba89eaff` recorded |
| P0.2 | **G0-B**: execute the colbymchenry upstream test suite (npm layer + kernel); record in `s0-colbymchenry-baseline.md §6` | executed command + log path recorded; status flips to **BASELINE-EXECUTED** |
| P0.3 | **G0-C**: execute the OpenViking upstream test suite (Python + Rust crates `ov_cli`/`ragfs`/`ragfs-python`; C++ ABI3 build if the suite requires it); record in `s0-openviking-baseline.md §6` | same as P0.2; if the C++ stage is blocked, root-cause + record per S0 convention (never silently skip) |
| P0.4 | D6 decision recorded (default C-a unless the user chooses otherwise) | state file `decisions.D6` = resolved + checkpoint entry |
| P0.5 | Gate scaffolds: `b2_coverage.rs` + `c2_coverage.rs` modules (three-way agreement on empty sets — must be green on empty); ledger templates `tb2-*.yaml` / `tc2-*.yaml`; registry-change process (ADR template + spec-bump check) documented | `cargo test` green on the two new gate modules (empty-set runs); `s2_coverage` **still** green, unmodified |
| P0.6 | State file + checkpoint protocol live (this file + §8) | first checkpoint entry written by the P0 completion itself |

**P0 exit:** G0-A (already executed 2026-10-25) + G0-B + G0-C all recorded;
D6 resolved; all three gates green.

### P1 — Quick wins + core semantics — **M**

B1 (15 languages, parallelizable per language — **L**) · B3 (framework
routes, data-only — **S**) · C1 (L0/L1/L2 layered contract on memory +
document — **M**) · C2 (virtual-FS semantics on `namespace.*` — **M**).
B1 and B3 precede the C packages: B3 is data-only and unblocks framework
evidence used by C1's doc-layer tests. **P1 exit:** each package golden-
tested; `b2`/`c2` gates green; registry spec bumped via ADR.

### P2 — Bridging + retrieval + compilation — **L**

B2 (iOS/RN/Expo + Tauri edge kinds — **M**) · B4 (FTS5 backend + Profile C
parity check + D5 evaluation — **M**) · C3 (directory-scoped search +
retrieval planner — **M**) · C4 (session commit + wiki/KB/report
compilation on `document.*` — **L**). **P2 exit:** gate green; C4 fixtures
include a compiled wiki + a committed session memory (golden).

### P3 — Depth — **XL**

B5 (resolution engine, per-language, spec-contract style — **XL**) · C5
(skills registry; D7 decided at entry — **M**) · A-r2 (Pro gap analysis vs
29 pro-compatible ops; port missing semantics — **L**). **P3 exit:** B5's
first language reaches `static_exact` in a golden test (this also starts
closing A-r1); C5 + A-r2 golden-tested.

### P4 — Optimization + federation — **L**

A-r1 (call-edge depth across B5-ported languages — **L**) · A-r3 (optional
ONNX embedding adapter behind the static-embedding default — **M**) · C6
(federation decision + optional separate-process bridge on
`gateway.*`/`peers.*` — **M**). **P4 exit:** `static_exact` coverage table
per language recorded (honest: which languages, which don't); C6 decision
recorded.

### P5 — Verification & hardening — **M**

- **Code-copy detection gate** (C6-d) run over all landed B/C source
- **Benchmarks:** Track A/B code-graph golden parity (vs upstream test
  fixtures from G0); Track C memory: LoCoMo subset + tau2-bench subset
  (reproduction scripts from `./benchmark`; model availability per D8 — if
  a model is unavailable, record BLOCKED with the exact command, never
  "pass by absence")
- **License audit:** NOTICE updated (MIT notice + codegraph-ai NOTICE
  preserved; zero AGPL code — D6 evidence)
- **Regression sweep:** `s2_coverage` (38/38) + `b2` + `c2` + full UKMA
  test/contract suite, one executed run, log recorded
- **Final report** generated from the state file

**P5 exit (program done):** every work package `parity-passed`; all gates
green in one sweep; license audit clean; final report + state file say
`done` with evidence paths.

## 6. Trackability

- **State:** `tripstream-state.yaml` — phases, packages, statuses, evidence
  pointers, decisions, checkpoints. Updated *only* by the checkpoint
  protocol (§8); never edited ad hoc.
- **Ledger slices:** `docs/migration/ledger/tb2-<lang>.yaml` (Track B),
  `tc2-<feature>.yaml` (Track C) — same per-slice format as `s2-*.yaml`
  (provenance, pin date, grammar/contract ported flag, golden test refs).
- **Gates (three-way agreement, mirroring `s2_coverage.rs`):**
  - `s2_coverage.rs` — Track A, **never modified** by this program
  - `b2_coverage.rs` — registry `Ported(B)` ↔ `tb2-*.yaml` ↔ `b2-parity-report.yaml`
  - `c2_coverage.rs` — registry `Ported(C)` ↔ `tc2-*.yaml` ↔ `c2-parity-report.yaml`
  - `code-copy-detection` — §4 C6-d (C-track mandatory)
- **Upstream drift:** re-pin protocol (§8 step 3) — any pin movement is a
  recorded event, never a silent update.

## 7. Verification protocol (auditable)

Status vocabulary (fixed; mirrors Track A's convention):

| Word | Required evidence |
|---|---|
| `identified` | read-only inspection of the pinned checkout, dated, file paths listed |
| `baseline-executed` | executed upstream test command + saved log path + per-binary results + attributed failures (upstream defect vs environment) |
| `ported` | ledger slice with `port: true` + registry entry (via ADR) |
| `parity-passed` | `ported` + golden test(s) passing + gate (b2/c2) green for that slice |

Rules:
1. No status advances without (a) an executed command, (b) a saved log path,
   (c) a gate result. The state file stores all three per package.
2. Failures are attributed before recording (upstream defect / environment /
   port defect) — per Track A S0 convention.
3. Re-runs overwrite nothing: every evidence entry is append-only with a
   timestamp.
4. Any document in `docs/migration/` changed mid-program requires a
   `plan_change` checkpoint entry.

## 8. Resume protocol (interruption → continuation)

A resumed session/agent does **only** these steps, in order:

1. **Read** `tripstream-state.yaml` (never "re-derive" progress from memory).
2. **Locate** the current phase = first phase whose status ≠ `done`; the
   current package = its `next_action`.
3. **Freshness check** — for each of the three upstreams:
   `git -C <checkout> rev-parse HEAD` vs the pin in the state file. If a pin
   moved: record a `pin_drift` checkpoint, decide per the re-pin policy
   (default: re-pin, re-record the lock, re-run the G0 diff for that stream,
   then continue), then continue.
4. **Run the entry gate** for the current package (command recorded in the
   state file). If red: stop, root-cause, record — do not skip.
5. **Execute** `next_action` (this document, §5, is the spec for what it
   means).
6. **On completion:** update the state file (status, evidence triple,
   `next_action` → the following package) and append a checkpoint entry.
7. **Interruption at any point loses nothing:** the state file, ledger
   slices, and logs are on disk; resume = step 2.

## 9. Decision register

| # | Decision | Options | Default / status |
|---|---|---|---|
| D1 | Combined license (permissive pair) | MIT-only / Apache-2.0 / dual | **Apache-2.0** (preserves MIT notice + codegraph-ai NOTICE) |
| D2 | Storage | SQLite / RocksDB / profiles | **Keep UKMA Profile A/B/C** (Profile C = SQLite); RocksDB stays optional; revisit with B4/C evidence |
| D3 | Retrieval | FTS5 / BM25+HNSW / both | **both** — complementary keyword + semantic (B4 + C3) |
| D4 | Naming collisions (product name / npm / `~/.codegraph`) | rebrand / namespace | UKMA keeps its own names; no action for the port itself |
| D5 | In-process API | npm `CodeGraph` class / UKMA `sdk/` (Go/Py/TS) | evaluate at B4 with data, not assumption |
| D6 | OpenViking (AGPL) integration mode | C-a clean-room / C-b federation / C-c code merge | **C-a default; C-c prohibited without explicit user acceptance** (P0.4) |
| D7 | Skills home | new `skills.*` namespace / `pro.*` extension | decide at C5 entry (P3) |
| D8 | Model-provider dependency (C needs embedding+VLM) | UKMA static-embedding default / optional external adapter | **static default; external adapter optional** (A-r3/C1) |

## 10. Risk register

| Risk | L | I | Mitigation |
|---|---|---|---|
| AGPL code contamination (C-track) | med | **high** | D6 (C-a default) + code-copy detection gate (C6-d) + per-slice provenance in `tc2-*.yaml` |
| G0-C C++/CMake (ABI3 backend) build blocked | med | med | root-cause + record per S0 convention; Rust crates + Python suite first; never silently skip |
| Three actively-moving upstreams (PR #8911 / #3658 / active) | high | med | re-pin protocol (§8.3); pin date recorded per ledger slice |
| SCHEMA_CLOSED registry vs new B/C operations | high | high | ADR + spec-bump process (P0.5); no direct registry edits, ever |
| C1/C3 semantics conflict with existing memory/document contracts | med | med | layered contract is additive (new operations via ADR); existing 50/25 ops unchanged |
| B5 (100K-line port) cost misestimate | high | high | per-language, spec-contract, golden-gated; `static_exact` is an optimization target, not a gate for P1–P2 |
| Benchmark model availability (Doubao VLM etc.) | med | med | D8; LoCoMo/tau2-bench subset only; BLOCKED recorded with exact command if a model is unavailable |
| Grammar pin conflicts (UKMA's 8 non-baseline pinned + B1's 15 new) | med | med | per-grammar provenance recorded in `tb2-*.yaml`; never silently re-pin |
| Scope creep | high | med | decision register gates new work; `plan_change` checkpoint required |

## 11. Program exit criteria

1. G0-A (executed 2026-10-25) + G0-B + G0-C recorded with executed evidence.
2. B1–B5, C1–C6, A-r1–r3 all `parity-passed` (golden + b2/c2 gates).
3. Track A 38/38 **still green** — the tri-stream program must never
   regress the first track.
4. License audit clean: D6 evidence (zero AGPL code), MIT notice +
   codegraph-ai NOTICE preserved in the combined NOTICE.
5. Benchmarks recorded (code-graph golden parity; LoCoMo subset +
   tau2-bench subset for Track C — or explicit BLOCKED entries with
   commands).
6. State file: every phase `done`; final report generated with evidence
   paths.

## 12. Honest boundaries

- This plan is a **plan**. Nothing here is executed evidence.
- Track B and C baselines are **IDENTIFIED, NOT EXECUTED** until G0-B/G0-C
  land (P0).
- `static_exact` call edges are an **optimization target** (P3/P4), not a
  porting gate for P1–P2.
- Pro features are *compatible re-implementations*, never "Pro ports"
  (UKMA README honest boundary — carried forward).
- UKMA's existing boundaries stand: security = heuristic (not proof); PDF no
  OCR; 8 language grammars pinned off-baseline; SBOM signature expiry;
  Gateway v1 non-streaming.
- OpenViking's C++ ABI3 backend is **not** ported as C++ (UKMA is
  Rust-native); only its *semantics* enter Track C packages.
