"""W-1.4 codegen: the kanban domain (5 operations).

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

CTX = {
    "request_id": "x",
    "trace_id": "x",
    "scope": {"tenant_id": "x", "project_id": "x"},
    "principal_id": "x",
    "scopes": [],
    "consistency": "eventual",
}


def req_schema(op: str, wire_def: str) -> dict:
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.request.schema.json",
        "title": f"{op} Request (typed)",
        "type": "object",
        "additionalProperties": False,
        "required": ["api_version", "operation", "context", "input"],
        "properties": {
            "api_version": {"const": "1"},
            "operation": {"const": f"ukma.{op}.v1"},
            "context": {"$ref": "shared.schema.json#/$defs/RequestContext"},
            "input": {"$ref": f"wire.schema.json#/$defs/{wire_def}"},
        },
    }


def resp_schema(op: str, wire_def: str) -> dict:
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": f"https://schemas.ukma.dev/v1/{op}.response.schema.json",
        "title": f"{op} Response (typed)",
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
            "data": {"$ref": f"wire.schema.json#/$defs/{wire_def}"},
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


def valid_response(data: dict) -> dict:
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


OPS = {
    "kanban.board_create": {
        "req_def": "KanbanBoardCreateRequest",
        "res_def": "KanbanBoardCreateResult",
        "req_input": {"board_id": "demo"},
        "res_data": {"board_id": "demo", "card_count": 0},
    },
    "kanban.board_list": {
        "req_def": "KanbanBoardListRequest",
        "res_def": "KanbanBoardListResult",
        "req_input": {},
        "res_data": {
            "boards": [
                {
                    "board_id": "demo",
                    "cards": [
                        {
                            "card_id": "2026-09-18-short-slug",
                            "title": "One-line task title",
                            "status": "open",
                            "owner": None,
                        }
                    ],
                }
            ]
        },
    },
    "kanban.card_create": {
        "req_def": "KanbanCardCreateRequest",
        "res_def": "KanbanCardCreateResult",
        "req_input": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
            "title": "One-line task title",
            "goal": ["the done criterion"],
        },
        "res_data": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
            "status": "open",
        },
    },
    "kanban.card_get": {
        "req_def": "KanbanCardGetRequest",
        "res_def": "KanbanCardGetResult",
        "req_input": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
        },
        "res_data": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
            "card": {
                "frontmatter": {
                    "id": "2026-09-18-short-slug",
                    "title": "One-line task title",
                    "status": "open",
                    "owner": None,
                    "board": "demo",
                    "updated": "2026-09-18T12:00:00+0800",
                },
                "sections": {
                    "goal": [{"text": "the done criterion", "done": False}],
                    "context": "what a cold reader needs",
                    "decisions": [],
                    "progress": [],
                    "next": ["the next action"],
                    "questions": [],
                    "log": [],
                },
                "archived": False,
                "archive": [],
            },
        },
    },
    "kanban.card_transition": {
        "req_def": "KanbanCardTransitionRequest",
        "res_def": "KanbanCardTransitionResult",
        "req_input": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
            "transition": "claim",
            "agent_id": "agent-1",
        },
        "res_data": {
            "board_id": "demo",
            "card_id": "2026-09-18-short-slug",
            "status": "in_progress",
            "owner": "agent-1",
            "updated": "2026-09-18T12:00:00+0800",
        },
    },
}


def write(path: Path, data) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main() -> None:
    for op, spec in OPS.items():
        write(SCHEMA_DIR / f"{op}.request.schema.json", req_schema(op, spec["req_def"]))
        write(SCHEMA_DIR / f"{op}.response.schema.json", resp_schema(op, spec["res_def"]))

        base = {
            "api_version": "1",
            "operation": f"ukma.{op}.v1",
            "context": CTX,
        }
        write(FIX_DIR / op / "valid" / f"{op}.request.json", dict(base, input=spec["req_input"]))
        write(FIX_DIR / op / "valid" / f"{op}.response.json", valid_response(spec["res_data"]))
        write(
            FIX_DIR / op / "invalid" / f"{op}.request.bad-api-version.json",
            {"api_version": "2", "operation": f"ukma.{op}.v1", "context": CTX, "input": spec["req_input"]},
        )
        write(FIX_DIR / op / "invalid" / f"{op}.request.missing-input.json", base)
        print(f"emitted {op}")


if __name__ == "__main__":
    main()
