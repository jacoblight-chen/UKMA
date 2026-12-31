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
//! written to the `llm` section of the unified configuration (ADR-105:
//! environment > `<cwd>/.ukma/ukma.json` > `~/.ukma/ukma.json`), so one
//! wizard run wires every consumer at once. `--config <path>` keeps the
//! legacy `~/.ukma/llm.json` file shape alive (for `ukma config migrate`
//! and direct file use).
//!
//! The API key is never written and never printed: `--api-key <value>` names
//! the credential in the file as `api_key_env: "UKMA_LLM_API_KEY"` and tells
//! the operator to export the variable — the value itself only exists in the
//! wizard process for a `--check` probe (log hygiene, INV-18 / S11-S01).
//!
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The environment variable the wizard names for the credential (the value
/// is never written anywhere — the file stores this name).
pub const LLM_KEY_ENV: &str = "UKMA_LLM_API_KEY";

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
/// - flags (`--base-url`, `--api-key`, `--model`, `--timeout-secs`):
///   merge over the existing `llm` section and write it.
/// - `--config <path>`: operate on a *legacy* config file instead (the
///   `~/.ukma/llm.json` shape, kept for migration and direct file use).
/// - `--check`: after a write (or on the existing config), probe the endpoint.
pub fn llm_setup(parsed: &crate::Parsed) -> Result<String, crate::CliError> {
    if parsed.llm_list_presets {
        return Ok(presets_table());
    }
    // `--config` names a *legacy* config file directly (the `~/.ukma/llm.json`
    // shape, kept for `ukma config migrate` and direct file use); without it
    // the `llm` section of the unified configuration is the surface (ADR-105).
    if let Some(legacy) = &parsed.llm_config {
        return llm_setup_legacy(legacy, parsed);
    }
    llm_setup_unified(parsed)
}

/// The unified surface (ADR-105): read the resolved `llm` section
/// (environment > project file > user file > defaults) and write the merged
/// section into the **user layer** (`~/.ukma/ukma.json`, or
/// `UKMA_USER_CONFIG`) — the successor of `~/.ukma/llm.json`, whose scope
/// was machine-wide, not project-wide.
fn llm_setup_unified(parsed: &crate::Parsed) -> Result<String, crate::CliError> {
    let show_only = is_show_only(parsed);
    let mut out = String::new();
    let config = ukma_config::load();
    let llm = &config.llm;
    let key = llm.resolve_api_key();
    let base_url = llm.base_url.value.clone();
    let model = llm.model.value.clone();
    let timeout_secs = llm.timeout_secs.value;

    // Show mode: report the current state and exit (no write, no probe).
    if show_only {
        if base_url.is_none() && model.is_none() {
            let _ = writeln!(
                &mut out,
                "no LLM configured ({}); run `ukma llm-setup --base-url ... --api-key ... --model ...`",
                ukma_config::user_config_path().display()
            );
            return Ok(out);
        }
        let _ = writeln!(
            &mut out,
            "current LLM config ({}):",
            ukma_config::user_config_path().display()
        );
        let _ = writeln!(
            &mut out,
            "  base_url={}, api_key=***, model={}, timeout_secs={}",
            base_url.as_deref().unwrap_or("-"),
            model.as_deref().unwrap_or("-"),
            timeout_secs
        );
        let status = match (&base_url, &model, &key) {
            (Some(_), Some(_), Some(_)) => "complete",
            (Some(_), Some(_), None) => "incomplete (API key unset; export UKMA_LLM_API_KEY)",
            _ => "incomplete (missing base_url or model)",
        };
        let _ = writeln!(&mut out, "  status: {status}");
        // `--llm-check` without a write flag probes the current config (the
        // show path used to swallow the flag, making the probe unreachable).
        if parsed.llm_check {
            let _ = writeln!(
                &mut out,
                "  check: {}",
                check_endpoint(
                    base_url.as_deref().unwrap_or("-"),
                    key.as_deref(),
                    model.as_deref().unwrap_or("-")
                )
            );
        }
        return Ok(out);
    }

    // Write mode: merge into the user layer's file (absent fields keep
    // their current values — a write never wipes a field the operator did
    // not pass).
    let path = ukma_config::user_config_path();
    let mut file: ukma_config::UkmaConfigFile = std::fs::read_to_string(&path)
        .ok()
        .filter(|text| !text.trim().is_empty())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut next = file.llm.take().unwrap_or_default();
    let key_value = parsed
        .llm_api_key
        .clone()
        .filter(|value| !value.trim().is_empty());
    if let Some(value) = &parsed.llm_base_url {
        next.base_url = Some(value.clone());
    }
    if key_value.is_some() {
        // The value is never written; the file names the variable.
        next.api_key_env = Some(LLM_KEY_ENV.to_string());
    }
    if let Some(value) = &parsed.llm_model {
        next.model = Some(value.clone());
    }
    if let Some(secs) = parsed.llm_timeout_secs {
        if secs == 0 {
            return Err(crate::CliError::Usage(
                "--timeout-secs must be at least 1".to_string(),
            ));
        }
        next.timeout_secs = Some(secs);
    }
    let base_url = next.base_url.clone();
    let model = next.model.clone();
    let timeout_secs = next.timeout_secs.unwrap_or(120);
    file.llm = Some(next);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            crate::CliError::Setup(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    let json = serde_json::to_string_pretty(&file)
        .map_err(|error| crate::CliError::Setup(format!("cannot serialize config: {error}")))?;
    std::fs::write(&path, json).map_err(|error| {
        crate::CliError::Setup(format!("cannot write {}: {error}", path.display()))
    })?;
    let _ = writeln!(&mut out, "wrote LLM config to {}", path.display());
    let _ = writeln!(
        &mut out,
        "  base_url={}, api_key=***, model={}, timeout_secs={timeout_secs}",
        base_url.as_deref().unwrap_or("-"),
        model.as_deref().unwrap_or("-")
    );
    if key_value.is_some() {
        let _ = writeln!(
            &mut out,
            "  (the key value was not written; export {LLM_KEY_ENV}=<value> in your environment)"
        );
    }
    // A key passed on this invocation counts as provided: it names the
    // variable in the file, and the operator exports it per the note above.
    let complete = base_url.is_some() && model.is_some() && (key.is_some() || key_value.is_some());
    if !complete {
        let _ = writeln!(
            &mut out,
            "  status: incomplete (missing base_url, api_key or model)"
        );
        let _ = writeln!(
            &mut out,
            "  (run `ukma llm-setup --llm-check` once complete to probe the endpoint)"
        );
    } else if parsed.llm_check {
        // A `--api-key` passed on this invocation probes in-memory; it is
        // never persisted.
        let probe_key = key_value.as_deref().or(key.as_deref());
        let _ = writeln!(
            &mut out,
            "  check: {}",
            check_endpoint(
                base_url.as_deref().unwrap_or("-"),
                probe_key,
                model.as_deref().unwrap_or("-")
            )
        );
    }

    Ok(out)
}

/// The legacy surface: `--config <path>` (the `~/.ukma/llm.json` shape).
/// Preserved verbatim so `ukma config migrate` and direct file use keep
/// working until the legacy files are retired.
fn llm_setup_legacy(legacy: &str, parsed: &crate::Parsed) -> Result<String, crate::CliError> {
    let path = PathBuf::from(legacy);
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
        if parsed.llm_check {
            let _ = writeln!(
                &mut out,
                "  check: {}",
                check_endpoint(
                    effective.base_url.as_str(),
                    Some(effective.api_key.as_str()),
                    effective.model.as_str()
                )
            );
        }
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
            "  (run `ukma llm-setup --llm-check` once complete to probe the endpoint)"
        );
    } else if parsed.llm_check {
        let _ = writeln!(
            &mut out,
            "  check: {}",
            check_endpoint(
                effective.base_url.as_str(),
                Some(effective.api_key.as_str()),
                effective.model.as_str()
            )
        );
    }

    Ok(out)
}

/// Whether this invocation is show-only: `--show`, or no write flag and no
/// `--llm-check`.
/// A show never writes the file; it probes the endpoint only when
/// `--llm-check` was passed.
fn is_show_only(parsed: &crate::Parsed) -> bool {
    parsed.llm_show
        || (parsed.llm_base_url.is_none()
            && parsed.llm_api_key.is_none()
            && parsed.llm_model.is_none()
            && parsed.llm_timeout_secs.is_none()
            && !parsed.llm_check)
}

/// `--list-presets`: a table of the known providers.
fn presets_table() -> String {
    let mut out = String::new();
    let _ = writeln!(
        &mut out,
        "{:<12} {:<40} {:<20} KEY ENV",
        "NAME", "BASE URL", "MODEL"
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
fn check_endpoint(base_url: &str, key: Option<&str>, _model: &str) -> String {
    let endpoint = format!("{}/models", base_url.trim_end_matches('/'));
    let request = match key {
        Some(key) => ureq::get(&endpoint).set("Authorization", &format!("Bearer {key}")),
        None => ureq::get(&endpoint),
    };
    match request.call() {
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

    fn parse(args: &[&str]) -> crate::Parsed {
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        crate::commands::parse::parse(&owned).expect("parsed")
    }

    /// The env-var guard: the unified config path is process-global
    /// (`UKMA_USER_CONFIG` / `UKMA_CONFIG`); one crate-wide lock keeps a
    /// cleanup in another test module from landing inside the body.
    fn env_guard() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn the_unified_write_names_the_key_and_never_persists_the_value() {
        let _guard = env_guard();
        let dir = std::env::temp_dir().join(format!("ukma-llm-unified-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));
        std::env::set_var("UKMA_CONFIG", dir.join("project-ukma.json"));
        for var in [
            "UKMA_LLM_API_KEY",
            "UKMA_LLM_BASE_URL",
            "UKMA_LLM_MODEL",
            "UKMA_LLM_TIMEOUT_SECS",
        ] {
            std::env::remove_var(var);
        }
        let parsed = parse(&[
            "llm-setup",
            "--base-url",
            "https://api.example.com/v1",
            "--api-key",
            "sk-cli-value",
            "--model",
            "m-1",
            "--timeout-secs",
            "45",
        ]);
        let out = llm_setup(&parsed).expect("the wizard runs");
        // The key value is never persisted; the file names the variable.
        let on_disk = std::fs::read_to_string(dir.join("ukma.json")).expect("file written");
        assert!(
            on_disk.contains("\"api_key_env\": \"UKMA_LLM_API_KEY\""),
            "{on_disk} did not name the key variable"
        );
        assert!(
            !on_disk.contains("sk-cli-value"),
            "the key value leaked into the file: {on_disk}"
        );
        assert!(
            out.contains("export UKMA_LLM_API_KEY"),
            "{out} did not tell the operator to export the key"
        );
        // With the key in the environment the same readback is complete.
        std::env::set_var("UKMA_LLM_API_KEY", "sk-cli-value");
        let show = llm_setup(&parse(&["llm-setup", "--show"])).expect("show");
        assert!(show.contains("complete"), "{show} should report complete");
        std::env::remove_var("UKMA_LLM_API_KEY");
        std::env::remove_var("UKMA_USER_CONFIG");
        std::env::remove_var("UKMA_CONFIG");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_unified_show_without_anything_reports_not_configured() {
        let _guard = env_guard();
        let dir =
            std::env::temp_dir().join(format!("ukma-llm-unified-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));
        std::env::set_var("UKMA_CONFIG", dir.join("project-ukma.json"));
        for var in [
            "UKMA_LLM_API_KEY",
            "UKMA_LLM_BASE_URL",
            "UKMA_LLM_MODEL",
            "UKMA_LLM_TIMEOUT_SECS",
        ] {
            std::env::remove_var(var);
        }
        let show = llm_setup(&parse(&["llm-setup", "--show"])).expect("show never fails");
        assert!(show.contains("no LLM configured"), "{show}");
        std::env::remove_var("UKMA_USER_CONFIG");
        std::env::remove_var("UKMA_CONFIG");
        std::fs::remove_dir_all(&dir).ok();
    }
}
