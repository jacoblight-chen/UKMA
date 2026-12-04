# Phase 11 ledger

One file per slice: `ledger/<slice>.yaml` (e.g. `S11-S03.yaml`).
Every status change to a slice or task in `../plan.yaml` MUST be recorded here
before the status is considered effective (INV-10: claims are derived from
evidence, never asserted).

Entry shape:

```yaml
slice: S11-S03
operator: <who/what made the change>
timestamp: 2026-12-xxTxx:xx:xx+08:00
change:
  from: in_progress
  to: implemented
decision: "<what was decided and why; link the ADR if the decision came from one>"
changes:
  - "<file or module changed, one line each>"
tests:
  - "<test id (GRAPH-01..05 / the slice's gate command) + result>"
license: "<new dependency added (name + version + license) or 'none'>"
gate:
  id: G-103
  command: "cargo test -p ukma-integration --test persistent_graph"
  result: pass
  evidence: ../evidence/s03/
notes: "<deviations from the plan task list, adjudications, blocked reasons>"
```

Rules:

- `blocked` entries must carry `notes.blocked: await-<adr-id>` and the blocking
  ADR; the slice does not start before that ADR is `accepted`.
- A `done` entry is only valid with `gate.result: pass` and an `evidence`
  directory that actually contains the gate output (see `../evidence/README.md`).
- Append-only: never rewrite an earlier entry; add a new entry for each change.
- External dependencies (e.g. the corpus licensing for S11-S07) are recorded in
  `notes.external` and tracked in the slice's `external` field in `../plan.yaml`;
  the slice proceeds on sample fixtures labeled `corpus: sample` until the
  external dependency resolves.
