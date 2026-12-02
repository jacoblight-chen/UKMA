#!/usr/bin/env python3
"""Phase 9 audit gate: plan/ledger/evidence consistency.

Exit codes:
  0  consistent
  1  inconsistency found

Checks (all are machine-verifiable, no interpretation):
  * plan.yaml parses and required top-level keys exist
  * every slice id is unique; every dep points at a known slice; the dep graph is acyclic
  * every slice gate exists in gates[]
  * every operation belongs to a known slice
  * every operation event is declared in registry_delta (or events_existing)
  * every operation error is declared in registry_delta
  * per_domain counts sum to operations_total_to
  * a slice with status in {implemented, verified, done} has a ledger file
  * a slice with status == done has a non-empty evidence directory
"""

from __future__ import annotations

import os
import sys

try:
    import yaml  # type: ignore
except ImportError:  # pragma: no cover
    print("check_phase9_ledger: PyYAML is required (pip install pyyaml)")
    sys.exit(2)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PLAN = os.path.join(ROOT, "docs", "memory-completeness", "plan.yaml")
LEDGER_DIR = os.path.join(ROOT, "docs", "memory-completeness", "ledger")
EVIDENCE_DIR = os.path.join(ROOT, "docs", "memory-completeness", "evidence")

DONE_STATES = {"implemented", "verified", "done"}


def main() -> int:
    with open(PLAN, encoding="utf-8") as handle:
        plan = yaml.safe_load(handle)

    errors: list[str] = []

    for key in ("meta", "slices", "operations", "gates", "registry_delta", "requirements"):
        if key not in plan:
            errors.append(f"plan.yaml missing top-level key: {key}")
    if errors:
        return report(errors)

    slices = {}
    for item in plan["slices"]:
        if item["id"] in slices:
            errors.append(f"duplicate slice id: {item['id']}")
        slices[item["id"]] = item

    gates = {gate["id"] for gate in plan["gates"]}

    for item in plan["slices"]:
        if item["gate"] not in gates:
            errors.append(f"{item['id']}: unknown gate {item['gate']}")
        for dep in item.get("deps", []):
            if dep not in slices:
                errors.append(f"{item['id']}: unknown dependency {dep}")

    # cycle detection
    state: dict[str, int] = {}

    def visit(node: str) -> None:
        state[node] = 1
        for dep in slices[node].get("deps", []):
            if state.get(dep) == 1:
                errors.append(f"dependency cycle at {dep}")
            elif dep in slices and state.get(dep) is None:
                visit(dep)
        state[node] = 2

    for node in slices:
        if state.get(node) is None:
            visit(node)

    delta = plan["registry_delta"]
    declared_events = set(delta["events_added"])
    declared_errors = set(delta["errors_added"])
    per_domain = delta["per_domain"]
    if sum(per_domain.values()) != delta["operations_total_to"]:
        errors.append("per_domain counts do not sum to operations_total_to")
    expected_new = delta["operations_total_to"] - delta["operations_total_from"]
    if len(plan["operations"]) != expected_new:
        errors.append(
            f"operation entries ({len(plan['operations'])}) != expected new ({expected_new})"
        )

    seen_ops = set()
    for op in plan["operations"]:
        op_id = op["operation_id"]
        if op_id in seen_ops:
            errors.append(f"duplicate operation: {op_id}")
        seen_ops.add(op_id)
        if op["slice"] not in slices:
            errors.append(f"{op_id}: unknown slice {op['slice']}")
        existing = set(op.get("events_existing", []))
        for event in op.get("events", []):
            if event not in declared_events and event not in existing:
                errors.append(f"{op_id}: undeclared event {event}")
        for code in op.get("errors_new", []):
            if code not in declared_errors:
                errors.append(f"{op_id}: undeclared error {code}")

    for slice_id, item in slices.items():
        status = item.get("status")
        ledger = os.path.join(LEDGER_DIR, f"mc-{slice_id.lower().replace('m9-', '')}.yaml")
        if status in DONE_STATES and not os.path.exists(ledger):
            errors.append(f"{slice_id}: status {status} but no ledger ({os.path.basename(ledger)})")
        if status == "done":
            evidence = os.path.join(EVIDENCE_DIR, slice_id.lower().replace("m9-", "") + "/")
            if not os.path.isdir(evidence) or not os.listdir(evidence):
                errors.append(f"{slice_id}: status done but evidence directory is empty")

    return report(errors)


def report(errors: list[str]) -> int:
    if errors:
        print("phase9 audit: FAIL")
        for error in errors:
            print(f"  - {error}")
        return 1
    print("phase9 audit: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
