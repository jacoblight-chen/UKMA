//! The whole-file unified-configuration surface over the gateway (SYS-53/54,
//! spec §11, ADR-105).
//!
//! Every test dispatches through the real gateway with the real handler set;
//! the config file paths are pointed at a temp directory via `UKMA_CONFIG` /
//! `UKMA_USER_CONFIG`, so no test touches the developer's real `~/.ukma`.
//! The suite pins the five dimensions:
//! - **positive**: `config_get` returns every section plus the load report;
//!   `config_set` field-level-merges a subset of sections and a read agrees
//!   with the write;
//! - **negative**: a no-section write is `INVALID_ARGUMENT`; a plaintext
//!   credential field and an unknown section are `INVALID_SCHEMA` (the file's
//!   own `deny_unknown_fields` rule, enforced at the gate);
//! - **authorization**: deny-by-default; a read-only principal cannot write;
//! - **version**: a request bound to another API major is refused;
//! - **failure**: a replay returns the recorded result; an unwritable path
//!   surfaces `INTERNAL`; a malformed layer degrades to the default with a
//!   report warning (never an error).
//!
//! The credential mask is pinned throughout: a secret set in the process
//! environment is reported as `*_set` + the fixed mask `***`, and never
//! echoed anywhere in the wire response.

use std::sync::Mutex;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{default_gateway, Gateway};

const PRINCIPAL: &str = "principal";

/// The env-var guard: the tests share one process, and the config paths and
/// the per-field / credential environment variables are process-global.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// A sanitized temp directory name (test *thread* names contain `:`, which
/// is illegal in a Windows path ??never derive a directory from them raw).
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ukma-config-ops-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// Point the unified configuration (ADR-105) at the test directory: the
/// project layer at `<dir>/ukma.json`, the user layer at
/// `<dir>/user-ukma.json`, and every per-field / credential environment
/// variable removed so the files are the only source (a test that wants a
/// credential "set" exports the named variable explicitly). The tests share
/// one process; call under `ENV_LOCK`.
fn point_at(dir: &std::path::Path) {
    std::env::set_var("UKMA_CONFIG", dir.join("ukma.json"));
    std::env::set_var("UKMA_USER_CONFIG", dir.join("user-ukma.json"));
    for var in [
        // per-field overrides
        "UKMA_PROFILE",
        "UKMA_DB_PATH",
        "UKMA_TENANT_ID",
        "UKMA_PROJECT_ID",
        "UKMA_PG_URL",
        "UKMA_QDRANT_URL",
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
        "UKMA_LLM_VIA_GATEWAY",
        "UKMA_GATEWAY_PORT",
        "UKMA_VLM_BASE_URL",
        "UKMA_VLM_MODEL",
        "UKMA_EMBED_BASE_URL",
        "UKMA_EMBED_MODEL",
        "UKMA_EMBED_DIMENSION",
        "UKMA_ONNX_MODEL_PATH",
        "UKMA_ONNX_TOKENIZER_PATH",
        "UKMA_ONNX_MODELS_DIR",
        "UKMA_RERANKER_MODEL_DIR",
        "UKMA_RERANKER_MODEL",
        "UKMA_DB_TENANT_ID",
        "UKMA_DB_PROJECT_ID",
        "UKMA_HOOK_SCOPES",
        "UKMA_AGENT_ID",
        "UKMA_SESSION_ID",
        "UKMA_DAEMON_POLL_SECS",
        "UKMA_DAEMON_IDLE_SECS",
        "UKMA_COMPILE_MODEL",
        "UKMA_TESSERACT_BIN",
        "UKMA_MEDIA_BASE_URL",
        "UKMA_MEDIA_MODEL",
        "UKMA_ENCRYPTION_KEY_ID",
        "UKMA_ENCRYPTION_REQUIRED",
        // the named credential variables (the `*_env` targets)
        "UKMA_LLM_API_KEY",
        "UKMA_GATEWAY_KEY",
        "UKMA_VLM_API_KEY",
        "UKMA_EMBED_API_KEY",
        "UKMA_MEDIA_API_KEY",
        "UKMA_ROOT_API_KEY",
        "UKMA_ENCRYPTION_KEY",
        // the deprecated per-file path overrides
        "UKMA_LLM_CONFIG",
        "UKMA_DB_CONFIG",
    ] {
        std::env::remove_var(var);
    }
}

fn grant(gateway: Gateway, scopes: &[&str]) -> Gateway {
    let resolver = StaticScopes::new().grant(PRINCIPAL, scopes);
    gateway.with_scope_resolver(std::sync::Arc::new(resolver))
}

fn envelope_with_api(operation: &str, api_version: &str, input: Value) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: api_version.into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: format!("req-{operation}"),
            trace_id: "trace-config-ops".into(),
            scope: ScopeRef {
                tenant_id: "tenant-dev".into(),
                project_id: "project-dev".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: PRINCIPAL.into(),
            scopes: vec!["system:read".into(), "system:manage".into()],
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(format!("idem-{operation}")),
            expected_etag: None,
            delegation_token: None,
        },
        input,
    }
}

fn envelope(operation: &str, input: Value) -> RequestEnvelope<Value> {
    envelope_with_api(operation, "1.2.3", input)
}

fn call(gateway: &Gateway, operation: &str, input: Value) -> Value {
    let response = gateway.dispatch(envelope(operation, input));
    serde_json::to_value(response).expect("response serialises")
}

fn data_of(gateway: &Gateway, operation: &str, input: Value) -> Value {
    let response = call(gateway, operation, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn code_of(gateway: &Gateway, operation: &str, input: Value) -> String {
    let response = call(gateway, operation, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"]["code"]
        .as_str()
        .expect("an error carries a code")
        .to_string()
}

// ---------------------------------------------------------------------------
// system.config_get (SYS-53) ??the resolved whole-file view
// ---------------------------------------------------------------------------

#[test]
fn the_config_get_returns_every_section_and_the_load_report() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("get-shape");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read"]);
    let data = data_of(&gateway, "system.config_get", json!({}));
    // Every section is present (the resolved view, never a partial file).
    for section in [
        "path",
        "user_path",
        "report",
        "profile",
        "encryption",
        "llm",
        "vlm",
        "embedding",
        "rerank",
        "db",
        "gateway",
        "hooks",
        "daemon",
        "extraction",
        "media",
        "security",
    ] {
        assert!(
            data.get(section).is_some(),
            "the {section} section is present in the resolved view"
        );
    }
    // The load report names both layers (absent here) and carries no warnings.
    assert_eq!(data["report"]["project"]["loaded"], false);
    assert_eq!(
        data["report"]["warnings"].as_array().expect("array").len(),
        0
    );
    // Credentials read as unset (nothing named, nothing in the environment).
    assert_eq!(data["llm"]["api_key_set"], false);
    assert_eq!(data["llm"]["api_key_masked"], Value::Null);
    assert_eq!(data["security"]["root_api_key_set"], false);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_get_masks_every_credential_and_never_echoes_a_secret() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("get-mask");
    point_at(&dir);
    // The file names the environment variables; the values live in the
    // process environment, never in the file.
    let path = dir.join("user-ukma.json");
    std::fs::write(
        &path,
        r#"{"llm":{"base_url":"https://api.example.com/v1","api_key_env":"UKMA_LLM_API_KEY","model":"m-1"},"security":{"root_api_key_env":"UKMA_ROOT_API_KEY"},"gateway":{"key_env":"UKMA_GATEWAY_KEY"}}"#,
    )
    .expect("write file");
    std::env::set_var("UKMA_LLM_API_KEY", "sk-secret-llm");
    std::env::set_var("UKMA_ROOT_API_KEY", "sk-secret-root");
    std::env::set_var("UKMA_GATEWAY_KEY", "sk-secret-gateway");
    let gateway = grant(default_gateway(), &["system:read"]);
    let response = call(&gateway, "system.config_get", json!({}));
    let data = response["data"].clone();
    assert_eq!(data["llm"]["api_key_set"], true);
    assert_eq!(data["llm"]["api_key_masked"], "***");
    assert_eq!(data["security"]["root_api_key_set"], true);
    assert_eq!(data["gateway"]["key_set"], true);
    // None of the secrets may appear anywhere in the wire response.
    let rendered = serde_json::to_string(&response).expect("renders");
    for secret in ["sk-secret-llm", "sk-secret-root", "sk-secret-gateway"] {
        assert!(
            !rendered.contains(secret),
            "the credential `{secret}` leaked into the response: {rendered}"
        );
    }
    std::env::remove_var("UKMA_LLM_API_KEY");
    std::env::remove_var("UKMA_ROOT_API_KEY");
    std::env::remove_var("UKMA_GATEWAY_KEY");
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// system.config_set (SYS-54) ??field-level merge into the project layer
// ---------------------------------------------------------------------------

#[test]
fn the_config_set_writes_the_file_and_the_read_agrees_with_the_write() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-roundtrip");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    let data = data_of(
        &gateway,
        "system.config_set",
        json!({
            "llm": {"base_url": "https://api.example.com/v1", "model": "m-1", "timeout_secs": 45},
            "daemon": {"poll_secs": 15}
        }),
    );
    assert_eq!(data["written"], true);
    assert_eq!(data["restart_required"], true);
    let sections = data["sections"].as_array().expect("an array");
    assert_eq!(
        sections.len(),
        2,
        "only the provided sections are reported: {sections:?}"
    );
    // The read agrees with the write, and the defaults fill the rest.
    let read = data_of(&gateway, "system.config_get", json!({}));
    assert_eq!(read["llm"]["base_url"], "https://api.example.com/v1");
    assert_eq!(read["llm"]["model"], "m-1");
    assert_eq!(read["llm"]["timeout_secs"], 45);
    assert_eq!(read["daemon"]["poll_secs"], 15);
    assert_eq!(
        read["daemon"]["idle_secs"], 3600,
        "the untouched field keeps its default"
    );
    // The on-disk file carries the sections and no plaintext credential.
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("ukma.json")).expect("file written"),
    )
    .expect("file is JSON");
    assert_eq!(on_disk["llm"]["timeout_secs"], 45);
    assert_eq!(on_disk["daemon"]["poll_secs"], 15);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_round_trips_the_neo4j_graph_add_on_field() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // The environment would win over the file at read time; the round trip
    // must test the file path, so the variable stays unset.
    std::env::remove_var("UKMA_NEO4J_URL");
    let dir = temp_dir("neo4j-field");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    let data = data_of(
        &gateway,
        "system.config_set",
        json!({
            "profile": {"kind": "postgres", "neo4j_url": "http://127.0.0.1:7474"}
        }),
    );
    assert_eq!(data["written"], true);
    let read = data_of(&gateway, "system.config_get", json!({}));
    assert_eq!(
        read["profile"]["neo4j_url"], "http://127.0.0.1:7474",
        "the read agrees with the write on the new profile field"
    );
    // The on-disk file carries the field; the other profile fields stay
    // at their defaults.
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("ukma.json")).expect("file written"),
    )
    .expect("file is JSON");
    assert_eq!(on_disk["profile"]["neo4j_url"], "http://127.0.0.1:7474");
    assert!(
        on_disk["profile"]["mysql_url"].is_null(),
        "the untouched field serializes as null, never a value: {on_disk}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_refuses_the_schema_minimums_the_typed_decode_cannot_express() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-minimums");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    // The published request schema constrains these six fields to
    // `minimum: 1`; the typed decode cannot express a minimum, so the
    // handler enforces it (the same refusal the legacy `llm_config_set`
    // makes for its `timeout_secs`).
    for input in [
        json!({"llm": {"timeout_secs": 0}}),
        json!({"llm": {"gateway_port": 0}}),
        json!({"embedding": {"dimension": 0}}),
        json!({"gateway": {"port": 0}}),
        json!({"daemon": {"poll_secs": 0}}),
        json!({"daemon": {"idle_secs": 0}}),
    ] {
        let code = code_of(&gateway, "system.config_set", input.clone());
        assert_eq!(
            code, "INVALID_ARGUMENT",
            "refused with the declared validation code for {input}"
        );
    }
    assert!(
        !dir.join("ukma.json").exists(),
        "a refused merge touches no file"
    );
    // The legal minimum (1) passes and lands on disk.
    let data = data_of(
        &gateway,
        "system.config_set",
        json!({"llm": {"timeout_secs": 1}, "daemon": {"poll_secs": 1}}),
    );
    assert_eq!(data["written"], true);
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("ukma.json")).expect("file written"),
    )
    .expect("file is JSON");
    assert_eq!(on_disk["llm"]["timeout_secs"], 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_is_a_field_level_merge_not_a_section_replacement() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-merge");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    // First write: the model.
    data_of(
        &gateway,
        "system.config_set",
        json!({"llm": {"model": "m-first"}}),
    );
    // Second write: only the base_url. The first write's model must survive
    // (field-level merge: an absent field keeps the file's value).
    data_of(
        &gateway,
        "system.config_set",
        json!({"llm": {"base_url": "https://api.example.com/v1"}}),
    );
    let read = data_of(&gateway, "system.config_get", json!({}));
    assert_eq!(read["llm"]["base_url"], "https://api.example.com/v1");
    assert_eq!(
        read["llm"]["model"], "m-first",
        "the earlier field must not be clobbered by a partial write"
    );
    // The same field-level rule holds inside the profile section: a partial
    // profile write (tenant only) keeps the mysql kind and DSN from before.
    data_of(
        &gateway,
        "system.config_set",
        json!({"profile": {"kind": "mysql", "mysql_url": "mysql://root@127.0.0.1:3306/ukma_test"}}),
    );
    data_of(
        &gateway,
        "system.config_set",
        json!({"profile": {"tenant_id": "tenant-x"}}),
    );
    let read = data_of(&gateway, "system.config_get", json!({}));
    assert_eq!(read["profile"]["kind"], "mysql");
    assert_eq!(
        read["profile"]["mysql_url"], "mysql://root@127.0.0.1:3306/ukma_test",
        "the earlier profile field must not be clobbered by a partial write"
    );
    assert_eq!(read["profile"]["tenant_id"], "tenant-x");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_rejects_an_empty_request_and_plain_credentials_and_unknown_sections() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-invalid");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    // No sections at all: nothing to merge.
    assert_eq!(
        code_of(&gateway, "system.config_set", json!({})),
        "INVALID_ARGUMENT"
    );
    // A plaintext credential field is the file's own refusal, enforced at the
    // gate (deny_unknown_fields): never silently accepted, never written.
    assert_eq!(
        code_of(
            &gateway,
            "system.config_set",
            json!({"llm": {"model": "m-1", "api_key": "sk-plaintext"}})
        ),
        "INVALID_SCHEMA"
    );
    // An unknown section is refused the same way.
    assert_eq!(
        code_of(
            &gateway,
            "system.config_set",
            json!({"not_a_section": {"x": 1}})
        ),
        "INVALID_SCHEMA"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_writes_the_language_section_and_refuses_unknown_keys_inside_it() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-language");
    point_at(&dir);
    // The environment wins over the file at read time; the round trip must
    // test the file path, so the language variables stay unset.
    std::env::remove_var("UKMA_CJK_ANALYZER");
    std::env::remove_var("UKMA_LANGUAGE_FOLDING");
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    // `language` is a section of `UkmaConfigFile` (the file format ML-E1
    // shipped): the merge honors it, alone as well as alongside other
    // sections. The read path (`system.config_get`) does not project it —
    // the published response schema is a frozen wire contract (deviation).
    let data = data_of(
        &gateway,
        "system.config_set",
        json!({"language": {"analyzer": "jieba", "folding": true}}),
    );
    assert_eq!(data["written"], true);
    let sections = data["sections"].as_array().expect("an array");
    assert_eq!(
        sections.len(),
        1,
        "only the provided section is reported: {sections:?}"
    );
    assert_eq!(sections[0], "language");
    // The on-disk file carries the language section verbatim.
    let on_disk: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("ukma.json")).expect("file written"),
    )
    .expect("file is JSON");
    assert_eq!(on_disk["language"]["analyzer"], "jieba");
    assert_eq!(on_disk["language"]["folding"], true);
    // An unknown key *inside* the section is the file's own refusal
    // (deny_unknown_fields on LanguageFile): never silently accepted.
    assert_eq!(
        code_of(
            &gateway,
            "system.config_set",
            json!({"language": {"bogus": true}})
        ),
        "INVALID_SCHEMA"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_set_replays_the_recorded_result_for_the_same_key() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-replay");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    let input = json!({"rerank": {"model": "rerank-1"}});
    let first = data_of(&gateway, "system.config_set", input.clone());
    // The same idempotency key with the same payload replays the recorded
    // result ??a retried config write does not double-apply.
    let second = data_of(&gateway, "system.config_set", input);
    assert_eq!(first, second);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_config_write_fails_honestly_when_the_path_is_unwritable() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-unwritable");
    point_at(&dir);
    // Point the project layer *inside a file*: `create_dir_all` on an
    // existing file fails, so the write must surface INTERNAL ??never a
    // silent success.
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "not a directory").expect("write blocker");
    std::env::set_var("UKMA_CONFIG", blocker.join("ukma.json"));
    let gateway = grant(default_gateway(), &["system:manage"]);
    assert_eq!(
        code_of(
            &gateway,
            "system.config_set",
            json!({"llm": {"model": "m-x"}})
        ),
        "INTERNAL"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// Authorization (§31.4) ??deny by default on both operations
// ---------------------------------------------------------------------------

#[test]
fn the_config_surface_is_deny_by_default_and_read_only_cannot_write() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("set-denied");
    point_at(&dir);
    // No scopes: both operations are refused before any handler runs.
    let denied = grant(default_gateway(), &[]);
    for operation in ["system.config_get", "system.config_set"] {
        let response = denied.dispatch(envelope(operation, json!({})));
        assert_eq!(
            response.error.expect("a denial carries an error").code,
            "FORBIDDEN",
            "{operation} must be deny-by-default"
        );
    }
    // A read-only principal can read but cannot write.
    let reader = grant(default_gateway(), &["system:read"]);
    let read = reader.dispatch(envelope("system.config_get", json!({})));
    assert!(
        read.error.is_none(),
        "system:read can read the whole-file view"
    );
    let write = reader.dispatch(envelope(
        "system.config_set",
        json!({"llm": {"model": "m"}}),
    ));
    assert_eq!(
        write.error.expect("a write denial carries an error").code,
        "FORBIDDEN"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// Version (§31.5) ??a request bound to another API major is refused
// ---------------------------------------------------------------------------

#[test]
fn a_request_bound_to_another_api_major_is_refused() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("version");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read"]);
    let response = gateway.dispatch(envelope_with_api("system.config_get", "9.9.9", json!({})));
    assert_eq!(
        response
            .error
            .expect("a version refusal carries an error")
            .code,
        "INVALID_SCHEMA",
        "an unknown API major is refused before the handler"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// A malformed file degrades to the default with a report warning (never an error)
// ---------------------------------------------------------------------------

#[test]
fn a_malformed_layer_degrades_to_the_default_and_is_reported_not_erred() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("malformed");
    point_at(&dir);
    // A malformed user layer is skipped with a report warning; the read
    // degrades to the default (every section present, nothing "configured"
    // from the file) and still succeeds ??never an error.
    std::fs::write(dir.join("user-ukma.json"), "{ this is not json").expect("write file");
    let gateway = grant(default_gateway(), &["system:read"]);
    let data = data_of(&gateway, "system.config_get", json!({}));
    assert_eq!(data["report"]["user"]["loaded"], false);
    let warnings = data["report"]["warnings"].as_array().expect("an array");
    assert!(
        !warnings.is_empty(),
        "a skipped malformed layer is named in the report: {warnings:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}
