//! The host config-file surface behind the four system config operations
//! (SYS-49..52). The live surface is the unified configuration (ADR-105):
//! the `[llm]` and `[db]` sections of `.ukma/ukma.json`, read via
//! [`ukma_config`] and written by [`database_intelligence::config`]
//! (`load_db_config` / `write_db_config`). These helpers keep the legacy
//! `~/.ukma/llm.json` / `~/.ukma/db.json` shape alive for `ukma config
//! migrate` (and for the `LlmFileConfig` wire type `system.llm_config_set`
//! still decodes).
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

use serde::{Deserialize, Serialize};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_type_is_strict_about_its_fields() {
        // The field strictness is the point: a partial shape (missing
        // `model`) must not parse — the wire type is the input contract
        // of `system.llm_config_set`.
        let dir =
            std::env::temp_dir().join(format!("ukma-config-files-partial-{}", std::process::id()));
        let path = dir.join("llm.json");
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(&path, r#"{"base_url":"https://x/v1","api_key":"k"}"#)
            .expect("write partial");
        assert!(serde_json::from_str::<LlmFileConfig>(
            &std::fs::read_to_string(&path).expect("read")
        )
        .is_err());

        // The complete shape parses, and the credential is only visible
        // through the boolean the wire view uses.
        std::fs::write(
            &path,
            r#"{"base_url":"https://x/v1","api_key":"k","model":"m","timeout_secs":30}"#,
        )
        .expect("write complete");
        let config: LlmFileConfig =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read"))
                .expect("complete shape parses");
        assert_eq!(config.timeout_secs, 30);
        assert!(!config.api_key.trim().is_empty());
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
        let config: LlmFileConfig =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parses");
        assert_eq!(config.timeout_secs, 120);
        std::fs::remove_dir_all(&dir).ok();
    }
}
