"""Dump the full raw responses of the job ops to see every field the
server actually emits (the schema is a 'Phase 4 candidate' and may lag)."""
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


def raw(operation, input_obj, idempotency_key=None, timeout=120):
    rid = f"dump-{int(time.time() * 1000)}"
    context = {
        "request_id": rid,
        "trace_id": rid,
        "scope": {"tenant_id": "default", "project_id": "default"},
        "principal_id": "intellij",
        "scopes": ["memory:read", "code:read", "code:index", "system:read"],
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
            return resp.status, resp.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()
    except Exception as e:
        return None, str(e)


s, body = raw(
    "code.analyze_repository",
    {
        "asynchronous": True,
        "exclude_globs": [],
        "include_globs": [],
        "parser_profile": "default",
        "revision": {
            "repository_id": "repo-1",
            "vcs": "git",
            "commit_sha": "@cwd",
            "dirty_policy": "snapshot",
        },
    },
    idempotency_key=f"dump-{int(time.time())}",
)
print(f"\n=== analyze_repository ({s}) ===", flush=True)
print(body, flush=True)

# job_id from the handle
job_id = None
try:
    j = json.loads(body)
    if j.get("status") == "ok":
        job_id = j.get("data", {}).get("job_id")
except Exception:
    pass

s, body = raw("code.get_analysis_job", {"job_id": job_id or "job-code-1"})
print(f"\n=== get_analysis_job ({s}) ===", flush=True)
print(body, flush=True)

s, body = raw(
    "code.cancel_analysis_job",
    {"job_id": job_id or "job-code-1", "reason": "raw dump"},
    idempotency_key=f"cancel-{int(time.time())}",
)
print(f"\n=== cancel_analysis_job (no explicit etag) ({s}) ===", flush=True)
print(body, flush=True)

child.kill()
child.wait(timeout=10)
print("\ndone", flush=True)
