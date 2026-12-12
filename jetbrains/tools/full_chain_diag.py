"""Verify the full plugin call chain against the release binary, in the
correct order (analyze first, which populates the read indices), with a
long client timeout so we can measure the server's real latency."""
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
REPO = "repo-1"

child = subprocess.Popen(
    [BINARY, "--mcp", "--index-cwd", ROOT],
    stdin=subprocess.PIPE,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.PIPE,
)


def reader():
    for raw in child.stderr:
        print("[stderr] " + raw.decode(errors="replace").rstrip(), flush=True)


threading.Thread(target=reader, daemon=True).start()

deadline = time.time() + 180
http_up = False
while time.time() < deadline:
    try:
        with urllib.request.urlopen(
            f"{BASE}/api/v1/health", timeout=2
        ) as r:
            if r.status == 200:
                http_up = True
                break
    except Exception:
        pass
    if child.poll() is not None:
        print("child exited early", flush=True)
        sys.exit(1)
    time.sleep(1)

if not http_up:
    print("gateway never came up; aborting", flush=True)
    sys.exit(1)
print("gateway up", flush=True)


def call(operation, input_obj, idempotency_key=None, timeout=300):
    rid = f"diag-{int(time.time() * 1000)}"
    context = {
        "request_id": rid,
        "trace_id": rid,
        "scope": {"tenant_id": "default", "project_id": "default"},
        "principal_id": "intellij",
        "scopes": [
            "memory:read",
            "code:read",
            "code:index",
            "document:read",
            "system:read",
            "traceability:read",
        ],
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
    t0 = time.time()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            body = json.loads(resp.read().decode())
            print(
                f"\n{operation}: HTTP {resp.status} in {time.time() - t0:.1f}s "
                f"(status={body.get('status')})",
                flush=True,
            )
            return resp.status, body
    except urllib.error.HTTPError as e:
        body = json.loads(e.read().decode())
        print(
            f"\n{operation}: HTTP {e.code} in {time.time() - t0:.1f}s "
            f"(status={body.get('status')}, code={body.get('error', {}).get('code')})",
            flush=True,
        )
        return e.code, body
    except Exception as e:
        print(f"\n{operation}: EXCEPTION in {time.time() - t0:.1f}s: {e}", flush=True)
        return None, {"exception": str(e)}


# 1. analyze_repository (idempotency-gated) — measure real latency
status, body = call(
    "code.analyze_repository",
    {
        "asynchronous": True,
        "exclude_globs": [],
        "include_globs": [],
        "parser_profile": "default",
        "revision": {
            "repository_id": REPO,
            "vcs": "git",
            "commit_sha": "@cwd",
            "dirty_policy": "snapshot",
        },
    },
    idempotency_key=f"diag-analyze-{int(time.time())}",
)
job_id = None
if body and body.get("status") == "ok":
    data = body.get("data", {})
    job_id = data.get("job_id") or (data.get("job") or {}).get("job_id")
    print(f"job_id = {job_id}", flush=True)
    etag = data.get("etag") or (data.get("job") or {}).get("etag")
    print(f"analyze etag = {etag}", flush=True)

# 2. find_symbols now (read index populated by the analyze job)
status, body = call(
    "code.find_symbols",
    {
        "repository_id": REPO,
        "revision": "@cwd",
        "query": "port_for_workspace",
        "kinds": [],
        "page": {"limit": 5},
    },
)
if body and body.get("status") == "ok":
    items = body.get("data", {}).get("items", [])
    names = [i.get("name") for i in items]
    print(f"find_symbols returned {len(items)} symbols: {names}", flush=True)

# 3. get_analysis_job (read; the plugin captures the etag from here)
if job_id:
    status, body = call(
        "code.get_analysis_job",
        {"job_id": job_id},
    )
    if body and body.get("status") == "ok":
        data = body.get("data", {})
        etag = data.get("etag") or (data.get("job") or {}).get("etag")
        print(f"get_analysis_job etag = {etag}", flush=True)

# 4. cancel_analysis_job (etag-gated; NO explicit etag -> the plugin would
# inject the captured one). Pass a stale etag to see the 409 refusal.
if job_id:
    status, body = call(
        "code.cancel_analysis_job",
        {"job_id": job_id, "reason": "functional test", "expected_etag": "0000-deadbeef-stale"},
    )
    print(
        f"cancel(stale etag) status={body.get('status') if body else None} "
        f"code={body.get('error', {}).get('code') if body else None}",
        flush=True,
    )

child.kill()
child.wait(timeout=10)
print("\ndone", flush=True)
