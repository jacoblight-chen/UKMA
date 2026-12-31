# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
NEEDLE = sys.argv[1] if len(sys.argv) > 1 else "assert_ready"
SKIP = {"target", ".git", "node_modules", "build", "dist"}

for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in SKIP and d != "target"]
        for n in fn:
            if not n.endswith(".rs"):
                continue
            path = os.path.join(dp, n)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            text = io.open(path, encoding="utf-8", errors="replace").read()
            if NEEDLE not in text:
                continue
            match = __import__("re").search(r"^#\[cfg\(test\)\]", text, __import__("re").M)
            prod = text[: match.start()] if match else text
            if NEEDLE in prod:
                for i, line in enumerate(prod.split("\n"), 1):
                    if NEEDLE in line:
                        print("%s:%d  %s" % (rel, i, line.strip()[:110]))
