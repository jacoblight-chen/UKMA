#!/usr/bin/env python3
"""Generate the database-domain contract schemas and fixtures.

The wire payload types are generated separately by
`cargo run -p ukma-wire-schema` (ADR-058); this script only writes the
envelope boilerplate (request/response schema files) and the
valid/invalid fixtures that `ukma-contract-check` validates against them.

Regenerate: `python scripts/gen_database_fixtures.py` (idempotent).
"""

import json
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCHEMA_DIR = os.path.join(ROOT, "contracts", "schema", "v1")
FIXTURE_DIR = os.path.join(ROOT, "contracts", "fixtures", "v1")

# operation_id -> (request wire def, response wire def, valid request input,
#                  valid response data)
OPS = {
    "database.connect": (
        "DatabaseConnect",
        "ConnectionAck",
        {
            "connection_id": "main",
            "engine": "sqlite",
            "endpoint": "db.internal:5432",
            "database": "app",
            "credential": None,
        },
        {
            "connection": {
                "connection_id": "main",
                "engine": "sqlite",
                "endpoint": "db.internal:5432",
                "database": "app",
                "profile_built": False,
                "last_probe": "ok",
            },
            "created": True,
        },
    ),
    "database.disconnect": (
        "DatabaseDisconnect",
        "DatabaseAck",
        {"connection_id": "main"},
        {"connection_id": "main", "profile_dropped": True},
    ),
    "database.connections": (
        "DatabaseConnections",
        "ConnectionListView",
        {"include_profiles": True},
        {
            "connections": [
                {
                    "connection_id": "main",
                    "engine": "postgres",
                    "endpoint": "db.internal:5432",
                    "database": "app",
                    "profile_built": True,
                    "last_probe": None,
                }
            ]
        },
    ),
    "database.profile": (
        "DatabaseProfileQuery",
        "DatabaseProfile",
        {"connection_id": "main", "refresh": False},
        {
            "connection_id": "main",
            "engine": "postgres",
            "database": "app",
            "built_at": "2026-12-26T00:00:00Z",
            "tables": [
                {
                    "name": "users",
                    "columns": [
                        {
                            "name": "id",
                            "data_type": "INTEGER",
                            "nullable": False,
                            "primary_key": True,
                        },
                        {
                            "name": "email",
                            "data_type": "TEXT",
                            "nullable": False,
                            "primary_key": False,
                        },
                    ],
                    "primary_key": ["id"],
                }
            ],
        },
    ),
    "database.query": (
        "DatabaseQuery",
        "QueryExecution",
        {"connection_id": "main", "query": "show user emails", "max_rows": 50},
        {
            "plan": {
                "sql": 'SELECT "email" FROM "users" LIMIT 50',
                "tables": ["users"],
                "strategy": "profile_match",
                "row_limit": 50,
            },
            "result": {
                "columns": ["email"],
                "rows": [["ada@example.com"]],
                "truncated": False,
            },
        },
    ),
    "database.generate": (
        "DatabaseGenerate",
        "GeneratedContent",
        {
            "connection_id": "main",
            "query": "list the users",
            "max_rows": 50,
            "instruction": "be brief",
        },
        {
            "content": "## Query: list the users\n\nThe query returned 1 row(s).",
            "generator": "rule-based/1",
            "plan": {
                "sql": 'SELECT "id", "email" FROM "users" LIMIT 50',
                "tables": ["users"],
                "strategy": "profile_match",
                "row_limit": 50,
            },
            "result": {
                "columns": ["id", "email"],
                "rows": [[1, "ada@example.com"]],
                "truncated": False,
            },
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


def request_schema(op_id, request_def):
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
            "input": {"$ref": f"wire.schema.json#/$defs/{request_def}"},
        },
    }


def response_schema(op_id, response_def):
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
            "data": {"$ref": f"wire.schema.json#/$defs/{response_def}"},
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
    for op_id, (request_def, response_def, request_input, response_data) in OPS.items():
        write_json(
            os.path.join(SCHEMA_DIR, f"{op_id}.request.schema.json"),
            request_schema(op_id, request_def),
        )
        write_json(
            os.path.join(SCHEMA_DIR, f"{op_id}.response.schema.json"),
            response_schema(op_id, response_def),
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

        # Negative fixtures (>= 2 per operation, contract-check FIXTURES):
        # a wrong API version, a missing request id, and an `ok` response
        # without data.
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
    print(f"generated schemas+fixtures for {len(OPS)} database operations")


if __name__ == "__main__":
    main()
