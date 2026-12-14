//! `ukma llm-setup` — the model provider wizard.
//!
//! Configures the LLM endpoint that the gateway, the extraction service and the
//! chat stream all read. It is deliberately separate from `ukma model`, which
//! provisions the *embedding* models (ONNX lookup tables and runtime); this
//! wizard is for the *generation* endpoint (an OpenAI-compatible chat
//! provider).
//!
//! The wizard is flag-driven so it works in a script and in a test, and it
//! degrades honestly: with no flags it reports what is currently configured
//! (the key masked), and `--check` is the only network call. The result is
//! written to a JSON config file the server and the SDK read, so one wizard
//! run wires every consumer at once.
//!
//! The API key is never printed: `--show` and every report mask it, because a
//! wizard that echoes a credential into a terminal is a leak (log hygiene,
//! INV-18 / S11-S01).

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The environment variable that names the LLM config file.
pub const ENV_LLM_CONFIG: &str = "UKMA_LLM_CONFIG";

/// The generation endpoint, as the wizard and the runtime both see it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmConfig {
    /// The OpenAI-compatible base URL (e.g. `https://api.openai.com/v1`).
    pub base_url: String,
    /// The API credential. Never rendered in any report.
    pub api_key: String,
    /// The model id (e.g. `gpt-4o-mini`).
    pub model: String,
    /// The per-call timeout, in seconds.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

/// The default per-call timeout, matching the runtime's.
fn default_timeout_secs() -> u64 {
    120
}

impl LlmConfig {
    /// Whether every field a call needs is present.
    pub fn complete(&self) -> bool {
        !self.base_url.trim().is_empty()
            && !self.api_key.trim().is_empty()
            && !self.model.trim().is_empty()
    }

    /// The config with the credential masked, for a report.
    pub fn masked(&self) -> String {
        format!(
            "base_url={}, api_key=***, model={}, timeout_secs={}",
            self.base_url, self.model, self.timeout_secs
        )
    }
}

/// A well-known provider preset, for `--list-presets`.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    /// The preset name.
    pub name: &'static str,
    /// The base URL template.
    pub base_url: &'static str,
    /// A representative model id.
    pub model: &'static str,
    /// The environment variable the credential comes from.
    pub key_env: &'static str,
}

/// The presets the wizard knows, in a stable order.
pub const PRESETS: [Preset; 5] = [
    Preset {
        name: "openai",
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        key_env: "OPENAI_API_KEY",
    },
    Preset {
        name: "deepseek",
        base_url: "https://api.deepseek.com/v1",
        model: "deepseek-chat",
        key_env: "DEEPSEEK_API_KEY",
    },
    Preset {
        name: "anthropic",
        base_url: "https://api.anthropic.com/v1",
        model: "claude-3-5-sonnet",
        key_env: "ANTHROPIC_API_KEY",
    },
    Preset {
        name: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        model: "openrouter/auto",
        key_env: "OPENROUTER_API_KEY",
    },
    Preset {
        name: "local",
        base_url: "http://127.0.0.1:11434/v1",
        model: "local-model",
        key_env: "UKMA_LLM_API_KEY",
    },
];

/// The config file path: `UKMA_LLM_CONFIG` else `~/.ukma/llm.json`.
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

/// Read the config file. A missing or malformed file is `None`, not an error,
/// because "not configured yet" is a state the wizard reports, not a failure.
pub fn read_llm_config(path: &PathBuf) -> Option<LlmConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<LlmConfig>(&text).ok()
}

/// `ukma llm-setup`.
///
/// - `--list-presets`: print the preset table and exit.
/// - `--show` (or no write flags): print the current config, masked.
/// - flags (`--base-url`, `--api-key`, `--model`, `--timeout-secs`,
///   `--config`): merge over the existing config and write the file.
/// - `--check`: after a write (or on the existing config), probe the endpoint.
pub fn llm_setup(parsed: &crate::Parsed) -> Result<String, crate::CliError> {
    if parsed.llm_list_presets {
        return Ok(presets_table());
    }
    let path = parsed
        .llm_config
        .clone()
        .map(PathBuf::from)
        .unwrap_or_else(llm_config_path);
    let show_only = is_show_only(parsed);
    let mut out = String::new();

    // The effective config: the file's config, with the write flags merged over
    // it (a write never wipes a field the operator did not pass).
    let mut effective = read_llm_config(&path).unwrap_or_default();
    if !show_only {
        if let Some(value) = &parsed.llm_base_url {
            effective.base_url = value.clone();
        }
        if let Some(value) = &parsed.llm_api_key {
            effective.api_key = value.clone();
        }
        if let Some(value) = &parsed.llm_model {
            effective.model = value.clone();
        }
        if let Some(value) = parsed.llm_timeout_secs {
            effective.timeout_secs = value;
        }
    }

    // Show mode: report the current state and exit (no write, no probe).
    if show_only {
        if read_llm_config(&path).is_none() && effective == LlmConfig::default() {
            let _ = writeln!(
                &mut out,
                "no LLM configured ({}); run `ukma llm-setup --base-url ... --api-key ... --model ...`",
                path.display()
            );
            return Ok(out);
        }
        let _ = writeln!(&mut out, "current LLM config ({}):", path.display());
        let _ = writeln!(&mut out, "  {}", effective.masked());
        let status = if effective.complete() {
            "complete"
        } else {
            "incomplete (missing base_url, api_key or model)"
        };
        let _ = writeln!(&mut out, "  status: {status}");
        return Ok(out);
    }

    // Write mode: persist the merged config.
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            crate::CliError::Setup(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    let json = serde_json::to_string_pretty(&effective)
        .map_err(|error| crate::CliError::Setup(format!("cannot serialize config: {error}")))?;
    std::fs::write(&path, json).map_err(|error| {
        crate::CliError::Setup(format!("cannot write {}: {error}", path.display()))
    })?;
    let _ = writeln!(&mut out, "wrote LLM config to {}", path.display());
    let _ = writeln!(&mut out, "  {}", effective.masked());
    if !effective.complete() {
        let _ = writeln!(
            &mut out,
            "  status: incomplete (missing base_url, api_key or model)"
        );
        let _ = writeln!(
            &mut out,
            "  (run `ukma llm-setup --check` once complete to probe the endpoint)"
        );
    } else if parsed.llm_check {
        let _ = writeln!(&mut out, "  check: {}", check_endpoint(&effective));
    }

    Ok(out)
}

/// Whether this invocation is show-only: `--show`, or no write flag at all.
/// A show never writes the file and never probes the endpoint.
fn is_show_only(parsed: &crate::Parsed) -> bool {
    parsed.llm_show
        || (parsed.llm_base_url.is_none()
            && parsed.llm_api_key.is_none()
            && parsed.llm_model.is_none()
            && parsed.llm_timeout_secs.is_none())
}

/// `--list-presets`: a table of the known providers.
fn presets_table() -> String {
    let mut out = String::new();
    let _ = writeln!(
        &mut out,
        "{:<12} {:<40} {:<20} {}",
        "NAME", "BASE URL", "MODEL", "KEY ENV"
    );
    for preset in PRESETS {
        let _ = writeln!(
            &mut out,
            "{:<12} {:<40} {:<20} {}",
            preset.name, preset.base_url, preset.model, preset.key_env
        );
    }
    out
}

/// `--check`: probe the endpoint. A GET to `{base_url}/models` with the
/// credential; any 2xx is reachable. The key is never rendered.
fn check_endpoint(config: &LlmConfig) -> String {
    let endpoint = format!("{}/models", config.base_url.trim_end_matches('/'));
    match ureq::get(&endpoint)
        .set("Authorization", &format!("Bearer {}", config.api_key))
        .call()
    {
        Ok(response) => {
            if (200..300).contains(&response.status()) {
                format!("reachable (HTTP {})", response.status())
            } else {
                format!("unreachable (HTTP {})", response.status())
            }
        }
        Err(_) => "unreachable (transport)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        // A per-test tag: the suite runs tests in parallel, so a single shared
        // path would let one test clobber another's file mid-run.
        let dir = std::env::temp_dir().join(format!("ukma-llm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("llm-{}-{}.json", std::process::id(), tag));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn a_round_trip_keeps_every_field() {
        let path = temp_path("round-trip");
        let config = LlmConfig {
            base_url: "https://example.com/v1".into(),
            api_key: "secret".into(),
            model: "a-model".into(),
            timeout_secs: 45,
        };
        let json = serde_json::to_string(&config).expect("serialized");
        std::fs::write(&path, json).expect("wrote");
        let read = read_llm_config(&path).expect("read back");
        assert_eq!(read, config);
    }

    #[test]
    fn a_masked_config_never_shows_the_key() {
        let config = LlmConfig {
            base_url: "https://example.com/v1".into(),
            api_key: "super-secret-key".into(),
            model: "a-model".into(),
            timeout_secs: 45,
        };
        let masked = config.masked();
        assert!(
            !masked.contains("super-secret-key"),
            "{masked} leaked the key"
        );
        assert!(masked.contains("***"), "{masked} did not mask the key");
        assert!(masked.contains("a-model"), "{masked} lost the model");
    }

    #[test]
    fn a_missing_file_is_none_not_an_error() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        assert!(read_llm_config(&path).is_none());
    }

    #[test]
    fn a_malformed_file_is_none_not_an_error() {
        let path = temp_path("malformed");
        std::fs::write(&path, "{not json").expect("wrote");
        assert!(read_llm_config(&path).is_none());
    }

    #[test]
    fn completeness_requires_all_three_fields() {
        let mut config = LlmConfig::default();
        assert!(!config.complete());
        config.base_url = "https://x".into();
        assert!(!config.complete());
        config.api_key = "k".into();
        assert!(!config.complete());
        config.model = "m".into();
        assert!(config.complete());
    }

    #[test]
    fn the_presets_are_stable_and_known() {
        assert_eq!(PRESETS.len(), 5);
        assert_eq!(PRESETS[0].name, "openai");
        assert!(PRESETS.iter().all(|preset| !preset.base_url.is_empty()));
    }
}
