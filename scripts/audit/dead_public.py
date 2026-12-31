# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

CRATES = [
    "intelligence-core", "graph-engine", "ukma-types", "storage-ports", "storage-router", "ukma-crypto",
    "retrieval-engine", "embedding-engine", "context-engine", "indexing-engine",
    "code-intelligence", "database-intelligence", "document-intelligence", "memory-domain",
    "memory-extraction", "traceability-engine",
]

# whole-repo corpus of rust sources
corpus = {}
for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in SKIP and d != "target"]
        for n in fn:
            if n.endswith(".rs"):
                path = os.path.join(dp, n)
                corpus[os.path.relpath(path, ROOT).replace(os.sep, "/")] = io.open(
                    path, encoding="utf-8", errors="replace"
                ).read()

blob = "\n".join(corpus.values())
words = re.findall(r"[A-Za-z_][A-Za-z0-9_]*", blob)
from collections import Counter

counts = Counter(words)

items = []
for crate in CRATES:
    base = os.path.join(ROOT, "crates", crate, "src")
    for dp, dn, fn in os.walk(base):
        for n in fn:
            if not n.endswith(".rs"):
                continue
            rel = os.path.relpath(os.path.join(dp, n), ROOT).replace(os.sep, "/")
            text = corpus.get(rel, "")
            match = re.search(r"^#\[cfg\(test\)\]", text, re.M)
            prod = text[: match.start()] if match else text
            for kind, name in re.findall(r"^\s*pub (?:async )?fn (\w+)|^\s*pub fn (\w+)", prod, re.M):
                pass
            for m in re.finditer(r"^\s*pub(?: async)? fn (\w+)", prod, re.M):
                items.append((crate, rel, m.group(1)))

print("public functions in L2/L3 crates:", len(items))
never = [(c, r, n) for c, r, n in items if counts.get(n, 0) <= 1]
print("never referenced anywhere (count <= 1):", len(never))
by_crate = {}
for crate, rel, name in never:
    by_crate.setdefault(crate, []).append((rel, name))
for crate in sorted(by_crate, key=lambda c: -len(by_crate[c])):
    entries = by_crate[crate]
    print("  %-26s %3d  %s" % (crate, len(entries), ", ".join(n for _, n in entries[:6])))
