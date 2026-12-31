# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

# `\s*` spans newlines on purpose: the chained form
#     self.event_failures
#         .lock()
#         .unwrap()
#         .push(..)
# is just as much a poison site as the one-line form (the first version of this
# script missed 4 of them in memory-domain alone).
lock_re = re.compile(r"\.lock\(\)\s*\.\s*(unwrap|expect)\(\s*(?:\"[^\"]*\")?\s*\)")
hits = {}
for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in SKIP and d != "target"]
        for n in fn:
            if not n.endswith(".rs") or n == "tests.rs" or n.endswith("_tests.rs"):
                continue
            path = os.path.join(dp, n)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            if "/tests/" in rel:
                continue
            text = io.open(path, encoding="utf-8", errors="replace").read()
            match = re.search(r"^#\[cfg\(test\)\]", text, re.M)
            prod = text[: match.start()] if match else text
            for found in lock_re.finditer(prod):
                line_no = prod.count("\n", 0, found.start()) + 1
                snippet = " ".join(found.group(0).split())[:90]
                hits.setdefault(rel, []).append((line_no, snippet))

total = sum(len(v) for v in hits.values())
print("production `.lock().unwrap()/expect()` sites:", total, "in", len(hits), "files")


def crate_of(rel):
    parts = rel.split("/")
    return parts[1] if parts[0] == "crates" else "/".join(parts[:2])


by_crate = {}
for rel, entries in hits.items():
    by_crate.setdefault(crate_of(rel), []).append((rel, entries))

for crate in sorted(by_crate, key=lambda c: -sum(len(e) for _, e in by_crate[c])):
    entries = by_crate[crate]
    count = sum(len(e) for _, e in entries)
    print("%-26s %4d  %s" % (crate, count, ", ".join(r.split("/")[-1] for r, _ in entries[:5])))

print("\ntop files:")
flat = sorted(((len(v), k) for k, v in hits.items()), reverse=True)[:12]
for count, rel in flat:
    print("  %3d  %s" % (count, rel))
