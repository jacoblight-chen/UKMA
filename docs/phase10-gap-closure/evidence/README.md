# Phase 10 gate evidence

One directory per gate run: `evidence/<slice>/` (e.g. `s03/`, `contract/`,
`claim/`). A slice may not be marked `done` without its evidence here.

Required content per gate run:

| File | Content |
|---|---|
| `gate-<timestamp>.json` | Gate id, full command, exit code, toolchain fingerprint (rustc / go / docker versions), host arch |
| `output.jsonl` | The gate command's stdout/stderr, one JSON line per event, or the raw test output |
| `SHA256.txt` | SHA-256 of `output.jsonl` (reproducibility check) |
| `fingerprint.json` *(S10-S12 only)* | Profile C service versions from `tools/profile-c/versions.json` + ports + readiness timestamps |
| `report.json` *(S10-S13 only)* | Eval report (dataset id + SHA-256 or `corpus: sample`, metrics, disclosure block: reader/judge model or "none") |

Reproducibility rule: report-style evidence (S10-S12 / S10-S13) must be
re-runnable; two runs on the same base commit + same inputs must diff empty.
If a delta appears, it is adjudicated in the slice's ledger entry.
