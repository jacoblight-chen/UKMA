import json
s = open(
    r"e:\memory\UKMA\contracts\schema\v1\wire.schema.json", encoding="utf-8"
).read()
d = json.loads(s)
cv = d["$defs"].get("CodeJobView")
print(json.dumps(cv, indent=1))
# Also list any $defs whose name mentions job/etag
print("\n--- defs mentioning job/etag ---")
for k in d["$defs"]:
    if "job" in k.lower() or "etag" in k.lower():
        print(k)
