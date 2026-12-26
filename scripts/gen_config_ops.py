#!/usr/bin/env python3
"""Generate the deployment config-file operations' contract artifacts.

The four operations (SYS-49..52) are the wire surface over the two host
config files (`~/.ukma/llm.json`, `~/.ukma/db.json`). Unlike the domain
operations they carry **inline** input/data schemas (the
`system.update_configuration` precedent): the payloads are small and
file-shaped, and `system.*` operations are exempt from the generated-wire
types rule (SCHEMA-03 checks the typed-payload shape, not a wire row).

The read responses **mask** the LLM credential: `api_key_set` says whether
a key exists and `api_key_masked` is the fixed mask `"***"` — the file's
secret is never echoed over the wire. The database config never carries a
credential by construction (`credential_env` names an environment
variable; the file schema refuses a `credential` field).

Regenerate: `python scripts/gen_config_ops.py` (idempotent, LF, ASCII).
"""

import json
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCHEMA_DIR = os.path.join(ROOT, "contracts", "schema", "v1")
FIXTURE_DIR = os.path.join(ROOT, "contracts", "fixtures", "v1")

# The no-input formality shared with `system.capabilities`: an optional
# scope the request may carry (required: []).
NO_INPUT = {
    "type": "object",
    "additionalProperties": False,
    "properties": {
        "scope": {"$ref": "shared.schema.json#/$defs/ScopeRef"},
    },
    "required": [],
}

# One declared connection as the config file spells it (credential-free).
DB_CONNECTION = {
    "type": "object",
    "additionalProperties": False,
    "properties": {
        "connection_id": {"type": ["string", "null"]},
        "engine": {"type": "string", "minLength": 1},
        "endpoint": {"type": "string", "minLength": 1},
        "database": {"type": "string"},
        "credential_env": {"type": ["string", "null"]},
    },
    "required": ["engine", "endpoint", "database"],
}

LLM_VIEW_PROPS = {
    "configured": {"type": "boolean"},
    "path": {"type": "string", "minLength": 1},
    "base_url": {"type": ["string", "null"]},
    "model": {"type": ["string", "null"]},
    "timeout_secs": {"type": ["integer", "null"], "minimum": 0},
    "api_key_set": {"type": "boolean"},
    "api_key_masked": {"type": ["string", "null"]},
}

LLM_CONFIG_SET_INPUT = {
    "type": "object",
    "additionalProperties": False,
    "minProperties": 1,
    "properties": {
        "base_url": {"type": "string"},
        "api_key": {"type": "string"},
        "model": {"type": "string"},
        "timeout_secs": {"type": "integer", "minimum": 1},
    },
    "required": [],
}

DB_CONFIG_SET_INPUT = {
    "type": "object",
    "additionalProperties": False,
    "properties": {
        "connections": {"type": "array", "items": DB_CONNECTION},
        "tenant_id": {"type": ["string", "null"]},
        "project_id": {"type": ["string", "null"]},
    },
    "required": ["connections"],
}

DB_CONFIG_VIEW_DATA = {
    "type": "object",
    "additionalProperties": False,
    "properties": {
        "configured": {"type": "boolean"},
        "path": {"type": "string", "minLength": 1},
        "tenant_id": {"type": ["string", "null"]},
        "project_id": {"type": ["string", "null"]},
        "connections": {"type": "array", "items": DB_CONNECTION},
    },
    "required": ["configured", "path", "connections"],
}

DB_CONFIG_SET_DATA = {
    "type": "object",
    "additionalProperties": False,
    "properties": {
        "written": {"type": "boolean"},
        "path": {"type": "string", "minLength": 1},
        "connection_count": {"type": "integer", "minimum": 0},
        "restart_required": {"type": "boolean"},
    },
    "required": ["written", "path", "connection_count", "restart_required"],
}

LLM_CONFIG_SET_DATA = dict(LLM_VIEW_PROPS)
LLM_CONFIG_SET_DATA.update(
    {
        "written": {"type": "boolean"},
        "restart_required": {"type": "boolean"},
    }
)

# operation_id -> (input schema, data schema, valid request input,
#                  valid response data)
OPS = {
    "system.llm_config_get": (
        NO_INPUT,
        {
            "type": "object",
            "additionalProperties": False,
            "properties": LLM_VIEW_PROPS,
            "required": ["configured", "path", "api_key_set"],
        },
        {},
        {
            "configured": True,
            "path": "/home/dev/.ukma/llm.json",
            "base_url": "https://api.openai.com/v1",
            "model": "gpt-4o-mini",
            "timeout_secs": 120,
            "api_key_set": True,
            "api_key_masked": "***",
        },
    ),
    "system.llm_config_set": (
        LLM_CONFIG_SET_INPUT,
        {
            "type": "object",
            "additionalProperties": False,
            "properties": LLM_CONFIG_SET_DATA,
            "required": [
                "configured",
                "path",
                "written",
                "restart_required",
                "api_key_set",
            ],
        },
        {
            "base_url": "https://api.openai.com/v1",
            "api_key": "sk-test-not-a-secret",
            "model": "gpt-4o-mini",
            "timeout_secs": 60,
        },
        {
            "configured": True,
            "path": "/home/dev/.ukma/llm.json",
            "base_url": "https://api.openai.com/v1",
            "model": "gpt-4o-mini",
            "timeout_secs": 60,
            "api_key_set": True,
            "api_key_masked": "***",
            "written": True,
            "restart_required": True,
        },
    ),
    "system.db_config_get": (
        NO_INPUT,
        DB_CONFIG_VIEW_DATA,
        {},
        {
            "configured": True,
            "path": "/home/dev/.ukma/db.json",
            "tenant_id": "tenant-dev",
            "project_id": "project-dev",
            "connections": [
                {
                    "connection_id": None,
                    "engine": "postgres",
                    "endpoint": "db.internal:5432",
                    "database": "app",
                    "credential_env": "UKMA_DB_POSTGRES_PASSWORD",
                }
            ],
        },
    ),
    "system.db_config_set": (
        DB_CONFIG_SET_INPUT,
        DB_CONFIG_SET_DATA,
        {
            "connections": [
                {
                    "connection_id": "main",
                    "engine": "sqlite",
                    "endpoint": "data/app.db",
                    "database": "",
                    "credential_env": None,
                }
            ],
            "tenant_id": "tenant-dev",
            "project_id": "project-dev",
        },
        {
            "written": True,
            "path": "/home/dev/.ukma/db.json",
            "connection_count": 1,
            "restart_required": True,
        },
    ),
}

REQUEST_ENVELOPE = {
    "api_version": "1",
    "operation": None,  # filled per op
    "context": {
        "request_id": "x",
        "trace_id": "x",
        "scope": {"tenant_id": "x", "project_id": "x"},
        "principal_id": "x",
        "scopes": [],
        "consistency": "eventual",
    },
    "input": None,  # filled per op
}


def request_schema(op_id, input_schema):
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op_id}.request.schema.json",
        "title": f"{op_id} Request",
        "type": "object",
        "additionalProperties": False,
        "required": ["api_version", "operation", "context", "input"],
        "properties": {
            "api_version": {"const": "1"},
            "operation": {"const": f"ukma.{op_id}.v1"},
            "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
            "input": input_schema,
        },
    }


def response_schema(op_id, data_schema):
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op_id}.response.schema.json",
        "title": f"{op_id} response",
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
            "data": data_schema,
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
                "if": {"properties": {"status": {"const": "error"}}, "required": ["status"]},
                "then": {"required": ["error"], "not": {"required": ["data"]}},
            },
            {
                "if": {"properties": {"status": {"const": "ok"}}, "required": ["status"]},
                "then": {"required": ["data"], "not": {"required": ["error"]}},
            },
            {
                "if": {"properties": {"status": {"const": "partial"}}, "required": ["status"]},
                "then": {
                    "required": ["partial_reasons"],
                    "properties": {"partial_reasons": {"minItems": 1}},
                },
            },
        ],
    }


def valid_response(op_id, data):
    return {
        "api_version": "1",
        "request_id": "x",
        "trace_id": "x",
        "status": "ok",
        "data": data,
        "warnings": [],
        "partial_reasons": [],
        "freshness": "unknown",
    }


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        json.dump(value, handle, indent=2, ensure_ascii=False)
        handle.write("\n")


def main():
    for op_id, (input_schema, data_schema, request_input, response_data) in OPS.items():
        write_json(
            os.path.join(SCHEMA_DIR, f"{op_id}.request.schema.json"),
            request_schema(op_id, input_schema),
        )
        write_json(
            os.path.join(SCHEMA_DIR, f"{op_id}.response.schema.json"),
            response_schema(op_id, data_schema),
        )
        fixture_dir = os.path.join(FIXTURE_DIR, op_id)
        valid_dir = os.path.join(fixture_dir, "valid")
        invalid_dir = os.path.join(fixture_dir, "invalid")

        request_envelope = json.loads(json.dumps(REQUEST_ENVELOPE))
        request_envelope["operation"] = f"ukma.{op_id}.v1"
        request_envelope["input"] = request_input
        write_json(
            os.path.join(valid_dir, f"{op_id}.request.json"), request_envelope
        )
        write_json(
            os.path.join(valid_dir, f"{op_id}.response.json"),
            valid_response(op_id, response_data),
        )

        # Negative fixtures (>= 2 per operation): a wrong API version, a
        # missing request id, and an `ok` response without data.
        bad_version = json.loads(json.dumps(request_envelope))
        bad_version["api_version"] = "2"
        write_json(
            os.path.join(invalid_dir, f"{op_id}.request.bad-api-version.json"),
            bad_version,
        )
        missing_id = json.loads(json.dumps(request_envelope))
        del missing_id["context"]["request_id"]
        write_json(
            os.path.join(invalid_dir, f"{op_id}.request.missing-request-id.json"),
            missing_id,
        )
        ok_without_data = valid_response(op_id, response_data)
        del ok_without_data["data"]
        write_json(
            os.path.join(invalid_dir, f"{op_id}.response.ok-without-data.json"),
            ok_without_data,
        )
    print(f"generated schemas+fixtures for {len(OPS)} config-file operations")


if __name__ == "__main__":
    main()