# UKMA Python SDK

A **stdlib-only** Python client for the UKMA API. Distributed independently
as the pip package `ukma-sdk` (it is **not** part of the main Rust SBOM).

## Honest boundary

- **Stdlib-only.** The runtime uses only `urllib` and `json` (the Python
  standard library). There are no third-party runtime dependencies.
- **Codegen, not hand-written logic.** The per-operation typed request /
  response dataclasses and the per-operation client methods are generated
  from the single source — `contracts/api/operation-registry.yaml` — by
  `scripts/gen_contracts.py` (the same generator that emits the Rust, MCP,
  TypeScript, and Go artifacts). Do not edit `ukma_operations.py` by hand;
  regenerate it. Drift is enforced by the codegen byte-identical gate.
- **A single envelope client, not a second protocol.** `UkmaClient` speaks
  the same wire envelope as every other surface (ADR-085 / ADR-113). It
  adds no protocol of its own.
- **Not a managed / SaaS client.** There is no managed service, no hosted
  control plane, and no SaaS claim. The client talks to a UKMA server you
  run (or a loopback in the tests).
- **Retries apply to idempotent operations only.** A transient HTTP
  failure is retried when the operation is idempotent (registry
  `idempotency: required`); a non-idempotent operation is never retried.

## Usage

```python
from ukma_client import UkmaClient

client = UkmaClient(
    "https://ukma.example.com/api/v1",
    api_key="<key>",
    principal_id="user:1",
    tenant_id="tenant-1",
    project_id="project-1",
)

# A typed, generated per-operation call:
resp = client.system_user_freeze(
    SystemUserFreezeRequest(account_id="account-1", user_id="user-1", action="freeze")
)
print(resp.state)  # "FROZEN"

# Or the generic dispatch:
data = client.call("system.capabilities", {})
```

## Layout

- `ukma_operations.py` — **generated**: one typed request / response
  dataclass + one client method per operation, and the registry-derived
  `OPERATIONS` table.
- `ukma_client.py` — the core: `UkmaClient` (auth, envelope
  (de)serialisation, error mapping, idempotent-only retries).
- `tests/` — the pytest gate: one round-trip per operation over a loopback
  HTTP fixture server, full coverage of the registry, and the
  codegen-regeneration byte-identical assertion.

## Gate (G-215)

```
python -m pytest sdk/python/tests -q
```

Without a Python environment, CI reports `sdk: skipped` and makes no parity
claim (the ADR-099 pattern).
