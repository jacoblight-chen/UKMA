"""Generate request/response schema files for the W-1.2 code-domain operations.

Pure-ASCII boilerplate; deterministic. Deleted after run (like other codegen helpers).
"""
import json
from pathlib import Path

SCHEMA_DIR = Path("contracts/schema/v1")
FIX_DIR = Path("contracts/fixtures/v1")

# (operation_id, request_wire_type, response_wire_type, input_dict, data_dict)
OPS = [
    ("code.get_read_context", "GetReadContextQuery", "ReadContextResult",
     {"repository_id": "x", "revision": "x"},
     {"context": ""}),
    ("code.affected_cross_tier", "CrossTierQuery", "CrossTierResult",
     {"repository_id": "x", "revision": "x", "target": "x"},
     {"target": "x", "affected": []}),
    ("code.find_by_imports", "FindByImportsQuery", "Page_for_ImportSource",
     {"repository_id": "x", "revision": "x", "imported": "x"},
     {"items": []}),
    ("code.dead_code", "DeadCodeQuery", "Page_for_DeadCodeItem",
     {"repository_id": "x", "revision": "x", "page": {"limit": 0}},
     {"items": []}),
    ("code.parameter_flow", "ParameterFlowQuery", "ParameterFlowResult",
     {"repository_id": "x", "revision": "x", "symbol": "x", "parameter": "x"},
     {"symbol": "x", "parameter": "x", "flows": []}),
    ("code.change_classify", "ChangeClassifyQuery", "ChangeClassifyResult",
     {"repository_id": "x", "base_revision": "x", "head_revision": "x"},
     {"changes": [], "risk_level": "none"}),
    ("code.mining_history", "MiningHistoryQuery", "MiningHistoryResult",
     {"repository_id": "x", "revision": "x", "mine_kind": "hotspots"},
     {"mine_kind": "hotspots", "entries": []}),
    ("code.mining_history_file", "MiningHistoryFileQuery", "MiningHistoryFileResult",
     {"repository_id": "x", "path": "x"},
     {"path": "x", "total_commits": 0, "entries": []}),
    ("code.search_git_history", "GitHistorySearchQuery", "Page_for_GitHistoryMatch",
     {"repository_id": "x", "query": "x"},
     {"items": []}),
    ("code.branch_rescan", "BranchRescanQuery", "BranchRescanResult",
     {"repository_id": "x", "branch": "x"},
     {"branch": "x", "files_changed": []}),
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


def _valid_request(op: str, input_obj: dict) -> dict:
    return {
        "api_version": "1",
        "operation": f"ukma.{op}.v1",
        "context": CONTEXT,
        "input": input_obj,
    }


def _valid_response(op: str, data: dict) -> dict:
    return {
        "api_version": "1",
        "request_id": "x",
        "trace_id": "x",
        "status": "ok",
        "data": data,
        "warnings": [],
        "partial_reasons": [],
        "freshness": "current",
    }


def main() -> None:
    for op, req_type, res_type, input_obj, data in OPS:
        req = SCHEMA_DIR / f"{op}.request.schema.json"
        res = SCHEMA_DIR / f"{op}.response.schema.json"
        req.write_text(json.dumps(request_schema(op, req_type), indent=2) + "\n", encoding="utf-8")
        res.write_text(json.dumps(response_schema(op, res_type), indent=2) + "\n", encoding="utf-8")

        fdir = FIX_DIR / op
        (fdir / "valid").mkdir(parents=True, exist_ok=True)
        (fdir / "invalid").mkdir(parents=True, exist_ok=True)
        valid_req = _valid_request(op, input_obj)
        (fdir / "valid" / f"{op}.request.json").write_text(json.dumps(valid_req, indent=2) + "\n", encoding="utf-8")
        (fdir / "valid" / f"{op}.response.json").write_text(
            json.dumps(_valid_response(op, data), indent=2) + "\n", encoding="utf-8")
        bad_req = dict(valid_req)
        bad_req["unexpected_field"] = True
        (fdir / "invalid" / f"{op}.request.additional-property.json").write_text(
            json.dumps(bad_req, indent=2) + "\n", encoding="utf-8")
        ok_no_data = {
            "api_version": "1",
            "request_id": "x",
            "trace_id": "x",
            "status": "ok",
            "warnings": [],
            "partial_reasons": [],
            "freshness": "current",
        }
        (fdir / "invalid" / f"{op}.response.ok-without-data.json").write_text(
            json.dumps(ok_no_data, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {op}: 2 schemas + 4 fixtures")


if __name__ == "__main__":
    main()
