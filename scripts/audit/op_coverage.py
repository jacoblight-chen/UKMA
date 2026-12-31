# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REG = os.path.join(ROOT, "contracts", "api", "operation-registry.yaml")
reg = io.open(REG, encoding="utf-8").read()

# op -> domain
pairs = re.findall(r"^  - operation_id: (\S+)\n(?:.*\n)*?    domain: (\S+)", reg, re.M)
op_domain = {}
for op, domain in re.findall(
    r"^  - operation_id: (\S+)[\s\S]{0,200}?^    domain: (\S+)", reg, re.M
):
    op_domain[op] = domain
print("ops with a domain:", len(op_domain))

# handlers registered in ukma-mcp
handlers_dir = os.path.join(ROOT, "crates", "ukma-mcp", "src", "handlers")
registered = set()
for dp, dn, fn in os.walk(handlers_dir):
    for n in fn:
        if not n.endswith(".rs"):
            continue
        text = io.open(os.path.join(dp, n), encoding="utf-8", errors="replace").read()
        for op in re.findall(r'"([a-z][a-z0-9_]*\.[a-z0-9_.]+)"', text):
            if op in op_domain:
                registered.add(op)
print("ops mentioned in handler sources:", len(registered))

by_domain = {}
for op, domain in op_domain.items():
    acc = by_domain.setdefault(domain, {"total": 0, "registered": 0, "missing": []})
    acc["total"] += 1
    if op in registered:
        acc["registered"] += 1
    else:
        acc["missing"].append(op)

print("\n%-24s %6s %6s  missing" % ("domain", "total", "wired"))
for domain in sorted(by_domain):
    acc = by_domain[domain]
    print("%-24s %6d %6d  %s" % (domain, acc["total"], acc["registered"], ", ".join(acc["missing"][:6])))

print("\ntotal missing:", sum(len(a["missing"]) for a in by_domain.values()))
