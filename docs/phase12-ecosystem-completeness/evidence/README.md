# Phase 12 gate evidence

One directory per gate run: `evidence/<slice>/` (e.g. `s03/`, `contract/`,
`claim/`). A slice may not be marked `done` without its evidence here.

Required content per gate run:

| File | Content |
|---|---|
| `gate-<timestamp>.json` | Gate id, full command, exit code, toolchain fingerprint (rustc / python versions), host arch |
| `output.jsonl` | The gate command's stdout/stderr, one JSON line per event, or the raw test output |
| `SHA256.txt` | SHA-256 of `output.jsonl` (reproducibility check) |
| `fingerprint.json` *(S12-S04 only)* | Gateway listener port + the loopback fixture upstream version + readiness timestamps |
| `report.json` *(S12-S16 only)* | Benchmark report (dataset id + SHA-256 or `corpus: sample`, metrics, disclosure block: reader/judge model or "none") |

Reproducibility rule: report-style evidence (S12-S16) must be
re-runnable; two runs on the same base commit + same inputs must diff empty.
If a delta appears, it is adjudicated in the slice's ledger entry.

S12-S15 (the Python SDK) evidence additionally records the
`python --version` of the runner and the codegen-regeneration
byte-identical assertion result; when the runner has no Python toolchain,
the evidence records `sdk: skipped` with the probe output (the ADR-099
pattern) and no parity claim is made.
