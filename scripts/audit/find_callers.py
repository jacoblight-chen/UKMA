# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
# 用法：python scripts/audit/find_callers.py <符號名>
# 註（OP-C4，2026-12-31）：只切掉檔尾的 `#[cfg(test)] mod ...`；早期版本的
# 「切在第一個 #[cfg(test)]」會讓帶有 test-only static 的檔（ukma-composition）
# 整個看起來沒有呼叫者，實測因此漏掉 3 個 `assert_ready` 呼叫點。
import io
import os
import re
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
            # Cut at the **trailing** `#[cfg(test)] mod ...` block, not at the
            # first `#[cfg(test)]` item: a file that carries a test-only static
            # early (ukma-composition's `TEST_ENV_LOCK`) hides every real call
            # site behind it. OP-C4 found exactly that.
            mods = list(re.finditer(r"(?m)^#\[cfg\(test\)\]\r?\nmod ", text))
            prod = text[: mods[-1].start()] if mods else text
            if NEEDLE in prod:
                for i, line in enumerate(prod.split("\n"), 1):
                    if NEEDLE in line:
                        print("%s:%d  %s" % (rel, i, line.strip()[:110]))
