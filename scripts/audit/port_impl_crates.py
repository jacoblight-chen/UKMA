# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

# collect every pub trait declared in the non-adapter crates
traits = {}
for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in SKIP and d != "target"]
        for n in fn:
            if not n.endswith(".rs"):
                continue
            path = os.path.join(dp, n)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            text = io.open(path, encoding="utf-8", errors="replace").read()
            for trait in re.findall(r"^pub trait (\w+)", text, re.M):
                traits.setdefault(trait, set()).add(rel)

# collect implementors across every crate
impls = {}
for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in SKIP and d != "target"]
        for n in fn:
            if not n.endswith(".rs"):
                continue
            path = os.path.join(dp, n)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            crate = rel.split("/")[1] if rel.startswith("crates/") else "/".join(rel.split("/")[:2])
            text = io.open(path, encoding="utf-8", errors="replace").read()
            for name in re.findall(r"\bimpl(?:<[^>{]*>)?\s+[\w:]*\b([A-Z]\w*)\s+for\s", text):
                if name in traits:
                    impls.setdefault(name, set()).add(crate)

orphans = []
for trait in sorted(traits):
    owners = impls.get(trait, set())
    if not owners:
        orphans.append(trait)

print("traits:", len(traits))
print("traits with no impl anywhere (0 implementors):", len(orphans))
for trait in orphans:
    print("   %-30s declared in %s" % (trait, sorted(traits[trait])[:2]))

print("\ntraits whose only implementors are testing helpers:")
for trait in sorted(traits):
    owners = impls.get(trait, set())
    if owners and all(o.endswith(("storage-ports", "testing")) for o in owners):
        print("   %-30s %s" % (trait, sorted(owners)))
