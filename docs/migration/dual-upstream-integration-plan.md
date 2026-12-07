# UKMA dual-upstream integration plan

> **SUPERSEDED (2026-12-06).** The governing plan is now
> [`../tripstream-implementation-plan.md`](../tripstream-implementation-plan.md)
> (three upstreams; state in `../tripstream-state.yaml`). This document's
> Track A gap table and Track B work packages B1–B5 **remain valid as
> reference detail** and are absorbed into the tri-stream plan (B1–B5 are
> the same packages; A-r1 is closed by B5). Track C (OpenViking) is new.
> Progress tracking happens in `tripstream-state.yaml`, not here.

**Purpose (historical — dual-upstream scope):** let UKMA simultaneously **port, integrate, and optimize** the
designs of both CodeGraph upstreams, tracked in `upstream-registry.yaml`:

- **Track A — `codegraph-ai/CodeGraph`** (Apache-2.0, single Rust binary,
  43 crates, 38 languages, 42+27 tools) — pinned `590c2ca`.
- **Track B — `colbymchenry/codegraph`** (MIT, TS CLI + Rust kernel,
  35 languages, 25 CLI commands / 8 MCP tools, SQLite + FTS5) — pinned
  `2571b3d1`.

Honest boundary (INV-11): this is a **plan**. Nothing below is executed
evidence. Track A's status claims cite `s2-status.md` (38/38 Ported, gate
enforced). Track B's baseline is **IDENTIFIED, NOT EXECUTED**
(`s0-colbymchenry-baseline.md` §6).

## 1. What is already covered (Track A — do not re-port)

From `s2-status.md` / `s2-parity-report.yaml`: all 38 language parsers are
`Ported` with golden parity, enforced by `s2_coverage.rs` (registry ↔ ledger
↔ parity-report three-way agreement). UKMA's 38-language set equals the
first upstream's 38 (incl. the 6 `--features extra-languages` ones:
COBOL/Fortran/Perl/Dart/Zig/R). UKMA's `code.*` operations already map
1:1 onto the first upstream's 42 community tools (verified name-by-name:
`get_ai_context`, `get_curated_context`, `analyze_impact`,
`analyze_complexity`, `find_circular_deps`, `find_hot_paths`,
`find_dead_imports`, `get_module_summary`, `pr_context`, `index_files`,
`index_directory`, `search_by_pattern`, `search_by_error`,
`find_by_signature`, `find_entry_points`, `find_implementors`,
`find_related_tests`, `traverse`). The server-flag surface
(`--workspace --exclude --profile <all|core|graph|memory|security>
--split-identifiers --full-body-embedding --graph-only --max-files`) is
already in `ukma-cli` usage.

**Track A residual gaps** (optimization, not porting):

| Gap | Evidence | UKMA current state |
|---|---|---|
| Call-edge depth | UKMA parity scope excludes cross-file name resolution, macro expansion, type inference; call edges are `static_possible`/`unresolved`, never `static_exact` | the first upstream resolves imports/calls **at index time** (README Architecture: "Cross-file import and call resolution at index time"); UKMA has no equivalent engine |
| Pro tool set | 27 Pro tools (17 security analyzers: taint tracing, SARIF, SBOM, CWE Top-25 heuristics, license policy, crypto misuse, IaC scan) | 29 pro-*compatible* operations (re-implementation, not a port — per README honest boundary) |
| ONNX model matrix | 4 embedding models (bge-small default, jina-code-v2, granite-97m, static/model2vec) | UKMA uses static-embedding ≈ the `static` mode only |
| Memory layer | 7 `memory_*` tools, RocksDB persistence | 50 `memory.*` operations (superset, different shape) |
| Docs tools | 7 docs tools (`verify_design`, `design_gaps`, `generate_architecture_doc`, …) | 25 `document.*` operations (superset) |

## 2. Track B — the colbymchenry delta (new work packages)

Precondition gate **G0**: execute the upstream baseline test suite
(`s0-colbymchenry-baseline.md` §6) and record it. **No B-package may
start before G0 is recorded** (mirrors Track A's S0-before-S1 rule).

| WP | Scope (unique to colbymchenry) | Upstream evidence (pin `2571b3d1`) | UKMA target |
|---|---|---|---|
| **B1** | 15 unique languages: JavaScript, Vue, Svelte, Astro, ArkTS, Razor/Blazor, Metal, CUDA, Liquid, Pascal/Delphi, Luau, CFML, VB.NET, Nix, Terraform | README 35-language table; `src/extraction/` per-language extractors; kernel grammars (luau, arkts, …) | new `ledger/b2-*.yaml` slices + grammars in `code-intelligence`, following the Track A `LanguageSpec` contract; golden parity per language |
| **B2** | Cross-language bridging edges: iOS / React Native / Expo (native↔JS bridge call edges), Tauri (Rust↔frontend calls) | README key features; `src/graph/` bridge edge construction | new edge kind in the graph domain; parity tests against upstream test fixtures (TBD at G0 — upstream test locations must be recorded from the executed baseline) |
| **B3** | Framework route expansion: 20+ frameworks vs UKMA's 18 specs (current: express, elysia, nestjs, laravel, drupal, codeigniter, django, flask, fastapi, rails, spring, play, go-http, go-axum, aspnet, vapor, next, astro, expo) | README "framework-aware routes (20+)"; `src/` route detection per framework | declarative `FrameworkRouteSpec` additions (data-only change per `frameworks/mod.rs` contract) — record the exact 20+ list verbatim at G0 |
| **B4** | FTS5 keyword retrieval path + SQLite storage profile + npm in-process API compatibility | `src/search/` (FTS5, 1,750 lines), `src/db/` (9,211 lines), npm embedding API (`CodeGraph` class) | (a) optional FTS5 backend behind UKMA's search (alongside BM25/HNSW); (b) Profile C (SQLite) already exists — parity check; (c) evaluate `sdk/` (Go/Python/TS) as the in-process-API equivalent (decision D5) |
| **B5** | **Resolution engine (the big one):** `src/resolution/` — 99,726 lines / 108 files (`name-matcher.ts` 37,272 lines; per-language name matching for Dart libraries/scope, VB.NET receivers, Swift type-path, JS builtins/super-calls, C/C++ define signatures, import lookups) | `src/resolution/` at the pin | port to a new `resolution` module in `code-intelligence` with per-language spec contracts; success criterion: call edges can reach `static_exact` for the languages whose rules are ported. **This is the optimization that upgrades both tracks' call-edge depth** (§1 gap 1) |

Sequencing: **G0 → B1 (quick wins, per-language parallelizable) → B3
(data-only) → B2 → B4 → B5 (last; highest cost, highest value)**. B5 is
ordered last because B1–B4 deliver value without it, and B5's port
benefits from B1's grammar specs being in place.

## 3. Decision register

| # | Decision | Options | Recommendation |
|---|---|---|---|
| D1 | Combined license | MIT-only / Apache-2.0 / dual-licensed | **Apache-2.0** (superset of both; preserve MIT notice + codegraph-ai NOTICE) |
| D2 | Unified storage | SQLite / RocksDB / dual | **Keep UKMA Profile A/B/C** (SQLite Profile C covers colbymchenry's model; RocksDB is optional feature — decision deferred until B4 evidence) |
| D3 | Retrieval | FTS5-only / BM25+HNSW-only / both | **both** — FTS5 as optional keyword backend (B4a); they are complementary (keyword vs semantic) in both upstreams |
| D4 | Naming collision | product name / npm namespace / `~/.codegraph` | rebrand or namespace the combined deliverable; UKMA keeps its own names (UKMA, `~/.ukma`, etc.) — no action needed for the port itself |
| D5 | In-process API | npm `CodeGraph` class / UKMA `sdk/` (Go/Py/TS clients) | evaluate at B4c; UKMA's `sdk/` covers the client side; an in-process engine API would be a new surface — decide with data, not assumption |

## 4. Gates (extend, never modify Track A's)

- **G0** (Track B precondition): upstream baseline test suite executed and
  recorded in `s0-colbymchenry-baseline.md` §6 with log paths.
- **B2-coverage gate** (new, modeled on `s2_coverage.rs`): three-way
  agreement for the B-track — registry `Ported(B)` ↔ `ledger/b2-*.yaml` ↔
  `b2-parity-report.yaml`. Track A's `s2_coverage.rs` is **not touched**;
  the B-track gate is a new module so the existing 38/38 evidence stays
  intact.
- **Re-pin gate**: both upstreams are actively developed (colbymchenry
  PR #3658 at its pin date); each B-phase starts by re-verifying the pin
  and re-recording the lock (both lock files carry this rule).

## 5. Risk register

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| B5 port cost under/overestimated (100K lines, per-language rules) | high | high | port per-language, golden-tested, in the B1 spec style; `static_exact` is an *optimization target*, not a parity gate for B1–B4 |
| Upstream moves mid-port (both repos active) | high | medium | re-pin gate; pin-locked local checkouts; record pin date per ledger slice |
| Grammar version pin conflicts between the two upstreams (kernel pins vs UKMA's 8 non-baseline pinned grammars — README honest boundary) | medium | medium | record per-grammar provenance in each `b2-*.yaml`; never silently re-pin |
| Naming collision leaks into UKMA's public surface | low | low | D4; UKMA keeps its own names |
| License obligation missed on a merged deliverable | low | high | D1; keep both notices in the combined `NOTICE` |
| B4c (in-process API) scope creep | medium | medium | D5 is a decision, not a port; gate behind a data-backed evaluation |

## 6. Exit criteria (what "integrated" means)

1. G0 recorded (Track B baseline executed, honest state).
2. B1–B3 Ported with golden parity, B2-coverage gate green (registry ↔
   ledger ↔ parity report).
3. B4a FTS5 backend optional + B4c decision recorded.
4. B5: at least the first language's call edges reach `static_exact` in a
   golden test — then "integrated + optimized" is a **demonstrated,
   gate-enforced** fact, not a claim.
5. Track A evidence (38/38, s2 gate) still green — the dual program must
   never regress the first track.

## 7. Optional early validation (not a gate)

A thin meta-MCP router in front of the two upstreams' live binaries
(colbymchenry kernel + codegraph-ai `codegraph-server`) can validate
tool-routing and result-merge assumptions before B2/B4 design is frozen.
This is an experiment, not part of the port; it produces no parity
evidence.
