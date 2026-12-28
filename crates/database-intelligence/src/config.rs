//! The `db` section of the unified UKMA configuration (ADR-105) — the
//! deployment config for the Database Intelligence domain.
//!
//! Resolution (per field): environment (`UKMA_DB_*`) >
//! `<cwd>/.ukma/ukma.json` > `~/.ukma/ukma.json` > defaults. The legacy
//! `~/.ukma/db.json` file is deprecated; `ukma config migrate` folds it
//! into the `db` section (see [`db_config_path`] / [`read_db_config`],
//! still available for that migration and for direct file use).
//!
//! Design decisions this module enforces (not just documents):
//! - **credentials never live in the file**: a connection names the
//!   *environment variable* that holds its credential (`credential_env`), and
//!   [`DbConnectionConfig::resolve_credential`] reads it at use time. A file
//!   carrying a `credential` field fails to parse — a refused write is an
//!   honest refusal, silent acceptance would be a credential leak
//!   (`deny_unknown_fields`).
//! - a missing or malformed layer is reported (named) and skipped, never a
//!   hard error: "not configured yet" is a state the deployment reports, not
//!   a failure.
//! - the config declares the `(tenant_id, project_id)` scope its connections
//!   are auto-connected under, so the operator always knows where a boot-time
//!   connection is visible; the default matches the CLI's default scope.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::domain::DatabaseEngine;

/// The environment variable that names the legacy database config file
/// (deprecated; reported by the unified loader when set).
pub const ENV_DB_CONFIG: &str = "UKMA_DB_CONFIG";

/// The tenant the connections land in when the file names none.
pub const DEFAULT_TENANT_ID: &str = "tenant-dev";
/// The project the connections land in when the file names none.
pub const DEFAULT_PROJECT_ID: &str = "project-dev";

/// The config file shape: default connections plus the scope they register
/// under. Unknown fields (notably `credential`) are a parse error.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DbConfig {
    /// The connections auto-connected at boot.
    #[serde(default)]
    pub connections: Vec<DbConnectionConfig>,
    /// The tenant scope; defaults to [`DEFAULT_TENANT_ID`].
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// The project scope; defaults to [`DEFAULT_PROJECT_ID`].
    #[serde(default)]
    pub project_id: Option<String>,
}

/// One declared connection. The endpoint and database are plain values; the
/// credential is an *environment variable name*, never the secret itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DbConnectionConfig {
    /// The connection id; derived (engine + endpoint hash) when absent.
    #[serde(default)]
    pub connection_id: Option<String>,
    /// The engine token (`sqlite` / `postgres` / `mysql`).
    pub engine: String,
    /// The target: a SQLite file path (or `:memory:`), or `host:port`.
    pub endpoint: String,
    /// The database (or schema) within the target; empty when unused.
    #[serde(default)]
    pub database: String,
    /// The environment variable holding the credential, when the target needs
    /// one. The value is read at connect time and never persisted.
    #[serde(default)]
    pub credential_env: Option<String>,
}

impl DbConfig {
    /// The `(tenant, project)` scope the connections register under.
    pub fn scope(&self) -> (String, String) {
        let tenant = self
            .tenant_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_TENANT_ID);
        let project = self
            .project_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_PROJECT_ID);
        (tenant.to_string(), project.to_string())
    }
}

impl DbConnectionConfig {
    /// Whether every field a registration needs is well-formed. The error
    /// names the field and the problem, never a credential value.
    pub fn validate(&self) -> Result<(), String> {
        if DatabaseEngine::parse(&self.engine).is_none() {
            return Err(format!(
                "unknown engine `{}` (expected sqlite, postgres or mysql)",
                self.engine
            ));
        }
        if self.endpoint.trim().is_empty() {
            return Err("the endpoint must not be empty".to_string());
        }
        if let Some(name) = &self.credential_env {
            if name.trim().is_empty() {
                return Err("credential_env must name an environment variable".to_string());
            }
        }
        if let Some(id) = &self.connection_id {
            if id.trim().is_empty() {
                return Err("connection_id must not be empty when present".to_string());
            }
        }
        Ok(())
    }

    /// The credential, read from the environment variable named by
    /// `credential_env`. `Ok(None)` when the connection names no credential
    /// variable; `Err` (naming the variable, never its value) when the
    /// variable is named but unset or empty — connecting without a required
    /// credential would fail at the first query, so the config entry is
    /// refused instead.
    pub fn resolve_credential(&self) -> Result<Option<String>, String> {
        let Some(name) = self.credential_env.as_deref() else {
            return Ok(None);
        };
        let name = name.trim();
        match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
            _ => Err(format!(
                "credential environment variable `{name}` is not set"
            )),
        }
    }
}

/// The config file path: `UKMA_DB_CONFIG` else `~/.ukma/db.json`.
pub fn db_config_path() -> PathBuf {
    if let Some(path) = std::env::var(ENV_DB_CONFIG)
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return PathBuf::from(path);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ukma").join("db.json")
}

/// Read the legacy config file (the `ukma config migrate` source). A missing
/// or malformed file is `None`, not an error, because "not configured yet"
/// is a state the deployment reports.
pub fn read_db_config(path: &PathBuf) -> Option<DbConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<DbConfig>(&text).ok()
}

/// Load the `db` section from the unified configuration (ADR-105):
/// environment > project file > user file > defaults. `None` when no
/// connections are declared anywhere — the honest "not configured" state
/// the boot-time auto-connect expects.
pub fn load_db_config() -> Option<DbConfig> {
    let config = ukma_config::load();
    if config.db.connections.value.is_empty() {
        return None;
    }
    Some(DbConfig {
        connections: config
            .db
            .connections
            .value
            .iter()
            .map(|connection| DbConnectionConfig {
                connection_id: connection.connection_id.clone(),
                engine: connection.engine.clone(),
                endpoint: connection.endpoint.clone(),
                database: connection.database.clone(),
                credential_env: connection.credential_env.clone(),
            })
            .collect(),
        tenant_id: Some(config.db.tenant_id.value.clone()),
        project_id: Some(config.db.project_id.value.clone()),
    })
}

/// Write the `db` section into the project-layer unified config file
/// (ADR-105): `<cwd>/.ukma/ukma.json` (or `UKMA_CONFIG`). The other
/// sections of the file are preserved; a missing file is created. A
/// plaintext `credential` in `config` is impossible by type (the field is
/// `credential_env`), so the write is structurally credential-free.
pub fn write_db_config(config: &DbConfig) -> Result<(), String> {
    use ukma_config::{DbConnectionFile, DbFile, UkmaConfigFile};
    let path = ukma_config::project_config_path();
    let mut file: UkmaConfigFile = std::fs::read_to_string(&path)
        .ok()
        .filter(|text| !text.trim().is_empty())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    file.db = Some(DbFile {
        tenant_id: config.tenant_id.clone(),
        project_id: config.project_id.clone(),
        connections: Some(
            config
                .connections
                .iter()
                .map(|connection| DbConnectionFile {
                    connection_id: connection.connection_id.clone(),
                    engine: connection.engine.clone(),
                    endpoint: connection.endpoint.clone(),
                    database: connection.database.clone(),
                    credential_env: connection.credential_env.clone(),
                })
                .collect(),
        ),
    });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(&file)
        .map_err(|error| format!("cannot serialize the config: {error}"))?;
    std::fs::write(&path, json).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ukma-db-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("db-{}-{}.json", std::process::id(), tag));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn entry() -> DbConnectionConfig {
        DbConnectionConfig {
            connection_id: Some("main".into()),
            engine: "sqlite".into(),
            endpoint: "./data/app.db".into(),
            database: String::new(),
            credential_env: None,
        }
    }

    #[test]
    fn a_round_trip_keeps_every_field() {
        let path = temp_path("round-trip");
        let config = DbConfig {
            connections: vec![DbConnectionConfig {
                connection_id: Some("main".into()),
                engine: "postgres".into(),
                endpoint: "db.example.com:5432".into(),
                database: "appdb".into(),
                credential_env: Some("UKMA_DB_MAIN_PASSWORD".into()),
            }],
            tenant_id: Some("t1".into()),
            project_id: Some("p1".into()),
        };
        let json = serde_json::to_string(&config).expect("serialized");
        std::fs::write(&path, json).expect("wrote");
        let read = read_db_config(&path).expect("read back");
        assert_eq!(read, config);
    }

    #[test]
    fn a_missing_file_is_none_not_an_error() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        assert!(read_db_config(&path).is_none());
    }

    #[test]
    fn a_malformed_file_is_none_not_an_error() {
        let path = temp_path("malformed");
        std::fs::write(&path, "{not json").expect("wrote");
        assert!(read_db_config(&path).is_none());
    }

    #[test]
    fn a_credential_field_in_the_file_is_a_parse_error() {
        // The honest refusal: a file that carries a credential never loads,
        // so a secret can never be persisted by a misinformed operator.
        let path = temp_path("credential");
        std::fs::write(
            &path,
            r#"{ "connections": [ { "engine": "sqlite", "endpoint": "x.db", "credential": "hunter2" } ] }"#,
        )
        .expect("wrote");
        assert!(read_db_config(&path).is_none());
    }

    #[test]
    fn the_default_scope_matches_the_cli_default() {
        let config = DbConfig::default();
        assert_eq!(
            config.scope(),
            (
                DEFAULT_TENANT_ID.to_string(),
                DEFAULT_PROJECT_ID.to_string()
            )
        );
        let scoped = DbConfig {
            connections: Vec::new(),
            tenant_id: Some("t".into()),
            project_id: Some("  ".into()),
        };
        // An empty project falls back to the default, not to a blank scope.
        assert_eq!(
            scoped.scope(),
            ("t".to_string(), DEFAULT_PROJECT_ID.to_string())
        );
    }

    #[test]
    fn validation_names_the_problem_field() {
        let mut bad = entry();
        bad.engine = "oracle".into();
        let error = bad.validate().expect_err("oracle is not an engine");
        assert!(error.contains("oracle"), "{error} must name the token");

        let mut bad = entry();
        bad.endpoint = "  ".into();
        assert!(bad.validate().unwrap_err().contains("endpoint"));

        let mut bad = entry();
        bad.credential_env = Some(" ".into());
        assert!(bad.validate().unwrap_err().contains("credential_env"));
    }

    #[test]
    fn a_connection_without_a_credential_variable_resolves_to_none() {
        let config = entry();
        assert_eq!(config.resolve_credential().expect("no env named"), None);
    }

    #[test]
    fn a_named_but_unset_credential_variable_is_an_error_naming_the_variable() {
        let config = DbConnectionConfig {
            credential_env: Some("UKMA_DB_TEST_ABSENT_CREDENTIAL".into()),
            ..entry()
        };
        let error = config
            .resolve_credential()
            .expect_err("the variable is unset");
        assert!(
            error.contains("UKMA_DB_TEST_ABSENT_CREDENTIAL"),
            "{error} must name the variable"
        );
        assert!(
            !error.contains("secret"),
            "{error} must never render a value"
        );
    }
}
