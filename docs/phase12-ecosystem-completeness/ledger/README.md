# Phase 12 ledger

One file per slice: `ledger/<slice>.yaml` (e.g. `S12-S03.yaml`).
Every status change to a slice or task in `../plan.yaml` MUST be recorded here
before the status is considered effective (INV-10: claims are derived from
evidence, never asserted).

Entry shape:

```yaml
slice: S12-S03
operator: <who/what made the change>
timestamp: 2026-12-xxTxx:xx:xx+08:00
change:
  from: in_progress
  to: implemented
decision: "<what was decided and why; link the ADR if the decision came from one>"
changes:
  - "<file or module changed, one line each>"
tests:
  - "<test id (the slice's gate command) + result>"
license: "<new dependency added (name + version + license) or 'none' (expected: none for every Phase 12 slice)>"
gate:
  id: G-203
  command: "cargo test -p ukma-integration --test gateway_keys"
  result: pass
  evidence: ../evidence/s03/
notes: "<deviations from the plan task list, adjudications, blocked reasons; for in_progress: the last completed task (T1..Tn)>"
```

Rules:

- `blocked` entries must carry `notes.blocked: await-<adr-id>` and the blocking
  ADR; the slice does not start before that ADR is `accepted` (all Phase 12
  ADRs are adjudicated in S12-S00).
- A `done` entry is only valid with `gate.result: pass` and an `evidence`
  directory that actually contains the gate output (see `../evidence/README.md`).
- Append-only: never rewrite an earlier entry; add a new entry for each change.
- No external dependencies block this phase (M9-S16-T8 is a Phase 9 carryover;
  the S12-S16 benchmark regression proceeds on `corpus: sample`). Record any
  external touch in `notes.external`.
