"""W-1.4 codegen: 4 harness-only Tier-3 Pro detectors.

The 4 ops share the ProRevisionRequest / ProReport wire types, so no new
$defs are needed; each op gets its x-operations mapping (already added by
hand), a request/response schema pair, and a 4-file fixture set.

Ops (all `pro.security_check_*`):
  default_crypto       (PRO-37)  CWE-1188  insecure default initialization
  encoding_mismatch    (PRO-38)  CWE-345   insufficient verification of data authenticity
  jwt_completeness    (PRO-39)  CWE-347   improper verification of cryptographic signature
  trust_anchor_source (PRO-40)  CWE-296   improper restriction of a security decision
                                     to a single trust anchor

Emits per op:
  contracts/schema/v1/<op>.request.schema.json
  contracts/schema/v1/<op>.response.schema.json
  contracts/fixtures/v1/<op>/valid/<op>.request.json
  contracts/fixtures/v1/<op>/valid/<op>.response.json
  contracts/fixtures/v1/<op>/invalid/<op>.request.bad-api-version.json
  contracts/fixtures/v1/<op>/invalid/<op>.request.missing-input.json
"""

import json
from pathlib import Path

SCHEMA_DIR = Path("contracts/schema/v1")
FIX_DIR = Path("contracts/fixtures/v1")
SRC = "pro.security_check_crypto"

OPS = [
    "pro.security_check_default_crypto",
    "pro.security_check_encoding_mismatch",
    "pro.security_check_jwt_completeness",
    "pro.security_check_trust_anchor_source",
]

REQ_TMPL = {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "$id": "https://schemas.ukma.dev/v1/{op}.request.schema.json",
    "title": "{op} Request (CodeGraph Pro typed candidate)",
    "type": "object",
    "additionalProperties": False,
    "required": ["api_version", "operation", "context", "input"],
    "properties": {
        "api_version": {"const": "1"},
        "operation": {"const": "ukma.{op}.v1"},
        "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
        "input": {"$ref": "wire.schema.json#/$defs/ProRevisionRequest"},
    },
}

RESP_TMPL = {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "$id": "https://schemas.ukma.dev/v1/{op}.response.schema.json",
    "title": "{op} Response (CodeGraph Pro typed candidate)",
    "type": "object",
    "additionalProperties": False,
    "required": [
        "api_version",
        "request_id",
        "trace_id",
        "status",
        "warnings",
        "partial_reasons",
        "freshness",
    ],
    "properties": {
        "api_version": {"const": "1"},
        "request_id": {"$ref": "shared.schema.json#/$defs/ID"},
        "trace_id": {"$ref": "shared.schema.json#/$defs/ID"},
        "status": {"enum": ["ok", "partial", "error"]},
        "data": {"$ref": "wire.schema.json#/$defs/ProReport"},
        "error": {"$ref": "shared.schema.json#/$defs/ErrorDetail"},
        "warnings": {"type": "array", "items": {"type": "string"}},
        "partial_reasons": {
            "type": "array",
            "items": {"$ref": "shared.schema.json#/$defs/PartialReason"},
        },
        "snapshot_id": {"$ref": "shared.schema.json#/$defs/ID"},
        "index_generation": {"$ref": "shared.schema.json#/$defs/ID"},
        "freshness": {"enum": ["current", "stale", "rebuilding", "unknown"]},
        "observed_revision": {"$ref": "shared.schema.json#/$defs/ID"},
    },
    "allOf": [
        {
            "if": {
                "properties": {"status": {"const": "error"}},
                "required": ["status"],
            },
            "then": {
                "required": ["error"],
                "not": {"required": ["data"]},
            },
        },
        {
            "if": {
                "properties": {"status": {"const": "ok"}},
                "required": ["status"],
            },
            "then": {
                "required": ["data"],
                "not": {"required": ["error"]},
            },
        },
        {
            "if": {
                "properties": {"status": {"const": "partial"}},
                "required": ["status"],
            },
            "then": {
                "required": ["partial_reasons"],
                "properties": {"partial_reasons": {"minItems": 1}},
            },
        },
        {
            "if": {
                "properties": {"status": {"const": "ok"}},
                "required": ["status"],
            },
            "then": {"required": ["data"]},
        },
        {
            "if": {
                "properties": {"status": {"const": "error"}},
                "required": ["status"],
            },
            "then": {"required": ["error"]},
        },
        {
            "if": {
                "properties": {"status": {"const": "partial"}},
                "required": ["status"],
            },
            "then": {
                "required": ["data"],
                "properties": {"partial_reasons": {"minItems": 1}},
            },
        },
    ],
}

CTX = {
    "request_id": "x",
    "trace_id": "x",
    "scope": {"tenant_id": "x", "project_id": "x"},
    "principal_id": "x",
    "scopes": [],
    "consistency": "eventual",
}


def render(tmpl: dict, op: str) -> dict:
    out = json.loads(json.dumps(tmpl))
    for key in ("$id", "title"):
        out[key] = out[key].format(op=op)
    if "operation" in out["properties"]:
        out["properties"]["operation"]["const"] = "ukma.{op}.v1".format(op=op)
    return out


def write(path: Path, data) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main() -> None:
    for op in OPS:
        write(SCHEMA_DIR / f"{op}.request.schema.json", render(REQ_TMPL, op))
        write(SCHEMA_DIR / f"{op}.response.schema.json", render(RESP_TMPL, op))

        base = {"api_version": "1", "operation": f"ukma.{op}.v1", "context": CTX}
        valid_req = dict(base, input={"revision": "x"})
        write(FIX_DIR / op / "valid" / f"{op}.request.json", valid_req)
        write(
            FIX_DIR / op / "valid" / f"{op}.response.json",
            {
                "api_version": "1",
                "request_id": "x",
                "trace_id": "x",
                "status": "ok",
                "data": {"report": {"findings": []}},
                "warnings": [],
                "partial_reasons": [],
                "freshness": "current",
            },
        )
        write(
            FIX_DIR / op / "invalid" / f"{op}.request.bad-api-version.json",
            {"api_version": "2", "operation": f"ukma.{op}.v1", "context": CTX, "input": {"revision": "x"}},
        )
        write(
            FIX_DIR / op / "invalid" / f"{op}.request.missing-input.json",
            base,
        )
        print(f"emitted {op}")


if __name__ == "__main__":
    main()
