//! LLM autonomy (S11-S01, ADR-090, ADR-105).
//!
//! One process-wide LLM runtime, built from the unified configuration
//! (environment > `.ukma/ukma.json` > defaults):
//! - `UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL` /
//!   `UKMA_LLM_TIMEOUT_SECS` ?? the OpenAI-compatible endpoint; the file
//!   layer is the `[llm]` section, with the API key named (never written)
//!   via `api_key_env`;
//! - `UKMA_LLM_TIMEOUT_SECS` ?? per-call timeout (default 120s).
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
use intelligence_core::llm_provider::ChatResponse;
#[cfg(feature = "openai")]
use intelligence_core::llm_provider::OpenAiLlm;
use intelligence_core::llm_provider::{ChatMessage, LlmProvider, LlmResult, ToolDefinition};
use memory_extraction::{
    ExtractionFailure, ExtractionService, ENV_API_KEY, ENV_BASE_URL, ENV_MODEL,
};

/// Environment variable naming the per-call timeout in seconds.
pub const ENV_TIMEOUT_SECS: &str = "UKMA_LLM_TIMEOUT_SECS";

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
    /// Build from the unified configuration (ADR-105). Never fails: a
    /// missing configuration is an honest "unwired", which is what the
    /// fail-closed paths expect.
    pub fn from_env() -> Self {
        let config = ukma_config::load();
        let llm = &config.llm;
        // Phase 12 S04 (ADR-104): the opt-in arm routes the model port
        // through the local gateway proxy (base URL = the loopback
        // proxy, credential = the issued gateway key). Off by default;
        // when it does not resolve, the S11-S01 direct path below is
        // taken unchanged.
        if let Some((base_url, model)) = Self::via_gateway_config() {
            if let Some(key) = llm.resolve_gateway_key() {
                #[cfg(feature = "openai")]
                return Self {
                    provider: Some(metered(Arc::new(OpenAiLlm::with_timeout(
                        &base_url,
                        &key,
                        &model,
                        Duration::from_secs(Self::env_timeout_secs()),
                    )))),
                };
                // A build without the adapter: the config stays unused and
                // the fail-closed paths below are intact.
                #[cfg(not(feature = "openai"))]
                let _ = (base_url, model, key);
            }
        }
        // Environment > file: `llm` is already resolved per field by
        // `ukma_config` (the `[llm]` section of `.ukma/ukma.json`, the
        // API key named — never written — via `api_key_env`).
        let Some((base_url, api_key, model, timeout_secs)) = llm.resolve_endpoint() else {
            return Self { provider: None };
        };
        #[cfg(feature = "openai")]
        {
            Self {
                provider: Some(metered(Arc::new(OpenAiLlm::with_timeout(
                    &base_url,
                    &api_key,
                    &model,
                    Duration::from_secs(timeout_secs),
                )))),
            }
        }
        // A build without the openai adapter cannot serve a provider: the
        // fail-closed paths stay intact (ADR-065), and the capabilities block
        // says "unwired" instead of naming a model that does not exist.
        #[cfg(not(feature = "openai"))]
        {
            let _ = (base_url, api_key, model, timeout_secs);
            Self { provider: None }
        }
    }

    /// Build around an already-configured provider (tests, embedders).
    pub fn with_provider(provider: Arc<dyn LlmProvider>) -> Self {
        Self {
            provider: Some(provider),
        }
    }

    /// The resolved via-gateway configuration (ADR-104, ADR-105). `Some`
    /// only when `UKMA_LLM_VIA_GATEWAY=1` (or `[llm] via_gateway = "1"`)
    /// AND the gateway key AND the model are set; the key itself is never
    /// returned (log hygiene, INV-18) ?? only the loopback base URL and
    /// the model. `None` keeps the S11-S01 direct path.
    pub fn via_gateway_config() -> Option<(String, String)> {
        let config = ukma_config::load();
        let llm = &config.llm;
        if llm.via_gateway.value.as_deref() != Some("1") {
            return None;
        }
        if llm.resolve_gateway_key().is_none() || llm.model.value.is_none() {
            return None;
        }
        Some((
            format!("http://127.0.0.1:{}/v1", llm.gateway_port.value),
            llm.model.value.clone().unwrap_or_default(),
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
        usage_recorder()
    }

    /// The effective per-call timeout in seconds (config-driven, default 120).
    pub fn timeout_secs(&self) -> u64 {
        Self::env_timeout_secs()
    }

    fn env_timeout_secs() -> u64 {
        ukma_config::load().llm.timeout_secs.value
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

    /// An honest note for the unwired state: which settings are missing.
    /// Never includes their values. The names are the canonical
    /// environment variables (the top precedence layer, ADR-105).
    pub fn missing_vars(&self) -> Option<Vec<&'static str>> {
        let llm = &ukma_config::load().llm;
        let missing: Vec<&'static str> = [
            (
                ENV_BASE_URL,
                llm.base_url.value.as_deref().is_none_or(str::is_empty),
            ),
            (ENV_API_KEY, llm.resolve_api_key().is_none()),
            (
                ENV_MODEL,
                llm.model.value.as_deref().is_none_or(str::is_empty),
            ),
        ]
        .into_iter()
        .filter(|(_, missing)| *missing)
        .map(|(name, _)| name)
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
        let config = ukma_config::load();
        if let Some(provider) = self.provider.as_ref() {
            serde_json::json!({
                "status": "wired",
                "provider": provider.id(),
                "model": config.llm.model.value.clone().filter(|value| !value.trim().is_empty()),
                "timeout_secs": config.llm.timeout_secs.value,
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

/// The process-wide usage recorder (resolved once from the environment).
pub fn usage_recorder() -> Option<Arc<crate::usage::UsageRecorder>> {
    static RESOLVED: OnceLock<Option<Arc<crate::usage::UsageRecorder>>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| crate::usage::UsageRecorder::from_env().map(Arc::new))
        .clone()
}

/// Wrap a provider so every model call is recorded in the usage audit.
///
/// The wrapper is the single choke point: every consumer (extraction,
/// consolidation, planning, chat, compilation) goes through `LlmRuntime`,
/// so the audit sees all of them without each caller remembering to record.
#[cfg(feature = "openai")]
fn metered(provider: Arc<dyn LlmProvider>) -> Arc<dyn LlmProvider> {
    match usage_recorder() {
        Some(recorder) => Arc::new(MeteredLlm {
            inner: provider,
            recorder,
        }),
        // Audit disabled / unavailable: the provider is used as-is.
        None => provider,
    }
}

/// A provider decorator that records one [`crate::usage::UsageEntry`] per call
/// (operation, provider id, token counts when reported, wall time).
///
/// Log hygiene (INV-18): only the counts and the provider id are recorded —
/// never a message, a completion, or a credential.
#[cfg(feature = "openai")]
struct MeteredLlm {
    inner: Arc<dyn LlmProvider>,
    recorder: Arc<crate::usage::UsageRecorder>,
}

#[cfg(feature = "openai")]
impl MeteredLlm {
    fn record(
        &self,
        operation: &str,
        latency_ms: u128,
        prompt: Option<u64>,
        completion: Option<u64>,
    ) {
        let entry = crate::usage::UsageEntry::new(operation, latency_ms)
            .with_provider(self.inner.id())
            .with_tokens(prompt, completion);
        let _ = self.recorder.record(&entry);
    }
}

#[cfg(feature = "openai")]
impl LlmProvider for MeteredLlm {
    fn chat(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        let started = std::time::Instant::now();
        let result = self.inner.chat(messages, tools, max_tokens, temperature);
        let latency = started.elapsed().as_millis();
        match &result {
            Ok(response) => self.record(
                "chat",
                latency,
                response.prompt_tokens,
                response.completion_tokens,
            ),
            Err(_) => self.record("chat", latency, None, None),
        }
        result
    }

    fn chat_stream(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<Box<dyn Iterator<Item = LlmResult<String>> + Send>> {
        let started = std::time::Instant::now();
        let inner = self
            .inner
            .chat_stream(messages, tools, max_tokens, temperature)?;
        Ok(Box::new(MeteredStream {
            inner,
            started,
            recorder: Arc::clone(&self.recorder),
            provider: self.inner.id().to_string(),
            recorded: false,
        }))
    }

    fn available(&self) -> bool {
        self.inner.available()
    }

    fn id(&self) -> &str {
        self.inner.id()
    }
}

/// Counts a streamed call once, when the stream ends or errors (the token
/// counts of a stream are not reported by the provider, so only the latency
/// is recorded).
#[cfg(feature = "openai")]
struct MeteredStream {
    inner: Box<dyn Iterator<Item = LlmResult<String>> + Send>,
    started: std::time::Instant,
    recorder: Arc<crate::usage::UsageRecorder>,
    provider: String,
    recorded: bool,
}

#[cfg(feature = "openai")]
impl Iterator for MeteredStream {
    type Item = LlmResult<String>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.inner.next() {
            Some(item) => {
                if item.is_err() && !self.recorded {
                    self.recorded = true;
                    let entry = crate::usage::UsageEntry::new(
                        "chat_stream",
                        self.started.elapsed().as_millis(),
                    )
                    .with_provider(self.provider.clone());
                    let _ = self.recorder.record(&entry);
                }
                Some(item)
            }
            None => {
                if !self.recorded {
                    self.recorded = true;
                    let entry = crate::usage::UsageEntry::new(
                        "chat_stream",
                        self.started.elapsed().as_millis(),
                    )
                    .with_provider(self.provider.clone());
                    let _ = self.recorder.record(&entry);
                }
                None
            }
        }
    }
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
    /// Build from the unified configuration (ADR-105). Never fails: a
    /// missing configuration is an honest "unwired".
    pub fn from_env() -> Self {
        let config = ukma_config::load();
        let vlm = &config.vlm;
        let Some(base_url) = vlm.base_url.value.clone() else {
            return Self { provider: None };
        };
        let Some(model) = vlm
            .model
            .value
            .clone()
            .filter(|value| !value.trim().is_empty())
        else {
            return Self { provider: None };
        };
        // The vision path shares the text timeout (one process, one timeout
        // set); the API key is named, never written (ADR-105).
        let api_key = config.resolve_vlm_api_key();
        #[cfg(feature = "openai")]
        {
            Self {
                provider: Some(Arc::new(OpenAiVlm::with_timeout(
                    &base_url,
                    api_key.as_deref().unwrap_or(""),
                    &model,
                    Duration::from_secs(config.llm.timeout_secs.value),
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

    /// An honest note for the unwired state: which settings are missing.
    /// Never includes their values. The names are the canonical
    /// environment variables (the top precedence layer, ADR-105). The
    /// model has a default (`gpt-4o-mini`), so it is never "missing".
    pub fn missing_vars(&self) -> Option<Vec<&'static str>> {
        let vlm = &ukma_config::load().vlm;
        let missing: Vec<&'static str> = [(
            ENV_VLM_BASE_URL,
            vlm.base_url.value.as_deref().is_none_or(str::is_empty),
        )]
        .into_iter()
        .filter(|(_, missing)| *missing)
        .map(|(name, _)| name)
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

    /// ADR-105: the `[llm]` section of the unified config file fills the
    /// fields the environment leaves unset; the API key is named
    /// (`api_key_env`), never written.
    #[test]
    fn the_unified_config_file_fills_missing_env_fields() {
        // The `UKMA_USER_CONFIG` write is process-global: without the
        // crate-wide lock a parallel fail-closed test (e.g. the extraction
        // one in `lib.rs`) would read this test's config and not fail.
        let _env_guard = crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = std::env::temp_dir().join(format!("ukma-composition-llm-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("ukma.json");
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            r#"{"llm":{"base_url":"https://example.com/v1","model":"m","api_key_env":"UKMA_TEST_UNIFIED_LLM_KEY"}}"#,
        )
        .expect("wrote config");
        let previous_user = std::env::var("UKMA_USER_CONFIG");
        let previous_key = std::env::var("UKMA_TEST_UNIFIED_LLM_KEY");
        std::env::set_var("UKMA_USER_CONFIG", &path);
        std::env::set_var("UKMA_TEST_UNIFIED_LLM_KEY", "k");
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
        match previous_user {
            std::result::Result::Ok(value) => std::env::set_var("UKMA_USER_CONFIG", value),
            std::result::Result::Err(_) => std::env::remove_var("UKMA_USER_CONFIG"),
        }
        match previous_key {
            std::result::Result::Ok(value) => std::env::set_var("UKMA_TEST_UNIFIED_LLM_KEY", value),
            std::result::Result::Err(_) => std::env::remove_var("UKMA_TEST_UNIFIED_LLM_KEY"),
        }
        let _ = std::fs::remove_file(&path);
    }
}
