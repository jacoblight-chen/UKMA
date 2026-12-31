//! UKMA contract-closure validator (P0-WP5).
//!
//! Enforces the machine-checkable gates the specification requires:
//! - **DOC-01** per-domain operation counts match the registry counts block
//!   (currently 337 = 282 domain + 55 system), ids unique (§43); the block's
//!   own `counts:` must agree with the operations listed (RM-E7)
//! - **DOC-02** every error code / scope / event is a member of a closed set,
//!   *and* the closed `ErrorCode` enum is exactly the registry's code set
//! - **DOC-03** a single registry declares each operation once, with the 15
//!   fields §41.1 requires (§31.1, ADR-034)
//! - **DOC-04** job responses expose orthogonal execution/commit/projection
//!   phases (ADR-037, §40.4)
//! - **SCHEMA-01** all 674 request+response schemas exist (337 operations × 2),
//!   are closed, and their `$ref`s resolve (§41.2); every schema file on disk
//!   belongs to a registered operation (RM-E7, reverse direction)
//! - **SCHEMA-02** every event carries the 11 registry fields and a closed
//!   payload schema (§40.6); the event registry and the envelope's
//!   `event_type` enum name the same set
//! - **SCHEMA-03** the generated wire payload table names no unregistered
//!   operation (RM-E7, reverse direction)
//! - positive/negative fixtures behave as declared (§41.3)
//! - registry ↔ generated Rust bindings ↔ MCP manifest drift == 0 (PROP-10)
//!
//! Exit code 0 only when every check passes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};
use serde_yaml::Value as Yaml;

const REGISTRY: &str = "contracts/api/operation-registry.yaml";
const ERROR_REGISTRY: &str = "contracts/api/error-registry.yaml";
const SCOPE_REGISTRY: &str = "contracts/api/scope-registry.yaml";
const EVENT_REGISTRY: &str = "contracts/events/event-registry.yaml";
const SCHEMA_DIR: &str = "contracts/schema/v1";
const FIXTURE_DIR: &str = "contracts/fixtures/v1";
const MCP_MANIFEST: &str = "contracts/mcp/tool-manifest.json";
/// OP-D2: the generated `tests:` id -> `#[test]` binding index.
const TEST_INDEX: &str = "contracts/api/test-index.json";
/// OP-D2 ratchet: how many registry test ids bind to a `#[test]` window today.
/// The check fails if the binding count drops below it; raise it when bindings
/// are added, never lower it.
const TEST_BINDING_FLOOR: usize = 112;
/// The registry's `tests:` ids that currently have no `#[test]` window are
/// listed by DOC-05 on every run — the floor above is the assertion, this is
/// the visibility.
const TEST_WINDOW_BEFORE: usize = 10;
const TEST_WINDOW_AFTER: usize = 3;

/// The 15 fields §41.1 requires on every operation.
const REQUIRED_OPERATION_FIELDS: [&str; 15] = [
    "operation_id",
    "api_major",
    "request_schema",
    "response_schema",
    "required_scopes",
    "preconditions",
    "state_machine",
    "consistency_modes",
    "idempotency",
    "concurrency",
    "error_codes",
    "events",
    "storage_ports",
    "tests",
    "declaration_section",
];

/// The 11 fields §40.6 requires on every registered event.
const REQUIRED_EVENT_FIELDS: [&str; 11] = [
    "event_type",
    "event_version",
    "aggregate_kind",
    "payload_schema_id",
    "required_scopes",
    "producer",
    "consumers",
    "ordering_key",
    "dedup_key",
    "privacy_class",
    "retention_policy",
];

/// Expected operation count per domain (§36.1; parity operations close the
/// CodeGraph gap in v1.2.3).
fn expected_counts() -> BTreeMap<&'static str, usize> {
    BTreeMap::from([
        ("code", 48),      // gap-fill 2026-12-17: + list_file_tree, control_flow
        ("database", 6),   // Database Intelligence (DBAPI-01..06), 2026-12-26
        ("document", 29),  // + document.download (OpenViking parity)
        ("memory", 61),    // ADR-093: + memory.chat; MAPI-54: + user_signal_record
        ("namespace", 19), // + namespace.edit (OpenViking parity), + namespace.read
        ("live", 10),
        ("peers", 4),
        ("gateway", 24), // gap-fill: + new_context, context_remaining
        ("traceability", 17),
        ("system", 55), // + 4 config-file ops (SYS-49..52); + config_get/config_set (SYS-53/54, ADR-105)
        ("pro", 41), // A-r2 gap closure: + 8 Tier-3 bounty detectors; W-1.4: + 4 harness-only detectors
        ("oauth", 5), // ADR-094
        ("skill", 5),
        ("mcp_tool", 4),
        ("kanban", 5), // W-1.4: kanban domain (board/card lifecycle)
        ("hooks", 2),  // gap-fill: + prompt_inject
        ("compile", 2),
    ])
}

#[derive(Default)]
struct Report {
    passed: usize,
    failures: Vec<String>,
    sections: Vec<(String, usize, usize)>,
}

impl Report {
    fn check(&mut self, section: &str, condition: bool, message: impl FnOnce() -> String) {
        if condition {
            self.passed += 1;
            self.bump(section, true);
        } else {
            self.bump(section, false);
            self.failures.push(format!("[{section}] {}", message()));
        }
    }

    fn fail(&mut self, section: &str, message: String) {
        self.bump(section, false);
        self.failures.push(format!("[{section}] {message}"));
    }

    fn bump(&mut self, section: &str, passed: bool) {
        if let Some(entry) = self
            .sections
            .iter_mut()
            .find(|(name, _, _)| name == section)
        {
            if passed {
                entry.1 += 1;
            } else {
                entry.2 += 1;
            }
        } else {
            let (ok, bad) = if passed { (1, 0) } else { (0, 1) };
            self.sections.push((section.to_string(), ok, bad));
        }
    }
}

fn load_yaml(path: &str) -> Result<Yaml, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_yaml::from_str(&raw).map_err(|e| format!("{path}: {e}"))
}

fn load_json(path: &Path) -> Result<Value, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))
}

fn as_str(value: &Yaml) -> Option<&str> {
    value.as_str()
}

fn as_seq(value: &Yaml) -> Vec<String> {
    value
        .as_sequence()
        .map(|seq| {
            seq.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn get<'a>(value: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    value.get(key)
}

/// Rewrites `$ref` pointers of one definition set into a namespaced pointer.
fn namespace_refs(value: &mut Value, prefix: &str) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref").cloned() {
                if let Some(name) = reference.rsplit("#/$defs/").next() {
                    if reference.contains("#/$defs/") {
                        map.insert(
                            "$ref".to_string(),
                            Value::String(format!("#/$defs/{prefix}.{name}")),
                        );
                    }
                }
            }
            for child in map.values_mut() {
                namespace_refs(child, prefix);
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| namespace_refs(item, prefix)),
        _ => {}
    }
}

/// Copies one `$defs` map under a `<prefix>.<name>` namespace.
fn namespace_defs(defs: &Value, prefix: &str) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    if let Some(map) = defs.as_object() {
        for (name, schema) in map {
            let mut cloned = schema.clone();
            namespace_refs(&mut cloned, prefix);
            out.insert(format!("{prefix}.{name}"), cloned);
        }
    }
    out
}

/// Points `wire.schema.json` / `shared.schema.json` refs at the namespaced defs.
fn qualify_envelope_refs(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref").cloned() {
                let qualified = if reference.starts_with("wire.schema.json#/$defs/") {
                    reference
                        .rsplit("#/$defs/")
                        .next()
                        .map(|name| format!("#/$defs/wire.{name}"))
                } else if reference.starts_with("shared.schema.json#/$defs/") {
                    reference
                        .rsplit("#/$defs/")
                        .next()
                        .map(|name| format!("#/$defs/shared.{name}"))
                } else {
                    None
                };
                if let Some(qualified) = qualified {
                    map.insert("$ref".to_string(), Value::String(qualified));
                }
            }
            for child in map.values_mut() {
                qualify_envelope_refs(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(qualify_envelope_refs),
        _ => {}
    }
}

/// Collects the namespaced definition names referenced anywhere in `value`.
fn referenced_names(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref") {
                if let Some(name) = reference.strip_prefix("#/$defs/") {
                    out.insert(name.to_string());
                }
            }
            for child in map.values() {
                referenced_names(child, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| referenced_names(item, out)),
        _ => {}
    }
}

/// Keeps only the definitions reachable from the document, so a tool schema
/// carries the types its payload actually uses and nothing else.
fn prune_defs(
    document: &Value,
    defs: &mut serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let mut reachable = BTreeSet::new();
    referenced_names(document, &mut reachable);
    loop {
        let mut added = 0;
        for name in reachable.clone() {
            if let Some(schema) = defs.get(&name) {
                let mut found = BTreeSet::new();
                referenced_names(schema, &mut found);
                for reference in found {
                    if reachable.insert(reference) {
                        added += 1;
                    }
                }
            }
        }
        if added == 0 {
            break;
        }
    }
    defs.iter()
        .filter(|(name, _)| reachable.contains(*name))
        .map(|(name, schema)| (name.clone(), schema.clone()))
        .collect()
}

/// Inline the `shared.schema.json` and `wire.schema.json` definitions so a
/// schema can be validated standalone. Both sets are namespaced because they
/// describe different type universes: the envelope types and the payload types.
fn compose(schema: &Value, shared_defs: &Value, wire_defs: &Value) -> Value {
    let mut doc = schema.clone();
    qualify_envelope_refs(&mut doc);
    let mut defs = namespace_defs(wire_defs, "wire");
    defs.extend(namespace_defs(shared_defs, "shared"));
    let pruned = prune_defs(&doc, &mut defs);
    doc.as_object_mut()
        .expect("schema root is an object")
        .insert("$defs".to_string(), Value::Object(pruned));
    doc
}

/// Collect every `$ref` string in a JSON document.
fn collect_refs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "$ref" {
                    if let Some(text) = child.as_str() {
                        out.push(text.to_string());
                    }
                }
                collect_refs(child, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_refs(item, out)),
        _ => {}
    }
}

fn validate_compiled(compiled: &jsonschema::JSONSchema, instance: &Value) -> Result<(), String> {
    let outcome = compiled.validate(instance);
    match outcome {
        Ok(()) => Ok(()),
        Err(errors) => {
            let mut messages: Vec<String> = Vec::new();
            for error in errors {
                messages.push(error.to_string());
            }
            Err(messages.join("; "))
        }
    }
}

/// RM-F1: the compiled schemas, cached by schema id.
///
/// The check runs tens of thousands of validations against a few hundred
/// schemas, so the compose + compile is repeated work once per *schema*, not
/// once per fixture. Each entry keeps the composed document its compile was
/// built from: a key that is handed a *different* schema is a hard failure of
/// the check, never a silent validation against the wrong schema.
/// OP-D1 measurement counters (nanoseconds, one slot per phase):
/// 0 = fingerprint (the cache-key guard), 1 = schema compile, 2 = validate on a
/// freshly compiled schema, 3 = validate on a cached schema, 4 = `compose`.
struct SchemaCacheStats {
    nanos: [std::sync::atomic::AtomicU64; 5],
    calls: [std::sync::atomic::AtomicU64; 5],
}

impl SchemaCacheStats {
    fn add(&self, slot: usize, elapsed: std::time::Duration) {
        self.nanos[slot].fetch_add(
            elapsed.as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.calls[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn print(&self) {
        let names = [
            "fingerprint",
            "compile",
            "validate-new",
            "validate-cached",
            "compose",
        ];
        for (slot, name) in names.iter().enumerate() {
            let nanos = self.nanos[slot].load(std::sync::atomic::Ordering::Relaxed);
            let calls = self.calls[slot].load(std::sync::atomic::Ordering::Relaxed);
            let seconds = nanos as f64 / 1e9;
            eprintln!("[schema-cache] {name:<16} calls={calls:<5} total={seconds:.2}s");
        }
    }
}

static SCHEMA_CACHE_STATS: SchemaCacheStats = SchemaCacheStats {
    nanos: [
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    ],
    calls: [
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    ],
};

#[derive(Default)]
struct SchemaCache {
    /// key -> (fingerprint of the schema the entry was built from, composed
    /// document, compiled schema). The composed document stays for the
    /// collision message; readiness is decided by the fingerprint.
    entries: std::collections::HashMap<String, (u64, Value, jsonschema::JSONSchema)>,
}

/// Order-independent-enough fingerprint of a JSON value: `Value` implements no
/// `Hash`, and hashing the serialized text would allocate on every call, so the
/// tree is walked and fed to a SipHash directly. `serde_json::Map` is ordered,
/// so the same schema always yields the same fingerprint.
fn fingerprint(value: &Value) -> u64 {
    use std::hash::{Hash, Hasher};

    fn feed(value: &Value, hasher: &mut std::collections::hash_map::DefaultHasher) {
        match value {
            Value::Null => 0u8.hash(hasher),
            Value::Bool(flag) => {
                1u8.hash(hasher);
                flag.hash(hasher);
            }
            Value::Number(number) => {
                2u8.hash(hasher);
                number.to_string().hash(hasher);
            }
            Value::String(text) => {
                3u8.hash(hasher);
                text.hash(hasher);
            }
            Value::Array(items) => {
                4u8.hash(hasher);
                items.len().hash(hasher);
                for item in items {
                    feed(item, hasher);
                }
            }
            Value::Object(map) => {
                5u8.hash(hasher);
                map.len().hash(hasher);
                for (name, item) in map {
                    name.hash(hasher);
                    feed(item, hasher);
                }
            }
        }
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    feed(value, &mut hasher);
    hasher.finish()
}

impl SchemaCache {
    fn validate(
        &mut self,
        key: &str,
        schema: &Value,
        shared_defs: &Value,
        wire_defs: &Value,
        instance: &Value,
    ) -> Result<(), String> {
        // OP-D1 (2026-12-31): `compose` used to run on **every** call — 1,752
        // calls for 674 schemas, 13.76 s of an 18 s run — only to answer "is this
        // the same schema the entry was built from?". The guard now compares a
        // fingerprint of the input, and composing happens on a miss only.
        let started = std::time::Instant::now();
        let schema_fingerprint = fingerprint(schema);
        SCHEMA_CACHE_STATS.add(0, started.elapsed());
        if let Some((cached_fingerprint, _composed, compiled)) = self.entries.get(key) {
            if *cached_fingerprint != schema_fingerprint {
                return Err(format!(
                    "schema cache key collision: `{key}` was already compiled from a different schema"
                ));
            }
            let started = std::time::Instant::now();
            let outcome = validate_compiled(compiled, instance);
            SCHEMA_CACHE_STATS.add(3, started.elapsed());
            return outcome;
        }
        let started = std::time::Instant::now();
        let composed = compose(schema, shared_defs, wire_defs);
        SCHEMA_CACHE_STATS.add(4, started.elapsed());
        let started = std::time::Instant::now();
        let compiled = jsonschema::JSONSchema::compile(&composed)
            .map_err(|error| format!("schema: {error}"))?;
        SCHEMA_CACHE_STATS.add(1, started.elapsed());
        let started = std::time::Instant::now();
        let outcome = validate_compiled(&compiled, instance);
        SCHEMA_CACHE_STATS.add(2, started.elapsed());
        self.entries
            .insert(key.to_string(), (schema_fingerprint, composed, compiled));
        outcome
    }
}
/// One `#[test]` in the Rust sources with the window DOC-05 looks at.
struct TestWindow {
    file: String,
    /// 1-based line of the `#[test]` attribute.
    line: usize,
    /// The function name, when the attribute is followed by `fn …`.
    name: String,
    /// The 10 lines above the attribute plus the 3 below it.
    window: String,
}

/// Every `.rs` under `crates/` and `apps/`, in the same order the generator
/// uses (root order, then the posix path) so the two walks cannot disagree.
fn rust_sources(root: &Path) -> Vec<(String, Vec<String>)> {
    fn walk(dir: &Path, out: &mut Vec<(String, Vec<String>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            if path.is_dir() {
                if matches!(name.as_str(), "target" | ".git" | "node_modules") {
                    continue;
                }
                walk(&path, out);
            } else if name.ends_with(".rs") {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                // The walk may start at "." (the checker runs from the repo
                // root): drop the "./" so the paths match the ones the
                // generator writes into `contracts/api/test-index.json`.
                let rel = path.to_string_lossy().replace('\\', "/");
                let rel = rel.strip_prefix("./").unwrap_or(&rel).to_string();
                out.push((rel, text.split('\n').map(str::to_string).collect()));
            }
        }
    }

    let mut files = Vec::new();
    for source in ["crates", "apps"] {
        let mut found = Vec::new();
        walk(&root.join(source), &mut found);
        found.sort_by(|left, right| left.0.cmp(&right.0));
        files.extend(found);
    }
    files
}

/// Every `#[test]` window in the workspace (OP-D2).
fn test_windows(root: &Path) -> Vec<TestWindow> {
    let mut windows = Vec::new();
    for (file, lines) in rust_sources(root) {
        for (index, line) in lines.iter().enumerate() {
            if line.trim() != "#[test]" {
                continue;
            }
            let low = index.saturating_sub(TEST_WINDOW_BEFORE);
            let high = (index + 1 + TEST_WINDOW_AFTER).min(lines.len());
            let mut name = String::new();
            for line in lines
                .iter()
                .skip(index + 1)
                .take(4.min(lines.len().saturating_sub(index + 1)))
            {
                let stripped = line.trim();
                if let Some(rest) = stripped.strip_prefix("fn ") {
                    name = rest
                        .split('(')
                        .next()
                        .unwrap_or_default()
                        .split('<')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    break;
                }
            }
            windows.push(TestWindow {
                file: file.clone(),
                line: index + 1,
                name,
                window: lines[low..high].join("\n"),
            });
        }
    }
    windows
}

/// The registry's `tests:` ids, deduplicated and sorted (OP-D2).
fn registry_test_ids(operations: &[&Yaml]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for operation in operations {
        for id in get(operation, "tests").map(as_seq).unwrap_or_default() {
            ids.insert(id);
        }
    }
    ids
}

fn section_of(registry: &Yaml) -> Vec<String> {
    registry
        .get("operations")
        .and_then(Yaml::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(|item| get(item, "operation_id").and_then(as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn main() -> ExitCode {
    // OP-D1: set `UKMA_CONTRACT_TIMINGS=1` to print one line per section. The
    // measurement must not change what is checked: every `lap` only reads the
    // clock, so a run with the variable unset behaves exactly as before.
    let timings = std::env::var("UKMA_CONTRACT_TIMINGS").is_ok();
    let mut clock = std::time::Instant::now();
    let mut lap = |label: &str| {
        if timings {
            eprintln!("[timing] {label}: {:.2?}", clock.elapsed());
        }
        clock = std::time::Instant::now();
    };
    lap("registry-load");
    let mut report = Report::default();

    let registry = match load_yaml(REGISTRY) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("fatal: {error}");
            return ExitCode::FAILURE;
        }
    };
    let error_registry = load_yaml(ERROR_REGISTRY).unwrap_or(Yaml::Null);
    let scope_registry = load_yaml(SCOPE_REGISTRY).unwrap_or(Yaml::Null);
    let event_registry = load_yaml(EVENT_REGISTRY).unwrap_or(Yaml::Null);

    let closed_codes: BTreeSet<String> = error_registry
        .get("error_codes")
        .and_then(Yaml::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(|item| get(item, "code").and_then(as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let known_scopes: BTreeSet<String> = scope_registry
        .get("scopes")
        .and_then(Yaml::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(|item| get(item, "scope").and_then(as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let event_entries: Vec<&Yaml> = event_registry
        .get("events")
        .and_then(Yaml::as_sequence)
        .map(|seq| seq.iter().collect())
        .unwrap_or_default();
    let known_events: BTreeSet<String> = event_entries
        .iter()
        .filter_map(|item| get(item, "event_type").and_then(as_str).map(str::to_string))
        .collect();

    report.check("DOC-02", !closed_codes.is_empty(), || {
        format!("error registry missing or empty ({ERROR_REGISTRY})")
    });
    report.check("DOC-02", !known_scopes.is_empty(), || {
        format!("scope registry missing or empty ({SCOPE_REGISTRY})")
    });
    report.check("SCHEMA-02", !known_events.is_empty(), || {
        format!("event registry missing or empty ({EVENT_REGISTRY})")
    });

    let operations: Vec<&Yaml> = registry
        .get("operations")
        .and_then(Yaml::as_sequence)
        .map(|seq| seq.iter().collect())
        .unwrap_or_default();

    lap("DOC-01 / DOC-03");
    // ---------- DOC-01 / DOC-03: operation catalog ----------
    let expected_total: usize = expected_counts().values().sum();
    let expected_domain = expected_total - expected_counts()["system"];
    report.check("DOC-01", operations.len() == expected_total, || {
        format!(
            "expected {expected_total} operations ({expected_domain} domain + {} system), found {}",
            expected_counts()["system"],
            operations.len()
        )
    });

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for operation in &operations {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>")
            .to_string();
        if !seen.insert(id.clone()) {
            report.fail("DOC-03", format!("duplicate operation id: {id}"));
        }
        if let Some(domain) = get(operation, "domain").and_then(as_str) {
            *counts.entry(domain.to_string()).or_default() += 1;
        }
    }
    for (domain, expected) in expected_counts() {
        let actual = counts.get(domain).copied().unwrap_or(0);
        report.check("DOC-01", actual == expected, || {
            format!("{domain}: expected {expected} operations, found {actual}")
        });
    }
    // RM-E7 (b): the registry's own `counts:` block must agree with the
    // operations it lists. `expected_counts()` above is the plan's target, so
    // the block a reader finds in the YAML could drift from both without any
    // check noticing; this closes that direction with an explicit diff.
    let declared_counts: BTreeMap<String, usize> = registry
        .get("counts")
        .and_then(|counts| counts.as_mapping())
        .map(|mapping| {
            mapping
                .iter()
                .filter_map(|(key, value)| {
                    let domain = key.as_str()?.to_string();
                    let count = value.as_u64()? as usize;
                    Some((domain, count))
                })
                .collect()
        })
        .unwrap_or_default();
    report.check("DOC-01", !declared_counts.is_empty(), || {
        "operation-registry.yaml: the `counts:` block is missing or empty".to_string()
    });
    let mut declared_domains: BTreeSet<String> = declared_counts.keys().cloned().collect();
    declared_domains.extend(counts.keys().cloned());
    // `total` is the block's own sum, not a domain.
    declared_domains.remove("total");
    let declared_total = declared_counts.get("total").copied();
    report.check("DOC-01", declared_total == Some(operations.len()), || {
        format!(
            "registry `counts.total` says {declared_total:?}, the operation list has {}",
            operations.len()
        )
    });
    for domain in declared_domains {
        let declared = declared_counts.get(&domain).copied();
        let actual = counts.get(&domain).copied().unwrap_or(0);
        report.check("DOC-01", declared == Some(actual), || {
            format!(
                "{domain}: registry `counts:` says {declared:?}, the operation list has {actual}"
            )
        });
    }
    let ids = section_of(&registry);

    lap("§41.1");
    // ---------- §41.1: 15 fields, uri/tool derivation, idempotency coherence ----------
    for operation in &operations {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>");
        for field in REQUIRED_OPERATION_FIELDS {
            report.check("DOC-03", get(operation, field).is_some(), || {
                format!("{id}: missing required field `{field}` (§41.1)")
            });
        }
        let uri = get(operation, "operation_uri")
            .and_then(as_str)
            .unwrap_or("");
        let expected_uri = format!("ukma.{id}.v1");
        report.check("DOC-03", uri == expected_uri, || {
            format!("{id}: operation_uri `{uri}` != `{expected_uri}` (§31.2)")
        });
        if let Some(domain) = get(operation, "domain").and_then(as_str) {
            let tool = get(operation, "mcp_tool").and_then(as_str).unwrap_or("");
            let operation_name = id.split_once('.').map(|(_, rest)| rest).unwrap_or(id);
            let expected_tool = format!("ukma_{domain}_{operation_name}_v1");
            report.check("DOC-03", tool == expected_tool, || {
                format!("{id}: mcp_tool `{tool}` != `{expected_tool}` (§36.4)")
            });
        }
        let idempotency = get(operation, "idempotency").and_then(as_str).unwrap_or("");
        let state = get(operation, "state_machine")
            .and_then(as_str)
            .unwrap_or("");
        let read_only = state == "read_only";
        report.check("DOC-03", (idempotency == "required") == !read_only, || {
            format!(
                "{id}: idempotency `{idempotency}` inconsistent with state machine `{state}` (§31.4)"
            )
        });
    }

    lap("DOC-02");
    // ---------- DOC-02: closed error codes / scopes / events ----------
    for operation in &operations {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>");
        for code in get(operation, "error_codes")
            .map(as_seq)
            .unwrap_or_default()
        {
            report.check("DOC-02", closed_codes.contains(&code), || {
                format!("{id}: error code `{code}` is not in the closed ErrorCode set")
            });
        }
        for scope in get(operation, "required_scopes")
            .map(as_seq)
            .unwrap_or_default()
        {
            report.check("DOC-02", known_scopes.contains(&scope), || {
                format!("{id}: scope `{scope}` is not declared in the scope registry")
            });
        }
        for event in get(operation, "events").map(as_seq).unwrap_or_default() {
            report.check("SCHEMA-02", known_events.contains(&event), || {
                format!("{id}: event `{event}` is not registered (§40.6)")
            });
        }
    }

    lap("SCHEMA-02");
    // ---------- SCHEMA-02: event registry fields + payload schemas ----------
    for entry in &event_entries {
        let event_type = get(entry, "event_type")
            .and_then(as_str)
            .unwrap_or("<missing>");
        for field in REQUIRED_EVENT_FIELDS {
            report.check("SCHEMA-02", get(entry, field).is_some(), || {
                format!("{event_type}: missing registry field `{field}` (§40.6)")
            });
        }
        let path = get(entry, "payload_schema_path")
            .and_then(as_str)
            .unwrap_or("");
        if path.is_empty() {
            report.fail("SCHEMA-02", format!("{event_type}: no payload_schema_path"));
            continue;
        }
        match load_json(Path::new(path)) {
            Ok(schema) => {
                report.check("SCHEMA-02", schema.get("$schema").is_some(), || {
                    format!("{path}: missing $schema")
                });
                report.check(
                    "SCHEMA-02",
                    schema.get("additionalProperties") == Some(&Value::Bool(false)),
                    || format!("{path}: payload must set additionalProperties:false (§40.6)"),
                );
            }
            Err(error) => report.fail("SCHEMA-02", error),
        }
    }

    lap("SCHEMA-01");
    // ---------- SCHEMA-01: operation schemas ----------
    let shared_path = Path::new(SCHEMA_DIR).join("shared.schema.json");
    let shared = match load_json(&shared_path) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("fatal: {error}");
            return ExitCode::FAILURE;
        }
    };
    let shared_defs = shared.get("$defs").cloned().unwrap_or_else(|| json!({}));
    report.check(
        "SCHEMA-01",
        shared_defs.as_object().is_some_and(|o| !o.is_empty()),
        || "shared.schema.json has no $defs (all cross-schema $refs would dangle)".to_string(),
    );
    let wire_path = Path::new(SCHEMA_DIR).join("wire.schema.json");
    let wire = match load_json(&wire_path) {
        Ok(value) => value,
        Err(error) => {
            report.fail(
                "SCHEMA-03",
                format!("{error} (run `cargo run -p ukma-wire-schema`)"),
            );
            json!({})
        }
    };
    let wire_defs = wire.get("$defs").cloned().unwrap_or_else(|| json!({}));
    report.check(
        "SCHEMA-03",
        wire_defs.as_object().is_some_and(|defs| !defs.is_empty()),
        || "wire.schema.json has no $defs (payload types would dangle)".to_string(),
    );
    let wire_operations = wire
        .get("x-operations")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    lap("DOC-02 (reverse)");
    // ---------- DOC-02 (reverse): the closed `ErrorCode` enum must cover the
    // registry. Without this, an error registered later (and declared by an
    // operation) can never be expressed by a response that validates.
    let schema_codes: BTreeSet<String> = shared_defs
        .get("ErrorCode")
        .and_then(|def| def.get("enum"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    report.check("DOC-02", !schema_codes.is_empty(), || {
        "shared.schema.json: $defs.ErrorCode enum is missing".to_string()
    });
    for code in &closed_codes {
        report.check("DOC-02", schema_codes.contains(code), || {
            format!(
                "error code `{code}` is registered but absent from shared.schema.json#/$defs/ErrorCode"
            )
        });
    }
    for code in &schema_codes {
        report.check("DOC-02", closed_codes.contains(code), || {
            format!("shared.schema.json#/$defs/ErrorCode advertises unregistered code `{code}`")
        });
    }

    lap("SCHEMA-02");
    // ---------- SCHEMA-02: envelope coverage + payload identity + $ref resolution ----------
    let envelope_path = get(&event_registry, "envelope_schema")
        .and_then(as_str)
        .unwrap_or("contracts/events/event-envelope.schema.json")
        .to_string();
    match load_json(Path::new(&envelope_path)) {
        Ok(envelope) => {
            let envelope_types: BTreeSet<String> = envelope
                .pointer("/properties/event_type/enum")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            report.check("SCHEMA-02", !envelope_types.is_empty(), || {
                format!("{envelope_path}: event_type enum is missing")
            });
            for event_type in &known_events {
                report.check("SCHEMA-02", envelope_types.contains(event_type), || {
                    format!(
                        "{event_type}: registered but absent from the {envelope_path} event_type enum"
                    )
                });
            }
            for extra in &envelope_types {
                report.check("SCHEMA-02", known_events.contains(extra), || {
                    format!("{extra}: envelope advertises an event type that is not registered")
                });
            }
        }
        Err(error) => report.fail("SCHEMA-02", error),
    }
    for entry in &event_entries {
        let event_type = get(entry, "event_type")
            .and_then(as_str)
            .unwrap_or("<missing>");
        let schema_id = get(entry, "payload_schema_id")
            .and_then(as_str)
            .unwrap_or("");
        let path = get(entry, "payload_schema_path")
            .and_then(as_str)
            .unwrap_or("");
        if path.is_empty() {
            continue;
        }
        let Ok(schema) = load_json(Path::new(path)) else {
            continue;
        };
        report.check(
            "SCHEMA-02",
            schema.get("$id").and_then(Value::as_str) == Some(schema_id),
            || {
                format!(
                    "{event_type}: payload $id does not match the registry payload_schema_id `{schema_id}`"
                )
            },
        );
        let mut refs = Vec::new();
        collect_refs(&schema, &mut refs);
        for reference in refs {
            if reference.starts_with('#') {
                continue;
            }
            let file = reference.split('#').next().unwrap_or("");
            let target = Path::new(path)
                .parent()
                .map(|dir| dir.join(file))
                .unwrap_or_default();
            report.check("SCHEMA-02", target.exists(), || {
                format!(
                    "{event_type}: payload $ref `{reference}` resolves to a missing file ({})",
                    target.display()
                )
            });
        }
    }

    for operation in &operations {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>");
        for (kind, key) in [
            ("request", "request_schema"),
            ("response", "response_schema"),
        ] {
            let path = PathBuf::from(SCHEMA_DIR).join(format!("{id}.{kind}.schema.json"));
            let schema = match load_json(&path) {
                Ok(schema) => schema,
                Err(error) => {
                    report.fail("SCHEMA-01", format!("{id}: {error}"));
                    continue;
                }
            };
            report.check("SCHEMA-01", schema.get("$schema").is_some(), || {
                format!("{id}.{kind}: missing $schema")
            });
            report.check("SCHEMA-01", schema.get("type").is_some(), || {
                format!("{id}.{kind}: missing type")
            });
            report.check("SCHEMA-01", schema.get("required").is_some(), || {
                format!("{id}.{kind}: missing required")
            });
            report.check(
                "SCHEMA-01",
                schema.get("additionalProperties") == Some(&Value::Bool(false)),
                || format!("{id}.{kind}: root must set additionalProperties:false (§41.2)"),
            );
            if let Some(declared) = get(operation, key).and_then(as_str) {
                let actual = schema.get("$id").and_then(Value::as_str).unwrap_or("");
                report.check("SCHEMA-01", actual == declared, || {
                    format!("{id}.{kind}: $id `{actual}` != registry `{declared}`")
                });
            }
            let mut refs = Vec::new();
            collect_refs(&schema, &mut refs);
            let local_defs = schema.get("$defs").and_then(Value::as_object);
            for reference in refs {
                let resolvable = match reference.rsplit("#/$defs/").next() {
                    Some(name) if reference.contains("#/$defs/") => {
                        let in_wire = reference.starts_with("wire.schema.json#/$defs/")
                            || (!reference.starts_with("shared.schema.json#/$defs/")
                                && !reference.starts_with('#')
                                && wire_defs.get(name).is_some());
                        let in_shared = reference.starts_with("shared.schema.json#/$defs/")
                            || (!reference.starts_with("wire.schema.json#/$defs/")
                                && !reference.starts_with('#')
                                && shared_defs.get(name).is_some());
                        in_wire
                            || in_shared
                            || local_defs.is_some_and(|defs| defs.contains_key(name))
                    }
                    _ => false,
                };
                report.check("SCHEMA-01", resolvable, || {
                    format!("{id}.{kind}: unresolvable $ref `{reference}`")
                });
            }
            let pointer = if kind == "request" {
                "/properties/input"
            } else {
                "/properties/data"
            };
            let payload = schema.pointer(pointer);
            let typed = payload.is_some_and(|value| {
                value.get("$ref").is_some()
                    || (value.get("type").and_then(Value::as_str) == Some("object")
                        && value
                            .get("properties")
                            .and_then(Value::as_object)
                            .is_some_and(|props| !props.is_empty()))
            });
            report.check("SCHEMA-03", typed, || {
                format!("{id}.{kind}: payload is not a typed schema (closure, §R1)")
            });
            if !id.starts_with("system.") {
                let entry = wire_operations.get(id);
                report.check("SCHEMA-03", entry.is_some(), || {
                    format!("{id}: no generated wire types (run `cargo run -p ukma-wire-schema`)")
                });
                for role in ["request", "response"] {
                    let name = entry
                        .and_then(|entry| entry.get(role))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    report.check("SCHEMA-03", wire_defs.get(name).is_some(), || {
                        format!("{id}: {role} type `{name}` missing from wire.schema.json")
                    });
                }
            }
            if kind == "request" {
                let declared = get(operation, "operation_uri")
                    .and_then(as_str)
                    .unwrap_or("");
                let actual = schema
                    .pointer("/properties/operation/const")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                report.check("SCHEMA-01", actual == declared, || {
                    format!("{id}.request: operation const `{actual}` != `{declared}`")
                });
            } else {
                let clauses = schema
                    .get("allOf")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let has = |needle: &str| clauses.iter().any(|c| c.to_string().contains(needle));
                report.check("SCHEMA-01", has("\"ok\"") && has("\"data\""), || {
                    format!("{id}.response: missing `status=ok => data` clause (§41.2)")
                });
                report.check("SCHEMA-01", has("\"error\""), || {
                    format!("{id}.response: missing `status=error => error` clause (§41.2)")
                });
                report.check("SCHEMA-01", has("\"partial\""), || {
                    format!(
                        "{id}.response: missing `status=partial => partial_reasons` clause (§41.2)"
                    )
                });
            }
        }
    }

    lap("SCHEMA-01 (reverse)");
    // ---------- SCHEMA-01 (reverse): every schema file belongs to a registered
    // operation. The forward direction (operation → its two schema files) cannot
    // see an orphan file: a schema left behind by a renamed or removed operation
    // still ships, is still generated into the client SDKs, and is checked by
    // nothing.
    let registry_ids: BTreeSet<String> = ids.iter().cloned().collect();
    let mut schema_files = 0usize;
    let mut orphan_schemas: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(SCHEMA_DIR) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?")
                .to_string();
            if name == "shared.schema.json" || name == "wire.schema.json" {
                continue;
            }
            schema_files += 1;
            let stem = name
                .strip_suffix(".request.schema.json")
                .or_else(|| name.strip_suffix(".response.schema.json"));
            match stem {
                Some(operation) if registry_ids.contains(operation) => {}
                Some(operation) => orphan_schemas.push(format!(
                    "{name}: operation `{operation}` is not in the registry"
                )),
                None => orphan_schemas.push(format!(
                    "{name}: not named `<operation>.<request|response>.schema.json`"
                )),
            }
        }
    }
    report.check("SCHEMA-01", schema_files > 0, || {
        format!("no operation schemas found under `{SCHEMA_DIR}`")
    });
    report.check("SCHEMA-01", orphan_schemas.is_empty(), || {
        format!("schema files with no registered operation: {orphan_schemas:?}")
    });

    lap("SCHEMA-03 (reverse)");
    // ---------- SCHEMA-03 (reverse): the generated wire payload table cannot
    // name an operation the registry does not have.
    let mut wire_only: Vec<String> = wire_operations
        .keys()
        .filter(|id| !registry_ids.contains(id.as_str()))
        .cloned()
        .collect();
    wire_only.sort();
    report.check("SCHEMA-03", wire_only.is_empty(), || {
        format!("wire.schema.json `x-operations` names unregistered operations: {wire_only:?}")
    });

    lap("§41.3");
    // ---------- §41.3: fixtures behave as declared ----------
    // RM-F1: one compiled schema per schema id, reused by every fixture of that
    // operation.
    let mut schemas = SchemaCache::default();
    for operation in &operations {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>");
        let base = PathBuf::from(FIXTURE_DIR).join(id);
        let request_schema =
            load_json(&PathBuf::from(SCHEMA_DIR).join(format!("{id}.request.schema.json"))).ok();
        let response_schema =
            load_json(&PathBuf::from(SCHEMA_DIR).join(format!("{id}.response.schema.json"))).ok();

        let valid_request = base.join("valid").join(format!("{id}.request.json"));
        let valid_response = base.join("valid").join(format!("{id}.response.json"));
        match (request_schema.as_ref(), load_json(&valid_request)) {
            (Some(schema), Ok(instance)) => {
                let outcome = schemas.validate(
                    &format!("{id}.request"),
                    schema,
                    &shared_defs,
                    &wire_defs,
                    &instance,
                );
                report.check("FIXTURES", outcome.is_ok(), || {
                    format!(
                        "{id}: valid request fixture rejected: {}",
                        outcome.unwrap_err()
                    )
                });
            }
            _ => report.fail("FIXTURES", format!("{id}: missing valid request fixture")),
        }
        match (response_schema.as_ref(), load_json(&valid_response)) {
            (Some(schema), Ok(instance)) => {
                let outcome = schemas.validate(
                    &format!("{id}.response"),
                    schema,
                    &shared_defs,
                    &wire_defs,
                    &instance,
                );
                report.check("FIXTURES", outcome.is_ok(), || {
                    format!(
                        "{id}: valid response fixture rejected: {}",
                        outcome.unwrap_err()
                    )
                });
            }
            _ => report.fail("FIXTURES", format!("{id}: missing valid response fixture")),
        }

        // Extra valid shapes: `{id}.response.<variant>.json` covers an optional
        // combination (for example a planned search response) that the primary
        // fixture cannot express. A variant is validated against the same
        // schema as its base, so it can only ever add coverage.
        if let Ok(entries) = std::fs::read_dir(base.join("valid")) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !name.starts_with(&format!("{id}.")) {
                    continue;
                }
                let is_request = name.contains(".request.");
                let is_response = name.contains(".response.");
                let is_primary =
                    name == format!("{id}.request.json") || name == format!("{id}.response.json");
                if is_primary || (!is_request && !is_response) {
                    continue;
                }
                let schema = if is_request {
                    request_schema.as_ref()
                } else {
                    response_schema.as_ref()
                };
                let Some(schema) = schema else { continue };
                match load_json(&path) {
                    Ok(instance) => {
                        let key = if is_request {
                            format!("{id}.request")
                        } else {
                            format!("{id}.response")
                        };
                        let outcome =
                            schemas.validate(&key, schema, &shared_defs, &wire_defs, &instance);
                        report.check("FIXTURES", outcome.is_ok(), || {
                            format!("{name}: valid fixture rejected: {}", outcome.unwrap_err())
                        });
                    }
                    Err(error) => report.fail("FIXTURES", format!("{name}: {error}")),
                }
            }
        }

        let invalid_dir = base.join("invalid");
        let mut invalid_count = 0;
        if let Ok(entries) = std::fs::read_dir(&invalid_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                invalid_count += 1;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("?")
                    .to_string();
                let schema = if name.contains(".response.") {
                    response_schema.as_ref()
                } else {
                    request_schema.as_ref()
                };
                let Some(schema) = schema else { continue };
                match load_json(&path) {
                    Ok(instance) => {
                        let key = if name.contains(".response.") {
                            format!("{id}.response")
                        } else {
                            format!("{id}.request")
                        };
                        report.check(
                            "FIXTURES",
                            schemas
                                .validate(&key, schema, &shared_defs, &wire_defs, &instance)
                                .is_err(),
                            || format!("{id}: invalid fixture `{name}` was accepted by the schema"),
                        );
                    }
                    Err(error) => report.fail("FIXTURES", error),
                }
            }
        }
        report.check("FIXTURES", invalid_count >= 2, || {
            format!("{id}: need >=2 negative fixtures, found {invalid_count} (§41.3)")
        });
    }

    lap("PROP-10");
    // ---------- PROP-10: drift against generated Rust bindings ----------
    let generated = &ukma_contracts::generated::OPERATIONS;
    report.check("DRIFT", generated.len() == operations.len(), || {
        format!(
            "generated Rust has {} operations, registry has {}",
            generated.len(),
            operations.len()
        )
    });
    for (index, operation) in operations.iter().enumerate() {
        let id = get(operation, "operation_id")
            .and_then(as_str)
            .unwrap_or("<missing>");
        let Some(spec) = generated.get(index) else {
            continue;
        };
        report.check("DRIFT", spec.operation_id == id, || {
            format!(
                "index {index}: generated `{}` != registry `{id}`",
                spec.operation_id
            )
        });
        let scopes = get(operation, "required_scopes")
            .map(as_seq)
            .unwrap_or_default();
        report.check(
            "DRIFT",
            spec.required_scopes == scopes.iter().map(String::as_str).collect::<Vec<_>>(),
            || format!("{id}: required_scopes drift"),
        );
        let tests = get(operation, "tests").map(as_seq).unwrap_or_default();
        report.check(
            "DRIFT",
            spec.tests == tests.iter().map(String::as_str).collect::<Vec<_>>(),
            || format!("{id}: tests drift"),
        );
        let events = get(operation, "events").map(as_seq).unwrap_or_default();
        report.check(
            "DRIFT",
            spec.events == events.iter().map(String::as_str).collect::<Vec<_>>(),
            || format!("{id}: events drift"),
        );
        let errors = get(operation, "error_codes")
            .map(as_seq)
            .unwrap_or_default();
        report.check(
            "DRIFT",
            spec.error_codes == errors.iter().map(String::as_str).collect::<Vec<_>>(),
            || format!("{id}: error_codes drift"),
        );
        let idempotency = get(operation, "idempotency").and_then(as_str).unwrap_or("");
        report.check(
            "DRIFT",
            (spec.idempotency == ukma_contracts::generated::Idempotency::Required)
                == (idempotency == "required"),
            || format!("{id}: idempotency drift"),
        );
    }

    lap("PROP-10");
    // ---------- PROP-10: drift against the MCP manifest ----------
    match load_json(Path::new(MCP_MANIFEST)) {
        Ok(manifest) => {
            let tools = manifest
                .get("tools")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            report.check("DRIFT", tools.len() == operations.len(), || {
                format!(
                    "MCP manifest has {} tools, registry has {} operations",
                    tools.len(),
                    operations.len()
                )
            });
            let manifest_ids: BTreeSet<String> = tools
                .iter()
                .filter_map(|tool| tool.get("operation_id").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            let registry_ids: BTreeSet<String> = ids.iter().cloned().collect();
            report.check("DRIFT", manifest_ids == registry_ids, || {
                let missing: Vec<_> = registry_ids.difference(&manifest_ids).cloned().collect();
                let extra: Vec<_> = manifest_ids.difference(&registry_ids).cloned().collect();
                format!("MCP manifest drift — missing: {missing:?}, extra: {extra:?}")
            });
            for tool in &tools {
                let path = tool
                    .get("input_schema")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let operation_id = tool
                    .get("operation_id")
                    .and_then(Value::as_str)
                    .unwrap_or("<missing>");
                report.check(
                    "DRIFT",
                    !path.is_empty() && Path::new(path).exists(),
                    || format!("MCP tool input schema missing: `{path}`"),
                );
                // The MCP tool schema is the composed request schema, so a stale
                // copy cannot advertise an untyped payload.
                let canonical =
                    PathBuf::from(SCHEMA_DIR).join(format!("{operation_id}.request.schema.json"));
                if let (Ok(tool_schema), Ok(request_schema)) =
                    (load_json(Path::new(path)), load_json(&canonical))
                {
                    let expected = compose(&request_schema, &shared_defs, &wire_defs);
                    report.check("SCHEMA-03", tool_schema == expected, || {
                        format!(
                            "{operation_id}: `{path}` drifted from the canonical request schema"
                        )
                    });
                } else {
                    report.fail(
                        "SCHEMA-03",
                        format!(
                            "{operation_id}: cannot compare `{path}` with `{}`",
                            canonical.display()
                        ),
                    );
                }
            }
        }
        Err(error) => report.fail("DRIFT", error),
    }

    lap("SCHEMA-03");
    // ---------- SCHEMA-03: no unresolved payload placeholders anywhere ----------
    for directory in [SCHEMA_DIR, "contracts/mcp/tools"] {
        let mut scanned = 0;
        let mut unresolved: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(directory) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                    continue;
                }
                scanned += 1;
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                for marker in ["UNRESOLVED TYPE", "NOT CLOSED", "PROVISIONAL"] {
                    if text.contains(marker) {
                        unresolved.push(format!("{}: {marker}", path.display()));
                    }
                }
            }
        }
        report.check("SCHEMA-03", scanned > 0, || {
            format!("no JSON schemas found under `{directory}`")
        });
        report.check("SCHEMA-03", unresolved.is_empty(), || {
            format!("unresolved payload placeholders remain: {unresolved:?}")
        });
    }

    lap("DOC-04");
    // ---------- DOC-04: orthogonal execution/commit/projection (§40.4) ----------
    // A submit operation returns a JobHandle; the orthogonal phases must be
    // observable through a registered polling operation returning
    // `OperationOutcome` (ADR-037).
    let phase_markers = ["execution", "commit", "projection"];
    let outcome_spec = shared_defs.get("OperationOutcome");
    let outcome_exposes_phases = outcome_spec.is_some_and(|spec| {
        let text = spec.to_string();
        phase_markers.iter().all(|marker| text.contains(marker))
    });
    report.check("DOC-04", outcome_exposes_phases, || {
        "shared OperationOutcome must expose execution/commit/projection (§40.4)".to_string()
    });
    let poll_ops: Vec<&str> = operations
        .iter()
        .filter(|operation| {
            get(operation, "operation_id").and_then(as_str) == Some("system.get_job")
        })
        .filter_map(|operation| get(operation, "operation_id").and_then(as_str))
        .collect();
    report.check("DOC-04", !poll_ops.is_empty(), || {
        "no job polling operation registered (system.get_job) — phases unobservable (§40.4)"
            .to_string()
    });
    let submit_ops = operations
        .iter()
        .filter(|operation| get(operation, "state_machine").and_then(as_str) == Some("job_submit"))
        .count();
    report.check("DOC-04", submit_ops > 0, || {
        "no job_submit operations found — registry inconsistent".to_string()
    });

    lap("output ----------");
    // ---------- DOC-05: `tests:` ids bind to `#[test]` functions (OP-D2) ----------
    // The registry names the test ids that cover each operation. "Mentioned
    // somewhere in the sources" is not a binding, so this section measures the
    // ids that sit in the 10-line window above a `#[test]` (or its name/doc),
    // compares that measurement with the committed `contracts/api/test-index.json`
    // and names every id that is still unbound. The count may only grow
    // (`TEST_BINDING_FLOOR`); the unbound list is printed, never silently passed.
    {
        let test_ids = registry_test_ids(&operations);
        let windows = test_windows(Path::new("."));
        let mut bound: BTreeMap<String, (String, usize, String)> = BTreeMap::new();
        let mut unbound: Vec<String> = Vec::new();
        for id in &test_ids {
            match windows
                .iter()
                .find(|window| window.window.contains(id.as_str()))
            {
                Some(hit) => {
                    bound.insert(id.clone(), (hit.file.clone(), hit.line, hit.name.clone()));
                }
                None => unbound.push(id.clone()),
            }
        }
        report.check("DOC-05", !test_ids.is_empty(), || {
            "the registry declares no `tests:` ids".to_string()
        });
        report.check("DOC-05", bound.len() >= TEST_BINDING_FLOOR, || {
            format!(
                "only {} of {} registry test ids bind to a #[test] window (floor {}); unbound: {}",
                bound.len(),
                test_ids.len(),
                TEST_BINDING_FLOOR,
                unbound.join(", ")
            )
        });
        let unbound_note = if unbound.is_empty() {
            String::new()
        } else if unbound.len() <= 12 {
            format!(" ({})", unbound.join(", "))
        } else {
            format!(
                " ({} … and {} more; the full list is in {TEST_INDEX})",
                unbound[..12].join(", "),
                unbound.len() - 12
            )
        };
        println!(
            "DOC-05 test ids: {} total, {} bound to a #[test] window, {} unbound{}",
            test_ids.len(),
            bound.len(),
            unbound.len(),
            unbound_note
        );
        match std::fs::read_to_string(TEST_INDEX)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        {
            None => report.fail(
                "DOC-05",
                format!(
                    "{TEST_INDEX} is missing or unreadable; run `python scripts/gen_contracts.py`"
                ),
            ),
            Some(index) => {
                let mut documented: BTreeMap<String, (String, u64, String)> = BTreeMap::new();
                for entry in index
                    .get("entries")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    documented.insert(
                        entry
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        (
                            entry
                                .get("file")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            entry
                                .get("line")
                                .and_then(Value::as_u64)
                                .unwrap_or_default(),
                            entry
                                .get("test")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                        ),
                    );
                }
                let mut drift = Vec::new();
                for (id, (file, line, name)) in &bound {
                    match documented.get(id) {
                        Some((cached_file, cached_line, cached_name))
                            if cached_file == file
                                && *cached_line == *line as u64
                                && cached_name == name => {}
                        Some(other) => drift.push(format!(
                            "{id}: live {file}:{line} ({name}) vs indexed {}:{} ({})",
                            other.0, other.1, other.2
                        )),
                        None => drift.push(format!(
                            "{id}: bound at {file}:{line} but absent from the index"
                        )),
                    }
                }
                for id in documented.keys() {
                    if !bound.contains_key(id) {
                        drift.push(format!("{id}: in the index but no longer bound"));
                    }
                }
                report.check("DOC-05", drift.is_empty(), || {
                    format!(
                        "{TEST_INDEX} is stale — run `python scripts/gen_contracts.py`; {} difference(s): {}",
                        drift.len(),
                        drift.iter().take(5).cloned().collect::<Vec<_>>().join("; ")
                    )
                });
                let documented_ids = index.get("test_ids").and_then(Value::as_u64);
                report.check(
                    "DOC-05",
                    documented_ids == Some(test_ids.len() as u64),
                    || {
                        format!(
                            "the index declares {} test ids, the registry has {}",
                            documented_ids.unwrap_or_default(),
                            test_ids.len()
                        )
                    },
                );
                let documented_unbound: BTreeSet<String> = index
                    .get("unbound")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect();
                let live_unbound: BTreeSet<String> = unbound.iter().cloned().collect();
                report.check("DOC-05", documented_unbound == live_unbound, || {
                    format!(
                        "the index's unbound list differs from the live scan ({} vs {})",
                        documented_unbound.len(),
                        live_unbound.len()
                    )
                });
            }
        }
    }

    if timings {
        SCHEMA_CACHE_STATS.print();
    }
    // ---------- output ----------
    println!("UKMA v1.2.3 contract-closure check");
    println!("{}", "-".repeat(60));
    for (section, ok, bad) in &report.sections {
        let status = if *bad == 0 { "PASS" } else { "FAIL" };
        println!("{section:<12} {status}  ok={ok:<5} failed={bad}");
    }
    println!("{}", "-".repeat(60));
    println!("checks passed: {}", report.passed);
    println!("checks failed: {}", report.failures.len());
    if !report.failures.is_empty() {
        let mut shown = String::new();
        for failure in report.failures.iter().take(100) {
            let _ = writeln!(shown, "  - {failure}");
        }
        if report.failures.len() > 100 {
            let _ = writeln!(shown, "  ... and {} more", report.failures.len() - 100);
        }
        println!("\nfailures:\n{shown}");
        return ExitCode::FAILURE;
    }
    println!("\nAll contract-closure checks passed.");
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schemas() -> (Value, Value) {
        let shared = json!({
            "Ok": {"type": "string"}
        });
        // `Count` lives in the wire set so the intra-set ref is namespaced the
        // same way the real `wire.schema.json` refs are.
        let wire = json!({
            "Count": {"type": "integer"},
            "Payload": {"type": "object", "properties": {"n": {"$ref": "#/$defs/Count"}}, "required": ["n"]},
            "Other": {"type": "object", "properties": {"m": {"type": "string"}}, "required": ["m"]}
        });
        (shared, wire)
    }

    /// A document schema whose `payload` property references one definition of
    /// the wire set, written the way the real per-operation schemas write it:
    /// `compose` rewrites `wire.schema.json#/$defs/<name>` into the namespaced
    /// pointer `#/$defs/wire.<name>`.
    fn object_schema(name: &str) -> Value {
        json!({
            "type": "object",
            "properties": {"payload": {"$ref": format!("wire.schema.json#/$defs/{name}")}},
            "required": ["payload"]
        })
    }

    /// Positive: a second validation under the same key reuses the compiled
    /// schema and answers the same question — a valid instance passes, an
    /// invalid one is rejected with the compile's messages.
    #[test]
    fn a_cached_schema_answers_like_a_fresh_compile() {
        let (shared, wire) = schemas();
        let schema = object_schema("Payload");
        let mut cache = SchemaCache::default();
        let good = json!({"payload": {"n": 3}});
        let bad = json!({"payload": {"n": "three"}});

        assert!(cache
            .validate("t.request", &schema, &shared, &wire, &good)
            .is_ok());
        // Second call: cache hit.
        assert!(cache
            .validate("t.request", &schema, &shared, &wire, &good)
            .is_ok());
        let error = cache
            .validate("t.request", &schema, &shared, &wire, &bad)
            .expect_err("the cached schema must still reject a bad instance");
        assert!(
            !error.is_empty(),
            "the cached compile must report its validation messages"
        );
        assert_eq!(cache.entries.len(), 1, "one schema id, one compiled schema");
    }

    /// Negative: the cache is keyed by schema id, so a *different* schema under
    /// the same key is refused by name instead of validating against the first
    /// schema's compile.
    #[test]
    fn a_reused_key_with_another_schema_is_refused() {
        let (shared, wire) = schemas();
        let mut cache = SchemaCache::default();
        // `{"payload": {"m": "x"}}` validates against `Other`, and fails against `Payload`.
        let instance = json!({"payload": {"m": "x"}});
        assert!(cache
            .validate(
                "t.request",
                &object_schema("Other"),
                &shared,
                &wire,
                &instance
            )
            .is_ok());

        let error = cache
            .validate(
                "t.request",
                &object_schema("Payload"),
                &shared,
                &wire,
                &instance,
            )
            .expect_err("a colliding cache key must fail the check");
        assert!(
            error.contains("schema cache key collision"),
            "expected a named collision, got: {error}"
        );
        assert_eq!(
            cache.entries.len(),
            1,
            "the refused schema must not be cached under the taken key"
        );
    }

    /// OP-D1: the cache-key guard now compares a fingerprint of the input schema
    /// instead of recomposing the document on every call (the recomposition cost
    /// 13.76 s of an 18 s run). These are the properties the guard rests on:
    /// deterministic, discriminating, and blind to key order.
    #[test]
    fn the_cache_guard_fingerprint_is_deterministic_and_discriminating() {
        let (shared, wire) = schemas();
        let schema = object_schema("Payload");
        assert_eq!(
            fingerprint(&schema),
            fingerprint(&schema.clone()),
            "the same schema must always fingerprint the same"
        );
        assert_ne!(
            fingerprint(&schema),
            fingerprint(&object_schema("Other")),
            "two different schemas must not share a fingerprint"
        );
        // Same tree, different key order: the guard must not fire on formatting.
        let reordered = json!({
            "required": ["payload"],
            "properties": {"payload": {"$ref": "wire.schema.json#/$defs/Payload"}},
            "type": "object"
        });
        assert_eq!(
            fingerprint(&schema),
            fingerprint(&reordered),
            "key order must not change the fingerprint"
        );
        // And the collision still fires through the fingerprint path.
        let mut cache = SchemaCache::default();
        let instance = json!({"payload": {"m": "x"}});
        assert!(cache
            .validate("k", &object_schema("Other"), &shared, &wire, &instance)
            .is_ok());
        let error = cache
            .validate("k", &schema, &shared, &wire, &instance)
            .expect_err("a different schema under the same key is still refused");
        assert!(error.contains("schema cache key collision"), "got: {error}");
    }

    /// The repository root, derived from this crate's manifest — the DOC-05
    /// scan reads the real sources, and `cargo test` runs with the *crate*
    /// directory as its working directory.
    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .to_path_buf()
    }

    /// OP-D2 positive: the scan finds the `#[test]` windows and binds at least
    /// `TEST_BINDING_FLOOR` of the registry's ids — a known one (`CAPI-01`)
    /// binds to a named test.
    #[test]
    fn doc05_binds_the_registry_test_ids_to_test_windows() {
        let root = repo_root();
        let registry = load_yaml(&root.join(REGISTRY).to_string_lossy()).expect("registry");
        let operations: Vec<&Yaml> = registry
            .get("operations")
            .and_then(Yaml::as_sequence)
            .map(|seq| seq.iter().collect())
            .unwrap_or_default();
        let ids = registry_test_ids(&operations);
        assert!(
            ids.len() > TEST_BINDING_FLOOR,
            "the registry names {} test ids, the floor is {TEST_BINDING_FLOOR}",
            ids.len()
        );
        let windows = test_windows(&root);
        let bound: Vec<&String> = ids
            .iter()
            .filter(|id| {
                windows
                    .iter()
                    .any(|window| window.window.contains(id.as_str()))
            })
            .collect();
        assert!(
            bound.len() >= TEST_BINDING_FLOOR,
            "only {} of {} ids bind to a #[test] window (floor {TEST_BINDING_FLOOR})",
            bound.len(),
            ids.len()
        );
        let capi01 = windows
            .iter()
            .find(|window| window.window.contains("CAPI-01"))
            .expect("CAPI-01 binds to a #[test] window");
        assert!(
            !capi01.name.is_empty(),
            "the binding names the test it points at"
        );
        assert!(capi01.line > 0, "the binding carries the attribute's line");
    }

    /// OP-D2 negative: an id that no `#[test]` window mentions is *unbound* —
    /// the check reports it by name rather than counting it as covered.
    #[test]
    fn doc05_names_an_id_that_no_test_window_covers() {
        let root = repo_root();
        let windows = test_windows(&root);
        let fake = "ZZ-NO-SUCH-TEST-ID-99";
        assert!(
            !windows.iter().any(|window| window.window.contains(fake)),
            "the fixture id must not exist in the sources"
        );
        // The rule the check implements: a window that does not contain the id
        // cannot bind it, so the id lands on the unbound list (and the floor
        // assertion is what would fail if the list grew).
        let mut synthetic = BTreeSet::new();
        synthetic.insert(fake.to_string());
        let unbound: Vec<&String> = synthetic
            .iter()
            .filter(|id| {
                !windows
                    .iter()
                    .any(|window| window.window.contains(id.as_str()))
            })
            .collect();
        assert_eq!(unbound.len(), 1, "the uncovered id is named, not dropped");
    }

    /// Failure path: a schema that cannot compile is an error, and nothing is
    /// cached for it (a later, valid schema under the same key is accepted).
    #[test]
    fn an_uncompilable_schema_is_not_cached() {
        let (shared, wire) = schemas();
        let mut cache = SchemaCache::default();
        let broken = json!({"type": "object", "properties": {"a": {"type": 7}}});
        let error = cache
            .validate("t.request", &broken, &shared, &wire, &json!({}))
            .expect_err("a schema with an invalid `type` must not compile");
        assert!(error.starts_with("schema: "), "got: {error}");
        assert!(cache.entries.is_empty(), "a failed compile is not cached");

        let good = object_schema("Other");
        assert!(cache
            .validate(
                "t.request",
                &good,
                &shared,
                &wire,
                &json!({"payload": {"m": "x"}})
            )
            .is_ok());
    }
}
