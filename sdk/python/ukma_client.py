"""UkmaClient — the Python SDK core (ADR-113).

Stdlib-only (``urllib`` + ``json``); sync; the HTTP surface. A single
envelope client over the registry-derived operations — not a second
protocol (ADR-085 / ADR-113). The per-operation typed methods come from
the generated ``ukma_operations`` module (one request / response
dataclass + one method per operation); this module supplies the generic
dispatch: auth, envelope (de)serialisation, error mapping, and retries
that apply to idempotent operations only.
"""
from __future__ import annotations

import json
import time
import urllib.error
import urllib.request
import uuid
from typing import Any, Dict, List, Optional

from ukma_operations import UkmaOperations, spec_for

__spec__ = "1.6.0"


class UkmaError(Exception):
    """A named refusal: the error ``code`` is a member of the closed error
    registry set (spec §31.3); an unlisted code is mapped to ``INTERNAL``."""

    def __init__(self, code: str, message: str = "", retryable: bool = False):
        super().__init__(message or code)
        self.code = code
        self.message = message or code
        self.retryable = retryable

    def __repr__(self) -> str:  # pragma: no cover - debugging aid
        return f"UkmaError(code={self.code!r}, message={self.message!r})"


# Transient HTTP status codes worth retrying (and only for idempotent ops).
_TRANSIENT = {500, 502, 503, 504}


class UkmaClient(UkmaOperations):
    """A synchronous envelope client over the registry-derived operations."""

    def __init__(
        self,
        base_url: str,
        *,
        api_key: Optional[str] = None,
        principal_id: Optional[str] = None,
        tenant_id: Optional[str] = None,
        project_id: Optional[str] = None,
        scopes: Optional[List[str]] = None,
        consistency: str = "eventual",
        timeout: float = 30.0,
        max_retries: int = 3,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.api_key = api_key
        self.principal_id = principal_id
        self.tenant_id = tenant_id
        self.project_id = project_id
        self.scopes = list(scopes or [])
        self.consistency = consistency
        self.timeout = timeout
        self.max_retries = max_retries

    def _context(
        self,
        idempotency_key: Optional[str] = None,
        expected_etag: Optional[str] = None,
    ) -> Dict[str, Any]:
        context: Dict[str, Any] = {
            "request_id": uuid.uuid4().hex,
            "trace_id": uuid.uuid4().hex,
            "scope": {
                "tenant_id": self.tenant_id or "default",
                "project_id": self.project_id or "default",
            },
            "principal_id": self.principal_id or "anonymous",
            "scopes": self.scopes,
            "consistency": self.consistency,
        }
        if idempotency_key is not None:
            context["idempotency_key"] = idempotency_key
        if expected_etag is not None:
            context["expected_etag"] = expected_etag
        return context

    def _headers(self) -> Dict[str, str]:
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
            headers["X-Ukma-Key"] = self.api_key
        return headers

    def call(
        self,
        operation_id: str,
        payload: Dict[str, Any],
        *,
        expected_etag: Optional[str] = None,
        idempotency_key: Optional[str] = None,
        _attempt: int = 0,
    ) -> Dict[str, Any]:
        """Dispatch one operation and return its ``data`` (or raise
        :class:`UkmaError`). Retries a transient HTTP failure — and only a
        transient one — when the operation is idempotent."""
        spec = spec_for(operation_id)
        if spec is None:
            raise UkmaError("NOT_FOUND", f"operation {operation_id} is not registered")
        body = {
            "api_version": "1",
            "operation": operation_id,
            "context": self._context(idempotency_key, expected_etag),
            "input": payload,
        }
        request = urllib.request.Request(
            f"{self.base_url}/{operation_id.replace('.', '/')}",
            data=json.dumps(body).encode("utf-8"),
            headers=self._headers(),
            method="POST",
        )
        try:
            with urllib.request.urlopen(request, timeout=self.timeout) as resp:
                envelope = json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as err:
            if (
                err.code in _TRANSIENT
                and spec["idempotency"] == "required"
                and _attempt < self.max_retries
            ):
                # A transient failure on an idempotent op: retry.
                time.sleep(0.01 * (_attempt + 1))
                return self.call(
                    operation_id,
                    payload,
                    expected_etag=expected_etag,
                    idempotency_key=idempotency_key,
                    _attempt=_attempt + 1,
                )
            raw = err.read().decode("utf-8", "replace")
            try:
                envelope = json.loads(raw)
            except ValueError:
                # No envelope to map: a bare HTTP failure.
                raise UkmaError(
                    "INTERNAL", f"transient failure (HTTP {err.code})"
                ) from None
            # Map the server's error envelope: the registered code is the
            # answer, never a generic INTERNAL.
            return self._map_envelope(envelope)
        return self._map_envelope(envelope)

    @staticmethod
    def _map_envelope(envelope: Dict[str, Any]) -> Dict[str, Any]:
        status = envelope.get("status")
        if status == "error":
            error = envelope.get("error") or {}
            code = error.get("code") or "INTERNAL"
            raise UkmaError(
                code,
                error.get("safe_message") or error.get("message") or code,
                retryable=bool(error.get("retryable", False)),
            )
        return envelope.get("data") or {}

    # ---- session helpers -------------------------------------------------
    def health(self) -> Dict[str, Any]:
        """A liveness probe over the ``system.capabilities`` read."""
        return self._call("system.capabilities", {})

    def capabilities(self) -> Dict[str, Any]:
        return self._call("system.capabilities", {})

    def get_operation(self, operation_id: str) -> Dict[str, Any]:
        return self._call("system.get_operation", {"operation_id": operation_id})

    # The generated per-operation methods delegate to ``_call``.
    def _call(self, operation_id: str, payload: Dict[str, Any]) -> Dict[str, Any]:
        return self.call(operation_id, payload)
