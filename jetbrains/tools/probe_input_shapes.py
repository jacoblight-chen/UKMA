"""Print the required input fields (and def requirements) for the four
INVALID_SCHEMA ops, to confirm the 400s are probe-side (wrong input
guess), not product defects."""
import json
import os

SCHEMA_DIR = r"e:\memory\UKMA\contracts\schema\v1"
ops = ["peers.list", "memory.list_working_blocks",
       "namespace.get_attrs", "traceability.get_link"]

for op in ops:
    path = os.path.join(SCHEMA_DIR, op + ".request.schema.json")
    if not os.path.exists(path):
        print(op, ": no schema file")
        continue
    with open(path, encoding="utf-8") as f:
        d = json.load(f)
    inp = d.get("properties", {}).get("input", {})
    ref = inp.get("$ref", "")
    req = inp.get("required", [])
    defs = d.get("$defs", {})
    target = None
    if ref:
        key = ref.split("/")[-1] if ref.startswith("#") else ref
        target = defs.get(key)
    treq = target.get("required", []) if isinstance(target, dict) else []
    tprops = target.get("properties", {}) if isinstance(target, dict) else {}
    print(f"{op}: ref={ref} input.required={req} def.required={treq}")
    for k in treq:
        v = tprops.get(k, {})
        print(f"    {k}: {json.dumps(v)[:100]}")
