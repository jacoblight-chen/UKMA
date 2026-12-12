import json

with open(r"E:\memory\UKMA\contracts\schema\v1\shared.schema.json", encoding="utf-8") as f:
    s = json.load(f)

ed = s.get("$defs", {}).get("ErrorDetail", {})
print(json.dumps(ed, indent=1))
