# Phase 10 ledger

One file per slice: `ledger/<slice>.yaml` (e.g. `S10-S03.yaml`).
Every status change to a slice or task in `../plan.yaml` MUST be recorded here
before the status is considered effective (INV-10: claims are derived from
evidence, never asserted).

Entry shape:

```yaml
slice: S10-S03
operator: <who/what made the change>
timestamp: 2026-12-xxTxx:xx:xx+08:00
change:
  from: in_progress
  to: implemented
decision: "<what was decided and why; link the ADR if the decision came from one>"
changes:
  - "<file or module changed, one line each>"
tests:
  - "<test id (NSW-01..06 / the slice's gate command) + result>"
license: "<new dependency added (name + version + license) or 'none'>"
gate:
  id: G-103
  command: "cargo test -p ukma-integration --test namespace_write"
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
