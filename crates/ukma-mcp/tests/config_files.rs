//! The deployment config-file surface over the gateway (SYS-49..52).
//!
//! Every test dispatches through the real gateway with the real handler set;
//! the config file paths are pointed at a temp directory via `UKMA_LLM_CONFIG`
//! / `UKMA_DB_CONFIG`, so no test touches the developer's real `~/.ukma`.
//! The suite pins: the positive round trip (set → read), the credential mask
//! (a secret never crosses the wire), the authorization refusals, the typed
//! refusals (a `credential` key in the db config is rejected — the file's own
//! rule, enforced at the gate), and the write-failure path.

use std::sync::Mutex;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{default_gateway, Gateway};

const PRINCIPAL: &str = "principal";

/// The env-var guard: the tests share one process, and the config paths are
/// process-global environment variables.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// A sanitized temp directory name (test *thread* names contain `:`, which
/// is illegal in a Windows path — never derive a directory from them raw).
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ukma-config-files-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// Point the unified configuration (ADR-105) at the test directory:
/// the project layer at `<dir>/ukma.json`, the user layer at
/// `<dir>/user-ukma.json`, and the per-field `UKMA_LLM_*` /
/// `UKMA_VLM_*` environment variables removed so the files are the only
/// source. The tests share one process; call under `ENV_LOCK`.
fn point_at(dir: &std::path::Path) {
    std::env::set_var("UKMA_CONFIG", dir.join("ukma.json"));
    std::env::set_var("UKMA_USER_CONFIG", dir.join("user-ukma.json"));
    for var in [
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
        "UKMA_VLM_BASE_URL",
        "UKMA_VLM_API_KEY",
        "UKMA_VLM_MODEL",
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

fn envelope(operation: &str, input: Value) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: format!("req-{operation}"),
            trace_id: "trace-config".into(),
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
// system.llm_config_get / system.llm_config_set (SYS-49 / SYS-50)
// ---------------------------------------------------------------------------

#[test]
fn an_unconfigured_llm_file_reads_as_not_configured() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-absent");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read"]);
    let data = data_of(&gateway, "system.llm_config_get", json!({}));
    assert_eq!(data["configured"], false);
    assert_eq!(data["api_key_set"], false);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_llm_read_masks_the_credential_and_never_echoes_it() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-mask");
    point_at(&dir);
    // The unified file names the environment variable; the value lives in
    // the process environment, never in the file.
    let path = dir.join("user-ukma.json");
    std::fs::write(
        &path,
        r#"{"llm":{"base_url":"https://api.example.com/v1","api_key_env":"UKMA_LLM_API_KEY","model":"m-1","timeout_secs":30}}"#,
    )
    .expect("write file");
    std::env::set_var("UKMA_LLM_API_KEY", "sk-secret-value");
    let gateway = grant(default_gateway(), &["system:read"]);
    let response = call(&gateway, "system.llm_config_get", json!({}));
    let data = response["data"].clone();
    assert_eq!(data["configured"], true);
    assert_eq!(data["api_key_set"], true);
    assert_eq!(data["api_key_masked"], "***");
    assert_eq!(data["model"], "m-1");
    // The secret itself must not appear anywhere in the wire response.
    let rendered = serde_json::to_string(&response).expect("renders");
    assert!(
        !rendered.contains("sk-secret-value"),
        "the credential leaked into the response: {rendered}"
    );
    std::env::remove_var("UKMA_LLM_API_KEY");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_llm_set_writes_the_file_masks_the_key_and_says_restart_required() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-set");
    point_at(&dir);
    // The key value exists in the process environment (named, not written)
    // so the write's "effective at next boot" view reports it as set.
    std::env::set_var("UKMA_LLM_API_KEY", "sk-secret-value");
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    let data = data_of(
        &gateway,
        "system.llm_config_set",
        json!({
            "base_url": "https://api.example.com/v1",
            "api_key": "sk-secret-value",
            "model": "m-1",
            "timeout_secs": 45,
        }),
    );
    assert_eq!(data["written"], true);
    assert_eq!(data["restart_required"], true);
    assert_eq!(data["api_key_set"], true);
    assert_eq!(data["api_key_masked"], "***");
    let rendered = serde_json::to_string(&data).expect("renders");
    assert!(
        !rendered.contains("sk-secret-value"),
        "the credential leaked into the response: {rendered}"
    );
    // The project-layer file on disk carries the section — the credential
    // travels as the environment variable *name*, never as a value.
    let path = dir.join("ukma.json");
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("file written"))
            .expect("file is JSON");
    assert_eq!(on_disk["llm"]["api_key_env"], "UKMA_LLM_API_KEY");
    assert!(
        on_disk["llm"].get("api_key").is_none(),
        "the file carries a plaintext api_key: {on_disk:?}"
    );
    assert_eq!(on_disk["llm"]["timeout_secs"], 45);
    // A subsequent read agrees with the write.
    let read = data_of(&gateway, "system.llm_config_get", json!({}));
    assert_eq!(read["model"], "m-1");
    assert_eq!(read["timeout_secs"], 45);
    std::env::remove_var("UKMA_LLM_API_KEY");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_llm_set_rejects_empty_fields_and_zero_timeouts() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-invalid");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    // No fields at all: nothing to merge.
    assert_eq!(
        code_of(&gateway, "system.llm_config_set", json!({})),
        "INVALID_ARGUMENT"
    );
    // An empty model would leave a config the runtime refuses.
    assert_eq!(
        code_of(&gateway, "system.llm_config_set", json!({"model": "  "})),
        "INVALID_ARGUMENT"
    );
    // A zero timeout is refused by name.
    assert_eq!(
        code_of(
            &gateway,
            "system.llm_config_set",
            json!({"timeout_secs": 0})
        ),
        "INVALID_ARGUMENT"
    );
    // A wrong-typed field is refused, not silently skipped.
    assert_eq!(
        code_of(
            &gateway,
            "system.llm_config_set",
            json!({"timeout_secs": "fast"})
        ),
        "INVALID_ARGUMENT"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_llm_set_replays_the_recorded_result_for_the_same_key() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-replay");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    let input = json!({"model": "m-replay"});
    let first = data_of(&gateway, "system.llm_config_set", input.clone());
    // The same idempotency key with the same payload replays the recorded
    // result — a retried config write does not double-apply.
    let second = data_of(&gateway, "system.llm_config_set", input);
    assert_eq!(first, second);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_llm_write_fails_honestly_when_the_path_is_unwritable() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-unwritable");
    point_at(&dir);
    // Point the project layer *inside a file*: `create_dir_all` on an
    // existing file fails, so the write must surface INTERNAL — never a
    // silent success.
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "not a directory").expect("write blocker");
    std::env::set_var("UKMA_CONFIG", blocker.join("ukma.json"));
    let gateway = grant(default_gateway(), &["system:manage"]);
    assert_eq!(
        code_of(&gateway, "system.llm_config_set", json!({"model": "m-x"})),
        "INTERNAL"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// system.db_config_get / system.db_config_set (SYS-51 / SYS-52)
// ---------------------------------------------------------------------------

#[test]
fn an_unconfigured_db_file_reads_as_not_configured() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("db-absent");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:read"]);
    let data = data_of(&gateway, "system.db_config_get", json!({}));
    assert_eq!(data["configured"], false);
    assert_eq!(data["connections"].as_array().expect("array").len(), 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_db_set_write_read_round_trip_keeps_the_file_credential_free() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("db-roundtrip");
    point_at(&dir);
    let path = dir.join("ukma.json");
    let gateway = grant(default_gateway(), &["system:read", "system:manage"]);
    let data = data_of(
        &gateway,
        "system.db_config_set",
        json!({
            "connections": [
                {
                    "connection_id": "main",
                    "engine": "postgres",
                    "endpoint": "db.internal:5432",
                    "database": "app",
                    "credential_env": "UKMA_DB_POSTGRES_PASSWORD"
                }
            ],
            "tenant_id": "tenant-dev",
            "project_id": "project-dev"
        }),
    );
    assert_eq!(data["written"], true);
    assert_eq!(data["connection_count"], 1);
    assert_eq!(data["restart_required"], true);
    let read = data_of(&gateway, "system.db_config_get", json!({}));
    assert_eq!(read["configured"], true);
    assert_eq!(read["connections"][0]["engine"], "postgres");
    assert_eq!(
        read["connections"][0]["credential_env"],
        "UKMA_DB_POSTGRES_PASSWORD"
    );
    // The file itself is credential-free by construction.
    let rendered = std::fs::read_to_string(&path).expect("file written");
    assert!(
        !rendered.contains("\"credential\""),
        "the file carries a credential field: {rendered}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_db_set_refuses_a_credential_key_like_the_file_itself_does() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("db-credential");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    // A `credential` key is the one field the config file refuses
    // (`deny_unknown_fields`); the typed decode enforces the same rule at
    // the gate, so the refusal happens before any write.
    assert_eq!(
        code_of(
            &gateway,
            "system.db_config_set",
            json!({
                "connections": [
                    {"engine": "postgres", "endpoint": "db:5432", "database": "app", "credential": "leak"}
                ]
            })
        ),
        "INVALID_SCHEMA"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_db_set_refuses_an_unknown_engine_and_an_empty_endpoint() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("db-invalid");
    point_at(&dir);
    let gateway = grant(default_gateway(), &["system:manage"]);
    assert_eq!(
        code_of(
            &gateway,
            "system.db_config_set",
            json!({
                "connections": [
                    {"engine": "oracle", "endpoint": "db:5432", "database": "app"}
                ]
            })
        ),
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        code_of(
            &gateway,
            "system.db_config_set",
            json!({
                "connections": [
                    {"engine": "sqlite", "endpoint": "   ", "database": ""}
                ]
            })
        ),
        "INVALID_ARGUMENT"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// Authorization (§31.4) — deny by default on both files
// ---------------------------------------------------------------------------

#[test]
fn the_config_surface_is_deny_by_default() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("db-denied");
    point_at(&dir);
    let denied = grant(default_gateway(), &[]);
    for operation in [
        "system.llm_config_get",
        "system.llm_config_set",
        "system.db_config_get",
        "system.db_config_set",
    ] {
        let response = denied.dispatch(envelope(operation, json!({})));
        assert_eq!(
            response.error.expect("a denial carries an error").code,
            "FORBIDDEN",
            "{operation} must be deny-by-default"
        );
    }
    // The write scopes are distinct: a read-only principal cannot write.
    let reader = grant(default_gateway(), &["system:read"]);
    let response = reader.dispatch(envelope("system.llm_config_set", json!({"model": "m"})));
    assert_eq!(response.error.unwrap().code, "FORBIDDEN");
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// A malformed file reads as "not configured" — never an error (§11)
// ---------------------------------------------------------------------------

#[test]
fn a_malformed_llm_file_reads_as_not_configured_not_as_an_error() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("llm-malformed");
    point_at(&dir);
    // A malformed layer is skipped with a report warning, never an error
    // — the read degrades to the default ("not configured").
    let path = dir.join("user-ukma.json");
    std::fs::write(&path, "{ this is not json").expect("write file");
    let gateway = grant(default_gateway(), &["system:read"]);
    let data = data_of(&gateway, "system.llm_config_get", json!({}));
    assert_eq!(data["configured"], false);
    std::fs::remove_dir_all(&dir).ok();
}
