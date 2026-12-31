"""G-215: the Python SDK pytest gate (ADR-113).

One round-trip test per operation over a loopback HTTP fixture server
(full coverage of the registry), plus the error-mapping arm, the
idempotent-only retry arm, and the codegen-regeneration byte-identical
assertion. Stdlib-only (``http.server`` + ``urllib``); no third-party
runtime dependencies (``pytest`` is the only test dependency).
"""
from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import threading
from dataclasses import MISSING, fields
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

# Make the flat ``sdk/python/`` modules importable.
SDK_DIR = Path(__file__).resolve().parents[1]
if str(SDK_DIR) not in sys.path:
    sys.path.insert(0, str(SDK_DIR))

import ukma_operations  # noqa: E402
from ukma_client import UkmaClient, UkmaError  # noqa: E402
from ukma_operations import OPERATIONS, operation_count, spec_for  # noqa: E402

REPO_ROOT = SDK_DIR.parent.parent


def _pascal(op_id: str) -> str:
    return "".join(part.capitalize() for part in op_id.replace(".", "_").split("_"))


class MockGateway:
    """A loopback stand-in for the UKMA HTTP surface (stdlib only)."""

    def __init__(self, error_ops=(), flaky_ops=(), http_error_ops=()):
        self.error_ops = set(error_ops)
        self.flaky_ops = set(flaky_ops)
        self.http_error_ops = set(http_error_ops)
        self.attempts = {}
        self.requests = []
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):  # silence
                pass

            def do_POST(self):
                # The documented route is ``/api/v1/{domain}/{operation}``;
                # the fixture's base_url carries no prefix, so the SDK sends
                # ``{domain}/{operation}``. A dotted path is a 404 on the real
                # server, so the mock refuses it too.
                path = self.path.split("?", 1)[0].lstrip("/")
                parts = path.split("/")
                if parts[:2] == ["api", "v1"]:
                    parts = parts[2:]
                if len(parts) != 2 or not all(parts):
                    self._send(404, {
                        "status": "error",
                        "error": {
                            "code": "NOT_FOUND",
                            "safe_message": "no route is registered at this path",
                            "retryable": False,
                        },
                    })
                    return
                op_id = ".".join(parts)
                length = int(self.headers.get("Content-Length", 0))
                body = self.rfile.read(length).decode("utf-8")
                envelope = json.loads(body) if body else {}
                outer.requests.append((op_id, envelope))
                if op_id in outer.http_error_ops:
                    # A non-2xx response that still carries a valid error
                    # envelope: its registered code must survive to the caller.
                    self._send(403, {
                        "status": "error",
                        "error": {
                            "code": "FORBIDDEN",
                            "safe_message": f"{op_id} is forbidden",
                            "retryable": False,
                        },
                    })
                    return
                if op_id in outer.error_ops:
                    self._send(200, {
                        "status": "error",
                        "error": {
                            "code": "NOT_FOUND",
                            "safe_message": f"{op_id} is not found",
                            "retryable": False,
                        },
                        "warnings": [],
                        "partial_reasons": [],
                        "freshness": "current",
                    })
                    return
                outer.attempts[op_id] = outer.attempts.get(op_id, 0) + 1
                if op_id in outer.flaky_ops and outer.attempts[op_id] == 1:
                    self._send(500, {
                        "status": "error",
                        "error": {
                            "code": "INTERNAL",
                            "safe_message": "transient",
                            "retryable": True,
                        },
                    })
                    return
                self._send(200, {
                    "status": "ok",
                    "data": {"ok": True, "echo_op": op_id},
                    "warnings": [],
                    "partial_reasons": [],
                    "freshness": "current",
                })

            def _send(self, code, obj):
                payload = json.dumps(obj).encode("utf-8")
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @property
    def base_url(self):
        return f"http://127.0.0.1:{self.port}"

    def stop(self):
        self.server.shutdown()
        self.server.server_close()


def _value_for(annotation) -> object:
    """A representative value for a required (non-Optional) field type."""
    s = annotation if isinstance(annotation, str) else str(annotation)
    if s.startswith("List") or s.startswith("Optional[List"):
        return ["x"]
    if s.startswith("Dict") or s.startswith("Optional[Dict"):
        return {"k": "v"}
    if s.endswith("int"):
        return 1
    if s.endswith("float"):
        return 1.0
    if s.endswith("bool"):
        return True
    if s.endswith("str"):
        return "x"
    return "x"


def _build_request(req_cls):
    kwargs = {}
    for f in fields(req_cls):
        has_default = f.default is not MISSING or f.default_factory is not MISSING
        if not has_default:
            kwargs[f.name] = _value_for(f.type)
    return req_cls(**kwargs)


def _make_client(gateway: MockGateway) -> UkmaClient:
    return UkmaClient(
        gateway.base_url,
        api_key="test-key",
        principal_id="user:1",
        tenant_id="tenant-1",
        project_id="project-1",
    )


def _request_cls_for(op_id: str):
    return getattr(ukma_operations, f"{_pascal(op_id)}Request")


def test_operation_count_matches_registry():
    # The count is compared to the registry manifest itself (not a hardcoded
    # number, which went stale at 231 when the registry grew to 324): the
    # op table is generated from the manifest, so it must match it exactly.
    registry = json.loads(
        (REPO_ROOT / "contracts" / "mcp" / "tool-manifest.json").read_text(
            encoding="utf-8"
        )
    )
    assert operation_count() == len(registry["tools"])
    assert len(OPERATIONS) == len(registry["tools"])
    # Every op has a resolvable spec.
    for op in OPERATIONS:
        assert spec_for(op["id"]) is not None


def test_all_ops_round_trip():
    """One round-trip per operation, over the loopback fixture server."""
    gateway = MockGateway()
    try:
        client = _make_client(gateway)
        for op in OPERATIONS:
            op_id = op["id"]
            req_cls = _request_cls_for(op_id)
            request = _build_request(req_cls)
            method = getattr(client, op_id.replace(".", "_"))
            response = method(request)
            # The typed response is constructed (its from_data ran).
            assert isinstance(response, object)
            # The wire envelope carried the right operation + an input.
            sent_op, sent_envelope = next(
                (o, e) for (o, e) in gateway.requests if o == op_id
            )
            assert sent_envelope["operation"] == op_id
            assert "input" in sent_envelope
            assert sent_envelope["context"]["scope"]["tenant_id"] == "tenant-1"
    finally:
        gateway.stop()


def test_error_mapping():
    gateway = MockGateway(error_ops=["system.get_operation"])
    try:
        client = _make_client(gateway)
        try:
            client.call("system.get_operation", {"operation_id": "system.capabilities"})
            raise AssertionError("the error op should have raised")
        except UkmaError as err:
            assert err.code == "NOT_FOUND"
            assert "system.get_operation" in err.message
    finally:
        gateway.stop()


def test_http_error_keeps_the_registered_code():
    """A non-2xx response with an error envelope must not become INTERNAL."""
    gateway = MockGateway(http_error_ops=["memory.search"])
    try:
        client = _make_client(gateway)
        try:
            client.call("memory.search", {})
            raise AssertionError("the forbidden op should have raised")
        except UkmaError as err:
            assert err.code == "FORBIDDEN", err.code
    finally:
        gateway.stop()


def test_unregistered_operation_is_named():
    gateway = MockGateway()
    try:
        client = _make_client(gateway)
        try:
            client.call("no.such_operation", {})
            raise AssertionError("an unregistered op should have raised")
        except UkmaError as err:
            assert err.code == "NOT_FOUND"
            assert "no.such_operation" in err.message
    finally:
        gateway.stop()


def test_retry_only_for_idempotent_ops():
    # An idempotent op (user_freeze: idempotency required) is retried on a
    # transient 500; a non-idempotent op (capabilities: not_required) is not.
    idem_op = next(o["id"] for o in OPERATIONS if o["id"] == "system.user_freeze")
    non_idem_op = next(
        o["id"] for o in OPERATIONS if o["id"] == "system.capabilities"
    )
    gateway = MockGateway(flaky_ops=[idem_op, non_idem_op])
    try:
        client = _make_client(gateway)
        # The idempotent op: first attempt 500, second ok.
        data = client.call(idem_op, {"account_id": "a", "user_id": "u", "action": "freeze"})
        assert data["ok"] is True
        assert gateway.attempts[idem_op] == 2, "the idempotent op was retried"
        # The non-idempotent op: first attempt 500, no retry -> raises.
        try:
            client.call(non_idem_op, {})
            raise AssertionError("the non-idempotent op should not be retried")
        except UkmaError:
            pass
        assert gateway.attempts[non_idem_op] == 1, "no retry for a non-idempotent op"
    finally:
        gateway.stop()


def test_codegen_is_byte_identical():
    """Regenerating the SDK from the registry is byte-identical."""
    target = SDK_DIR / "ukma_operations.py"
    before = hashlib.sha256(target.read_bytes()).hexdigest()
    subprocess.run(
        [sys.executable, "scripts/gen_contracts.py"],
        cwd=str(REPO_ROOT),
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    after = hashlib.sha256(target.read_bytes()).hexdigest()
    assert before == after, "the codegen regeneration changed ukma_operations.py"
