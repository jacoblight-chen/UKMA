import json

base = r"e:\memory\UKMA\contracts"

wire = json.load(open(base + r"\schema\v1\wire.schema.json", encoding="utf-8"))
for name in ("CodeJobHandle", "CodeGetJob", "CodeCancelJob"):
    print(f"=== {name} ===")
    print(json.dumps(wire["$defs"].get(name), indent=1))

print("\n=== analyze_repository response.data ref ===")
resp = json.load(
    open(base + r"\schema\v1\code.analyze_repository.response.schema.json", encoding="utf-8")
)
print(json.dumps(resp["properties"]["data"], indent=1))

print("\n=== cancel_analysis_job input ===")
inp = json.load(
    open(base + r"\mcp\tools\ukma_code_cancel_analysis_job_v1.input.schema.json", encoding="utf-8")
)
print(json.dumps(inp, indent=1)[:1500])
