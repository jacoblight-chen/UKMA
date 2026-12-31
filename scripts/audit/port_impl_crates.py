# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

# 刻意未接（是決定，不是缺陷；不要為了讓下面這張表變短而「修」出一個假實作）：
#   - memory-domain::TranslationCachePort — OP-C1（2026-12-31）：沒有模型可接，
#     `translation_cache_warm` 在任何 build 都不可用；`maintenance_gap` 的訊息
#     已改成「no TranslationCachePort implementation exists」（計畫 §9 OP-C1）。
#     `crates/memory-domain/tests/maintenance.rs` 有一個 test-only 實作，用來釘住
#     「接上 port 就能跑」這條正向路徑——它不算產品實作（下面會分開列）。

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

# collect implementors across every crate (prod_impls excludes `tests/` targets)
impls = {}
prod_impls = {}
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
            # A `tests/` target is not a product implementation: an impl there
            # only pins behaviour (OP-C1's `TranslationCachePort` case).
            test_only_file = "/tests/" in rel or rel.endswith(("_tests.rs", "tests.rs"))
            for name in re.findall(r"\bimpl(?:<[^>{]*>)?\s+[\w:]*\b([A-Z]\w*)\s+for\s", text):
                if name in traits:
                    impls.setdefault(name, set()).add(crate)
                    if not test_only_file:
                        prod_impls.setdefault(name, set()).add(crate)

orphans = []
for trait in sorted(traits):
    owners = prod_impls.get(trait, set())
    if not owners:
        orphans.append(trait)

print("traits:", len(traits))
print("traits with no production impl (0 implementors outside tests/):", len(orphans))
for trait in orphans:
    test_only = sorted(impls.get(trait, set()))
    print(
        "   %-30s declared in %s%s"
        % (
            trait,
            sorted(traits[trait])[:2],
            "  [test-only impl in %s]" % test_only if test_only else "",
        )
    )

print("\ntraits whose only implementors are testing helpers:")
for trait in sorted(traits):
    owners = impls.get(trait, set())
    if owners and all(o.endswith(("storage-ports", "testing")) for o in owners):
        print("   %-30s %s" % (trait, sorted(owners)))
