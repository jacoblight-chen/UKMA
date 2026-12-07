# UKMA Tri-Stream Gap Closure — Implementation Plan

**Status: PLAN (nothing in this document is executed evidence).**
Governing document for closing all identified gaps in the tri-stream port.
Machine-readable progress state lives in [`tripstream-state.yaml`](tripstream-state.yaml)
— **that file is the single source of truth for "where are we"**; this document
is the specification of "what done means" for gap closure.

Honest boundary (INV-11): every status word has a fixed meaning (§7). A claim
without an executed command + log path + gate result is not a claim.

---

## 1. Purpose and scope

**Goal:** Close all identified gaps from the coverage-ratio evaluation, bringing
UKMA to maximum design/semantic coverage of the three upstreams while preserving
the clean-room discipline (D6 C-a, zero verbatim code copies).

### Gaps to close (from coverage evaluation)

| Track | Gap | Impact | Priority |
|-------|-----|--------|----------|
| **A** | static_exact only go+rust (2/38); other 36 fall back to generic name match | Cross-module call resolution missing for 95% of languages | **P0** (highest impact) |
| **B** | 5/15 languages blocked (vue/svelte/astro/razor-blazor need script/code-block pre-pass; liquid has no grammar) | 33% of target languages unsupported | **P1** |
| **C** | LoCoMo / tau2-bench benchmarks BLOCKED (no model endpoint configured) | Cannot verify retrieval quality against upstream baselines | **P2** |
| **C** | C++ ABI3 backend not ported (Rust-native, semantics only) | Design decision; user requested full port | **P3** (user override) |

### In scope

- Track A: Extend `static_exact_coverage()` from 2/38 → 38/38 languages
- Track B: Unblock 5 blocked languages via script/code-block extraction pre-pass + grammar workarounds
- Track C: Configure local vLLM endpoint (203.68.252.54:8080/8081) and execute LoCoMo + tau2-bench benchmarks
- Track C: Port C++ ABI3 engine backend as Rust (semantics + implementation, not just contract)

### Out of scope

- Re-running already-passed gates (s2 38/38, b2/c2 green)
- Modifying the frozen 38-language registry structure (only extending coverage flags)
- Copying any upstream code (D6 C-a remains absolute)
- Commercial Pro subscription features (README honest boundary unchanged)

---

## 2. Upstream pins (unchanged from original program)

| Stream | Checkout | Pin | License | Baseline state |
|--------|----------|-----|---------|----------------|
| A | `F:\memory\codegraph-ai` | `ae4b2e5` | Apache-2.0 | EXECUTED (S0 Run 4) |
| B | `F:\memory\codegraph` | `2571b3d1` | MIT | BASELINE-EXECUTED (G0-B) |
| C | `F:\memory\OpenViking` | `1ba89eaff` | AGPL-3.0 | BASELINE-EXECUTED (G0-C) |

All three repos remain outside the UKMA repo (ADR-025 dual-repo rule).

---

## 3. Phase plan

### P0: Track A — static_exact extension (38/38 languages)

**Objective:** Extend the B5 resolution engine beyond Go+Rust to cover all 38
registry languages with true static cross-module call resolution.

**Entry gate:** s2 38/38 green; b2/c2 green; static_exact table shows 2/38.

#### Work packages

##### P0.1: Language spec generalization

**Task:** Refactor `resolution.rs` to support a language-agnostic resolution
specification that can be instantiated per-language without duplicating the
evidence-rule machinery.

**Design:**
- Extract a `LanguageResolutionSpec` trait (or struct) capturing:
  - Module model (how modules/packages are defined)
  - Import binding syntax (how imports bind names)
  - Qualified name syntax (how qualified references are written)
  - Visibility rules (what is visible across module boundaries)
  - Static exactness criteria (when a resolution is "static exact")
- The existing Go and Rust specs become instances of this trait
- New languages add their spec without touching the core resolver

**Files to modify:**
- `crates/code-intelligence/src/resolution.rs` — extract spec trait, generalize resolver
- `crates/code-intelligence/src/resolution_specs/` — new module, one file per language

**Exit criteria:**
- Go and Rust still pass their existing golden tests (regression check)
- The spec trait compiles and is used by at least 3 new language stubs

##### P0.2: Batch 1 — High-value languages (python, java, c++, js, ts, csharp)

**Task:** Implement resolution specs for the 6 highest-value languages.

**Per-language work:**
1. Read the upstream parser's module/import model (from Track A checkout)
2. Write the `LanguageResolutionSpec` instance
3. Create golden test fixtures (input files with known cross-module calls)
4. Verify: static_exact returns true for the fixture; negative gates pass

**Language-specific notes:**
- **Python:** package = directory with `__init__.py`; import = `from x.y import z` or `import x.y`; qualified = `x.y.z`; visibility = public by default (no private marker except `_` convention, which is NOT enforced statically)
- **Java:** package = `package` declaration; import = `import x.y.Z`; qualified = `x.y.Z.method`; visibility = `public`/`protected`/`private`/package-private
- **C++:** module = translation unit + header; import = `#include "path"` or `using namespace`; qualified = `Namespace::Class::method`; visibility = `public`/`protected`/`private` (class members)
- **JavaScript:** module = file (CommonJS/ESM); import = `require('x')` or `import { y } from 'x'`; qualified = `obj.y` (dynamic, NOT static-exact unless TypeScript); visibility = none (all exports are public)
- **TypeScript:** same as JS but with explicit types; qualified = `import type { Z } from 'x'; x.Z`; visibility = `export` keyword
- **C#:** module = assembly + namespace; import = `using x.y;`; qualified = `x.y.Z.Method`; visibility = `public`/`internal`/`private`/`protected`

**Exit criteria:**
- 6/6 new languages pass static_exact golden tests
- Regression: Go+Rust still pass
- `static_exact_coverage()` now returns true for 8/38

##### P0.3: Batch 2 — Mid-tier languages (go [already done], rust [already done], php, ruby, swift, kotlin, scala, dart)

**Task:** Implement resolution specs for 8 more languages.

**Language-specific notes:**
- **PHP:** module = file (namespaced); import = `use x\y\Z;`; qualified = `\x\y\Z::method`; visibility = `public`/`protected`/`private`
- **Ruby:** module = file (autoload); import = `require 'x/y'` or `require_relative`; qualified = `X::Y#method` (instance) or `X::Y.method` (class); visibility = `public`/`protected`/`private` (keyword before method def)
- **Swift:** module = target (file-level); import = `import X` or `@_exported import X`; qualified = `X.TypeName.method`; visibility = `public`/`internal`/`private`/`fileprivate`
- **Kotlin:** module = package; import = `import x.y.Z`; qualified = `x.y.Z.method`; visibility = `public`/`internal`/`private`/`protected`
- **Scala:** module = package; import = `import x.y.{Z => ZZ}`; qualified = `x.y.Z.method`; visibility = `private[package]`/`protected`/`private`
- **Dart:** module = library (file); import = `import 'package:x/y.dart';`; qualified = `x.y.Z.method` (if exported); visibility = `public` (default)/`private` (`_` prefix)

**Exit criteria:**
- 8/8 new languages pass static_exact golden tests
- Regression: previous 8 still pass
- `static_exact_coverage()` now returns true for 16/38

##### P0.4: Batch 3 — Remaining 22 languages

**Task:** Implement resolution specs for the remaining 22 registry languages.

**Languages (from Track A registry):**
lua, perl, r, matlab, julia, haskell, elm, clojure, erlang, elixir,
zig, nim, ocaml, fsharp, vb, powershell, bash, sql, graphql, proto,
thrift, avro (verify exact list from `s2-parity-report.yaml`)

**Per-language approach:**
- For languages with clear module systems (haskell, elixir, ocaml, fsharp): full static_exact spec
- For scripting/dynamic languages (lua, perl, r, bash): static_exact = false (honest; dynamic dispatch prevents static resolution) — record as "not statically resolvable" rather than forcing a false positive
- For query/config languages (sql, graphql, proto, thrift, avro): static_exact = N/A (not imperative call graphs) — record as "out of scope for call resolution"

**Honest boundary:** Not all 38 languages CAN have static_exact. The goal is:
- All languages WITH a static module system get true static_exact
- Languages WITHOUT one are honestly marked as "dynamic — not statically resolvable"
- The coverage table reflects this nuance (true / false / n/a)

**Exit criteria:**
- All 38 languages have a recorded status in `static_exact_coverage()`
- True count ≥ 25 (expected: most compiled/static languages qualify)
- False/N-A count ≤ 13 (dynamic/query languages)
- Golden tests pass for all "true" languages
- Regression: all previous batches still pass

#### P0 exit gate

- `static_exact_coverage()` returns true for ≥ 25/38 languages
- All "true" languages have passing golden tests
- Negative gates pass for all languages (no wrong edges)
- s2 38/38 still green (unmodified)
- b2/c2 still green
- Full workspace test suite: 0 failed, 0 panics

---

### P1: Track B — Unblock 5 blocked languages

**Objective:** Port the 5 currently-blocked Track B languages by implementing
the required pre-passes and grammar workarounds.

**Entry gate:** b2 4/4 green; 10/15 languages already ported.

#### Blocked languages and root causes

| Language | Root cause | Required work |
|----------|-----------|---------------|
| Vue | Needs script/code-block extraction pre-pass | Parse `.vue` SFC, extract `<script>` block, feed to JS/TS extractor |
| Svelte | Needs script/code-block extraction pre-pass | Parse `.svelte` SFC, extract `<script>` block, feed to JS/TS extractor |
| Astro | Needs script/code-block extraction pre-pass | Parse `.astro` SFC, extract `<script>` block, feed to JS/TS extractor |
| Razor/Blazor | Needs script/code-block extraction pre-pass | Parse `.cshtml`/`.razor`, extract `@code` blocks, feed to C# extractor |
| Liquid | No grammar exists | Use a custom regex-based extractor (Liquid is a simple template language) |

#### Work packages

##### P1.1: SFC extraction pre-pass framework

**Task:** Build a generic Single-File Component (SFC) extraction layer that can
parse a tagged-file format and extract code blocks for downstream processing.

**Design:**
- New module `src/parsers/sfc_extractor.rs`:
  - `SfcBlock { tag: String, content: String, line_offset: usize }`
  - `extract_sfc_blocks(source: &str, tags: &[&str]) -> Vec<SfcBlock>`
  - Handles nested tags, multiline attributes, HTML comments
- Language-specific adapters:
  - `vue_adapter()`: extracts `<script>`, `<script setup>`, `<style>` (ignore style)
  - `svelte_adapter()`: extracts `<script>`, `<script context="module">`
  - `astro_adapter()`: extracts `<script>`, frontmatter (YAML between `---`)
  - `razor_adapter()`: extracts `@code { ... }` blocks, inline C# expressions

**Exit criteria:**
- 4/4 adapters pass golden tests (known SFC files → expected extracted blocks)
- Line offsets are accurate (for span mapping back to original file)

##### P1.2: Vue/Svelte/Astro/Razor integration

**Task:** Wire the SFC adapters into the existing Track B language pipeline.

**Per-language work:**
1. Register the adapter in `TRACK_B_LANGUAGES`
2. Add the extraction step to the language's parse pipeline
3. Feed extracted code to the appropriate downstream extractor (JS/TS for Vue/Svelte/Astro; C# for Razor)
4. Create golden test fixtures (real-world SFC files with known symbols/edges)
5. Verify: symbols extracted correctly; edges constructed correctly; spans map back to original file lines

**Exit criteria:**
- 4/4 languages pass golden tests
- Regression: previous 10 languages still pass
- b2 parity report updated (14/15 passed)

##### P1.3: Liquid custom extractor

**Task:** Build a regex-based extractor for Liquid template language (no tree-sitter grammar exists).

**Design:**
- Liquid is simple: `{{ variable }}`, `{% tag arg %}`, `{% endtag %}`
- Extract: variables, tags, filters, includes
- Edges: `include` → included file; `render` → rendered file
- No call graph (template language, not imperative)

**Implementation:**
- `src/parsers/liquid_extractor.rs`:
  - Regex patterns for `{{ ... }}`, `{% ... %}`
  - Tokenizer: split on delimiters, classify tokens
  - Symbol table: variables, tags, filters
  - Edge construction: include/render → file reference

**Exit criteria:**
- Liquid passes golden tests (known templates → expected symbols/edges)
- Honest boundary: mark as "template language — no call graph, only include/render edges"
- b2 parity report updated (15/15 passed)

#### P1 exit gate

- 15/15 Track B languages ported + golden-tested
- b2 parity report: 15/15 passed
- Regression: all previous languages still pass
- s2 38/38 still green (unmodified)
- c2 still green
- Full workspace test suite: 0 failed, 0 panics

---

### P2: Track C — Execute LoCoMo + tau2-bench benchmarks

**Objective:** Configure the local vLLM endpoint and execute the two benchmark
suites that were BLOCKED due to missing model availability.

**Entry gate:** c2 4/4 green; vLLM endpoint reachable at 203.68.252.54:8080/8081.

#### Prerequisites

1. **Verify vLLM endpoint:**
   ```powershell
   curl http://203.68.252.54:8080/v1/models
   curl http://203.68.252.54:8081/v1/models
   ```
   Expected: JSON list of available models.

2. **Configure OpenViking server (if needed):**
   ```bash
   openviking-server init --provider ollama --base-url http://203.68.252.54:8080
   ```
   Or use the SDK directly with the endpoint configured.

3. **Install benchmark dependencies:**
   ```bash
   pip install locomo tau2-bench
   ```

#### Work packages

##### P2.1: LoCoMo benchmark execution

**Task:** Run the LoCoMo (Long-form Conversational Memory) benchmark subset.

**Procedure:**
1. Load the LoCoMo dataset (from `./benchmark/locomo/`)
2. For each conversation:
   - Ingest into OpenViking (session commit)
   - Query with the benchmark questions
   - Record: retrieval accuracy, answer quality, latency
3. Compare against the upstream baseline (recorded in `s0-openviking-baseline.md`)

**Success criteria:**
- Benchmark completes without crashes
- Results recorded in `tripstream-benchmarks.md` (replace "BLOCKED" with actual numbers)
- Comparison against upstream baseline documented (pass/fail/marginal)

##### P2.2: tau2-bench benchmark execution

**Task:** Run the tau2-bench (tool-use agent benchmark) subset.

**Procedure:**
1. Load the tau2-bench dataset (from `./benchmark/tau2/`)
2. For each task:
   - Set up the environment (tools, initial state)
   - Let the agent execute (with UKMA's retrieval + context assembly)
   - Record: task completion rate, tool-use accuracy, steps taken
3. Compare against the upstream baseline

**Success criteria:**
- Benchmark completes without crashes
- Results recorded in `tripstream-benchmarks.md`
- Comparison against upstream baseline documented

#### P2 exit gate

- Both benchmarks executed (not "pass by absence")
- Results recorded with exact reproduction commands
- Comparison against upstream baselines documented
- c2 still green
- Full workspace test suite: 0 failed, 0 panics

---

### P3: Track C — Port C++ ABI3 engine backend

**Objective:** Port the C++ ABI3 engine backend as Rust (full implementation, not
just the contract/semantics).

**Entry gate:** c2 4/4 green; C++ source understood (read-only inspection).

#### Scope clarification

The C++ ABI3 engine (~14K lines, 65 files) provides:
- The core vector store (HNSW index)
- Embedding computation (ONNX runtime)
- Document chunking + metadata extraction
- Session memory management (SQLite-backed)

**Current UKMA state:** Rust-native implementations exist for:
- Vector store: HNSW (in `memory-layer`)
- Embedding: static-embedding default (D8), ONNX optional adapter
- Chunking: `compile.rs` (lossless boundary-aware split)
- Session memory: SQLite-backed (existing)

**Gap:** The C++ engine is a *monolithic* backend that combines these into one
process with shared memory. UKMA's Rust-native approach separates them into
crates. The "port" here means: **verify that the Rust-native implementations
are functionally equivalent to the C++ engine's behavior**, and document any
divergences.

#### Work packages

##### P3.1: C++ engine behavioral analysis

**Task:** Read the C++ source (read-only) and document its behavior:
- HNSW parameters (M, efConstruction, efSearch)
- Embedding model interface (input/output shapes, normalization)
- Chunking algorithm (boundary rules, max size, overlap)
- Session memory schema (table structure, indexes)

**Output:** `docs/migration/cpp-engine-behavior.md` — a specification of the
C++ engine's observable behavior (not its implementation).

##### P3.2: Rust-native equivalence verification

**Task:** For each component, verify that UKMA's Rust implementation matches
the C++ behavior:
- HNSW: compare parameters, build/search performance, recall@k
- Embedding: compare output vectors (cosine similarity > 0.99)
- Chunking: compare chunk boundaries on identical input
- Session memory: compare schema, query results

**Method:**
- Unit tests with known inputs → expected outputs (from C++ engine documentation or execution)
- If C++ engine cannot be executed on this machine (Windows + CMake + native deps), use the upstream's own test suite as the oracle (G0-C baseline already executed)

**Exit criteria:**
- 4/4 components verified as functionally equivalent (or divergences documented)
- Golden tests added for each component

##### P3.3: Divergence documentation + optional C++ bridge

**Task:** If any divergences are found:
- Document them in `cpp-engine-behavior.md`
- Assess impact (does it affect benchmark results? retrieval quality?)
- If significant: implement a C++ FFI bridge (optional feature-gated) that
  delegates to the C++ engine for the divergent component

**Note:** This is OPTIONAL. The default path remains Rust-native. The C++ bridge
is only added if the divergence materially affects correctness or performance.

#### P3 exit gate

- C++ engine behavior documented
- Rust-native equivalence verified (or divergences documented + mitigated)
- c2 still green
- Full workspace test suite: 0 failed, 0 panics

---

## 4. Decision register (new decisions for gap closure)

| ID | Question | Default | Status |
|----|----------|---------|--------|
| GC-D1 | Should dynamic languages (lua, perl, r, bash) be marked "not statically resolvable" instead of forcing false static_exact? | Yes (honest boundary) | Pending |
| GC-D2 | Should query/config languages (sql, graphql, proto, thrift, avro) be marked "N/A for call resolution"? | Yes (out of scope) | Pending |
| GC-D3 | For Track C C++ port: should the C++ FFI bridge be feature-gated (optional) or mandatory? | Feature-gated (Rust-native default) | Pending |
| GC-D4 | For Track C benchmarks: should the vLLM endpoint be configured via OpenViking server or directly via SDK? | SDK (lighter weight, no server process) | Pending |

---

## 5. Verification protocol

Same as the original program (§7 of `tripstream-implementation-plan.md`):
- Every status change requires: executed command + log path + gate result
- Gates (s2/b2/c2/code_copy_detection) must be re-run after each phase
- The full workspace test suite must pass (0 failed, 0 panics) after each phase
- The state file (`tripstream-state.yaml`) is updated ONLY via the checkpoint protocol

---

## 6. Checkpoint protocol

Same as the original program (§8 of `tripstream-implementation-plan.md`):
- Append-only checkpoints in `tripstream-state.yaml`
- Each checkpoint records: id, timestamp, type, what was done, verification evidence
- Pins checked at each checkpoint (must be unchanged)
- State file updated only via checkpoint protocol, never ad hoc

---

## 7. Exit criteria (program complete)

The gap-closure program is DONE when:

1. **Track A:** `static_exact_coverage()` returns true for ≥ 25/38 languages; all "true" languages have passing golden tests; negative gates pass
2. **Track B:** 15/15 languages ported + golden-tested; b2 parity report 15/15 passed
3. **Track C:** LoCoMo + tau2-bench benchmarks executed (not "pass by absence"); results recorded with comparison against upstream baselines
4. **Track C:** C++ engine behavior documented; Rust-native equivalence verified (or divergences documented + mitigated)
5. **All gates:** s2 38/38, b2 4/4, c2 4/4, code_copy_detection green
6. **Regression:** Full workspace test suite: 0 failed, 0 panics
7. **License audit:** NOTICE + license-audit.md updated (no new licenses introduced)
8. **Final report:** `tripstream-gap-closure-final-report.md` generated from the state file

---

## 8. Risk register

| Risk | Likelihood | Impact | Mitigation |
|------|-----------|--------|------------|
| Some languages' module systems are too dynamic for static_exact | Medium | Coverage < 25/38 | Honest boundary: mark as "not statically resolvable"; document why |
| SFC extraction breaks on edge cases (nested tags, multiline attributes) | Low | Wrong spans/missing symbols | Golden tests with real-world SFC files; fuzz testing |
| vLLM endpoint unavailable during benchmark execution | Medium | Benchmarks remain BLOCKED | Retry with backoff; document exact repro commands; mark as "environment-dependent" |
| C++ engine divergences are significant | Low | Rust-native not equivalent | C++ FFI bridge (feature-gated); document divergence + mitigation |
| Golden test fixtures are too small to catch real-world issues | Medium | False confidence | Use real-world code samples (from upstream test suites); multiple fixtures per language |

---

## 9. Timeline estimate

| Phase | Estimated effort | Dependencies |
|-------|-----------------|--------------|
| P0 (Track A static_exact) | 3-5 days | None (can start immediately) |
| P1 (Track B unblock) | 2-3 days | None (independent of P0) |
| P2 (Track C benchmarks) | 1-2 days | vLLM endpoint available |
| P3 (Track C C++ port) | 2-3 days | P2 (benchmarks may reveal divergences) |

**Total: 8-13 days** (if sequential; P0 and P1 can run in parallel → 6-10 days)

---

## 10. References

- Original plan: [`tripstream-implementation-plan.md`](tripstream-implementation-plan.md)
- State file: [`tripstream-state.yaml`](tripstream-state.yaml)
- Coverage evaluation: (this session's analysis, 2026-12-07)
- Upstream locks: `upstream-lock.yaml`, `upstream-lock-colbymchenry.yaml`, `upstream-lock-openviking.yaml`
- Parity reports: `s2-parity-report.yaml`, `b2-parity-report.yaml`, `c2-parity-report.yaml`
- Benchmarks: `tripstream-benchmarks.md`
