import json
import io

d = json.load(
    io.open(r"e:\memory\UKMA\contracts\schema\v1\wire.schema.json", encoding="utf-8")
)
cv = d["$defs"]["CodeJobView"]
ch = d["$defs"]["CodeJobHandle"]
print("CodeJobView etag:", "etag" in cv["properties"])
print("CodeJobHandle etag:", "etag" in ch["properties"])
print("CodeJobView required:", cv["required"])
print("CodeJobHandle required:", ch["required"])
print()
print(json.dumps(cv["properties"]["etag"], indent=1))
