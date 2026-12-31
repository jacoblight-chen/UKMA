# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REG = os.path.join(ROOT, "contracts", "api", "operation-registry.yaml")
ERR = os.path.join(ROOT, "contracts", "api", "error-registry.yaml")
FIX = os.path.join(ROOT, "contracts", "fixtures", "v1")

reg = io.open(REG, encoding="utf-8").read()
ops = re.findall(r"^  - operation_id: (\S+)", reg, re.M)
print("operations:", len(ops))

# fixtures per op
missing_valid = []
missing_invalid = []
for op in ops:
    d = os.path.join(FIX, op)
    if not os.path.isdir(d):
        missing_valid.append(op)
        continue
    valid = os.path.join(d, "valid")
    invalid = os.path.join(d, "invalid")
    if not (os.path.isdir(valid) and os.listdir(valid)):
        missing_valid.append(op)
    if not (os.path.isdir(invalid) and os.listdir(invalid)):
        missing_invalid.append(op)
print("ops with no valid fixture:", len(missing_valid), missing_valid[:12])
print("ops with no invalid fixture:", len(missing_invalid), missing_invalid[:12])

# declared error codes vs codes actually mentioned in Rust sources
declared = set(re.findall(r"^  - code: (\S+)", io.open(ERR, encoding="utf-8").read(), re.M))
print("error codes:", len(declared))

corpus = []
for base in ("crates", "apps"):
    for dp, dn, fn in os.walk(os.path.join(ROOT, base)):
        dn[:] = [d for d in dn if d not in {"target", ".git", "node_modules"}]
        for n in fn:
            if n.endswith(".rs"):
                corpus.append(io.open(os.path.join(dp, n), encoding="utf-8", errors="replace").read())
blob = "\n".join(corpus)
# drop contract-check (it only reads the registries) so a code being "mentioned" there does not count
unused = []
for code in sorted(declared):
    occurrences = blob.count('"%s"' % code) + blob.count("'%s'" % code)
    if occurrences == 0:
        unused.append(code)
print("error codes never quoted in Rust source:", len(unused), unused)

# ops that declare tests: ids — how many distinct ids, and are they referenced elsewhere?
test_ids = set(re.findall(r"^      - ([A-Z][A-Z0-9\-]*)$", reg, re.M))
print("distinct tests: ids in the registry:", len(test_ids))
sample = sorted(test_ids)[:8]
print("sample:", sample)
found = sum(1 for tid in test_ids if tid in blob)
print("test ids mentioned in Rust source:", found, "of", len(test_ids))
