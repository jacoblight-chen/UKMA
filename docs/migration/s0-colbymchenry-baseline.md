# UKMA S0-Colbymchenry — Second-Upstream Baseline Report

**Status: BASELINE-EXECUTED (G0-B, 2026-12-07)** — see §6 for the executed
test command, log paths, per-binary results and attributed failures.
This is the baseline for the *second* upstream of the dual-upstream program
(see `dual-upstream-integration-plan.md`). The first upstream
(`codegraph-ai/CodeGraph`, `590c2ca`) is fully baselined and 38/38 language-
ported — see `upstream-baseline-report.md` and `s2-status.md`.

Honest boundary (INV-11): the inventory in §1–§5 was obtained by
**read-only inspection of the local checkout on 2026-12-06** (file listing,
line counts, `package.json`, `Cargo.toml`, `LICENSE`, git metadata). The
upstream test suite **has** been executed on this machine at the pin
(§6, 2026-12-07) and is the executed baseline evidence for this track; no
source has been migrated into UKMA yet.

## 1. Identity

| Field | Value |
|---|---|
| Repository | `https://github.com/colbymchenry/codegraph` |
| Pinned commit | `2571b3d11a82e945527ae2138d3f8ffa0cd89267` |
| Commit date | 2026-12-05T05:45:23-06:00 (author Colby Mchenry) |
| Subject | `fix(resolution): the walk for an inherited method no longer rescans same-named supertypes (#3658)` |
| Package | `@colbymchenry/codegraph` v1.6.7 (npm; `bin: codegraph -> dist/bin/codegraph.js`) |
| Node | `>=20.0.0 <25.0.0` |
| License | **MIT** — "Copyright (c) 2026 Colby Mchenry" |
| Local checkout | `E:\memory\codegraph` (working clone, branch `main`; fast-forwarded from `1e09f1e9` by 38 commits on 2026-12-06; clean tree) |
| Distinct from first upstream | Yes — no cross-references either way (grep for `codegraph-ai`/`anvanster` in this repo: 1 false positive, a hyphenated "CodeGraph-AI" in `scripts/agent-eval/offload-eval.md`) |

## 2. Stack (observed at the pin)

Two-tier: **TypeScript CLI + Rust kernel (napi cdylib)**, ~258K lines total.

- `src/` — 354 TS/SQL files, ~213,525 lines. The largest subsystems:
  `resolution/` **99,726 lines / 108 files** (reference-resolution engine;
  `name-matcher.ts` alone is 37,272 lines — per-language symbol name matching
  for reference resolution across Dart, VB.NET, Swift, JS builtins, etc.),
  `extraction/` 39,972 lines / 71 files, `mcp/` 20,047, `ui-server/` 11,916,
  `db/` 9,211 (SQLite), `installer/` 6,245, `graph/` 7,359, `sync/` 1,847,
  `search/` 1,750 (FTS5), `telemetry/` 719, `upgrade/` 1,414.
- `codegraph-kernel/` — single Rust crate `codegraph-kernel` 0.1.0
  (`crate-type = ["cdylib"]`), 39 files / ~45,132 lines; tree-sitter grammars
  for ~20 languages (typescript, javascript, java, python, go, c, cpp, rust,
  csharp, ruby, php, swift, r, luau, arkts, …).
- `ui/` — Svelte 5 + Vite; one source tree, two builds: the `codegraph ui`
  loopback viewer (static, served by the CLI) and `@colbymchenry/codegraph-ui`
  (consumed by the commercial CodeGraph Pro for Symbol view / Flow strip / Map).
- Side services: `telemetry-dashboard/`, `telemetry-worker/`, `site/`,
  `__tests__/`, agent eval scripts.

## 3. Surface inventory (observed)

- **CLI: 25 commands** — install, uninstall, init, uninit, index, sync, status,
  unlock, query, explore, context, node, files, callers, callees, impact,
  implementations, affected, cycles, daemon, telemetry, upgrade, version, help
  (+ installer). CLI-centric design.
- **MCP: 8 tools** — `codegraph_explore` (listed by default) +
  `codegraph_node/search/callers/callees/impact/files/status` (hidden by
  default; re-enabled via `CODEGRAPH_MCP_TOOLS`).
- **Languages: 35** (README table). Overlap with the first upstream's 38:
  ~20; colbymchenry-only ~15: JavaScript, Vue, Svelte, Astro, ArkTS,
  Razor/Blazor, Metal, CUDA, Liquid, Pascal/Delphi, Luau, CFML, VB.NET, Nix,
  Terraform (first upstream lists it as HCL/Terraform — counting may shift
  the shared count by one).
- **Key features** (README + source inspection): Rust kernel (20 langs),
  adaptive worker pools, surgical AI context, FTS5 (SQLite), impact analysis,
  native-OS-event file watcher with 2s debounce, framework-aware routes
  (20+ frameworks), iOS / React Native / Expo cross-language bridging edges,
  Tauri call bridging, 100% local SQLite, npm embedding API (`CodeGraph`
  class, in-process), telemetry (command + services), staleness banners,
  connect-time catch-up.
- **Commercial:** "The CodeGraph platform is coming" (waitlist; not shipped —
  the `ui/` library is what Pro renders).

## 4. License

MIT (full text in `LICENSE`). Compatibility with the first upstream
(Apache-2.0) is clean: a combined deliverable should be **Apache-2.0**
(the superset grant), preserving the MIT copyright notice and the
codegraph-ai `NOTICE` (see `dual-upstream-integration-plan.md` decision D1).

## 5. Why a second track (and not a re-pin of the first)

The two upstreams are architecturally distinct (CLI-first TS+kernel vs
server-first single Rust binary; SQLite vs RocksDB; FTS5 vs BM25+ONNX;
8 tools / 25 commands vs 42+27 tools). UKMA's existing S2 track covers the
first upstream's 38 languages 38/38. The unique assets of this upstream
(15 languages, cross-language bridging, Tauri, 20+ framework routes, FTS5,
npm in-process API, and the ~100K-line `resolution/` engine behind call-edge
depth) are the **integration delta** — see
`dual-upstream-integration-plan.md` work packages B1–B5.

## 6. Baseline execution (G0-B) — EXECUTED 2026-12-07

**Status: BASELINE-EXECUTED.** Upstream test suite (npm layer + kernel)
executed at pin `2571b3d1`. Per the first upstream's S0 convention:
executed command, saved log path, per-binary results, attributed failures.

- [x] **Execute the upstream baseline test suite** (npm layer + kernel).
- [ ] Re-pin when the active upstream moves (PR #3658 at pin date).
- [ ] Record the full 35-language list and the 20+ framework list verbatim
  from the README into `ledger/` before B1/B3 porting starts.

### 6.1 Environment (recorded up front)

- Machine: Windows, node 24.17.0, npm 11.13.0, cargo 1.99.1
  (`stable-x86_64-pc-windows-msvc` via a directory-scoped `rustup override`
  on `F:\memory\codegraph`; the machine default toolchain is
  `x86_64-pc-windows-gnu` and lacks `dlltool`, so the GNU toolchain cannot
  build `libloading`/`napi` here — the first run's cargo stage failed on
  that and was re-run on MSVC, per S0 "never silently skip").
- The user profile resolves to an 8.3 short name (`JACOBL~1`) distinct from
  its long form (`jacoblight`). This short/long-path divergence is the root
  of the attributed failures below (it trips the native `fs-event` watcher
  assertion and the 8.3-path test expectations).

### 6.2 Kernel (cargo) — run2 (MSVC)

- Command: `cargo test --manifest-path codegraph-kernel/Cargo.toml`
- Log: `F:\memory\logs\g0b-cargo2.log`
- Result: **97 passed, 0 failed** (1 target). Clean.

### 6.3 npm layer (vitest) — run1 (cold, full suite)

- Command: `npm ci` then `npm test` (`vitest run`); the test setup rebuilt
  the engine on first use (cold).
- Logs: `F:\memory\logs\g0b-npmci.log`, `F:\memory\logs\g0b-npmtest.log`
- Result: **12425 passed, 43 failed, 2 expected-fail, 1884 skipped** (14426).
- `npm ci` exit 0 (173 packages; 5 vulnerabilities noted, not a baseline
  concern).

### 6.4 Failure attribution (per S0: attribute before recording)

A warm-engine re-run of the 13 failed files (`F:\memory\logs\run-g0b-run3.ps1`
→ `F:\memory\logs\g0b-npmtest2.log`) reproduced **40 of 43** with identical
signatures (160 passed / 40 failed / 5 skipped on those 13 files), confirming
the failures are deterministic on this machine, not flakes. All 40 reduce to
one root cause — the 8.3 short/long temp-path divergence — in two classes:

1. **Native `fs-event` watcher assertion** (dominant class; the daemon/
   proxy/rebuild/stdio tests — `daemon-older-version`, `daemon-silent-holder`,
   `index-daemon-rebuild`, `mcp-daemon`, `mcp-nested-repo-projectpath`,
   `mcp-stdout-failure`, `mcp-unindexed`): the daemon spawns a file watcher;
   the watch root is the temp dir's short path (`...JACOBL~1\...`) while the
   filesystem events arrive as long paths (`...jacoblight\...`), tripping
   `Assertion failed: !_wcsnicmp(filename, dir, dirlen), file
   src\win\fs-event.c, line 72`. The daemon process dies before it can serve,
   so the client times out waiting for a tool call. → **environment** (the
   upstream `fs-event` native module is strict; the machine's 8.3 name
   triggers it). Not an upstream logic defect, not a port defect.
2. **8.3-path / temp-file `EPERM` expectations** (`worktree-detection` 8,
   `windows-powershell-module-path` 2, `git-hooks` 1): test expectations
   compare the long-path form the code emits against the short-path form the
   helper `real()`/git yields (`expected 'C:\Users\jacoblight\...' to be
   'C:\Users\JACOBL~1\...'`), or a bundle-replace hits `EPERM` on the
   short-path temp file. → **environment** (same root cause; the test's
   path normalisation does not reconcile 8.3 forms on this machine).

The remaining **3** of the 43 (`function-ref`, `large-file-indexing`,
`mcp-subproject-adoption`) passed in the warm re-run; they failed in the cold
run because the engine was still compiling/first-loading during the first
pass (a one-time cold-start timeout, not a logic failure). → **environment,
cold-start**, resolved by the warm re-run.

**No failure is attributed to an upstream logic defect at this pin.** The
43 failures are all environment (40 deterministic 8.3-path / `fs-event`, 3
cold-start). The 12425 passes and the 97/97 kernel passes are the executed
baseline evidence.

### 6.5 Conclusion

G0-B is **BASELINE-EXECUTED**. Kernel 97/97. npm layer 12425 passed with 43
environment-attributed failures (root cause: Windows 8.3 short-path
divergence on this machine). A B-track phase may now cite this as the
verified baseline; any port that changes these numbers must re-run and record
the delta.
