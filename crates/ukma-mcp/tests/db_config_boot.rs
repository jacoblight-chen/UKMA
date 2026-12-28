//! The boot auto-connect wiring (the `db` section of the unified
//! configuration at the gateway, ADR-105).
//!
//! `Services::with_db_connections_from_config` reads the deployment config
//! and registers its well-formed entries under the scope it declares.
//! These tests pin the honest boundaries: a declared sqlite connection is
//! registered at boot, an entry whose credential variable is unset is
//! skipped (never connected credential-less), and no file means no
//! connections. The env is process-wide, so the scenarios run under a mutex.

use std::sync::Mutex;

use ukma_contracts::{Consistency, RequestContext, ScopeRef};
use ukma_mcp::Services;

/// Serialises the env-mutating tests: `std::env::set_var` is process-wide.
static ENV_LOCK: Mutex<()> = Mutex::new(());

const CONFIG_VAR: &str = "UKMA_USER_CONFIG";

/// A context in the default scope, holding every database scope.
fn default_scope_context() -> RequestContext {
    RequestContext {
        request_id: "test-boot".into(),
        trace_id: "trace-boot".into(),
        scope: ScopeRef {
            tenant_id: database_intelligence::config::DEFAULT_TENANT_ID.into(),
            project_id: database_intelligence::config::DEFAULT_PROJECT_ID.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "test".into(),
        scopes: vec![
            database_intelligence::service::SCOPE_CONNECT.to_string(),
            database_intelligence::service::SCOPE_READ.to_string(),
            database_intelligence::service::SCOPE_QUERY.to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn connection_ids(services: &Services) -> Vec<String> {
    services
        .database
        .connections(
            &default_scope_context(),
            &database_intelligence::domain::DatabaseConnections {
                include_profiles: false,
            },
        )
        .expect("the default scope reads cleanly")
        .connections
        .into_iter()
        .map(|view| view.connection_id)
        .collect()
}

fn temp_config(tag: &str, body: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ukma-db-boot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("db-{tag}-{}.json", std::process::id()));
    std::fs::write(&path, body).expect("wrote");
    path
}

#[test]
fn a_declared_sqlite_connection_is_registered_at_boot() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let path = temp_config(
        "sqlite",
        r#"{
            "db": {
                "connections": [
                    { "connection_id": "boot-main", "engine": "sqlite", "endpoint": ":memory:" }
                ]
            }
        }"#,
    );
    let previous = std::env::var(CONFIG_VAR).ok();
    std::env::set_var(CONFIG_VAR, &path);
    std::env::remove_var("UKMA_DB_TENANT_ID");
    std::env::remove_var("UKMA_DB_PROJECT_ID");
    let ids = connection_ids(&Services::in_memory().with_db_connections_from_config());
    match previous {
        Some(value) => std::env::set_var(CONFIG_VAR, value),
        None => std::env::remove_var(CONFIG_VAR),
    }
    assert!(
        ids.contains(&"boot-main".to_string()),
        "the declared connection must be registered under the default scope, got {ids:?}"
    );
}

#[test]
fn an_entry_whose_credential_variable_is_unset_is_skipped() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let path = temp_config(
        "missing-credential",
        r#"{
            "db": {
                "connections": [
                    {
                        "connection_id": "guarded",
                        "engine": "postgres",
                        "endpoint": "db.example.com:5432",
                        "credential_env": "UKMA_DB_BOOT_ABSENT_CREDENTIAL"
                    }
                ]
            }
        }"#,
    );
    let previous = std::env::var(CONFIG_VAR).ok();
    std::env::set_var(CONFIG_VAR, &path);
    std::env::remove_var("UKMA_DB_BOOT_ABSENT_CREDENTIAL");
    std::env::remove_var("UKMA_DB_TENANT_ID");
    std::env::remove_var("UKMA_DB_PROJECT_ID");
    let ids = connection_ids(&Services::in_memory().with_db_connections_from_config());
    match previous {
        Some(value) => std::env::set_var(CONFIG_VAR, value),
        None => std::env::remove_var(CONFIG_VAR),
    }
    assert!(
        !ids.contains(&"guarded".to_string()),
        "an unset credential variable must skip the entry, got {ids:?}"
    );
}

#[test]
fn a_file_that_carries_a_credential_field_registers_nothing() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    // The connection shape refuses a `credential` field
    // (`deny_unknown_fields`), so the layer is malformed and skipped —
    // the boot sees "no config" and connects nothing. A secret on disk
    // can never become a live connection.
    let path = temp_config(
        "credential",
        r#"{
            "db": {
                "connections": [
                    {
                        "connection_id": "leaky",
                        "engine": "sqlite",
                        "endpoint": ":memory:",
                        "credential": "hunter2"
                    }
                ]
            }
        }"#,
    );
    let previous = std::env::var(CONFIG_VAR).ok();
    std::env::set_var(CONFIG_VAR, &path);
    let ids = connection_ids(&Services::in_memory().with_db_connections_from_config());
    match previous {
        Some(value) => std::env::set_var(CONFIG_VAR, value),
        None => std::env::remove_var(CONFIG_VAR),
    }
    assert!(
        ids.is_empty(),
        "a config file carrying a credential must not boot any connection, got {ids:?}"
    );
}

#[test]
fn no_config_file_boots_no_connections() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let previous = std::env::var(CONFIG_VAR).ok();
    std::env::remove_var(CONFIG_VAR);
    // Point at a path that cannot exist, so the well-known file in a real
    // home directory cannot make this test environment-dependent.
    std::env::set_var(
        CONFIG_VAR,
        std::path::Path::new("/nonexistent-db-config-path/db.json"),
    );
    let ids = connection_ids(&Services::in_memory().with_db_connections_from_config());
    match previous {
        Some(value) => std::env::set_var(CONFIG_VAR, value),
        None => std::env::remove_var(CONFIG_VAR),
    }
    assert!(
        ids.is_empty(),
        "no config file must boot nothing, got {ids:?}"
    );
}
