# Operation-Registry Change Process (Tripstream P0.5)

The operation registry (`contracts/api/operation-registry.yaml`) is
**SCHEMA_CLOSED** (spec 1.6.0, 231 operations). Every tripstream work
package that adds or extends an operation goes through this process.
**Never a direct registry edit.** (tripstream plan §3, SCHEMA_CLOSED
constraint; ADR-034, ADR-040.)

## When this applies

Any tripstream change that (a) adds a new `*.yaml` operation to a domain,
(b) changes an operation's 15-field contract (§41.1), or (c) bumps a
domain's operation count. Pure data-plane changes (e.g. B3's
`FrameworkRouteSpec` additions, which extend an existing `code.*`
operation's behaviour without a new registry entry) do **not** bump the
registry — they are recorded in the ledger slice instead.

## The process (five steps, in order)

1. **ADR** — create `docs/adr/ADR-0NN.md` (next free number; the index
   `docs/adr/README.md` gets a row). Template:

   ```markdown
   # ADR-0NN — <one-line decision name>

   - Status: accepted | proposed
   - Date: YYYY-MM-DD
   - Related: ADR-XXX, tripstream slice T?2-<name>
   - Phase: <P? / work package>

   ## 1. Decision
   <what changes, in one paragraph — new operations, fields, domains>

   ## 2. Invariants
   - <machine-checkable invariant 1>
   - <machine-checkable invariant 2>

   ## 3. Consequences
   - <what the change means for the spec, the registry, the gates>
   ```

2. **Spec** — update `docs/UKMA_v1.2.3_Full_Spec.md` §36.1 (domain
   counts table) and the relevant operation section. The spec is the
   `source_file` the registry declares.

3. **Registry** — edit `contracts/api/operation-registry.yaml`:
   - bump `spec_version` (minor bump for a new operation within an
     existing api_major; the count block must match the new spec),
   - add the operation with **all 15 §41.1 fields**,
   - update the `counts` block.

4. **Contract check (the spec-bump check)** — run the closure validator;
   it must exit 0 with the *new* counts:

   ```
   cargo run -p ukma-contract-check
   ```

   This enforces DOC-01/02/03 (operation ids unique, closed error/scope/
   event sets, 15 fields per operation), SCHEMA-01/02 (schemas exist and
   are closed) and the PROP-10 drift == 0 between registry, generated
   bindings and the MCP manifest. A red run here is a stop: root-cause,
   fix, re-run. Never record a bump on a red check.

5. **Checkpoint** — append a checkpoint entry to
   `docs/tripstream-state.yaml` (plan §8 step 6) naming the ADR, the new
   `spec_version`, and the executed `cargo run -p ukma-contract-check`
   result with its log path.

## Rules

- One ADR per logical change; ADRs are append-only (a superseded ADR is
  not edited, a new one supersedes it).
- The three parity gates (`s2_coverage.rs`, `b2_coverage.rs`,
  `c2_coverage.rs`) are **never** part of a registry change — they are
  run in the regression sweep (P5) to prove the change did not regress
  ported evidence.
- A spec bump without an ADR, or an ADR whose invariants the contract
  check cannot see, is incomplete and must not be checkpointed.
