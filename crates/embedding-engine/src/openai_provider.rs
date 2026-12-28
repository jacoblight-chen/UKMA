//! OpenAI-compatible embedding API provider (§7.4).
//!
//! Supports any endpoint that speaks the OpenAI `/v1/embeddings` protocol:
//! OpenAI, Azure OpenAI, Ollama, vLLM, LM Studio, etc.
//!
//! Privacy: `RemoteWithEgressPolicy` — data leaves the process only when the
//! operator has explicitly configured an endpoint and key.

use crate::{EmbeddingError, EmbeddingPort, EmbeddingResult, ModelProfile, PrivacyPolicy};

/// An embedding provider that calls an OpenAI-compatible REST API.
#[derive(Debug, Clone)]
pub struct OpenAiProvider {
    base_url: String,
    api_key: String,
    model_name: String,
    dimension: usize,
}

impl OpenAiProvider {
    /// Create a new provider pointing at `base_url` (e.g. `https://api.openai.com/v1`).
    pub fn new(base_url: &str, api_key: &str, model_name: &str, dimension: usize) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model_name: model_name.to_string(),
            dimension,
        }
    }

    /// Build from the unified configuration (ADR-105): the `embedding`
    /// section, with `UKMA_EMBED_*` environment variables winning per field.
    /// Returns `MODEL_UNAVAILABLE` when the base URL is unset.
    pub fn from_env() -> EmbeddingResult<Self> {
        let config = ukma_config::load();
        let base_url =
            config
                .embedding
                .base_url
                .value
                .clone()
                .ok_or(EmbeddingError::ModelUnavailable {
                    profile_id: "openai".into(),
                })?;
        let api_key = config.resolve_embedding_api_key().unwrap_or_default();
        let model_name = config
            .embedding
            .model
            .value
            .clone()
            .unwrap_or_else(|| "text-embedding-3-small".to_string());
        let dimension = config.embedding.dimension.value.unwrap_or(1536) as usize;
        Ok(Self::new(&base_url, &api_key, &model_name, dimension))
    }

    /// The model profile this provider serves.
    pub fn profile(&self) -> ModelProfile {
        ModelProfile {
            profile_id: format!("openai-{}-{}", self.model_name, self.dimension),
            model_id: self.model_name.clone(),
            model_revision: "1".into(),
            digest: String::new(),
            tokenizer_revision: "openai-tok".into(),
            dimension: self.dimension,
            metric: storage_ports::Metric::Cosine,
            normalization: "l2".into(),
            language_support: vec!["*".into()],
            privacy_policy: PrivacyPolicy::RemoteWithEgressPolicy,
        }
    }

    /// Embed a single text via the API.
    fn embed_one(&self, text: &str) -> EmbeddingResult<Vec<f32>> {
        let body = serde_json::json!({
            "model": self.model_name,
            "input": text,
            "encoding_format": "float",
        });
        let url = format!("{}/embeddings", self.base_url);
        let response = ureq::post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .timeout(std::time::Duration::from_secs(30))
            .send_string(&body.to_string())
            .map_err(|e| EmbeddingError::InvalidArgument {
                field: "api_call",
                reason: format!("transport error: {e}"),
            })?;
        let raw: String = response
            .into_string()
            .map_err(|e| EmbeddingError::InvalidArgument {
                field: "api_response",
                reason: format!("read response: {e}"),
            })?;
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| EmbeddingError::InvalidArgument {
                field: "api_response",
                reason: format!("non-JSON response: {e}"),
            })?;
        let embedding = json["data"][0]["embedding"].as_array().ok_or_else(|| {
            EmbeddingError::InvalidArgument {
                field: "api_response",
                reason: "missing data[0].embedding array".into(),
            }
        })?;
        let vector: Vec<f32> = embedding
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as f32))
            .collect();
        if vector.len() != self.dimension {
            return Err(EmbeddingError::ModelProfileMismatch {
                detail: format!(
                    "API returned {} dimensions, expected {}",
                    vector.len(),
                    self.dimension
                ),
            });
        }
        Ok(vector)
    }
}

impl EmbeddingPort for OpenAiProvider {
    fn embed(&self, _profile_id: &str, texts: &[String]) -> EmbeddingResult<Vec<Vec<f32>>> {
        texts.iter().map(|t| self.embed_one(t)).collect()
    }

    fn model_available(&self, _profile_id: &str) -> bool {
        // A real availability check would ping the endpoint; we assume available
        // when constructed with a non-empty URL.
        !self.base_url.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_has_correct_shape() {
        let provider = OpenAiProvider::new(
            "https://api.openai.com/v1",
            "sk-test",
            "text-embedding-3-small",
            1536,
        );
        let profile = provider.profile();
        assert_eq!(profile.dimension, 1536);
        assert_eq!(
            profile.privacy_policy,
            PrivacyPolicy::RemoteWithEgressPolicy
        );
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn from_env_fails_when_unset() {
        std::env::remove_var("UKMA_EMBED_BASE_URL");
        assert!(OpenAiProvider::from_env().is_err());
    }
}
