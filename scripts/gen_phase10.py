#!/usr/bin/env python3
"""One-off generator (Phase 10 gap closure, ADR-078): per-op request/response
schema JSONs + valid/invalid fixtures for the 17 new operations. The shapes
follow the existing v1.4.0 contract exactly (same as the parity generators).
Run once from the repo root; the emitted files are the checked-in contract."""

import json
from pathlib import Path

SCHEMA_DIR = Path("contracts/schema/v1")
FIXTURE_DIR = Path("contracts/fixtures/v1")

WIRE = json.loads((SCHEMA_DIR / "wire.schema.json").read_text(encoding="utf-8"))
SHARED = json.loads((SCHEMA_DIR / "shared.schema.json").read_text(encoding="utf-8"))

# op_id -> (input wire def, data wire def)
OPS = {
    "code.list_routes": ("ListRoutesQuery", "Page_for_RouteBinding"),
    "namespace.write": ("NamespaceWrite", "NamespaceWriteReceipt"),
    "namespace.move": ("NamespaceMove", "NamespaceMoveReceipt"),
    "namespace.remove": ("NamespaceRemove", "DeletionReceipt"),
    "live.register": ("LiveRegister", "LiveNodeView"),
    "live.unregister": ("LiveUnregister", "DeletionReceipt"),
    "live.list": ("LiveList", "Page_for_LiveNodeView"),
    "live.status": ("LiveStatus", "LiveNodeStatus"),
    "live.sync": ("LiveSync", "LiveSyncResult"),
    "live.find": ("LiveFind", "Page_for_LiveToolMatch"),
    "live.invoke": ("LiveInvoke", "LiveInvokeResult"),
    "live.mount": ("LiveMount", "LiveMountView"),
    "live.unmount": ("LiveUnmount", "DeletionReceipt"),
    "live.mounts": ("LiveMounts", "Page_for_LiveMountView"),
    "document.watch": ("DocumentWatch", "DocumentWatchView"),
    "document.unwatch": ("DocumentUnwatch", "DocDeletionReceipt"),
    "document.watch_list": ("DocumentWatchList", "Page_for_DocumentWatchView"),
}

DEFS = {}
DEFS.update(WIRE.get("$defs", {}))
DEFS.update(SHARED.get("$defs", {}))


def resolve_ref(name: str) -> dict:
    for sep in ("#/$defs/", "/"):
        if sep in name:
            name = name.rsplit(sep, 1)[1]
    return DEFS[name]


def pattern_value(pattern: str) -> object:
    p = pattern
    if p.startswith("^") and ":[0-9a-f]" in p:  # Hash-like
        return "abc:01234567"
    if p in ("^[A-Za-z0-9_-]+$", "^[A-Za-z0-9_.-]+$"):
        return "abc123"
    if "date-time" in p:
        return "2024-01-01T00:00:00Z"
    return "x"


def gen(schema: dict, depth: int = 0) -> object:
    if depth > 12:
        return "x"
    merged = dict(schema)
    for key in ("allOf", "anyOf", "oneOf"):
        for branch in schema.get(key, []):
            if isinstance(branch, dict):
                for k, v in branch.items():
                    merged.setdefault(k, v)
    if "const" in merged:
        return merged["const"]
    if "enum" in merged:
        return merged["enum"][0]
    if "$ref" in merged:
        return gen(resolve_ref(merged["$ref"]), depth + 1)
    typ = merged.get("type", "object")
    if isinstance(typ, list):
        typ = "null" in typ and "null" or typ[0]
    if typ == "string":
        return pattern_value(merged["pattern"]) if "pattern" in merged else "x"
    if typ in ("integer", "number"):
        return 0
    if typ == "boolean":
        return True
    if typ == "array":
        if merged.get("minItems", 0) >= 1:
            items = merged.get("items", {})
            return [gen(items, depth + 1)]
        return []
    if typ == "object":
        out = {}
        for prop in merged.get("required", []):
            out[prop] = gen(merged.get("properties", {}).get(prop, {}), depth + 1)
        return out
    return "x"


def wire_instance(type_name: str) -> object:
    return gen(DEFS[type_name])


CONTEXT = {
    "request_id": "x",
    "trace_id": "x",
    "scope": {"tenant_id": "x", "project_id": "x"},
    "principal_id": "x",
    "scopes": [],
    "consistency": "eventual",
}


def request_schema(op: str, input_def: str) -> dict:
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.request.schema.json",
        "title": f"{op} Request (Phase 10 typed candidate)",
        "type": "object",
        "additionalProperties": False,
        "required": ["api_version", "operation", "context", "input"],
        "properties": {
            "api_version": {"const": "1"},
            "operation": {"const": f"ukma.{op}.v1"},
            "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
            "input": {"$ref": f"wire.schema.json#/$defs/{input_def}"},
        },
    }


def if_status(const: str) -> dict:
    return {"if": {"properties": {"status": {"const": const}}, "required": ["status"]}}


def then_required(items: list) -> dict:
    return {"required": items}


def response_schema(op: str, data_def: str) -> dict:
    partial_props = {"properties": {"partial_reasons": {"minItems": 1}}}
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.response.schema.json",
        "title": f"{op} Response (Phase 10 typed candidate)",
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
            "data": {"$ref": f"wire.schema.json#/$defs/{data_def}"},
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
                **if_status("error"),
                "then": {
                    **then_required(["error"]),
                    "not": {"required": ["data"]},
                },
            },
            {
                **if_status("ok"),
                "then": {
                    **then_required(["data"]),
                    "not": {"required": ["error"]},
                },
            },
            {
                **if_status("partial"),
                "then": {**then_required(["partial_reasons"]), **partial_props},
            },
            {**if_status("ok"), "then": then_required(["data"])},
            {**if_status("error"), "then": then_required(["error"])},
            {
                **if_status("partial"),
                "then": {**then_required(["data"]), **partial_props},
            },
        ],
    }


def valid_request(op: str, input_obj: object) -> dict:
    return {
        "api_version": "1",
        "operation": "ukma." + op + ".v1",
        "context": dict(CONTEXT),
        "input": input_obj,
    }


def valid_response(op: str, data_obj: object) -> dict:
    return {
        "api_version": "1",
        "request_id": "x",
        "trace_id": "x",
        "status": "ok",
        "data": data_obj,
        "warnings": [],
        "partial_reasons": [],
        "freshness": "current",
    }


def invalid_bad_api_version(req: dict) -> dict:
    out = json.loads(json.dumps(req))
    out["api_version"] = "2"
    return out


def invalid_additional_property(req: dict) -> dict:
    out = json.loads(json.dumps(req))
    out["unexpected_field"] = True
    return out


def invalid_missing_request_id(req: dict) -> dict:
    out = json.loads(json.dumps(req))
    out["context"].pop("request_id", None)
    return out


def invalid_ok_without_data(resp: dict) -> dict:
    out = json.loads(json.dumps(resp))
    out.pop("data", None)
    return out


def write(path: Path, obj: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main() -> None:
    for op, (input_def, data_def) in OPS.items():
        write(SCHEMA_DIR / f"{op}.request.schema.json", request_schema(op, input_def))
        write(SCHEMA_DIR / f"{op}.response.schema.json", response_schema(op, data_def))
        input_obj = wire_instance(input_def)
        data_obj = wire_instance(data_def)
        base = FIXTURE_DIR / op
        req = valid_request(op, input_obj)
        resp = valid_response(op, data_obj)
        write(base / "valid" / f"{op}.request.json", req)
        write(base / "valid" / f"{op}.response.json", resp)
        inv = base / "invalid"
        write(inv / f"{op}.request.bad-api-version.json", invalid_bad_api_version(req))
        write(inv / f"{op}.request.additional-property.json", invalid_additional_property(req))
        write(inv / f"{op}.request.missing-request-id.json", invalid_missing_request_id(req))
        write(inv / f"{op}.response.ok-without-data.json", invalid_ok_without_data(resp))
        print("schemas+fixtures for", op, "| input:", input_def, "data:", data_def)
    print("done:", len(OPS), "operations")


if __name__ == "__main__":
    main()
