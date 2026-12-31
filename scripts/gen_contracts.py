"""P0-WP4 codegen. Single source: operation registry.

OP-D2: also emits contracts/api/test-index.json — the structured binding of
the registry's `tests:` ids to the `#[test]` functions that sit under them.

Emits:
  crates/ukma-contracts/src/generated/operations.rs   Rust OperationId + spec table
  crates/ukma-contracts/src/generated/mod.rs
  contracts/mcp/tool-manifest.json                    all registry operations (count registry-derived)
  contracts/mcp/tools/<tool>.input.schema.json        self-contained inputSchema per tool
  sdk/typescript/ukma-operations.ts                   TS operation-id union + spec table
  sdk/go/ukma_operations.go                           Go operation table
  sdk/python/ukma_operations.py                       Python operation table
"""

import json
from pathlib import Path

import yaml

REG = yaml.safe_load(Path("contracts/api/operation-registry.yaml").read_text(encoding="utf-8"))
ERROR_REG = yaml.safe_load(Path("contracts/api/error-registry.yaml").read_text(encoding="utf-8"))
SCHEMA_DIR = Path("contracts/schema/v1")
MCP_DIR = Path("contracts/mcp")
GEN_DIR = Path("crates/ukma-contracts/src/generated")
GO_DIR = Path("sdk/go")
TS_DIR = Path("sdk/typescript")
PY_DIR = Path("sdk/python")

SHARED = json.loads((SCHEMA_DIR / "shared.schema.json").read_text(encoding="utf-8"))
WIRE = json.loads((SCHEMA_DIR / "wire.schema.json").read_text(encoding="utf-8"))


def _qualify_envelope_refs(value):
    """Point wire./shared. file-qualified refs at the namespaced defs."""
    if isinstance(value, dict):
        ref = value.get("$ref")
        if isinstance(ref, str):
            if ref.startswith("wire.schema.json#/$defs/"):
                value["$ref"] = "#/$defs/wire." + ref.rsplit("#/$defs/", 1)[1]
            elif ref.startswith("shared.schema.json#/$defs/"):
                value["$ref"] = "#/$defs/shared." + ref.rsplit("#/$defs/", 1)[1]
        for child in value.values():
            _qualify_envelope_refs(child)
    elif isinstance(value, list):
        for item in value:
            _qualify_envelope_refs(item)


def _namespace_refs(value, prefix: str):
    if isinstance(value, dict):
        ref = value.get("$ref")
        if isinstance(ref, str) and "#/$defs/" in ref:
            value["$ref"] = "#/$defs/" + prefix + "." + ref.rsplit("#/$defs/", 1)[1]
        for child in value.values():
            _namespace_refs(child, prefix)
    elif isinstance(value, list):
        for item in value:
            _namespace_refs(item, prefix)


def _namespace_defs(defs: dict, prefix: str) -> dict:
    out = {}
    for name, schema in defs.items():
        import copy
        cloned = copy.deepcopy(schema)
        _namespace_refs(cloned, prefix)
        out[f"{prefix}.{name}"] = cloned
    return out


def _referenced_names(value, out: set):
    if isinstance(value, dict):
        ref = value.get("$ref")
        if isinstance(ref, str) and ref.startswith("#/$defs/"):
            out.add(ref[len("#/$defs/"):])
        for child in value.values():
            _referenced_names(child, out)
    elif isinstance(value, list):
        for item in value:
            _referenced_names(item, out)


def _prune_defs(doc: dict, defs: dict) -> dict:
    reachable = set()
    _referenced_names(doc, reachable)
    while True:
        added = False
        for name in sorted(reachable):
            schema = defs.get(name)
            if schema is None:
                continue
            found = set()
            _referenced_names(schema, found)
            for ref in found:
                if ref not in reachable:
                    reachable.add(ref)
                    added = True
        if not added:
            break
    return {name: defs[name] for name in defs if name in reachable}


def compose(schema: dict) -> dict:
    """Mirror the contract-check compose exactly: inline + namespace + prune the
    wire and shared $defs so the tool schema is self-contained."""
    import copy
    doc = copy.deepcopy(schema)
    _qualify_envelope_refs(doc)
    defs = _namespace_defs(WIRE.get("$defs", {}), "wire")
    defs.update(_namespace_defs(SHARED.get("$defs", {}), "shared"))
    doc["$defs"] = _prune_defs(doc, defs)
    return doc


def pascal(op_id: str) -> str:
    return "".join(part.capitalize() for part in op_id.replace(".", "_").split("_"))


def rust_str_list(values) -> str:
    if not values:
        return "&[]"
    inner = ", ".join(f'"{v}"' for v in values)
    return f"&[{inner}]"


def rust_enum_value(value: str) -> str:
    return {
        "required": "Required",
        "not_required": "NotRequired",
        "expected_etag": "ExpectedEtag",
        "immutable_snapshot": "ImmutableSnapshot",
        "not_applicable": "NotApplicable",
    }[value]


def rust_state_value(value: str) -> str:
    mapping = {
        "read_only": "ReadOnly",
        "job_submit": "JobSubmit",
        "job_cancel": "JobCancel",
        "revision_cas": "RevisionCas",
        "delete_tombstone": "DeleteTombstone",
        "create": "Create",
        # ADR-064 / ADR-071 additions (Phase 9).
        "create_or_append": "Create",
        "optimistic_etag": "RevisionCas",
        "generation_publish": "RevisionCas",
        "review": "RevisionCas",
        "upsert_versioned": "RevisionCas",
        "activate_version": "RevisionCas",
        # ADR-065 / ADR-072 additions (Phase 9): a state machine may be named
        # by its transition rather than by its family.
        "update": "RevisionCas",
        "promote": "RevisionCas",
    }
    return mapping[value]


def generate_rust(ops):
    lines = [
        "//! GENERATED FILE — do not edit by hand.",
        "//!",
        "//! Source: `contracts/api/operation-registry.yaml` (§41.1 single registry).",
        "//! Regenerate: `python scripts/gen_contracts.py`; drift is enforced by",
        "//! `cargo run -p ukma-contract-check`.",
        "",
        "/// Idempotency requirement of an operation (§41.1).",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        "pub enum Idempotency {",
        "    /// Idempotency key is mandatory (all mutating operations).",
        "    Required,",
        "    /// Idempotency key is not applicable (read-only operations).",
        "    NotRequired,",
        "}",
        "",
        "/// Concurrency control of an operation (§41.1).",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        "pub enum Concurrency {",
        "    /// Caller must supply `expected_etag`.",
        "    ExpectedEtag,",
        "    /// Read-only snapshot semantics.",
        "    ImmutableSnapshot,",
        "    /// Creates a new aggregate; no prior revision to compare.",
        "    NotApplicable,",
        "}",
        "",
        "/// State machine class of an operation (§41.1 `state_machine`).",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        "pub enum StateMachine {",
        "    /// No state transition; read only.",
        "    ReadOnly,",
        "    /// Submits a cancellable background job.",
        "    JobSubmit,",
        "    /// Cancels a background job (cancellation does not undo a commit).",
        "    JobCancel,",
        "    /// Revision compare-and-swap with `expected_etag`.",
        "    RevisionCas,",
        "    /// Creates a new aggregate.",
        "    Create,",
        "    /// Deletes with a durable tombstone.",
        "    DeleteTombstone,",
        "}",
        "",
        "/// Fully declared contract of one operation (§41.1).",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct OperationSpec {",
        "    /// Canonical operation id, e.g. `code.find_symbols`.",
        "    pub operation_id: &'static str,",
        "    /// Public API major version.",
        "    pub api_major: u32,",
        "    /// Canonical operation URI, e.g. `ukma.code.find_symbols.v1`.",
        "    pub operation_uri: &'static str,",
        "    /// JSON Schema `$id` of the request schema.",
        "    pub request_schema: &'static str,",
        "    /// JSON Schema `$id` of the response schema.",
        "    pub response_schema: &'static str,",
        "    /// Required authorization scopes (deny-by-default).",
        "    pub required_scopes: &'static [&'static str],",
        "    /// Preconditions that must hold before execution.",
        "    pub preconditions: &'static [&'static str],",
        "    /// State-machine class.",
        "    pub state_machine: StateMachine,",
        "    /// Supported consistency modes.",
        "    pub consistency_modes: &'static [&'static str],",
        "    /// Idempotency requirement.",
        "    pub idempotency: Idempotency,",
        "    /// Concurrency control.",
        "    pub concurrency: Concurrency,",
        "    /// Error codes this operation may return (subset of the closed set).",
        "    pub error_codes: &'static [&'static str],",
        "    /// Domain events emitted on success.",
        "    pub events: &'static [&'static str],",
        "    /// Storage ports this operation depends on.",
        "    pub storage_ports: &'static [&'static str],",
        "    /// Required test ids (§36.1 / §41.3).",
        "    pub tests: &'static [&'static str],",
        "    /// MCP tool name (§36.4).",
        "    pub mcp_tool: &'static str,",
        "    /// REST route (§31.2).",
        "    pub server_method: &'static str,",
        "}",
        "",
        "/// Every registered operation id (§41.1: the single registry).",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]",
        "pub enum OperationId {",
    ]
    for op in ops:
        lines.append(f"    /// `{op['operation_id']}`")
        lines.append(f"    {pascal(op['operation_id'])},")
    lines += [
        "}",
        "",
        "/// All operations, in registry order.",
        "pub const OPERATIONS: &[OperationSpec] = &[",
    ]
    for op in ops:
        lines.append("    OperationSpec {")
        lines.append(f'        operation_id: "{op["operation_id"]}",')
        lines.append(f'        api_major: {op["api_major"]},')
        lines.append(f'        operation_uri: "{op["operation_uri"]}",')
        lines.append(f'        request_schema: "{op["request_schema"]}",')
        lines.append(f'        response_schema: "{op["response_schema"]}",')
        lines.append(f'        required_scopes: {rust_str_list(op["required_scopes"])},')
        lines.append(f'        preconditions: {rust_str_list(op["preconditions"])},')
        lines.append(f'        state_machine: StateMachine::{rust_state_value(op["state_machine"])},')
        lines.append(f'        consistency_modes: {rust_str_list(op["consistency_modes"])},')
        lines.append(f'        idempotency: Idempotency::{rust_enum_value(op["idempotency"])},')
        lines.append(f'        concurrency: Concurrency::{rust_enum_value(op["concurrency"])},')
        lines.append(f'        error_codes: {rust_str_list(op["error_codes"])},')
        lines.append(f'        events: {rust_str_list(op["events"])},')
        lines.append(f'        storage_ports: {rust_str_list(op["storage_ports"])},')
        lines.append(f'        tests: {rust_str_list(op["tests"])},')
        lines.append(f'        mcp_tool: "{op["mcp_tool"]}",')
        lines.append(f'        server_method: "{op["server_method"]}",')
        lines.append("    },")
    lines += [
        "];",
        "",
        "impl OperationId {",
        "    /// Registry id string of this operation.",
        "    pub fn as_str(self) -> &'static str {",
        "        self.spec().operation_id",
        "    }",
        "",
        "    /// Declared contract of this operation.",
        "    pub fn spec(self) -> &'static OperationSpec {",
        "        &OPERATIONS[self as usize]",
        "    }",
        "",
        "    /// Look up an operation by its canonical id.",
        "    pub fn from_id(id: &str) -> Option<Self> {",
        "        OPERATIONS",
        "            .iter()",
        "            .position(|spec| spec.operation_id == id)",
        "            .map(|index| OPERATION_ENUM[index])",
        "    }",
        "}",
        "",
        "/// `OperationId` variants in the same order as [`OPERATIONS`].",
        "pub const OPERATION_ENUM: &[OperationId] = &[",
    ]
    for op in ops:
        lines.append(f"    OperationId::{pascal(op['operation_id'])},")
    lines += ["];", ""]
    return "\n".join(lines)


def generate_rust_errors(error_reg):
    """The retryability table of the closed error set (RM-E6).

    One source of `retryable`: the gateway asks `is_retryable` instead of
    keeping a second hand-written `matches!` list next to the registry.
    `conditional` renders as `false` — a conditional retry needs a precondition
    the caller must re-check, and `true` would invite a blind retry loop.
    """
    rows = [(entry["code"], entry["retryable"] is True) for entry in error_reg["error_codes"]]
    lines = [
        "//! GENERATED FILE — do not edit by hand.",
        "//!",
        "//! Source: `contracts/api/error-registry.yaml` (§31.3 closed union + §15",
        "//! retry semantics). Regenerate: `python scripts/gen_contracts.py`; drift is",
        "//! enforced by `cargo run -p ukma-contract-check`.",
        "//!",
        "//! This is the ONE source of `retryable` (RM-E6): the gateway asks",
        "//! [`is_retryable`] rather than keeping a second hand-written list.",
        "",
        "/// Every declared error code with its retry flag, in registry order.",
        "pub const RETRYABILITY: &[(&str, bool)] = &[",
    ]
    for code, retryable in rows:
        lines.append(f'    ("{code}", {"true" if retryable else "false"}),')
    lines += [
        "];",
        "",
        "/// Whether a retry of `code` may succeed (§15).",
        "///",
        "/// `conditional` is treated as `false` (the caller must re-check the",
        "/// precondition), and an unknown code is `false`: the registry forbids",
        "/// inventing codes, and the gateway maps an unlisted code to `INTERNAL`",
        "/// (retryable) before answering.",
        "pub fn is_retryable(code: &str) -> bool {",
        "    matches!(",
        "        code,",
    ]
    first = True
    for code, retryable in rows:
        if not retryable:
            continue
        prefix = "            " if first else "            | "
        lines.append(f'{prefix}"{code}"')
        first = False
    lines += [
        "    )",
        "}",
        "",
    ]
    return "\n".join(lines)


def generate_go(ops):
    # The template ends `},` (the trailing comma on the final element is
    # REQUIRED for a multi-line Go composite literal, and gofmt keeps it);
    # the joiner must therefore not add another comma, or every line comes
    # out `},,` (a Go syntax error).
    entries = "\n".join(
        '\t{ID: "%s", URI: "%s", MCP: "%s", Scopes: []string{%s}, Idempotency: "%s"},'
        % (
            op["operation_id"],
            op["operation_uri"],
            op["mcp_tool"],
            ", ".join(f'"{s}"' for s in op["required_scopes"]),
            op["idempotency"],
        )
        for op in ops
    )
    stubs = "\n".join(
        f"type {pascal(op['operation_id'])}Request struct{{ Payload json.RawMessage }}\n"
        f"type {pascal(op['operation_id'])}Response struct{{ Payload json.RawMessage }}"
        for op in ops
    )
    return (
        "// GENERATED FILE — do not edit by hand.\n"
        "// Source: contracts/api/operation-registry.yaml (spec §41.1).\n"
        "// Regenerate: python scripts/gen_contracts.py\n"
        "package ukma\n"
        "\n"
        'import "encoding/json"\n'
        "\n"
        "// OperationId is a canonical operation id from the registry (spec §41.1).\n"
        "type OperationId string\n"
        "\n"
        "// OperationSpec is the fully declared contract of one operation (spec §41.1).\n"
        "type OperationSpec struct {\n"
        "\t// ID is the canonical operation id, e.g. `code.find_symbols`.\n"
        "\tID OperationId\n"
        "\t// URI is the canonical operation URI, e.g. `ukma.code.find_symbols.v1`.\n"
        "\tURI string\n"
        "\t// MCP is the registry-derived MCP tool name.\n"
        "\tMCP string\n"
        "\t// Scopes are the required authorization scopes (deny-by-default).\n"
        "\tScopes []string\n"
        "\t// Idempotency is `required` or `not_required`.\n"
        "\tIdempotency string\n"
        "}\n"
        "\n"
        "// OPERATIONS is the registry-derived spec table (single source: the registry).\n"
        "var OPERATIONS = []OperationSpec{\n"
        + entries
        + "\n}\n"
        "\n"
        "// SpecFor looks up the spec of an operation id (nil when the id is not registered).\n"
        "func SpecFor(op OperationId) *OperationSpec {\n"
        "\tfor i := range OPERATIONS {\n"
        "\t\tif OPERATIONS[i].ID == op {\n"
        "\t\t\treturn &OPERATIONS[i]\n"
        "\t\t}\n"
        "\t}\n"
        "\treturn nil\n"
        "}\n"
        "\n"
        "// OperationCount is the number of registered operations (the registry's own count).\n"
        "func OperationCount() int { return len(OPERATIONS) }\n"
        "\n"
        "// Per-operation request / response payload carriers (ADR-085): thin,\n"
        "// registry-derived named types. The payload is validated against the\n"
        "// operation's JSON schema by the server, not by the client.\n"
        + stubs
        + "\n"
    )


# ---------------------------------------------------------------------------
# Python backend (ADR-113): stdlib-only, codegen, one typed request /
# response dataclass + one client method per operation.
# ---------------------------------------------------------------------------

def _snake(name: str) -> str:
    out = []
    for i, ch in enumerate(name):
        if ch in "-. ":
            out.append("_")
        elif ch.isupper():
            if i > 0:
                out.append("_")
            out.append(ch.lower())
        else:
            out.append(ch)
    s = "".join(out)
    while "__" in s:
        s = s.replace("__", "_")
    return s.strip("_") or "field"


def _py_type(schema) -> str:
    """Map a JSON-schema fragment to a Python type expression (ADR-113)."""
    if not isinstance(schema, dict):
        return "Any"
    if "$ref" in schema:
        return "Any"
    types = schema.get("type")
    if types is None:
        return "Any"
    if isinstance(types, list):
        non_null = [t for t in types if t != "null"]
        base = _py_type({**schema, "type": non_null[0] if non_null else "string"})
        return f"Optional[{base}]"
    return {
        "string": "str",
        "integer": "int",
        "number": "float",
        "boolean": "bool",
        "array": "List[Any]",
        "object": "Dict[str, Any]",
        "null": "Any",
    }.get(types, "Any")


def _field_lines(props_schema: dict, all_optional: bool) -> str:
    """Emit the dataclass field body for a properties schema.

    `all_optional=True` (response): every field defaults to None (an absent
    field is None). `all_optional=False` (request): the schema-required
    fields are mandatory; the rest default to None.
    """
    props = props_schema.get("properties", {})
    required = set(props_schema.get("required", []))
    req_lines, opt_lines = [], []
    for key, sch in props.items():
        name = _snake(key)
        base = _py_type(sch)
        if not all_optional and key in required:
            req_lines.append(f"    {name}: {base}")
        else:
            if base.startswith("Optional["):
                opt_lines.append(f"    {name}: {base} = None")
            else:
                opt_lines.append(f"    {name}: Optional[{base}] = None")
    if not req_lines and not opt_lines:
        return "    payload: Dict[str, Any] = field(default_factory=dict)"
    return "\n".join(req_lines + opt_lines)


def _to_input_lines(props_schema: dict) -> str:
    props = props_schema.get("properties", {})
    if not props:
        return "        return dict(self.payload)\n"
    lines = ["        return {"]
    for key, _sch in props.items():
        name = _snake(key)
        lines.append(f'            "{key}": self.{name},')
    lines.append("        }")
    return "\n".join(lines) + "\n"


def _from_data_lines(props_schema: dict) -> str:
    props = props_schema.get("properties", {})
    if not props:
        return '        return cls(payload=dict(data))\n'
    lines = ["        return cls("]
    for key, _sch in props.items():
        name = _snake(key)
        lines.append(f'            {name}=data.get("{key}"),')
    lines.append("        )")
    return "\n".join(lines) + "\n"


def _schema_section(path: Path, section: str) -> dict:
    """Read a per-op schema and return the `input` / `data` sub-schema."""
    if not path.exists():
        return {}
    doc = json.loads(path.read_text(encoding="utf-8"))
    return doc.get("properties", {}).get(section, {}) or {}


def _dataclass(op_id: str, kind: str, props_schema: dict, all_optional: bool) -> str:
    name = f"{pascal(op_id)}{kind}"
    fields = _field_lines(props_schema, all_optional)
    if kind == "Request":
        method = (
            "    def to_input(self) -> Dict[str, Any]:\n"
            + _to_input_lines(props_schema)
        )
    else:
        method = (
            f"    @classmethod\n"
            f'    def from_data(cls, data: Dict[str, Any]) -> "{name}":\n'
            + _from_data_lines(props_schema)
        )
    return f"@dataclass\nclass {name}:\n{fields}\n{method}"


def _method(op: dict) -> str:
    req = f"{pascal(op['operation_id'])}Request"
    resp = f"{pascal(op['operation_id'])}Response"
    fname = _snake(op["operation_id"])
    return (
        f"    def {fname}(self, request: {req}) -> {resp}:\n"
        f'        data = self._call("{op["operation_id"]}", request.to_input())\n'
        f"        return {resp}.from_data(data)\n"
    )


def generate_python(ops) -> str:
    blocks = []
    for op in ops:
        op_id = op["operation_id"]
        request_schema = _schema_section(
            SCHEMA_DIR / f"{op_id}.request.schema.json", "input"
        )
        data_schema = _schema_section(
            SCHEMA_DIR / f"{op_id}.response.schema.json", "data"
        )
        blocks.append(_dataclass(op_id, "Request", request_schema, False))
        blocks.append(_dataclass(op_id, "Response", data_schema, True))
    ops_table = ",\n".join(
        '    {"id": "%s", "uri": "%s", "mcp": "%s", "scopes": [%s], "idempotency": "%s"}'
        % (
            op["operation_id"],
            op["operation_uri"],
            op["mcp_tool"],
            ", ".join(f'"{s}"' for s in op["required_scopes"]),
            op["idempotency"],
        )
        for op in ops
    )
    methods = "\n\n".join(_method(op) for op in ops)
    return (
        "# GENERATED FILE \u2014 do not edit by hand.\n"
        "# Source: contracts/api/operation-registry.yaml (spec \u00a741.1).\n"
        "# Regenerate: python scripts/gen_contracts.py\n"
        "from __future__ import annotations\n"
        "\n"
        "from dataclasses import dataclass, field\n"
        "from typing import Any, Dict, List, Optional\n"
        "\n"
        "OPERATIONS: List[Dict[str, Any]] = [\n" + ops_table + ",\n]\n"
        "\n"
        "\n"
        "def spec_for(operation_id: str) -> Optional[Dict[str, Any]]:\n"
        "    for spec in OPERATIONS:\n"
        "        if spec[\"id\"] == operation_id:\n"
        "            return spec\n"
        "    return None\n"
        "\n"
        "\n"
        "def operation_count() -> int:\n"
        "    return len(OPERATIONS)\n"
        "\n"
        "\n"
        + "\n\n".join(blocks)
        + "\n\n"
        "# One client method per operation (delegates to the client's generic\n"
        "# `call`; the typed dataclasses are registry-derived carriers).\n"
        "class UkmaOperations:\n"
        + methods
        + "\n"
    )



# ---------------------------------------------------------------------------
# OP-D2: `tests:` id -> `#[test]` binding index
# ---------------------------------------------------------------------------

TEST_INDEX = Path("contracts/api/test-index.json")
SOURCE_ROOTS = ("crates", "apps")
SKIP_DIRS = {"target", ".git", "node_modules"}
# The card's window: an id binds to a test when it appears in the 10 lines above
# a `#[test]` attribute or in the first 3 lines after it (the fn name/doc).
WINDOW_BEFORE = 10
WINDOW_AFTER = 3


def _rust_sources():
    for root in SOURCE_ROOTS:
        base = Path(root)
        if not base.is_dir():
            continue
        # sorted by the posix path so the Rust checker (DOC-05) walks the same order
        for path in sorted(base.rglob("*.rs"), key=lambda p: p.as_posix()):
            if any(part in SKIP_DIRS for part in path.parts):
                continue
            yield path.as_posix(), path.read_text(encoding="utf-8", errors="replace").split("\n")


def test_windows():
    """[(file, #[test] line, fn name, window text)] over every Rust source."""
    windows = []
    for rel, lines in _rust_sources():
        for i, line in enumerate(lines):
            if line.strip() != "#[test]":
                continue
            low = max(0, i - WINDOW_BEFORE)
            high = min(len(lines), i + 1 + WINDOW_AFTER)
            name = ""
            for probe in range(i + 1, min(len(lines), i + 5)):
                stripped = lines[probe].strip()
                if stripped.startswith("fn "):
                    name = stripped[3:].split("(")[0].split("<")[0].strip()
                    break
            windows.append((rel, i + 1, name, "\n".join(lines[low:high])))
    return windows


def generate_test_index(ops):
    """The index document: id -> file:line of the `#[test]` that covers it."""
    ids = sorted({tid for op in ops for tid in (op.get("tests") or [])})
    windows = test_windows()
    entries = []
    unbound = []
    for tid in ids:
        hit = next((w for w in windows if tid in w[3]), None)
        if hit is None:
            unbound.append(tid)
        else:
            entries.append(
                {"id": tid, "file": hit[0], "line": hit[1], "test": hit[2]}
            )
    return {
        "schema": "ukma.test-index/1",
        "source": "scripts/gen_contracts.py",
        "test_ids": len(ids),
        "bound": len(entries),
        "entries": entries,
        "unbound": unbound,
    }


def main() -> None:
    ops = REG["operations"]
    # ADR-075: the registry's own count is the single source of truth; the
    # generator must not carry a second number that can drift.
    expected_total = int(REG["counts"]["total"])
    assert len(ops) == expected_total, (len(ops), expected_total)

    GEN_DIR.mkdir(parents=True, exist_ok=True)
    (GEN_DIR / "operations.rs").write_text(generate_rust(ops), encoding="utf-8")
    (GEN_DIR / "errors.rs").write_text(generate_rust_errors(ERROR_REG), encoding="utf-8")
    (GEN_DIR / "mod.rs").write_text(
        "//! GENERATED — registry-derived contract bindings.\n"
        "//!\n"
        "//! Regenerate with `python scripts/gen_contracts.py`.\n"
        "\n"
        "pub mod errors;\n"
        "pub mod operations;\n"
        "\n"
        "pub use operations::{Concurrency, Idempotency, OperationId, OperationSpec, "
        "StateMachine, OPERATIONS, OPERATION_ENUM};\n",
        encoding="utf-8",
    )

    # ---- MCP tools ----
    MCP_DIR.mkdir(parents=True, exist_ok=True)
    tools_dir = MCP_DIR / "tools"
    tools_dir.mkdir(parents=True, exist_ok=True)
    manifest = {
        "spec_version": str(REG["spec_version"]),
        "api_major": int(REG["api_major"]),
        "generated_from": "contracts/api/operation-registry.yaml",
        "source": "docs/UKMA_v0.2.0_Full_Spec.md §36.4 (MCP operation mapping)",
        "rule": "Tool names are registry-derived; a tool absent from the registry MUST be rejected.",
        "tools": [],
    }
    for op in ops:
        tool = op["mcp_tool"]
        request_schema = json.loads(
            (SCHEMA_DIR / f"{op['operation_id']}.request.schema.json").read_text(encoding="utf-8")
        )
        composed = compose(request_schema)
        tool_schema_path = tools_dir / f"{tool}.input.schema.json"
        tool_schema_path.write_text(
            json.dumps(composed, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        manifest["tools"].append({
            "name": tool,
            "description": f"{op['operation_id']} (api v{op['api_major']})",
            "operation_id": op["operation_id"],
            "operation_uri": op["operation_uri"],
            "input_schema": f"contracts/mcp/tools/{tool}.input.schema.json",
            "input_schema_id": op["request_schema"],
            "output_schema_id": op["response_schema"],
            "required_scopes": op["required_scopes"],
            "consistency_modes": op["consistency_modes"],
            "idempotency": op["idempotency"],
            "error_codes": op["error_codes"],
        })
    (MCP_DIR / "tool-manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )

    # ---- TypeScript ----
    TS_DIR.mkdir(parents=True, exist_ok=True)
    ids = " |\n  | ".join(f"'{op['operation_id']}'" for op in ops)
    rows = ",\n".join(
        "  { id: '%s', uri: '%s', mcp: '%s', scopes: [%s], idempotency: '%s' }"
        % (op["operation_id"], op["operation_uri"], op["mcp_tool"],
           ", ".join(f"'{s}'" for s in op["required_scopes"]), op["idempotency"])
        for op in ops
    )
    ts = (
        "// GENERATED FILE — do not edit by hand.\n"
        "// Source: contracts/api/operation-registry.yaml (spec §41.1).\n"
        "// Regenerate: python scripts/gen_contracts.py\n\n"
        "export type OperationId =\n  | " + ids + ";\n\n"
        "export interface OperationSpec {\n"
        "  readonly id: OperationId;\n"
        "  readonly uri: string;\n"
        "  readonly mcp: string;\n"
        "  readonly scopes: readonly string[];\n"
        "  readonly idempotency: 'required' | 'not_required';\n"
        "}\n\n"
        "export const OPERATIONS: readonly OperationSpec[] = [\n" + rows + ",\n];\n"
    )
    (TS_DIR / "ukma-operations.ts").write_text(ts, encoding="utf-8")

    # ---- Go ----
    GO_DIR.mkdir(parents=True, exist_ok=True)
    (GO_DIR / "ukma_operations.go").write_text(generate_go(ops), encoding="utf-8")

    # ---- Python (ADR-113) ----
    PY_DIR.mkdir(parents=True, exist_ok=True)
    (PY_DIR / "ukma_operations.py").write_text(generate_python(ops), encoding="utf-8")
    # OP-D2: the structured `tests:` id -> `#[test]` bindings (ukma-contract-check
    # DOC-05 reads this file and re-scans the sources to detect drift).
    TEST_INDEX.write_text(
        json.dumps(generate_test_index(ops), indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )

    print(f"rust operations: {len(ops)}")
    print(f"mcp tools: {len(manifest['tools'])} (+{len(manifest['tools'])} input schemas)")
    print(f"ts operation ids: {len(ops)}")
    print(f"go operations: {len(ops)}")
    print(f"python operations: {len(ops)}")


if __name__ == "__main__":
    main()
