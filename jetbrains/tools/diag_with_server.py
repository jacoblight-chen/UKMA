"""Launch the release binary's gateway, then run the direct-HTTP diagnostics."""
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

http_line = []
stop = threading.Event()


def reader():
    for raw in child.stderr:
        line = raw.decode(errors="replace").rstrip()
        print("[stderr] " + line, flush=True)
        if "http=" in line or "HTTP surface unavailable" in line:
            http_line.append(line)


t = threading.Thread(target=reader, daemon=True)
t.start()

deadline = time.time() + 180
while time.time() < deadline:
    if http_line:
        break
    if child.poll() is not None:
        print(f"child EXITED {child.returncode}", flush=True)
        sys.exit(1)
    time.sleep(1)

if not http_line:
    print("no http line; aborting", flush=True)
    sys.exit(1)

time.sleep(1)  # give the accept loop a moment


def post(operation, input_obj, timeout=300):
    rid = f"diag-{int(time.time() * 1000)}"
    envelope = {
        "api_version": "1",
        "operation": operation,
        "context": {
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
        },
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
            body = resp.read().decode()
            print(f"\n{operation}: HTTP {resp.status} in {time.time() - t0:.1f}s")
            print(body[:4000])
            return body
    except urllib.error.HTTPError as e:
        body = e.read().decode()
        print(f"\n{operation}: HTTP {e.code} in {time.time() - t0:.1f}s")
        print(body[:4000])
        return body
    except Exception as e:
        print(f"\n{operation}: EXCEPTION in {time.time() - t0:.1f}s: {e}")
        return None


# 1. find_symbols — full FORBIDDEN message
post(
    "code.find_symbols",
    {
        "repository_id": "repo-1",
        "revision": "@cwd",
        "query": "port_for_workspace",
        "kinds": [],
        "page": {"limit": 5},
    },
)

# 2. analyze_repository — real server latency (plugin client times out at 15s)
post(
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
)

stop.set()
child.kill()
child.wait(timeout=10)
print("\ndone", flush=True)
