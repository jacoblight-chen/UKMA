"""Print required_scopes for the probe's 403'd + 400'd ops (from the
generated registry mirror)."""
import re

path = r"e:\memory\UKMA\crates\ukma-contracts\src\generated\operations.rs"
s = open(path, encoding="utf-8").read()
want = ["gateway.upstream_list", "live.list", "peers.list",
        "traceability.get_link", "memory.list_working_blocks",
        "document.get_ingest_job", "namespace.get_attrs",
        "pro.find_unused_code"]
for op in want:
    i = s.find('operation_id: "' + op + '"')
    if i < 0:
        print(op, ": not in generated registry")
        continue
    seg = s[i:i + 700]
    m = re.search(r"required_scopes: &\[(.*?)\]", seg)
    print(op, "->", m.group(1) if m else "?")
