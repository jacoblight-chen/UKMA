"""The per-op request schemas ref into wire.schema.json — print the
required fields of those four defs there."""
import json

path = r"e:\memory\UKMA\contracts\schema\v1\wire.schema.json"
with open(path, encoding="utf-8") as f:
    d = json.load(f)
defs = d.get("$defs", {})
for key in ["PeerList", "ListWorkingBlocks", "NamespaceGetAttrs", "GetLink"]:
    t = defs.get(key)
    if t is None:
        print(key, ": not in wire schema")
        continue
    req = t.get("required", [])
    props = t.get("properties", {})
    print(f"{key}: required={req}")
    for k in req:
        v = props.get(k, {})
        print(f"    {k}: {json.dumps(v)[:90]}")
