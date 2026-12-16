"""Generate request/response schema + fixtures for the OpenViking gap-closure
operations: document.download + namespace.edit.
Pure-ASCII boilerplate; deterministic. Deleted after run.
"""
import json
from pathlib import Path

SCHEMA_DIR = Path("contracts/schema/v1")
FIX_DIR = Path("contracts/fixtures/v1")

REF = {
    "path": "ukma://t/p/memory/entity-1",
    "domain": "memory",
    "entity_id": "entity-1",
}

OPS = [
    ("document.download", "DocumentDownload", "DocumentDownloadView",
     {"document_id": "doc-1"},
     {"document_id": "doc-1", "filename": "spec.md", "media_type": "text/markdown",
      "size_bytes": 1024, "content_hash": "sha256:abc", "artifact_ref": "artifact:abc",
      "etag": "\"g1\""}),
    ("namespace.edit", "NamespaceEdit", "NamespaceEditReceipt",
     {"resource": REF, "old_string": "x", "new_string": "y", "replace_all": False},
     {"resource": REF, "etag": "etag:abc", "revision": "ns:abc",
      "changed": True, "idempotent_replay": False}),
]

CONTEXT = {
    "request_id": "x", "trace_id": "x",
    "scope": {"tenant_id": "x", "project_id": "x"},
    "principal_id": "x", "scopes": [], "consistency": "eventual",
}


def request_schema(op, req_type):
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.request.schema.json",
        "title": f"{op} Request (Phase 4 typed candidate)",
        "type": "object", "additionalProperties": False,
        "required": ["api_version", "operation", "context", "input"],
        "properties": {
            "api_version": {"const": "1"},
            "operation": {"const": f"ukma.{op}.v1"},
            "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
            "input": {"$ref": f"wire.schema.json#/$defs/{req_type}"},
        },
    }


def _sb(kind, req, props):
    then = {"required": req}
    if props:
        then["properties"] = props
    return {"if": {"properties": {"status": {"const": kind}}, "required": ["status"]}, "then": then}


def response_schema(op, res_type):
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.response.schema.json",
        "title": f"{op} Response (Phase 4 typed candidate)",
        "type": "object", "additionalProperties": False,
        "required": ["api_version", "request_id", "trace_id", "status", "warnings", "partial_reasons", "freshness"],
        "properties": {
            "api_version": {"const": "1"},
            "request_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "trace_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "status": {"enum": ["ok", "partial", "error"]},
            "data": {"$ref": f"wire.schema.json#/$defs/{res_type}"},
            "error": {"$ref": "shared.schema.json#/$defs/ErrorDetail"},
            "warnings": {"type": "array", "items": { "type": "string" }},
            "partial_reasons": {"type": "array", "items": {"$ref": "shared.schema.json#/$defs/PartialReason"}},
            "snapshot_id": {"$ref": "shared.schema.json#/$defs/ID"},
            "index_generation": {"$ref": "shared.schema.json#/$defs/ID"},
            "freshness": {"enum": ["current", "stale", "rebuilding", "unknown"]},
            "observed_revision": {"$ref": "shared.schema.json#/$defs/ID"},
        },
        "allOf": [
            _sb("error", ["error"], None), _sb("ok", ["data"], None),
            _sb("partial", ["partial_reasons"], {"partial_reasons": {"minItems": 1}}),
            _sb("ok", ["data"], None), _sb("error", ["error"], None),
            _sb("partial", ["data"], {"partial_reasons": {"minItems": 1}}),
        ],
    }


def main():
    for op, rt, rt2, input_obj, data in OPS:
        (SCHEMA_DIR / f"{op}.request.schema.json").write_text(json.dumps(request_schema(op, rt), indent=2) + "\n", encoding="utf-8")
        (SCHEMA_DIR / f"{op}.response.schema.json").write_text(json.dumps(response_schema(op, rt2), indent=2) + "\n", encoding="utf-8")
        fdir = FIX_DIR / op
        (fdir / "valid").mkdir(parents=True, exist_ok=True)
        (fdir / "invalid").mkdir(parents=True, exist_ok=True)
        vr = {"api_version": "1", "operation": f"ukma.{op}.v1", "context": CONTEXT, "input": input_obj}
        (fdir / "valid" / f"{op}.request.json").write_text(json.dumps(vr, indent=2) + "\n", encoding="utf-8")
        (fdir / "valid" / f"{op}.response.json").write_text(json.dumps(
            {"api_version": "1", "request_id": "x", "trace_id": "x", "status": "ok",
             "data": data, "warnings": [], "partial_reasons": [], "freshness": "current"}, indent=2) + "\n", encoding="utf-8")
        br = dict(vr); br["unexpected_field"] = True
        (fdir / "invalid" / f"{op}.request.additional-property.json").write_text(json.dumps(br, indent=2) + "\n", encoding="utf-8")
        (fdir / "invalid" / f"{op}.response.ok-without-data.json").write_text(json.dumps(
            {"api_version": "1", "request_id": "x", "trace_id": "x", "status": "ok",
             "warnings": [], "partial_reasons": [], "freshness": "current"}, indent=2) + "\n", encoding="utf-8")
        print(f"wrote {op}")


if __name__ == "__main__":
    main()