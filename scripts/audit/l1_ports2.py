# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ADAPTERS = ["embedded", "filesystem", "sqlite", "postgres", "mysql", "qdrant", "neo4j", "dbclient"]

# every port trait that an adapter could implement: storage-ports + graph-engine
# + the per-domain persistence ports
PORTS = {}
for rel, pattern in [
    ("crates/storage-ports/src", r"^pub trait (\w+)"),
    ("crates/graph-engine/src", r"^pub trait (\w+)"),
    ("crates/code-intelligence/src", r"^pub trait (\w+)"),
    ("crates/document-intelligence/src", r"^pub trait (\w+)"),
    ("crates/database-intelligence/src", r"^pub trait (\w+)"),
    ("crates/memory-domain/src", r"^pub trait (\w+)"),
    ("crates/traceability-engine/src", r"^pub trait (\w+)"),
]:
    base = os.path.join(ROOT, rel.replace("/", os.sep))
    for dp, dn, fn in os.walk(base):
        dn[:] = [d for d in dn if d != "target"]
        for n in fn:
            if not n.endswith(".rs"):
                continue
            text = io.open(os.path.join(dp, n), encoding="utf-8", errors="replace").read()
            for trait in re.findall(pattern, text, re.M):
                PORTS[trait] = rel.split("/")[1]

print("candidate port traits:", len(PORTS))

matrix = {}
for adapter in ADAPTERS:
    base = os.path.join(ROOT, "crates", "adapters", adapter, "src")
    found = set()
    for dp, dn, fn in os.walk(base):
        for n in fn:
            if not n.endswith(".rs"):
                continue
            text = io.open(os.path.join(dp, n), encoding="utf-8", errors="replace").read()
            match = re.search(r"^#\[cfg\(test\)\]", text, re.M)
            prod = text[: match.start()] if match else text
            for name in re.findall(r"\bimpl(?:<[^>{]*>)?\s+[\w:]*\b([A-Z]\w*)\s+for\s", prod):
                if name in PORTS:
                    found.add(name)
    matrix[adapter] = found

print("%-12s %s" % ("adapter", "ports"))
for adapter in ADAPTERS:
    print("%-12s %2d %s" % (adapter, len(matrix[adapter]), ", ".join(sorted(matrix[adapter]))))

print("\nports with no adapter implementor:")
for trait in sorted(PORTS):
    owners = [a for a in matrix if trait in matrix[a]]
    if not owners:
        print("   %-28s (%s)" % (trait, PORTS[trait]))
