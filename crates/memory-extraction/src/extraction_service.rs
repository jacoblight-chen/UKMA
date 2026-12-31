//! Extraction orchestration (M9-S04, ADR-065).
//!
//! UNWIRED (2026-12-31, OP-C2): no production caller — `ExtractionService` is
//! built only by tests (the composition entry `extraction_service_from_env` is
//! called by a test too). A client extracts and submits `memory.extract`. See
//! `docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2.
//!
//! Turns conversation turns into *proposals* that `memory.extract` can record.
//! This is the only code path in the workspace that calls a model, and it is
//! deliberately outside `memory-domain`:
//!
//! - the domain validates and stores proposals, it never calls an LLM;
//! - a missing model configuration fails closed with `MODEL_UNAVAILABLE`;
//! - a failed extraction returns an error and produces no proposals, so the
//!   caller cannot accidentally write partial results.

use std::sync::Arc;

use intelligence_core::llm_provider::LlmProvider;
use memory_domain::domain::MemoryKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::memory_schema::{ExtractionConfig, MemoryTypeSchema};
use crate::react_extractor::{ExtractionError, ReactExtractor, TurnInput};

/// The canonical environment variable naming the model endpoint (the top
/// precedence layer of the unified configuration, ADR-105).
pub const ENV_BASE_URL: &str = "UKMA_LLM_BASE_URL";
/// The canonical environment variable naming the API key.
pub const ENV_API_KEY: &str = "UKMA_LLM_API_KEY";
/// The canonical environment variable naming the model.
pub const ENV_MODEL: &str = "UKMA_LLM_MODEL";

/// Where the model configuration came from. Recorded so a run is auditable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigSource {
    /// Read from the process environment.
    Environment,
    /// Supplied by the embedder of this crate (tests, CLI flags).
    Explicit,
}

/// Model configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractorConfig {
    /// Base URL of an OpenAI-compatible endpoint.
    pub base_url: String,
    /// API key. Never logged.
    pub api_key: String,
    /// Model id.
    pub model: String,
    /// Where the values came from.
    pub source: ConfigSource,
}

impl ExtractorConfig {
    /// Build from an explicit triple.
    pub fn explicit(base_url: &str, api_key: &str, model: &str) -> Self {
        Self {
            base_url: base_url.to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            source: ConfigSource::Explicit,
        }
    }

    /// Read the configuration from the unified configuration (ADR-105):
    /// environment (`UKMA_LLM_*`) > `.ukma/ukma.json` > defaults.
    ///
    /// Fails closed: a partial configuration is an error, never a silent
    /// fallback to a null model (ADR-065).
    pub fn from_env() -> Result<Self, ExtractionFailure> {
        let llm = &ukma_config::load().llm;
        let missing: Vec<&str> = [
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
        if !missing.is_empty() {
            return Err(ExtractionFailure::ModelUnavailable {
                detail: format!("missing {}", missing.join(", ")),
            });
        }
        let (base_url, api_key, model, _) = llm.resolve_endpoint().expect("all fields checked");
        Ok(Self {
            base_url,
            api_key,
            model,
            source: ConfigSource::Environment,
        })
    }

    /// Redacted rendering, safe for logs and error messages.
    pub fn redacted(&self) -> String {
        format!(
            "{} model={} key=*** (source={:?})",
            self.base_url, self.model, self.source
        )
    }
}

/// Why an extraction produced nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractionFailure {
    /// No usable model configuration.
    ModelUnavailable {
        /// Detail (never includes the key).
        detail: String,
    },
    /// The model call failed.
    Llm {
        /// Detail.
        detail: String,
    },
    /// The model answered, but nothing usable came back.
    Empty,
}

impl ExtractionFailure {
    /// The registered error code this failure maps to.
    pub fn code(&self) -> &'static str {
        match self {
            ExtractionFailure::ModelUnavailable { .. } => "MODEL_UNAVAILABLE",
            ExtractionFailure::Llm { .. } | ExtractionFailure::Empty => "EXTRACTION_FAILED",
        }
    }
}

impl std::fmt::Display for ExtractionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtractionFailure::ModelUnavailable { detail } => {
                write!(f, "model unavailable: {detail}")
            }
            ExtractionFailure::Llm { detail } => write!(f, "extraction failed: {detail}"),
            ExtractionFailure::Empty => write!(f, "the model produced no usable proposal"),
        }
    }
}

impl std::error::Error for ExtractionFailure {}

/// A proposal ready for `memory.extract`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryProposal {
    /// Memory kind to write on acceptance.
    pub kind: MemoryKind,
    /// Identity of the claim.
    pub key: String,
    /// Structured payload; `content` becomes the body.
    pub payload: Value,
    /// Model confidence in `[0, 1]`.
    pub confidence: f64,
}

/// The result of one extraction pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractionOutcome {
    /// Proposals in model order.
    pub proposals: Vec<MemoryProposal>,
    /// Model that produced them.
    pub model_id: String,
    /// Number of LLM calls.
    pub llm_calls: u32,
    /// Total tokens reported by the model.
    pub total_tokens: u64,
    /// Non-fatal warnings (schema skips, low confidence).
    pub warnings: Vec<String>,
}

impl ExtractionOutcome {
    /// Whether the pass produced anything worth recording.
    pub fn is_empty(&self) -> bool {
        self.proposals.is_empty()
    }
}

/// Extraction service: turns turns into proposals.
pub struct ExtractionService {
    extractor: ReactExtractor,
    model_id: String,
    config: ExtractionConfig,
}

impl ExtractionService {
    /// Build a service over an already-configured provider.
    pub fn new(llm: Arc<dyn LlmProvider>, config: ExtractionConfig) -> Self {
        let model_id = llm.id().to_string();
        Self {
            extractor: ReactExtractor::new(llm, config.clone()),
            model_id,
            config,
        }
    }

    /// Build from the environment, failing closed when unconfigured.
    ///
    /// The concrete provider is supplied by the caller so this crate stays
    /// free of vendor SDKs (ADR-003): only the endpoint configuration is read
    /// here.
    pub fn from_env(
        provider: impl FnOnce(&ExtractorConfig) -> Arc<dyn LlmProvider>,
        config: ExtractionConfig,
    ) -> Result<Self, ExtractionFailure> {
        let model = ExtractorConfig::from_env()?;
        Ok(Self::new(provider(&model), config))
    }

    /// The types this service will look for.
    pub fn schemas(&self) -> &[MemoryTypeSchema] {
        &self.config.schemas
    }

    /// Model id used for the proposals.
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// Extract proposals from a batch of turns.
    ///
    /// An empty batch is `Empty`, not a success with zero proposals, so a
    /// caller that records the outcome cannot mistake "nothing was read" for
    /// "nothing was there".
    pub fn extract(&self, turns: &[TurnInput]) -> Result<ExtractionOutcome, ExtractionFailure> {
        if turns.is_empty() {
            return Err(ExtractionFailure::Empty);
        }
        let result = self.extractor.extract(turns).map_err(|error| match error {
            ExtractionError::Llm(detail) => ExtractionFailure::Llm { detail },
            ExtractionError::NoExtractions => ExtractionFailure::Empty,
        })?;
        let mut proposals = Vec::with_capacity(result.memories.len());
        let mut warnings = result.warnings.clone();
        for (ordinal, memory) in result.memories.iter().enumerate() {
            match proposal_of(memory, ordinal) {
                Ok(proposal) => proposals.push(proposal),
                Err(reason) => warnings.push(reason),
            }
        }
        if proposals.is_empty() {
            return Err(ExtractionFailure::Empty);
        }
        Ok(ExtractionOutcome {
            proposals,
            model_id: self.model_id.clone(),
            llm_calls: result.llm_calls,
            total_tokens: result.total_tokens,
            warnings,
        })
    }
}

/// Derive the claim identity of an extraction.
///
/// The key must be stable across runs for the same fact, otherwise an update
/// would look like a create. The schema fields carry the natural identity per
/// kind, so they are used first; `kind:ordinal` is only a fallback.
fn proposal_of(
    memory: &crate::react_extractor::ExtractedMemory,
    ordinal: usize,
) -> Result<MemoryProposal, String> {
    let key = ["subject", "title", "event", "content"]
        .iter()
        .filter_map(|field| memory.payload.get(field).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(|value| value.chars().take(200).collect::<String>())
        .unwrap_or_else(|| format!("{}:{ordinal}", memory.kind.as_str()));
    if key.trim().is_empty() {
        return Err(format!("extraction {ordinal} has no usable key"));
    }
    Ok(MemoryProposal {
        kind: memory.kind,
        key,
        payload: memory.payload.clone(),
        confidence: memory.confidence.clamp(0.0, 1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatMessage, ChatResponse, ToolCall, ToolDefinition};

    /// A provider that answers with a fixed set of tool calls.
    struct MockLlm {
        calls: std::sync::atomic::AtomicUsize,
        tool_calls: Vec<ToolCall>,
    }

    impl MockLlm {
        fn new(tool_calls: Vec<ToolCall>) -> Self {
            Self {
                calls: std::sync::atomic::AtomicUsize::new(0),
                tool_calls,
            }
        }
    }

    impl LlmProvider for MockLlm {
        fn available(&self) -> bool {
            true
        }

        fn id(&self) -> &str {
            "mock-llm"
        }

        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> intelligence_core::llm_provider::LlmResult<ChatResponse> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ChatResponse {
                content: String::new(),
                tool_calls: self.tool_calls.clone(),
                prompt_tokens: Some(10),
                completion_tokens: Some(5),
            })
        }
    }

    fn turn() -> TurnInput {
        TurnInput {
            index: 0,
            user_message: "remember the sky is blue".into(),
            assistant_message: "noted".into(),
        }
    }

    fn semantic_call() -> ToolCall {
        ToolCall {
            name: "extract_semantic".into(),
            arguments: serde_json::json!({
                "subject": "the sky",
                "predicate": "is",
                "object": "blue",
                "content": "the sky is blue",
                "confidence": 0.9
            }),
        }
    }

    #[test]
    fn a_tool_call_becomes_a_proposal_keyed_on_its_subject() {
        let service = ExtractionService::new(
            Arc::new(MockLlm::new(vec![semantic_call()])),
            ExtractionConfig::default(),
        );
        let outcome = service.extract(&[turn()]).expect("extraction");
        assert_eq!(outcome.proposals.len(), 1);
        assert_eq!(outcome.proposals[0].kind, MemoryKind::Semantic);
        assert_eq!(outcome.proposals[0].key, "the sky");
        assert_eq!(outcome.model_id, "mock-llm");
        assert_eq!(outcome.llm_calls, 1);
        assert_eq!(outcome.total_tokens, 15);
    }

    #[test]
    fn an_empty_batch_is_a_failure_not_an_empty_success() {
        let service = ExtractionService::new(
            Arc::new(MockLlm::new(vec![semantic_call()])),
            ExtractionConfig::default(),
        );
        let error = service.extract(&[]).expect_err("no turns");
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn a_model_without_usable_output_is_a_failure() {
        let service = ExtractionService::new(
            Arc::new(MockLlm::new(Vec::new())),
            ExtractionConfig::default(),
        );
        let error = service.extract(&[turn()]).expect_err("nothing extracted");
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn a_low_confidence_extraction_is_dropped() {
        let mut call = semantic_call();
        call.arguments["confidence"] = serde_json::json!(0.1);
        let service = ExtractionService::new(
            Arc::new(MockLlm::new(vec![call])),
            ExtractionConfig::default(),
        );
        let error = service.extract(&[turn()]).expect_err("dropped");
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn a_partial_configuration_fails_closed() {
        temp_env_remove();
        let error = ExtractorConfig::from_env().expect_err("unconfigured");
        assert_eq!(error.code(), "MODEL_UNAVAILABLE");
        assert!(error.to_string().contains(ENV_BASE_URL));
    }

    #[test]
    fn the_rendered_config_never_contains_the_key() {
        let config = ExtractorConfig::explicit("http://localhost:11434/v1", "sk-secret", "qwen");
        let rendered = config.redacted();
        assert!(!rendered.contains("sk-secret"), "{rendered}");
        assert!(rendered.contains("qwen"));
    }

    fn temp_env_remove() {
        for name in [ENV_BASE_URL, ENV_API_KEY, ENV_MODEL] {
            std::env::remove_var(name);
        }
    }
}
