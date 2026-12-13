"""Generate request/response schema + fixtures for W-1.3 traceability-domain ops.
Pure-ASCII boilerplate; deterministic. Deleted after run.
"""
import json
from pathlib import Path

SCHEMA_DIR = Path("contracts/schema/v1")
FIX_DIR = Path("contracts/fixtures/v1")

# (operation_id, request_wire_type, response_wire_type, input_dict, data_dict)
OPS = [
    ("traceability.revalidation_policy_set", "RevalidationPolicySet", "PolicySetResult",
     {"policy_id": "x", "triggers": [{"trigger": "deleted", "action": "invalidate"}]},
     {"policy_id": "x", "version": 1}),
    ("traceability.derivation_record", "DerivationRecord", "DerivationProvenance",
     {"derivation": {"derivation_id": "x", "inputs": ["x"], "method": "x",
                     "confidence": 0.9, "producer": "x", "source_hash": "x",
                     "target_hash": "x", "produced_at": "x"}},
     {"derivation_id": "x", "inputs": ["x"], "method": "x", "confidence": 0.9,
      "producer": "x", "source_hash": "x", "target_hash": "x", "produced_at": "x"}),
    ("traceability.derivation_get", "DerivationGet", "DerivationProvenance",
     {"derivation_id": "x"},
     {"derivation_id": "x", "inputs": ["x"], "method": "x", "confidence": 0.9,
      "producer": "x", "source_hash": "x", "target_hash": "x", "produced_at": "x"}),
    ("traceability.design_verify", "DesignVerify", "DesignVerifyResult",
     {"repository_id": "x", "design_ref": "x", "dimension": "code"},
     {"design_ref": "x", "dimension": "code", "verdict": "consistent"}),
]

CONTEXT = {
    "request_id": "x",
    "trace_id": "x",
    "scope": {"tenant_id": "x", "project_id": "x"},
    "principal_id": "x",
    "scopes": [],
    "consistency": "eventual",
}


def request_schema(op: str, req_type: str) -> dict:
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.request.schema.json",
        "title": f"{op} Request (Phase 4 typed candidate)",
        "type": "object",
        "additionalProperties": False,
        "required": ["api_version", "operation", "context", "input"],
        "properties": {
            "api_version": {"const": "1"},
            "operation": {"const": f"ukma.{op}.v1"},
            "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
            "input": {"$ref": f"wire.schema.json#/$defs/{req_type}"},
        },
    }


def _status_block(kind: str, extra_required, extra_props) -> dict:
    then = {"required": extra_required}
    if extra_props:
        then["properties"] = extra_props
    return {"if": {"properties": {"status": {"const": kind}}, "required": ["status"]}, "then": then}


def response_schema(op: str, res_type: str) -> dict:
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.response.schema.json",
        "title": f"{op} Response (Phase 4 typed candidate)",
        "type": "object",
        "additionalProperties": False,
        "required": ["api_version", "request_id", "trace_id", "status", "warnings", "partial_reasons", "freshness"],
        "properties": {
            "api_version": {"const": "1"},
            "request_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "trace_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "status": {"enum": ["ok", "partial", "error"]},
            "data": {"$ref": f"wire.schema.json#/$defs/{res_type}"},
            "error": {"$ref": "shared.schema.json#/$defs/ErrorDetail"},
            "warnings": {"type": "array", "items": {"type": "string"}},
            "partial_reasons": {"type": "array", "items": {"$ref": "shared.schema.json#/$defs/PartialReason"}},
            "snapshot_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "index_generation": {"$ref": "shared.schema.json#/$defs/ID"},
            "freshness": {"enum": ["current", "stale", "rebuilding", "unknown"]},
            "observed_revision": {"$ref": "shared.schema.json#/$defs/ID"},
        },
        "allOf": [
            _status_block("error", ["error"], None),
            _status_block("ok", ["data"], None),
            _status_block("partial", ["partial_reasons"], {"partial_reasons": {"minItems": 1}}),
            _status_block("ok", ["data"], None),
            _status_block("error", ["error"], None),
            _status_block("partial", ["data"], {"partial_reasons": {"minItems": 1}}),
        ],
    }


def main() -> None:
    for op, req_type, res_type, input_obj, data in OPS:
        (SCHEMA_DIR / f"{op}.request.schema.json").write_text(
            json.dumps(request_schema(op, req_type), indent=2) + "\n", encoding="utf-8")
        (SCHEMA_DIR / f"{op}.response.schema.json").write_text(
            json.dumps(response_schema(op, res_type), indent=2) + "\n", encoding="utf-8")
        fdir = FIX_DIR / op
        (fdir / "valid").mkdir(parents=True, exist_ok=True)
        (fdir / "invalid").mkdir(parents=True, exist_ok=True)
        valid_req = {"api_version": "1", "operation": f"ukma.{op}.v1", "context": CONTEXT, "input": input_obj}
        (fdir / "valid" / f"{op}.request.json").write_text(json.dumps(valid_req, indent=2) + "\n", encoding="utf-8")
        (fdir / "valid" / f"{op}.response.json").write_text(json.dumps({
            "api_version": "1", "request_id": "x", "trace_id": "x", "status": "ok",
            "data": data, "warnings": [], "partial_reasons": [], "freshness": "current"}, indent=2) + "\n", encoding="utf-8")
        bad_req = dict(valid_req)
        bad_req["unexpected_field"] = True
        (fdir / "invalid" / f"{op}.request.additional-property.json").write_text(
            json.dumps(bad_req, indent=2) + "\n", encoding="utf-8")
        (fdir / "invalid" / f"{op}.response.ok-without-data.json").write_text(json.dumps({
            "api_version": "1", "request_id": "x", "trace_id": "x", "status": "ok",
            "warnings": [], "partial_reasons": [], "freshness": "current"}, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {op}: 2 schemas + 4 fixtures")


if __name__ == "__main__":
    main()
