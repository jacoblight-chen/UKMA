//! The host config-file surface behind the four system config operations
//! (SYS-49..52): `~/.ukma/llm.json` and `~/.ukma/db.json`.
//!
//! One rule per file:
//! - **`llm.json`** (`UKMA_LLM_CONFIG` overrides the path): the generation
//!   endpoint. The struct below mirrors the file shape `ukma llm-setup`
//!   writes and `LlmRuntime` reads *strictly* (no field defaults on
//!   `base_url` / `api_key` / `model`), so a partially written file reads
//!   as "not configured" here exactly as it does in the CLI — one file,
//!   one parse contract. Reads **mask** the credential: the wire view
//!   carries `api_key_set` plus the fixed mask `"***"`, never the secret.
//! - **`db.json`** (`UKMA_DB_CONFIG` overrides the path): the boot-time
//!   database connections, typed by [`database_intelligence::config`].
//!   Credential-free by construction — `deny_unknown_fields` makes a file
//!   carrying a `credential` field a parse error, so neither the read nor
//!   the write path can persist a secret.
//!
//! Writes take effect at the **next gateway boot**: the LLM runtime is a
//! process-wide `OnceLock` and the boot-time connections are auto-connected
//! once at startup. The wire view says so (`restart_required`), because a
//! config write that silently does nothing until restart is a trap.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The environment variable that names the LLM config file (the CLI's
/// `ENV_LLM_CONFIG`; duplicated here so the gateway does not depend on the
/// CLI crate — the value is the contract, not an implementation detail).
pub const ENV_LLM_CONFIG: &str = "UKMA_LLM_CONFIG";

/// The generation endpoint, as `ukma llm-setup` writes it. The field
/// strictness is deliberate (see the module docs): no `#[serde(default)]`
/// on the three string fields, so a partial file fails to parse exactly
/// as the CLI's `read_llm_config` fails.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmFileConfig {
    /// The OpenAI-compatible base URL (e.g. `https://api.openai.com/v1`).
    pub base_url: String,
    /// The API credential. Never rendered in any wire view or report.
    pub api_key: String,
    /// The model id (e.g. `gpt-4o-mini`).
    pub model: String,
    /// The per-call timeout, in seconds.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

/// The default per-call timeout, matching the CLI wizard's and the
/// runtime's.
fn default_timeout_secs() -> u64 {
    120
}

impl LlmFileConfig {
    /// Whether the credential is present (non-blank).
    pub fn api_key_set(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

/// The LLM config file path: `UKMA_LLM_CONFIG` else `~/.ukma/llm.json`.
pub fn llm_config_path() -> PathBuf {
    if let Some(path) = std::env::var(ENV_LLM_CONFIG)
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return PathBuf::from(path);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ukma").join("llm.json")
}

/// Read the LLM config file. A missing or malformed file is `None`, not an
/// error: "not configured yet" is a state the surface reports (the same
/// contract as the CLI's `read_llm_config`).
pub fn read_llm_config(path: &Path) -> Option<LlmFileConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<LlmFileConfig>(&text).ok()
}

/// Write the LLM config file (creating the parent directory). Pretty
/// JSON with a trailing newline — the shape `ukma llm-setup --show` and
/// the SDK read back.
pub fn write_llm_config(path: &Path, config: &LlmFileConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(config)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    std::fs::write(path, format!("{text}\n"))
}

/// Write the database boot config (the typed `DbConfig` — its
/// `deny_unknown_fields` means a serialised config can never carry a
/// credential, so this write path is credential-free by construction).
pub fn write_db_config(
    path: &Path,
    config: &database_intelligence::config::DbConfig,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(config)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    std::fs::write(path, format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_llm_file_reads_as_unconfigured_like_the_cli() {
        // The field strictness is the point: a file missing `model` must
        // not parse here when the CLI refuses it.
        let dir =
            std::env::temp_dir().join(format!("ukma-config-files-partial-{}", std::process::id()));
        let path = dir.join("llm.json");
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(&path, r#"{"base_url":"https://x/v1","api_key":"k"}"#)
            .expect("write partial");
        assert_eq!(read_llm_config(&path), None);

        // The complete shape parses, and the credential is only visible
        // through the boolean the wire view uses.
        std::fs::write(
            &path,
            r#"{"base_url":"https://x/v1","api_key":"k","model":"m","timeout_secs":30}"#,
        )
        .expect("write complete");
        let config = read_llm_config(&path).expect("complete file parses");
        assert_eq!(config.timeout_secs, 30);
        assert!(config.api_key_set());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_timeout_defaults_to_the_wizard_default() {
        let dir =
            std::env::temp_dir().join(format!("ukma-config-files-default-{}", std::process::id()));
        let path = dir.join("llm.json");
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(
            &path,
            r#"{"base_url":"https://x/v1","api_key":"k","model":"m"}"#,
        )
        .expect("write");
        let config = read_llm_config(&path).expect("parses");
        assert_eq!(config.timeout_secs, 120);
        std::fs::remove_dir_all(&dir).ok();
    }
}
