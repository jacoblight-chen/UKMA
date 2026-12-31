# 來源：2026-12-31 L0–L5 重新盤點（docs/UKMA_L0-L5_Optimization_Plan.md OP-00）
import io
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

LAYERS = {
    "L0": ["ukma-contracts", "ukma-contract-check"],
    "L1": [
        "ukma-adapter-embedded",
        "ukma-adapter-filesystem",
        "ukma-adapter-sqlite",
        "ukma-adapter-postgres",
        "ukma-adapter-qdrant",
        "ukma-adapter-neo4j",
        "ukma-adapter-mysql",
    ],
    "L2a": [
        "intelligence-core",
        "graph-engine",
        "ukma-types",
        "storage-ports",
        "storage-router",
        "ukma-crypto",
        # OP-B2: 純庫裡的共用核心（隱私目錄與設定）歸 L2a
        "ukma-privacy",
        "ukma-config",
    ],
    "L2b": ["retrieval-engine", "embedding-engine"],
    "L2pre": ["context-engine", "indexing-engine"],
    "L3": [
        "code-intelligence",
        "database-intelligence",
        "document-intelligence",
        "memory-domain",
        "memory-extraction",
        "traceability-engine",
        # OP-B2: 依賴 memory-domain 的網域級能力
        "ukma-pack",
        # OP-B3: 網域 port 的 adapter 實作（需同時看見網域型別與 vendor SDK）
        "ukma-domain-stores",
    ],
    "L4": [
        "ukma-mcp",
        "ukma-composition",
        "ukma-hooks",
        "ukma-security",
        "ukma-worker",
        "ukma-napi",
    ],
    "L5": ["ukma-cli", "ukma-server", "ukma-bot", "ukma-integration", "ukma-bench"],
}

RANK = {"L1": 1, "L2a": 2, "L2pre": 2, "L2b": 3, "L3": 4, "L4": 5, "L5": 6, "L0": 0}

crate_layer = {}
for layer, crates in LAYERS.items():
    for crate in crates:
        crate_layer[crate] = layer

# read every Cargo.toml in the workspace
manifests = {}
for dirpath, dirnames, filenames in os.walk(ROOT):
    dirnames[:] = [d for d in dirnames if d not in {"target", ".git", "node_modules"}]
    if "Cargo.toml" in filenames:
        path = os.path.join(dirpath, "Cargo.toml")
        text = io.open(path, encoding="utf-8", errors="replace").read()
        name = re.search(r'^name\s*=\s*"([^"]+)"', text, re.M)
        if name:
            manifests[name.group(1)] = (path, text)

print("workspace crates:", len(manifests))


def deps_of(text):
    out = {}
    section = None
    for line in text.split("\n"):
        m = re.match(r"^\s*\[([^\]]+)\]", line)
        if m:
            section = m.group(1)
            continue
        if section and section.endswith("dependencies"):
            m = re.match(r"^\s*([A-Za-z0-9_\-]+)\s*=", line)
            if m:
                out[m.group(1)] = section
    return out


edges = []
for crate, (path, text) in sorted(manifests.items()):
    layer = crate_layer.get(crate)
    if layer is None:
        continue
    for dep, section in deps_of(text).items():
        if dep in crate_layer and dep != crate:
            edges.append((crate, layer, dep, crate_layer[dep], section))

print("internal edges:", len(edges))

# Classify every upward edge (rank(dep) > rank(self)).
#
#  - dev-only       : declared under [dev-dependencies]; excluded from the rule
#                     (storage-router -> ukma-adapter-sqlite, ukma-napi -> ukma-server)
#  - port-inversion : an L1 adapter depending on the shared core (L2a) -- it
#                     implements the ports declared there (storage-ports,
#                     graph-engine) and may use the shared core itself
#                     (ukma-types' lock helper). Expected by the port/adapter
#                     inversion; NOT a violation.
#  - violation      : everything else -- these are what OP-B3 must remove.
#                     (kept identical to `is_upward_offence` in
#                      crates/memory-domain/tests/architecture.rs `mc_debt_05`)
upward = [e for e in edges if RANK[e[3]] > RANK[e[1]]]
dev_only = [e for e in upward if "dev-dependencies" in e[4]]
port_inversion = [
    e for e in upward if e not in dev_only and e[1] == "L1" and RANK[e[3]] == 2
]
violations = [e for e in upward if e not in dev_only and e not in port_inversion]

print("upward edges:", len(upward))
print("  dev-only (excluded from the rule):", len(dev_only))
print("  port-inversion L1 -> L2a (expected):", len(port_inversion))
print("  VIOLATIONS:", len(violations))
for e in violations:
    print("    ", e[0], "(%s)" % e[1], "->", e[2], "(%s)" % e[3], "[%s]" % e[4])

# edges that skip more than one level downward (informational)
cross = {}
for crate, la, dep, lb, section in edges:
    key = (la, lb)
    cross.setdefault(key, set()).add((crate, dep, section))
print("--- layer pair matrix")
for key in sorted(cross):
    deps = cross[key]
    names = sorted({"%s->%s" % (c, d) for c, d, s in deps})
    print("  %-6s -> %-6s  %2d crates: %s" % (key[0], key[1], len(names), ", ".join(names[:8])))
