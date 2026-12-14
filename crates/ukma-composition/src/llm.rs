//! LLM autonomy (S11-S01, ADR-090).
//!
//! One process-wide LLM runtime, built from the environment:
//! - `UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL` ??the
//!   OpenAI-compatible endpoint (the same variables the extraction service
//!   has always used);
//! - `UKMA_LLM_TIMEOUT_SECS` ??per-call timeout (default 120s).
//!
//! An unconfigured process stays on the existing fail-closed paths: no
//! consolidation port, the heuristic planner, the deterministic compiler,
//! `MODEL_UNAVAILABLE` where a model was expected. When configured, the
//! runtime serves one shared provider to every consumer (extraction,
//! consolidation, planning, compilation), so a process never talks to two
//! different models and a timeout is set once.
//!
//! The API key never appears in any report, note, or error message.

use std::sync::{Arc, OnceLock};
#[cfg(feature = "openai")]
use std::time::Duration;

#[cfg(feature = "openai")]
use intelligence_core::llm_provider::OpenAiLlm;
use intelligence_core::llm_provider::{ChatMessage, LlmProvider, LlmResult, ToolDefinition};
use memory_extraction::{
    ExtractionFailure, ExtractionService, ENV_API_KEY, ENV_BASE_URL, ENV_MODEL,
};

/// The LLM config file shape: `(base_url, api_key, model, timeout_secs)`;
/// a missing or empty field is `None`.
type LlmConfigFile = (Option<String>, Option<String>, Option<String>, Option<u64>);

/// Environment variable naming the per-call timeout in seconds.
pub const ENV_TIMEOUT_SECS: &str = "UKMA_LLM_TIMEOUT_SECS";

/// The default per-call timeout.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// Phase 12 S04 (ADR-104): the opt-in flag that routes the model port
/// through the local gateway proxy (default off; the S11-S01 direct
/// path is unchanged when it is unset or anything but `1`).
pub const ENV_LLM_VIA_GATEWAY: &str = "UKMA_LLM_VIA_GATEWAY";
/// The issued gateway key secret (the credential for the arm). Never
/// rendered in any report, note, or error (log hygiene, INV-18).
pub const ENV_GATEWAY_KEY: &str = "UKMA_GATEWAY_KEY";
/// The gateway proxy port.
pub const ENV_GATEWAY_PORT: &str = "UKMA_GATEWAY_PORT";
/// The default gateway proxy port.
pub const DEFAULT_GATEWAY_PORT: u16 = 8787;

/// One process-wide LLM runtime.
///
/// `provider` is `None` when the process is unconfigured; the note then says
/// which variables are missing (never the values).
#[derive(Default)]
pub struct LlmRuntime {
    provider: Option<Arc<dyn LlmProvider>>,
}

impl LlmRuntime {
    /// Build from the environment. Never fails: a missing configuration is an
    /// honest "unwired", which is what the fail-closed paths expect.
    pub fn from_env() -> Self {
        // Phase 12 S04 (ADR-104): the opt-in arm routes the model port
        // through the local gateway proxy (base URL = the loopback
        // proxy, credential = the issued gateway key). Off by default;
        // when it does not resolve, the S11-S01 direct path below is
        // taken unchanged.
        if let Some((base_url, model)) = Self::via_gateway_config() {
            if let Some(key) = std::env::var(ENV_GATEWAY_KEY)
                .ok()
                .filter(|value| !value.trim().is_empty())
            {
                #[cfg(feature = "openai")]
                return Self {
                    provider: Some(Arc::new(OpenAiLlm::with_timeout(
                        &base_url,
                        &key,
                        &model,
                        Duration::from_secs(Self::env_timeout_secs()),
                    ))),
                };
                // A build without the adapter: the config stays unused and
                // the fail-closed paths below are intact.
                #[cfg(not(feature = "openai"))]
                let _ = (base_url, model, key);
            }
        }
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        // Fallback: when the environment is incomplete, the config file
        // (`UKMA_LLM_CONFIG` else `~/.ukma/llm.json`, written by
        // `ukma llm-setup`) fills the missing fields. The environment
        // wins per field, so a partial env plus a file still resolves.
        let (file_base, file_key, file_model, file_timeout) =
            Self::config_file().unwrap_or_default();
        // The timeout is only consumed by the openai adapter; acknowledge it in
        // a build without that feature so the destructure stays warning-free.
        #[cfg(not(feature = "openai"))]
        let _ = file_timeout;
        let base_url = read(ENV_BASE_URL)
            .or(file_base)
            .filter(|value| !value.trim().is_empty());
        let api_key = read(ENV_API_KEY)
            .or(file_key)
            .filter(|value| !value.trim().is_empty());
        let model = read(ENV_MODEL)
            .or(file_model)
            .filter(|value| !value.trim().is_empty());
        if base_url.is_none() || api_key.is_none() || model.is_none() {
            return Self { provider: None };
        }
        #[cfg(feature = "openai")]
        {
            let timeout_secs = std::env::var(ENV_TIMEOUT_SECS)
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .filter(|secs| *secs >= 1)
                .or(file_timeout)
                .unwrap_or(DEFAULT_TIMEOUT_SECS);
            Self {
                provider: Some(Arc::new(OpenAiLlm::with_timeout(
                    base_url.as_ref().unwrap(),
                    api_key.as_ref().unwrap(),
                    model.as_ref().unwrap(),
                    Duration::from_secs(timeout_secs),
                ))),
            }
        }
        // A build without the openai adapter cannot serve a provider: the
        // fail-closed paths stay intact (ADR-065), and the capabilities block
        // says "unwired" instead of naming a model that does not exist.
        #[cfg(not(feature = "openai"))]
        {
            Self { provider: None }
        }
    }

    /// The LLM config file fallback: `UKMA_LLM_CONFIG` else
    /// `~/.ukma/llm.json` (the file `ukma llm-setup` writes). Returns
    /// `(base_url, api_key, model, timeout_secs)`; missing or empty fields
    /// are `None`. A missing or malformed file is `None` (an honest
    /// "no config"), never an error ??the fail-closed paths expect that.
    fn config_file() -> Option<LlmConfigFile> {
        let path = std::env::var("UKMA_LLM_CONFIG")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(|home| {
                        std::path::PathBuf::from(home)
                            .join(".ukma")
                            .join("llm.json")
                    })
            })?;
        let content = std::fs::read_to_string(&path).ok()?;
        let value = serde_json::from_str::<serde_json::Value>(&content).ok()?;
        let field = |name: &str| -> Option<String> {
            value
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .filter(|text| !text.trim().is_empty())
        };
        let timeout = value
            .get("timeout_secs")
            .and_then(serde_json::Value::as_u64)
            .filter(|secs| *secs >= 1);
        Some((field("base_url"), field("api_key"), field("model"), timeout))
    }

    /// Build around an already-configured provider (tests, embedders).
    pub fn with_provider(provider: Arc<dyn LlmProvider>) -> Self {
        Self {
            provider: Some(provider),
        }
    }

    /// The resolved via-gateway configuration (ADR-104). `Some` only
    /// when `UKMA_LLM_VIA_GATEWAY=1` AND the gateway key AND the model
    /// are set; the key itself is never returned (log hygiene, INV-18) ??    /// only the loopback base URL and the model. `None` keeps the
    /// S11-S01 direct path.
    pub fn via_gateway_config() -> Option<(String, String)> {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        if read(ENV_LLM_VIA_GATEWAY).as_deref() != Some("1") {
            return None;
        }
        if read(ENV_GATEWAY_KEY).is_none() || read(ENV_MODEL).is_none() {
            return None;
        }
        let port = read(ENV_GATEWAY_PORT)
            .and_then(|value| value.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_GATEWAY_PORT);
        Some((
            format!("http://127.0.0.1:{port}/v1"),
            read(ENV_MODEL).unwrap(),
        ))
    }

    /// The shared provider, when configured.
    pub fn provider(&self) -> Option<Arc<dyn LlmProvider>> {
        self.provider.clone()
    }

    /// The convenience for the SSE chat surface: a single-user-message request
    /// streamed through the configured provider, or `None` when no provider is
    /// configured. Callers degrade to an honest `llm_unavailable` signal rather
    /// than fabricating a stream. The model is the one the provider was built
    /// with (the runtime does not keep separate credentials, so a per-call model
    /// override is not offered here).
    pub fn chat_stream(
        &self,
        prompt: &str,
    ) -> Option<Box<dyn Iterator<Item = LlmResult<String>> + Send>> {
        let provider = self.provider.as_ref()?;
        let messages = vec![ChatMessage::user(prompt)];
        let tools = Vec::<ToolDefinition>::new();
        provider.chat_stream(&messages, &tools, None, None).ok()
    }

    /// The process-wide usage recorder, when the audit is enabled. Resolved
    /// once (lazily, from the environment) and shared; `None` when the audit
    /// is disabled or no log path can be resolved. Callers record token
    /// counts and latency here; a failed write is best-effort (see the
    /// recorder) and never fails a model call.
    pub fn usage_recorder(&self) -> Option<Arc<crate::usage::UsageRecorder>> {
        static RESOLVED: OnceLock<Option<Arc<crate::usage::UsageRecorder>>> = OnceLock::new();
        RESOLVED
            .get_or_init(|| crate::usage::UsageRecorder::from_env().map(Arc::new))
            .clone()
    }

    /// The effective per-call timeout in seconds (env-driven, default 120).
    pub fn timeout_secs(&self) -> u64 {
        Self::env_timeout_secs()
    }

    fn env_timeout_secs() -> u64 {
        std::env::var(ENV_TIMEOUT_SECS)
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|secs| *secs >= 1)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
    }

    /// Whether the runtime serves a provider.
    pub fn is_wired(&self) -> bool {
        self.provider.is_some()
    }

    /// The provider's stable id, when configured.
    pub fn provider_id(&self) -> Option<String> {
        self.provider
            .as_ref()
            .map(|provider| provider.id().to_string())
    }

    /// An honest note for the unwired state: which variables are missing.
    /// Never includes their values.
    pub fn missing_vars(&self) -> Option<Vec<&'static str>> {
        let missing: Vec<&'static str> = [ENV_BASE_URL, ENV_API_KEY, ENV_MODEL]
            .into_iter()
            .filter(|name| {
                std::env::var(name)
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .is_none()
            })
            .collect();
        if self.is_wired() || missing.is_empty() {
            None
        } else {
            Some(missing)
        }
    }

    /// Build the extraction service over the shared provider.
    ///
    /// Fails closed with `MODEL_UNAVAILABLE` naming the missing variables ??    /// the same code an unconfigured `ExtractorConfig::from_env` produces, so
    /// callers do not need a second translation.
    pub fn extraction_service(&self) -> Result<ExtractionService, ExtractionFailure> {
        match self.provider() {
            Some(provider) => Ok(ExtractionService::new(
                provider,
                memory_extraction::ExtractionConfig::default(),
            )),
            None => Err(ExtractionFailure::ModelUnavailable {
                detail: match self.missing_vars() {
                    Some(missing) => format!("missing {}", missing.join(", ")),
                    None => "model configuration".to_string(),
                },
            }),
        }
    }

    /// The wire block for `system.capabilities` (T7).
    pub fn capabilities(&self) -> serde_json::Value {
        if let Some(provider) = self.provider.as_ref() {
            serde_json::json!({
                "status": "wired",
                "provider": provider.id(),
                "model": std::env::var(ENV_MODEL).ok().filter(|value| !value.trim().is_empty()),
                "timeout_secs": std::env::var(ENV_TIMEOUT_SECS)
                    .ok()
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .unwrap_or(DEFAULT_TIMEOUT_SECS),
            })
        } else {
            let mut block = serde_json::json!({
                "status": "unwired",
            });
            if let Some(missing) = self.missing_vars() {
                block["note"] = serde_json::json!(format!("missing {}", missing.join(", ")));
            }
            block
        }
    }
}

static LLM_RUNTIME: OnceLock<LlmRuntime> = OnceLock::new();

/// The process-wide runtime (built once, from the environment).
pub fn llm_runtime() -> &'static LlmRuntime {
    LLM_RUNTIME.get_or_init(LlmRuntime::from_env)
}

/// Install a scripted runtime (tests). A second installation is a no-op:
/// the process-wide runtime is built once, like the storage runtime.
pub fn install_llm_runtime(runtime: LlmRuntime) -> &'static LlmRuntime {
    let _ = LLM_RUNTIME.set(runtime);
    llm_runtime()
}

// ---------------------------------------------------------------------------
// VLM (vision-language model) runtime ??multimodal memory.
//
// Mirrors `LlmRuntime` for the vision path. Kept on separate variables
// (`UKMA_VLM_*`) because a deployment often routes vision to a different
// model / endpoint than the text model. An unconfigured process stays on
// the fail-closed path (`available() == false`); the API key never appears
// in any report, note, or error message.
// ---------------------------------------------------------------------------

#[cfg(feature = "openai")]
use intelligence_core::vlm_provider::OpenAiVlm;
use intelligence_core::vlm_provider::VlmProvider;

/// Environment variable naming the VLM base URL.
pub const ENV_VLM_BASE_URL: &str = "UKMA_VLM_BASE_URL";
/// Environment variable naming the VLM API key.
pub const ENV_VLM_API_KEY: &str = "UKMA_VLM_API_KEY";
/// Environment variable naming the VLM model.
pub const ENV_VLM_MODEL: &str = "UKMA_VLM_MODEL";

/// One process-wide VLM runtime.
#[derive(Default)]
pub struct VlmRuntime {
    provider: Option<Arc<dyn VlmProvider>>,
}

impl VlmRuntime {
    /// Build from the environment. Never fails: a missing configuration is an
    /// honest "unwired".
    pub fn from_env() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        let base_url = read(ENV_VLM_BASE_URL);
        let api_key = read(ENV_VLM_API_KEY);
        let model = read(ENV_VLM_MODEL);
        if base_url.is_none() || model.is_none() {
            return Self { provider: None };
        }
        #[cfg(feature = "openai")]
        {
            let timeout_secs = std::env::var(ENV_TIMEOUT_SECS)
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .filter(|secs| *secs >= 1)
                .unwrap_or(DEFAULT_TIMEOUT_SECS);
            Self {
                provider: Some(Arc::new(OpenAiVlm::with_timeout(
                    base_url.as_ref().unwrap(),
                    api_key.as_ref().unwrap_or(&String::new()),
                    model.as_ref().unwrap(),
                    Duration::from_secs(timeout_secs),
                ))),
            }
        }
        #[cfg(not(feature = "openai"))]
        {
            let _ = (base_url, api_key, model);
            Self { provider: None }
        }
    }

    /// Build around an already-configured provider (tests, embedders).
    pub fn with_provider(provider: Arc<dyn VlmProvider>) -> Self {
        Self {
            provider: Some(provider),
        }
    }

    /// The shared provider, when configured.
    pub fn provider(&self) -> Option<Arc<dyn VlmProvider>> {
        self.provider.clone()
    }

    /// Whether the runtime serves a provider.
    pub fn is_wired(&self) -> bool {
        self.provider.is_some()
    }

    /// The provider's stable id, when configured.
    pub fn provider_id(&self) -> Option<String> {
        self.provider
            .as_ref()
            .map(|provider| provider.id().to_string())
    }

    /// An honest note for the unwired state: which variables are missing.
    /// Never includes their values.
    pub fn missing_vars(&self) -> Option<Vec<&'static str>> {
        let missing: Vec<&'static str> = [ENV_VLM_BASE_URL, ENV_VLM_MODEL]
            .into_iter()
            .filter(|name| {
                std::env::var(name)
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .is_none()
            })
            .collect();
        if self.is_wired() || missing.is_empty() {
            None
        } else {
            Some(missing)
        }
    }

    /// The wire block for `system.capabilities`.
    pub fn capabilities(&self) -> serde_json::Value {
        if let Some(provider) = self.provider.as_ref() {
            serde_json::json!({
                "status": "wired",
                "provider": provider.id(),
            })
        } else {
            let mut block = serde_json::json!({
                "status": "unwired",
            });
            if let Some(missing) = self.missing_vars() {
                block["note"] = serde_json::json!(format!("missing {}", missing.join(", ")));
            }
            block
        }
    }
}

static VLM_RUNTIME: OnceLock<VlmRuntime> = OnceLock::new();

/// The process-wide VLM runtime (built once, from the environment).
pub fn vlm_runtime() -> &'static VlmRuntime {
    VLM_RUNTIME.get_or_init(VlmRuntime::from_env)
}

/// Install a scripted VLM runtime (tests). A second installation is a no-op.
pub fn install_vlm_runtime(runtime: VlmRuntime) -> &'static VlmRuntime {
    let _ = VLM_RUNTIME.set(runtime);
    vlm_runtime()
}

#[cfg(all(test, feature = "openai"))]
mod config_file_tests {
    use super::LlmRuntime;

    /// The config file fills the fields the environment leaves unset.
    #[test]
    fn a_config_file_fills_missing_env_fields() {
        let path =
            std::env::temp_dir().join(format!("ukma-composition-llm-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            r#"{"base_url":"https://example.com/v1","api_key":"k","model":"m","timeout_secs":33}"#,
        )
        .expect("wrote config");
        let previous = std::env::var("UKMA_LLM_CONFIG");
        std::env::set_var("UKMA_LLM_CONFIG", &path);
        for name in [
            "UKMA_LLM_BASE_URL",
            "UKMA_LLM_API_KEY",
            "UKMA_LLM_MODEL",
            "UKMA_LLM_VIA_GATEWAY",
        ] {
            std::env::remove_var(name);
        }
        let runtime = LlmRuntime::from_env();
        assert!(
            runtime.provider().is_some(),
            "the config file should resolve a provider"
        );
        // Cleanup: restore the environment and remove the file.
        std::env::set_var("UKMA_LLM_CONFIG", "C:\\does-not-exist-ukma-test.json");
        match previous {
            std::result::Result::Ok(value) => std::env::set_var("UKMA_LLM_CONFIG", value),
            std::result::Result::Err(_) => std::env::remove_var("UKMA_LLM_CONFIG"),
        }
        let _ = std::fs::remove_file(&path);
    }
}
