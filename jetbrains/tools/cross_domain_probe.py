"""Cross-domain spot check: does the REST surface the plugin's tool window
exposes respond for every domain?

Spawns the gateway (the same child the plugin spawns), waits for the health
endpoint, runs `analyze_repository` first (the auto-index does not pre-populate
the read index), then calls one representative READ operation per domain with
an input built from the manifest's own input schema (required fields filled
with plausible values). Prints the status code + error/success for each.
"""
import json
import re
import subprocess
import sys
import threading
import time
import urllib.request
import urllib.error

BINARY = r"e:\memory\UKMA\target\release\ukma.exe"
ROOT = r"e:\memory\UKMA"
PORT = 29597
BASE = f"http://127.0.0.1:{PORT}"

child = subprocess.Popen(
    [BINARY, "--mcp", "--index-cwd", ROOT],
    stdin=subprocess.PIPE,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.PIPE,
)


def reader():
    for raw in child.stderr:
        line = raw.decode(errors="replace").rstrip()
        if "http=" in line or "indexed" in line:
            print("[stderr] " + line, flush=True)


threading.Thread(target=reader, daemon=True).start()

deadline = time.time() + 180
up = False
while time.time() < deadline:
    try:
        with urllib.request.urlopen(f"{BASE}/api/v1/health", timeout=2) as r:
            if r.status == 200:
                up = True
                break
    except Exception:
        pass
    if child.poll() is not None:
        print("child exited early", flush=True)
        sys.exit(1)
    time.sleep(1)
if not up:
    print("gateway never came up", flush=True)
    sys.exit(1)


def call(operation, input_obj, idempotency_key=None, timeout=120):
    rid = f"probe-{int(time.time() * 1000)}"
    context = {
        "request_id": rid,
        "trace_id": rid,
        "scope": {"tenant_id": "default", "project_id": "default"},
        "principal_id": "intellij",
        "scopes": ["memory:read", "memory:write", "code:read", "code:index",
                   "document:read", "document:write", "trace:read",
                   "traceability:read", "system:read", "pro:read",
                   "gateway:read", "live:read", "peers:list",
                   "namespace:read"],
        "consistency": "read_your_writes",
    }
    if idempotency_key:
        context["idempotency_key"] = idempotency_key
    envelope = {
        "api_version": "1",
        "operation": operation,
        "context": context,
        "input": input_obj,
    }
    data = json.dumps(envelope).encode()
    req = urllib.request.Request(
        f"{BASE}/api/v1/{operation.replace('.', '/')}",
        data=data,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            body = resp.read().decode()
            return resp.status, body
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


SCHEMA_DIR = r"e:\memory\UKMA\contracts\schema\v1"


def load_request_schema(op):
    """Load {op}.request.schema.json and resolve its in-file $refs."""
    import os
    path = os.path.join(SCHEMA_DIR, op + ".request.schema.json")
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    defs = doc.get("$defs", {})

    def resolve(node):
        if not isinstance(node, dict):
            return node
        ref = node.get("$ref")
        key = None
        if ref:
            if ref.startswith("#/$defs/"):
                key = ref[len("#/$defs/"):]
            elif ref in defs:
                key = ref
        if key:
            target = defs.get(key)
            if isinstance(target, dict):
                # splice in a copy of $defs so nested refs stay resolvable
                out = dict(target)
                out["$defs"] = defs
                return out
        out = {}
        for k, v in node.items():
            if isinstance(v, dict):
                out[k] = resolve(v)
            elif isinstance(v, list):
                out[k] = [resolve(x) if isinstance(x, dict) else x for x in v]
            else:
                out[k] = v
        return out

    return resolve(doc)


def fill(schema, depth=0):
    """Build a plausible value for a JSON schema (required fields only)."""
    if not isinstance(schema, dict):
        return None
    if depth > 6:
        return None
    t = schema.get("type")
    if "enum" in schema:
        return schema["enum"][0]
    if "$ref" in schema:
        # unresolved object ref — an empty object is the safest plausible value
        return {}
    if t == "string":
        return "x"
    if t == "boolean":
        return True
    if t in ("integer", "number"):
        return 1
    if t == "array":
        return []
    if t in ("object", None):
        if schema.get("additionalProperties") is False and "properties" not in schema:
            return {}
        out = {}
        for k in schema.get("required", []):
            sub = schema.get("properties", {}).get(k)
            if sub is not None:
                out[k] = fill(sub, depth + 1)
        return out
    return None


# ---- 1. manifest: one representative read per domain ----------------
mp = subprocess.run([BINARY, "manifest"], capture_output=True, timeout=60)
tools = json.loads(mp.stdout.decode()).get("tools", [])
per_domain = {}
for tool in tools:
    name = tool.get("name", "")
    domain = name.removeprefix("ukma_").split("_")[0] if name else "other"
    per_domain.setdefault(domain, []).append(tool)

# representative read ops per domain (prefer a *read*, skip job/writes)
PREFERRED = {
    "code": "ukma_code_find_symbols_v1",
    "system": "ukma_system_capabilities_v1",
    "memory": None,   # picked below: first read-ish op
    "document": None,
    "traceability": None,
    "pro": None,
}

def pick(domain, tools_list):
    pref = PREFERRED.get(domain)
    if pref:
        for t in tools_list:
            if t.get("name") == pref:
                return t
    for t in tools_list:
        n = t.get("name", "")
        if any(m in n for m in ("search", "list", "get_", "find_")):
            return t
    return tools_list[0] if tools_list else None


print("domains in manifest: " + ", ".join(sorted(per_domain.keys())), flush=True)

# ---- 2. analyze first (populates the read index) -------------------
status, body = call("code.analyze_repository", {
    "asynchronous": True,
    "exclude_globs": [],
    "include_globs": [],
    "parser_profile": "default",
    "revision": {"repository_id": "repo-1", "vcs": "git",
                "commit_sha": "@cwd", "dirty_policy": "snapshot"},
}, idempotency_key="probe-analyze-1", timeout=300)
env = json.loads(body)
print(f"code.analyze_repository: HTTP {status} status={env.get('status')}"
      f" job={env.get('data', {}).get('job_id')}", flush=True)

# ---- 3. one read per domain ----------------------------------------
results = []
for domain in sorted(per_domain.keys()):
    tool = pick(domain, per_domain[domain])
    if tool is None:
        continue
    op = tool.get("operation_id")
    doc = load_request_schema(op)
    if doc is None:
        print(f"{op}: no request schema file on disk; skipped", flush=True)
        continue
    # the input shape: doc.properties.input (with $ref resolved to a def)
    input_spec = doc.get("properties", {}).get("input", {})
    inp = fill(input_spec)
    # domain-specific tweaks for plausible inputs
    if domain == "code" and op == "code.find_symbols":
        inp = {"repository_id": "repo-1", "revision": "@cwd",
               "query": "port_for_workspace", "kinds": [],
               "page": {"limit": 3}}
    elif domain == "system" and op == "system.capabilities":
        inp = {}
    elif op == "document.get_ingest_job":
        inp = {"job_id": "x"}
    elif op == "memory.list_working_blocks":
        inp = {"session_id": "x", "agent_id": "x"}
    elif op == "namespace.get_attrs":
        inp = {"ref": "x"}
    elif op == "pro.find_unused_code":
        inp = {"repository_id": "repo-1", "revision": "@cwd"}
    start = time.time()
    status, body = call(op, inp, idempotency_key="probe-" + op, timeout=120)
    dt = time.time() - start
    try:
        env = json.loads(body)
        err = env.get("error") or {}
        code = err.get("code", "-")
    except Exception:
        code = "unparseable"
    ok = status in (200, 201)
    print(f"{op}: HTTP {status} in {dt:.1f}s error={code}"
          + ("" if ok else "  <- input may be implausible (schema-fill)"),
          flush=True)
    results.append((op, status, ok))

print("\nsummary:", flush=True)
for op, status, ok in results:
    print(f"  {op}: {'OK' if ok else 'HTTP ' + str(status)}", flush=True)

child.kill()
