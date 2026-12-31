# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SKIP = {"target", ".git", "node_modules", "build", "dist"}

MARKERS = {
    "todo!": re.compile(r"\btodo!\s*\("),
    "unimplemented!": re.compile(r"\bunimplemented!\s*\("),
    "unreachable!": re.compile(r"\bunreachable!\s*\("),
    "panic!": re.compile(r"\bpanic!\s*\("),
    "unwrap()": re.compile(r"\.unwrap\(\)"),
    "expect(": re.compile(r"\.expect\("),
    "unsafe": re.compile(r"\bunsafe\b"),
    "allow(dead_code)": re.compile(r"#\[allow\(dead_code\)\]"),
    "TODO/FIXME": re.compile(r"\b(TODO|FIXME|XXX|HACK)\b"),
}


def cut_tests(text):
    # drop the `#[cfg(test)] mod tests { ... }` tail (first occurrence at line start)
    match = re.search(r"^#\[cfg\(test\)\]", text, re.M)
    if match:
        return text[: match.start()]
    return text


rows = []
for base in ("crates", "apps"):
    for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, base)):
        dirnames[:] = [d for d in dirnames if d not in SKIP and d != "target"]
        if "tests" in dirpath.replace(os.sep, "/").split("/"):
            continue
        for name in filenames:
            if not name.endswith(".rs") or name == "tests.rs" or name.endswith("_tests.rs"):
                continue
            path = os.path.join(dirpath, name)
            text = io.open(path, encoding="utf-8", errors="replace").read()
            prod = cut_tests(text)
            crate = os.path.relpath(path, ROOT).replace(os.sep, "/").split("/")
            crate = crate[1] if crate[0] == "crates" else "/".join(crate[:2])
            counts = {k: len(v.findall(prod)) for k, v in MARKERS.items()}
            rows.append((crate, os.path.relpath(path, ROOT).replace(os.sep, "/"), prod.count("\n"), counts))

by_crate = {}
for crate, rel, loc, counts in rows:
    acc = by_crate.setdefault(crate, {"loc": 0, "files": 0, **{k: 0 for k in MARKERS}})
    acc["loc"] += loc
    acc["files"] += 1
    for key, value in counts.items():
        acc[key] += value

print("%-28s %6s %5s %5s %5s %5s %5s %6s %5s %5s %5s" % (
    "crate", "loc", "files", "todo!", "unimp", "unre", "panic", "unwrap", "expect", "unsafe", "dead"))
total = {"loc": 0}
for crate in sorted(by_crate, key=lambda c: -by_crate[c]["loc"]):
    acc = by_crate[crate]
    print("%-28s %6d %5d %5d %5d %5d %5d %6d %5d %5d %5d" % (
        crate, acc["loc"], acc["files"], acc["todo!"], acc["unimplemented!"], acc["unreachable!"],
        acc["panic!"], acc["unwrap()"], acc["expect("], acc["unsafe"], acc["allow(dead_code)"]))
    total["loc"] += acc["loc"]
print("total production LOC:", total["loc"])

print("--- files with todo!/unimplemented!")
for crate, rel, loc, counts in rows:
    if counts["todo!"] or counts["unimplemented!"]:
        print("  %s todo!=%d unimp=%d" % (rel, counts["todo!"], counts["unimplemented!"]))

print("--- TODO/FIXME comments (top 25)")
todo_rows = sorted(rows, key=lambda r: -r[3]["TODO/FIXME"])[:25]
for crate, rel, loc, counts in todo_rows:
    if counts["TODO/FIXME"]:
        print("  %3d  %s" % (counts["TODO/FIXME"], rel))
