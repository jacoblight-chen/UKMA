"""Direct-HTTP diagnostics for the two failing plugin calls.

Sends the same envelopes the plugin would send (mirrors UkmaClient.call),
but with a long timeout, to see the full error bodies and the server's
actual latency.
"""
import json
import sys
import time
import urllib.request

PORT = 29597
BASE = f"http://127.0.0.1:{PORT}"


def post(operation, input_obj, timeout=90):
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
            print(f"{operation}: HTTP {resp.status} in {time.time() - t0:.1f}s")
            print(json.dumps(json.loads(body), indent=1)[:3000])
    except urllib.error.HTTPError as e:
        body = e.read().decode()
        print(f"{operation}: HTTP {e.code} in {time.time() - t0:.1f}s")
        print(body[:3000])
    except Exception as e:
        print(f"{operation}: EXCEPTION in {time.time() - t0:.1f}s: {e}")
    print()


# 1. find_symbols — get the full FORBIDDEN message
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

# 2. analyze_repository — the plugin's 15s client timeout may be shorter than
# the server's validation. Measure the server's real latency.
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
    timeout=300,
)
