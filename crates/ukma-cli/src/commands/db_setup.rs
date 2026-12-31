//! `ukma db-setup` — the database config wizard.
//!
//! The database analogue of `ukma llm-setup`: it reads and writes the `db`
//! section of the unified configuration (ADR-105: environment >
//! `<cwd>/.ukma/ukma.json` > `~/.ukma/ukma.json`), the settings the
//! gateway auto-connects at boot. `--config` names a *legacy* config file
//! directly (the `~/.ukma/db.json` shape, kept for `ukma config migrate`
//! and direct file use).
//!
//! The credential rule this wizard enforces by construction: the config
//! stores the *environment variable name* (`credential_env`), never the
//! secret. The wizard has no `--password`-style flag at all — a credential
//! that only exists in the operator's environment cannot leak through this
//! surface.
//!
//! Modes:
//! - no flags (or `--show`): report the current config — every field except
//!   the credential, plus whether the named credential variable is set;
//! - `--list-engines`: the engines this build carries drivers for;
//! - `--engine <e> --endpoint <h> [--connection-id <id>] [--database <db>]
//!   [--credential-env <VAR>]`: add or replace one entry and write;
//! - `--remove <connection-id>`: drop one entry and write;
//! - `--check` (with a write, or after a show): probe each declared
//!   connection through the compiled drivers.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use database_intelligence::config::{
    load_db_config, read_db_config, write_db_config, DbConfig, DbConnectionConfig,
};
use database_intelligence::domain::{ConnectionSpec, DatabaseEngine};
use database_intelligence::service::DatabaseDriverPort;

use crate::{CliError, Parsed};

/// `ukma db-setup`.
pub fn db_setup(parsed: &Parsed) -> Result<String, crate::CliError> {
    if parsed.db_list_engines {
        let mut out = String::new();
        let _ = writeln!(&mut out, "engines with a driver in this build:");
        let engines = ukma_domain_stores::compiled_engines();
        if engines.is_empty() {
            let _ = writeln!(&mut out, "  (none)");
        }
        for engine in engines {
            let _ = writeln!(&mut out, "  {engine}");
        }
        return Ok(out);
    }

    // `--config` names a *legacy* config file directly (the `~/.ukma/db.json`
    // shape, kept for `ukma config migrate` and direct file use); without
    // it the `db` section of the unified configuration is the surface
    // (ADR-105).
    let explicit = parsed.llm_config.clone().map(PathBuf::from);
    let path = explicit
        .clone()
        .unwrap_or_else(ukma_config::project_config_path);

    let write_mode = parsed.db_engine.is_some() || parsed.db_remove.is_some();
    if !write_mode {
        return show(explicit.as_ref(), parsed.check);
    }

    let mut config: DbConfig = match &explicit {
        Some(path) => read_db_config(path).unwrap_or_default(),
        None => load_db_config().unwrap_or_default(),
    };

    if let Some(remove) = &parsed.db_remove {
        let before = config.connections.len();
        config.connections.retain(|entry| {
            entry.connection_id.as_deref() != Some(remove.as_str()) && entry_id(entry) != *remove
        });
        if config.connections.len() == before {
            return Err(CliError::Usage(format!(
                "no connection `{remove}` in {}",
                path.display()
            )));
        }
    }

    if let Some(engine) = &parsed.db_engine {
        let endpoint = parsed
            .db_endpoint
            .clone()
            .ok_or_else(|| CliError::Usage("--engine requires --endpoint".to_string()))?;
        let database = parsed.db_database.clone().unwrap_or_default();
        let entry = DbConnectionConfig {
            connection_id: match &parsed.db_connection_id {
                Some(id) => Some(id.clone()),
                None => Some(database_intelligence::service::derive_connection_id(
                    DatabaseEngine::parse(engine).ok_or_else(|| {
                        CliError::Usage(format!(
                            "unknown engine `{engine}` (expected sqlite, postgres or mysql)"
                        ))
                    })?,
                    &endpoint,
                    &database,
                )),
            },
            engine: engine.clone(),
            endpoint,
            database,
            credential_env: parsed.db_credential_env.clone(),
        };
        entry.validate().map_err(CliError::Usage)?;
        match config.connections.iter().position(|existing| {
            existing.connection_id.as_deref() == entry.connection_id.as_deref()
        }) {
            Some(index) => config.connections[index] = entry,
            None => config.connections.push(entry),
        }
    }

    match &explicit {
        Some(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    CliError::Setup(format!("cannot create {}: {error}", parent.display()))
                })?;
            }
            let json = serde_json::to_string_pretty(&config)
                .map_err(|error| CliError::Setup(format!("cannot serialize config: {error}")))?;
            std::fs::write(path, json).map_err(|error| {
                CliError::Setup(format!("cannot write {}: {error}", path.display()))
            })?;
        }
        None => write_db_config(&config).map_err(|error| {
            CliError::Setup(format!("cannot write {}: {error}", path.display()))
        })?,
    }

    let mut out = String::new();
    let _ = writeln!(&mut out, "wrote database config to {}", path.display());
    let (tenant, project) = config.scope();
    let _ = writeln!(&mut out, "  scope: {tenant}/{project}");
    for entry in &config.connections {
        let _ = writeln!(&mut out, "  {}", describe(entry));
    }
    if parsed.check {
        for entry in &config.connections {
            let _ = writeln!(
                &mut out,
                "  check {}: {}",
                entry_id(entry),
                check_entry(entry)
            );
        }
    }
    Ok(out)
}

/// Show mode: report the current config. The credential is only ever shown as
/// "set"/"unset" for the variable it names — the value never exists here.
fn show(explicit: Option<&PathBuf>, check: bool) -> Result<String, CliError> {
    let mut out = String::new();
    let (path, config) = match explicit {
        Some(path) => (path.clone(), read_db_config(path)),
        None => (ukma_config::project_config_path(), load_db_config()),
    };
    let Some(config) = config else {
        let _ = writeln!(
            &mut out,
            "no database config ({}); run `ukma db-setup --engine <sqlite|postgres|mysql> \
             --endpoint <endpoint> [--connection-id <id>] [--database <db>] \
             [--credential-env <VAR>]`",
            path.display()
        );
        return Ok(out);
    };
    let (tenant, project) = config.scope();
    let _ = writeln!(&mut out, "database config ({}):", path.display());
    let _ = writeln!(&mut out, "  scope: {tenant}/{project}");
    if config.connections.is_empty() {
        let _ = writeln!(&mut out, "  (no connections declared)");
    }
    for entry in &config.connections {
        let _ = writeln!(&mut out, "  {}", describe(entry));
        if check {
            let _ = writeln!(
                &mut out,
                "  check {}: {}",
                entry_id(entry),
                check_entry(entry)
            );
        }
    }
    Ok(out)
}

/// The report line for one entry: every field except the credential, plus the
/// credential variable's set/unset state.
fn describe(entry: &DbConnectionConfig) -> String {
    let id = entry_id(entry);
    let credential = match &entry.credential_env {
        Some(name) => {
            let set = std::env::var(name.trim())
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false);
            format!(
                "credential_env={name} ({})",
                if set { "set" } else { "unset" }
            )
        }
        None => "credential_env=(none)".to_string(),
    };
    format!(
        "{id}: engine={}, endpoint={}, database={}, {credential}",
        entry.engine,
        entry.endpoint,
        if entry.database.is_empty() {
            "(none)"
        } else {
            &entry.database
        },
    )
}

/// The id an entry registers under: its own when named, the derived one
/// otherwise (the same derivation the service uses).
fn entry_id(entry: &DbConnectionConfig) -> String {
    entry.connection_id.clone().unwrap_or_else(|| {
        let engine = DatabaseEngine::parse(&entry.engine).unwrap_or(DatabaseEngine::Sqlite);
        database_intelligence::service::derive_connection_id(
            engine,
            &entry.endpoint,
            &entry.database,
        )
    })
}

/// `--check`: probe one declared connection through the driver this build
/// compiled. A driver-less engine is reported as such — never "unreachable",
/// which would claim a network verdict the binary cannot make.
fn check_entry(entry: &DbConnectionConfig) -> String {
    let Some(engine) = DatabaseEngine::parse(&entry.engine) else {
        return format!("skipped (unknown engine `{}`)", entry.engine);
    };
    let credential = match entry.resolve_credential() {
        Ok(credential) => credential,
        Err(reason) => return format!("skipped ({reason})"),
    };
    let driver: Option<Arc<dyn DatabaseDriverPort>> = match engine {
        DatabaseEngine::Sqlite => Some(Arc::new(ukma_domain_stores::SqliteClient)),
        DatabaseEngine::Postgres => {
            #[cfg(feature = "db-postgres")]
            {
                Some(Arc::new(ukma_domain_stores::PostgresClient))
            }
            #[cfg(not(feature = "db-postgres"))]
            {
                None
            }
        }
        DatabaseEngine::Mysql => {
            #[cfg(feature = "db-mysql")]
            {
                Some(Arc::new(ukma_domain_stores::MysqlClient))
            }
            #[cfg(not(feature = "db-mysql"))]
            {
                None
            }
        }
    };
    let Some(driver) = driver else {
        return format!("no driver for `{engine}` in this build");
    };
    let spec = ConnectionSpec {
        connection_id: entry_id(entry),
        engine,
        endpoint: entry.endpoint.clone(),
        database: entry.database.clone(),
        credential,
    };
    match driver.probe(&spec) {
        Ok(()) => "reachable".to_string(),
        // The driver's error contract: a safe reason, never the credential.
        Err(error) => format!("unreachable ({error})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        // A per-test tag: the suite runs tests in parallel, so a single shared
        // path would let one test clobber another's file mid-run.
        let dir = std::env::temp_dir().join(format!("ukma-db-setup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("db-{}-{}.json", std::process::id(), tag));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn parse(args: &[&str]) -> Parsed {
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        crate::commands::parse::parse(&owned).expect("parsed")
    }

    #[test]
    fn a_show_without_a_config_reports_the_missing_file() {
        let path = temp_path("missing-show");
        let parsed = parse(&[
            "db-setup",
            "--show",
            "--config",
            path.to_str().expect("utf-8 path"),
        ]);
        let out = db_setup(&parsed).expect("show never fails");
        assert!(out.contains("no database config"), "{out}");
    }

    #[test]
    fn a_write_then_show_round_trips_and_never_stores_a_credential() {
        let path = temp_path("round-trip");
        let path_str = path.to_str().expect("utf-8 path");
        let parsed = parse(&[
            "db-setup",
            "--config",
            path_str,
            "--engine",
            "postgres",
            "--endpoint",
            "db.example.com:5432",
            "--connection-id",
            "prod",
            "--database",
            "appdb",
            "--credential-env",
            "UKMA_DB_PROD_PASSWORD",
        ]);
        let out = db_setup(&parsed).expect("write");
        assert!(out.contains("wrote database config"), "{out}");
        assert!(out.contains("prod: engine=postgres"), "{out}");

        // The file itself carries the variable *name*, never a value.
        let text = std::fs::read_to_string(&path).expect("read back");
        assert!(text.contains("UKMA_DB_PROD_PASSWORD"), "{text}");
        assert!(
            !text.contains("credential\":"),
            "{text} must not carry a credential"
        );

        let parsed = parse(&["db-setup", "--show", "--config", path_str]);
        let out = db_setup(&parsed).expect("show");
        assert!(out.contains("prod: engine=postgres"), "{out}");
        assert!(out.contains("UKMA_DB_PROD_PASSWORD"), "{out}");
        assert!(
            out.contains("unset"),
            "{out} must report the variable state"
        );
    }

    #[test]
    fn a_set_without_an_endpoint_is_a_usage_error() {
        let parsed = parse(&["db-setup", "--engine", "sqlite"]);
        let error = db_setup(&parsed).expect_err("endpoint is required");
        assert!(
            format!("{error}").contains("--endpoint"),
            "{error} must name the missing flag"
        );
    }

    #[test]
    fn an_entry_without_an_id_gets_the_derived_one() {
        let entry = DbConnectionConfig {
            connection_id: None,
            engine: "sqlite".into(),
            endpoint: "./data/app.db".into(),
            database: String::new(),
            credential_env: None,
        };
        let derived = entry_id(&entry);
        assert!(derived.starts_with("sqlite-"), "{derived}");
        // The same derivation the service registers under.
        assert_eq!(
            derived,
            database_intelligence::service::derive_connection_id(
                DatabaseEngine::Sqlite,
                "./data/app.db",
                ""
            )
        );
    }

    #[test]
    fn a_remove_of_an_unknown_connection_is_a_usage_error() {
        let path = temp_path("remove-unknown");
        std::fs::write(
            &path,
            r#"{ "connections": [ { "connection_id": "main", "engine": "sqlite", "endpoint": "x.db" } ] }"#,
        )
        .expect("wrote");
        let parsed = parse(&[
            "db-setup",
            "--config",
            path.to_str().expect("utf-8 path"),
            "--remove",
            "ghost",
        ]);
        let error = db_setup(&parsed).expect_err("ghost is not declared");
        assert!(format!("{error}").contains("ghost"), "{error}");
    }

    #[test]
    fn a_check_on_a_sqlite_entry_probes_the_real_driver() {
        let entry = DbConnectionConfig {
            connection_id: Some("mem".into()),
            engine: "sqlite".into(),
            endpoint: ":memory:".into(),
            database: String::new(),
            credential_env: None,
        };
        // sqlite always compiles (the CLI's `ukma-domain-stores` default features); the
        // probe of `:memory:` always succeeds.
        assert_eq!(check_entry(&entry), "reachable");
    }
}
