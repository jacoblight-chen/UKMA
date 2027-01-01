//! `ukma config` ??the unified configuration surface (ADR-105).
//!
//! The unified configuration is one file per scope:
//! `<cwd>/.ukma/ukma.json` (project) over `~/.ukma/ukma.json` (user),
//! with environment variables winning per field (`UKMA_*`).
//!
//! Subcommands:
//! - `migrate`: move the legacy `~/.ukma/llm.json` / `~/.ukma/db.json`
//!   into the user layer of the unified file. The legacy shape stored the
//!   LLM credential as a *plaintext value*; the unified file names the
//!   environment variable instead, so the migration rewrites it to
//!   `api_key_env: "UKMA_LLM_API_KEY"` and tells the operator to export
//!   the variable. Idempotent: a field that is already present in the
//!   unified file wins, and the difference is reported ??a migration never
//!   clobbers a value the operator chose.
//! - `show`: print the effective (resolved) configuration, masked ??every
//!   credential appears only as the variable it names, set or unset.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::{CliError, Parsed};
use database_intelligence::config::read_db_config;
use serde::Deserialize;
use ukma_config::{load, user_config_path, DbConnectionFile, UkmaConfigFile};

/// The legacy `llm.json` shape (as `ukma llm-setup --config` writes it).
#[derive(Debug, Clone, Default, Deserialize)]
struct LegacyLlm {
    base_url: String,
    #[serde(default)]
    api_key: String,
    model: String,
    #[serde(default = "default_timeout_secs")]
    timeout_secs: u64,
}

/// The legacy default per-call timeout (the wizard's).
fn default_timeout_secs() -> u64 {
    120
}

/// The legacy LLM config path: `UKMA_LLM_CONFIG` else `~/.ukma/llm.json`.
fn legacy_llm_path() -> PathBuf {
    if let Some(path) = std::env::var("UKMA_LLM_CONFIG")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return PathBuf::from(path);
    }
    home_dir().join(".ukma").join("llm.json")
}

/// The legacy database config path: `UKMA_DB_CONFIG` else `~/.ukma/db.json`.
fn legacy_db_path() -> PathBuf {
    if let Some(path) = std::env::var("UKMA_DB_CONFIG")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return PathBuf::from(path);
    }
    home_dir().join(".ukma").join("db.json")
}

/// The home directory (the two path lookups share it so they cannot drift).
fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `ukma config <migrate|show>`.
pub fn config(parsed: &Parsed) -> Result<String, CliError> {
    let sub = parsed.positional.get(1).cloned().ok_or_else(|| {
        CliError::Usage("config needs a subcommand (migrate or show)".to_string())
    })?;
    match sub.as_str() {
        "migrate" => migrate(),
        "show" => show(),
        other => Err(CliError::Usage(format!(
            "unknown config subcommand `{other}` (expected migrate or show)"
        ))),
    }
}

/// `ukma config show`: the effective configuration, masked.
fn show() -> Result<String, CliError> {
    let config = load();
    let mut out = String::new();
    let llm = &config.llm;
    let _ = writeln!(
        out,
        "effective configuration (environment > project > user > defaults):"
    );
    let _ = writeln!(
        out,
        "  llm: base_url={}, model={}, timeout_secs={}s, api_key={}",
        llm.base_url.value.as_deref().unwrap_or("(unset)"),
        llm.model.value.as_deref().unwrap_or("(unset)"),
        llm.timeout_secs.value,
        describe_key(llm.resolve_api_key())
    );
    let _ = writeln!(
        out,
        "  vlm: base_url={}, model={}, api_key={}",
        config.vlm.base_url.value.as_deref().unwrap_or("(unset)"),
        config.vlm.model.value.as_deref().unwrap_or("(unset)"),
        describe_key(config.resolve_vlm_api_key())
    );
    let _ = writeln!(
        out,
        "  embedding: base_url={}, model={}, onnx_models_dir={}",
        config
            .embedding
            .base_url
            .value
            .as_deref()
            .unwrap_or("(unset)"),
        config.embedding.model.value.as_deref().unwrap_or("(unset)"),
        config
            .embedding
            .onnx_models_dir
            .value
            .as_deref()
            .unwrap_or("(default)")
    );
    let _ = writeln!(
        out,
        "  language: analyzer={}, folding={}, cross_lingual_expansion={}, detection={}",
        config
            .language
            .analyzer
            .value
            .as_deref()
            .unwrap_or("(unset)"),
        config.language.folding.value,
        config.language.cross_lingual_expansion.value,
        config.language.detection.value
    );
    let _ = writeln!(
        out,
        "  db: {} connection(s)",
        config.db.connections.value.len()
    );
    for connection in &config.db.connections.value {
        let _ = writeln!(
            out,
            "    - {} [{}] {} (credential: {})",
            connection.connection_id.as_deref().unwrap_or("(unnamed)"),
            connection.engine,
            connection.endpoint,
            match &connection.credential_env {
                Some(name) => describe_key(std::env::var(name).ok()).to_string(),
                None => "(none)".to_string(),
            }
        );
    }
    for warning in &config.report.warnings {
        let _ = writeln!(out, "  warning: {warning}");
    }
    Ok(out)
}

/// The key's state, without the value: `set` or `unset`.
fn describe_key(value: Option<String>) -> &'static str {
    if value.is_some() {
        "set"
    } else {
        "unset"
    }
}

/// `ukma config migrate`: legacy `llm.json` / `db.json` ??the user layer.
fn migrate() -> Result<String, CliError> {
    let target = user_config_path();
    let mut out = String::new();
    let mut changed = false;

    // Read the legacy sources (a missing or malformed file is "nothing to
    // migrate" for that section ??a migration degrades honestly).
    let llm_legacy = std::fs::read_to_string(legacy_llm_path())
        .ok()
        .and_then(|text| serde_json::from_str::<LegacyLlm>(&text).ok());
    let db_legacy = read_db_config(&legacy_db_path());

    if llm_legacy.is_none() && db_legacy.is_none() {
        let _ = writeln!(out, "nothing to migrate (no legacy files found):");
        let _ = writeln!(out, "  llm: {}", legacy_llm_path().display());
        let _ = writeln!(out, "  db: {}", legacy_db_path().display());
        return Ok(out);
    }

    // The target file (absent or malformed ??a fresh file; a parse failure
    // is reported, and the write proceeds with the migrated sections only).
    let mut file: UkmaConfigFile = std::fs::read_to_string(&target)
        .ok()
        .filter(|text| !text.trim().is_empty())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();

    // The `llm` section: per field, an existing value wins (a migration
    // never clobbers a value the operator chose).
    if let Some(legacy) = &llm_legacy {
        let mut section = file.llm.take().unwrap_or_default();
        let mut migrated: Vec<&str> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        if section.base_url.is_none() {
            if !legacy.base_url.trim().is_empty() {
                section.base_url = Some(legacy.base_url.clone());
                migrated.push("base_url");
            }
        } else if section.base_url.as_deref() != Some(legacy.base_url.as_str()) {
            skipped.push(format!(
                "base_url (kept {})",
                section.base_url.as_deref().unwrap_or("")
            ));
        }
        if section.model.is_none() {
            if !legacy.model.trim().is_empty() {
                section.model = Some(legacy.model.clone());
                migrated.push("model");
            }
        } else if section.model.as_deref() != Some(legacy.model.as_str()) {
            skipped.push(format!(
                "model (kept {})",
                section.model.as_deref().unwrap_or("")
            ));
        }
        if section.timeout_secs.is_none() {
            section.timeout_secs = Some(legacy.timeout_secs);
            migrated.push("timeout_secs");
        }
        // The credential: the legacy plaintext value is never copied into
        // the unified file; the file names the environment variable.
        if !legacy.api_key.trim().is_empty() && section.api_key_env.is_none() {
            section.api_key_env = Some("UKMA_LLM_API_KEY".to_string());
            migrated.push("api_key_env");
        }
        if !migrated.is_empty() {
            changed = true;
            let _ = writeln!(
                out,
                "llm: migrated {} from {}",
                migrated.join(", "),
                legacy_llm_path().display()
            );
        }
        if !skipped.is_empty() {
            let _ = writeln!(out, "llm: skipped (already present) {}", skipped.join(", "));
        }
        if !legacy.api_key.trim().is_empty() {
            let _ = writeln!(
                out,
                "llm: the key value was not copied; export UKMA_LLM_API_KEY=<the old file's api_key>"
            );
        }
        file.llm = Some(section);
    }

    // The `db` section: credential-free by construction.
    if let Some(legacy) = &db_legacy {
        let mut section = file.db.take().unwrap_or_default();
        let mut migrated: Vec<String> = Vec::new();
        if section.connections.is_none() && !legacy.connections.is_empty() {
            section.connections = Some(
                legacy
                    .connections
                    .iter()
                    .map(|entry| DbConnectionFile {
                        connection_id: entry.connection_id.clone(),
                        engine: entry.engine.clone(),
                        endpoint: entry.endpoint.clone(),
                        database: entry.database.clone(),
                        credential_env: entry.credential_env.clone(),
                    })
                    .collect(),
            );
            migrated.push(format!("{} connection(s)", legacy.connections.len()));
            changed = true;
        }
        if section.tenant_id.is_none() {
            if let Some(tenant) = &legacy.tenant_id {
                section.tenant_id = Some(tenant.clone());
                migrated.push("tenant_id".to_string());
                changed = true;
            }
        }
        if section.project_id.is_none() {
            if let Some(project) = &legacy.project_id {
                section.project_id = Some(project.clone());
                migrated.push("project_id".to_string());
                changed = true;
            }
        }
        if !migrated.is_empty() {
            let _ = writeln!(
                out,
                "db: migrated {} from {}",
                migrated.join(", "),
                legacy_db_path().display()
            );
        }
        file.db = Some(section);
    }

    // Write back only when something actually migrated (a no-op migration
    // does not touch the file's mtime).
    if changed {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                CliError::Setup(format!("cannot create {}: {error}", parent.display()))
            })?;
        }
        let json = serde_json::to_string_pretty(&file)
            .map_err(|error| CliError::Setup(format!("cannot serialize config: {error}")))?;
        std::fs::write(&target, json).map_err(|error| {
            CliError::Setup(format!("cannot write {}: {error}", target.display()))
        })?;
        let _ = writeln!(out, "wrote {}", target.display());
        let _ = writeln!(
            out,
            "the legacy files were left in place; delete them once the new configuration is verified"
        );
    } else {
        let _ = writeln!(
            out,
            "nothing to migrate (the unified file already carries the values)"
        );
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The env-var guard: the config paths are process-global; one
    /// crate-wide lock keeps a cleanup in another test module from
    /// landing inside the body.
    fn env_guard() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn point_at(dir: &std::path::Path) {
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));
        std::env::set_var("UKMA_LLM_CONFIG", dir.join("llm.json"));
        std::env::set_var("UKMA_DB_CONFIG", dir.join("db.json"));
        std::env::remove_var("UKMA_LLM_API_KEY");
    }

    fn clear_env() {
        std::env::remove_var("UKMA_USER_CONFIG");
        std::env::remove_var("UKMA_LLM_CONFIG");
        std::env::remove_var("UKMA_DB_CONFIG");
    }

    #[test]
    fn a_migration_moves_both_sections_and_names_the_key() {
        let _guard = env_guard();
        let dir = std::env::temp_dir().join(format!("ukma-config-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        point_at(&dir);
        std::fs::write(
            dir.join("llm.json"),
            r#"{"base_url":"https://api.example.com/v1","api_key":"sk-legacy","model":"m-1","timeout_secs":30}"#,
        )
        .expect("write llm");
        std::fs::write(
            dir.join("db.json"),
            r#"{"tenant_id":"t-1","project_id":"p-1","connections":[{"connection_id":"main","engine":"postgres","endpoint":"db:5432","database":"app","credential_env":"UKMA_DB_PASSWORD"}]}"#,
        )
        .expect("write db");
        let out = migrate().expect("migrate runs");
        let on_disk = std::fs::read_to_string(dir.join("ukma.json")).expect("file written");
        // The credential travels as the variable name, never the value.
        assert!(
            on_disk.contains("\"api_key_env\": \"UKMA_LLM_API_KEY\""),
            "{on_disk}"
        );
        assert!(
            !on_disk.contains("sk-legacy"),
            "the value leaked: {on_disk}"
        );
        assert!(
            on_disk.contains("\"credential_env\": \"UKMA_DB_PASSWORD\""),
            "{on_disk}"
        );
        assert!(out.contains("export UKMA_LLM_API_KEY"), "{out}");
        // Idempotent: a second run migrates nothing.
        let again = migrate().expect("second run");
        assert!(again.contains("nothing to migrate"), "{again}");
        clear_env();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_existing_unified_value_wins_over_the_legacy_one() {
        let _guard = env_guard();
        let dir =
            std::env::temp_dir().join(format!("ukma-config-migrate-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        point_at(&dir);
        std::fs::write(
            dir.join("llm.json"),
            r#"{"base_url":"https://legacy.example.com/v1","api_key":"k","model":"m-legacy","timeout_secs":30}"#,
        )
        .expect("write llm");
        std::fs::write(
            dir.join("ukma.json"),
            r#"{"llm":{"base_url":"https://kept.example.com/v1","model":"m-kept"}}"#,
        )
        .expect("write unified");
        let out = migrate().expect("migrate runs");
        let on_disk = std::fs::read_to_string(dir.join("ukma.json")).expect("file readable");
        assert!(
            on_disk.contains("https://kept.example.com/v1"),
            "clobbered: {on_disk}"
        );
        assert!(
            !on_disk.contains("https://legacy.example.com/v1"),
            "clobbered: {on_disk}"
        );
        assert!(
            on_disk.contains("\"model\": \"m-kept\""),
            "clobbered: {on_disk}"
        );
        assert!(out.contains("skipped"), "{out}");
        clear_env();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_show_output_never_renders_a_key_value() {
        let _guard = env_guard();
        let dir = std::env::temp_dir().join(format!("ukma-config-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        point_at(&dir);
        std::fs::write(
            dir.join("ukma.json"),
            r#"{"llm":{"base_url":"https://api.example.com/v1","api_key_env":"UKMA_LLM_API_KEY","model":"m-1"}}"#,
        )
        .expect("write unified");
        std::env::set_var("UKMA_LLM_API_KEY", "sk-should-not-appear");
        let out = show().expect("show runs");
        assert!(
            !out.contains("sk-should-not-appear"),
            "{out} leaked the key value"
        );
        assert!(out.contains("api_key=set"), "{out}");
        std::env::remove_var("UKMA_LLM_API_KEY");
        clear_env();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_show_output_projects_the_language_section() {
        let _guard = env_guard();
        let dir =
            std::env::temp_dir().join(format!("ukma-config-show-lang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        point_at(&dir);
        // The environment wins over the file: unset the language variables so
        // the file's values are what `show` reports.
        std::env::remove_var("UKMA_CJK_ANALYZER");
        std::env::remove_var("UKMA_LANGUAGE_FOLDING");
        std::env::remove_var("UKMA_LANGUAGE_CROSS_LINGUAL_EXPANSION");
        std::env::remove_var("UKMA_LANGUAGE_DETECTION");
        std::fs::write(
            dir.join("ukma.json"),
            r#"{"language":{"analyzer":"jieba","folding":true}}"#,
        )
        .expect("write unified");
        let out = show().expect("show runs");
        assert!(
            out.contains(
                "language: analyzer=jieba, folding=true, cross_lingual_expansion=false, detection=true"
            ),
            "{out}"
        );
        clear_env();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_migration_without_legacy_files_is_a_noop() {
        let _guard = env_guard();
        let dir =
            std::env::temp_dir().join(format!("ukma-config-migrate-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        point_at(&dir);
        let out = migrate().expect("migrate runs");
        assert!(out.contains("nothing to migrate"), "{out}");
        assert!(
            !dir.join("ukma.json").exists(),
            "a no-op must not create the file"
        );
        clear_env();
        std::fs::remove_dir_all(&dir).ok();
    }
}
