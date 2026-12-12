"""Targeted: the four remaining INVALID_SCHEMA ops. Send corrected inputs
(the real required keys from wire.schema.json) and print the FULL error
body, so the refusal is named — not just the code.

No analyze needed: none of these four is a code-domain read.
"""
import json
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


def call(operation, input_obj, timeout=60):
    rid = f"final-{int(time.time() * 1000)}"
    context = {
        "request_id": rid,
        "trace_id": rid,
        "scope": {"tenant_id": "default", "project_id": "default"},
        "principal_id": "intellij",
        "scopes": ["memory:read", "code:read", "system:read", "pro:read",
                   "gateway:read", "live:read", "peers:list",
                   "namespace:read", "trace:read"],
        "consistency": "read_your_writes",
    }
    envelope = {"api_version": "1", "operation": operation,
               "context": context, "input": input_obj}
    data = json.dumps(envelope).encode()
    req = urllib.request.Request(
        f"{BASE}/api/v1/{operation.replace('.', '/')}",
        data=data, headers={"Content-Type": "application/json"}, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


CASES = [
    ("peers.list", {}),
    ("memory.list_working_blocks",
     {"session_id": "x", "agent_id": "x",
      "page": {"limit": 5}}),
    ("namespace.get_attrs",
     {"resource": {"namespace": "default", "name": "x"}}),
    ("traceability.get_link",
     {"link": {"tenant_id": "default", "project_id": "default",
               "link_id": "x"}}),
]

for op, inp in CASES:
    status, body = call(op, inp)
    try:
        env = json.loads(body)
        err = env.get("error") or {}
        print(f"{op}: HTTP {status} code={err.get('code', '-')} "
              f"msg={err.get('safe_message', '-')}", flush=True)
    except Exception:
        print(f"{op}: HTTP {status} unparseable: {body[:200]}", flush=True)

child.kill()
