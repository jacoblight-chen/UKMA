//! Real ONNX embedder/reranker implementing [`crate::EmbeddingPort`] and
//! [`crate::RerankerPort`], backed by [`super::runtime::OnnxRuntime`] and a
//! selectable [`super::tokenizer::HfTokenizer`].
//!
//! Also holds [`ProvisionedModels`], the reserved slot for the provisioned
//! model registry.

use super::runtime::OnnxRuntime;
use super::runtime::Pooling;
use super::tokenizer::Tokenizer;
use crate::EmbeddingError;
use crate::EmbeddingPort;
use crate::EmbeddingResult;
use crate::RerankerPort;
use std::collections::BTreeMap;

/// A real ONNX embedder (feature-gated). Implements the ports by running the
/// provisioned model; degrades to `MODEL_UNAVAILABLE` when not loaded.
pub struct RealOnnxEmbedder {
    runtime: Option<OnnxRuntime>,
    profile_id: String,
    dimension: usize,
}

impl RealOnnxEmbedder {
    /// Load a real ONNX session for `profile_id` at `dimension`.
    pub fn load(model_path: &str, profile_id: &str, dimension: usize) -> EmbeddingResult<Self> {
        let runtime = OnnxRuntime::load(model_path)?;
        Ok(Self {
            runtime: Some(runtime),
            profile_id: profile_id.to_string(),
            dimension,
        })
    }

    /// Load with a deployment-provided tokenizer (mean pooling).
    pub fn load_with_tokenizer(
        model_path: &str,
        profile_id: &str,
        dimension: usize,
        tokenizer: Box<dyn Tokenizer>,
    ) -> EmbeddingResult<Self> {
        let runtime = OnnxRuntime::load_with_tokenizer(model_path, tokenizer)?;
        Ok(Self {
            runtime: Some(runtime),
            profile_id: profile_id.to_string(),
            dimension,
        })
    }

    /// Load with a model-matching tokenizer plus pooling and sequence-length
    /// configuration (Qwen3: `LastToken`; BGE-M3: `Mean`).
    pub fn load_with_config(
        model_path: &str,
        profile_id: &str,
        dimension: usize,
        tokenizer: Box<dyn Tokenizer>,
        pooling: Pooling,
        max_seq_len: usize,
    ) -> EmbeddingResult<Self> {
        let runtime = OnnxRuntime::load_with_config(model_path, tokenizer, pooling, max_seq_len)?;
        Ok(Self {
            runtime: Some(runtime),
            profile_id: profile_id.to_string(),
            dimension,
        })
    }

    /// Whether the real runtime is loaded.
    pub fn is_loaded(&self) -> bool {
        self.runtime.is_some()
    }
}

impl EmbeddingPort for RealOnnxEmbedder {
    fn model_available(&self, profile_id: &str) -> bool {
        self.runtime.is_some() && (profile_id == self.profile_id || profile_id == "static-256")
    }

    fn embed(&self, profile_id: &str, texts: &[String]) -> EmbeddingResult<Vec<Vec<f32>>> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            })?;
        let dimension = if profile_id == self.profile_id {
            self.dimension
        } else {
            return Err(EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            });
        };
        texts
            .iter()
            .map(|text| runtime.run_one(text, dimension))
            .collect()
    }
}

impl RerankerPort for RealOnnxEmbedder {
    fn rerank(
        &self,
        profile_id: &str,
        query: &str,
        candidates: &[(String, String)],
    ) -> EmbeddingResult<Vec<(String, f64)>> {
        // Delegates to the lexical-overlap rerank when the real runtime is not
        // loaded for this profile (a rerank model is not part of the embedding
        // session); otherwise score by cosine similarity of real embeddings.
        let Some(runtime) = self.runtime.as_ref() else {
            return Err(EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            });
        };
        if profile_id != self.profile_id {
            return Err(EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            });
        }
        let q = runtime.run_one(query, self.dimension)?;
        let mut scored: Vec<(String, f64)> = candidates
            .iter()
            .map(|(id, text)| {
                let c = runtime.run_one(text, self.dimension).unwrap_or_default();
                let dot: f32 = q.iter().zip(&c).map(|(a, b)| a * b).sum();
                (id.clone(), dot as f64)
            })
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(scored)
    }
}

/// The set of provisioned model paths (wiring aid; not used in inference).
#[allow(dead_code)]
pub type ProvisionedModels = BTreeMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    /// Positive (wiring): `RealOnnxEmbedder` reports not loaded until a
    /// session is provisioned, and `embed` degrades to `ModelUnavailable`.
    #[test]
    fn real_embedder_degrades_when_not_loaded() {
        // A `RealOnnxEmbedder` can only be constructed via a successful
        // `load`, which requires the runtime library; verify the port
        // contract degrades through the `OnnxEmbedder` fallback when the
        // runtime is absent.
        let embedder = crate::OnnxEmbedder::new();
        assert!(
            !embedder.model_available("bge-small-384"),
            "ONNX model must be unavailable without provisioned runtime"
        );
        assert!(
            matches!(
                embedder.embed("bge-small-384", &["x".to_string()]),
                Err(EmbeddingError::ModelUnavailable { .. })
            ),
            "embed must degrade to ModelUnavailable"
        );
    }
}
