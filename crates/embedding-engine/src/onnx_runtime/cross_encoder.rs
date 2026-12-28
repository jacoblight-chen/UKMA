//! True cross-encoder reranker session (FC-C3, FMA §5.1).
//!
//! Consumes a sequence-classification ONNX graph — the shape
//! `optimum-cli export onnx --task sequence-classification` produces for
//! `bge-reranker-v2-m3` (`input_ids` / `attention_mask` / `token_type_ids`
//! → `logits [batch, 1]`) — by pair-encoding query and document through the
//! [`Tokenizer`] pair seam and running one session per candidate.
//!
//! This is the consumer the FC-C3 ledger entry named: before it, the only
//! `RerankerPort` implementations scored by embedding inner product or
//! lexical overlap, and the provisioned sequence-classification graph had no
//! UKMA consumer. The graph emits a raw logit; the relevance score here is
//! the logistic squash of that logit (sentence-transformers `CrossEncoder`
//! convention), so scores land in `(0, 1)` and sort best-first.
//!
//! FP16 outputs are read natively (`half`); FP32 graphs are read as-is.

use super::runtime::OnnxRuntime;
use super::tokenizer::Tokenizer;
use crate::EmbeddingError;
use crate::EmbeddingResult;
use crate::RerankerPort;
use ort::session::Session;
use ort::value::{DynTensor, DynValue, Tensor};
use std::sync::Mutex;

/// A real cross-encoder reranker (feature `onnx`): one provisioned
/// sequence-classification session, pair-encoding per candidate.
pub struct RealOnnxReranker {
    session: Mutex<Session>,
    tokenizer: Box<dyn Tokenizer>,
    profile_id: String,
    max_seq_len: usize,
    /// Declared graph input names, captured at load (the run loop must not
    /// re-borrow the session to ask).
    input_names: Vec<String>,
}

impl std::fmt::Debug for RealOnnxReranker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealOnnxReranker")
            .field("profile_id", &self.profile_id)
            .field("max_seq_len", &self.max_seq_len)
            .finish_non_exhaustive()
    }
}

impl RealOnnxReranker {
    /// Open the sequence-classification graph at `model_path` with the
    /// deployment-provided tokenizer and context window.
    pub fn load(
        model_path: &str,
        profile_id: &str,
        tokenizer: Box<dyn Tokenizer>,
        max_seq_len: usize,
    ) -> EmbeddingResult<Self> {
        let session = OnnxRuntime::open_session(model_path)?;
        let input_names: Vec<String> = session
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        if !input_names.iter().any(|name| name == "input_ids") {
            return Err(EmbeddingError::InvalidArgument {
                field: "model",
                reason: format!(
                    "`{model_path}` declares inputs {input_names:?}; a cross-encoder reranker \
                     session requires a sequence-classification graph with `input_ids`"
                ),
            });
        }
        if session.outputs().is_empty() {
            return Err(EmbeddingError::InvalidArgument {
                field: "model",
                reason: format!("`{model_path}` declares no outputs; there is no score to read"),
            });
        }
        Ok(Self {
            session: Mutex::new(session),
            tokenizer,
            profile_id: profile_id.to_string(),
            max_seq_len: max_seq_len.max(1),
            input_names,
        })
    }

    /// One pair-encoded candidate score in `(0, 1)` (logistic squash of the
    /// graph logit).
    fn score_pair(&self, query: &str, document: &str) -> EmbeddingResult<f64> {
        let pair = self
            .tokenizer
            .tokenize_pair(query, document, self.max_seq_len);
        if pair.ids.is_empty() {
            return Err(EmbeddingError::InvalidArgument {
                field: "candidates",
                reason: "the (query, document) pair encodes to an empty token sequence; a \
                         cross-encoder score over no tokens is never fabricated"
                    .to_string(),
            });
        }
        let mut session = self
            .session
            .lock()
            .map_err(|_| EmbeddingError::InvalidArgument {
                field: "session",
                reason: "session lock poisoned".to_string(),
            })?;
        let mut inputs: Vec<(String, DynTensor)> = Vec::new();
        let mut push = |name: &str, data: Vec<i64>| -> EmbeddingResult<()> {
            let tensor = Tensor::<i64>::from_array(([1_i64, data.len() as i64], data))
                .map_err(|e| EmbeddingError::InvalidArgument {
                    field: "tensor",
                    reason: e.to_string(),
                })?
                .upcast();
            inputs.push((name.to_string(), tensor));
            Ok(())
        };
        push("input_ids", pair.ids)?;
        for name in &self.input_names {
            match name.as_str() {
                "input_ids" => {}
                "attention_mask" => push(name, pair.attention_mask.clone())?,
                "token_type_ids" => push(name, pair.token_type_ids.clone())?,
                other => {
                    return Err(EmbeddingError::InvalidArgument {
                        field: "model",
                        reason: format!(
                            "graph declares input `{other}` which the pair-encoding protocol \
                             cannot provide"
                        ),
                    })
                }
            }
        }
        let outputs = session
            .run(inputs)
            .map_err(|e| EmbeddingError::InvalidArgument {
                field: "run",
                reason: e.to_string(),
            })?;
        // The pinned export names its output `logits`; any other single
        // output is used as-is (the graph *is* the scorer).
        let output = match outputs.get("logits") {
            Some(value) => value,
            None => &outputs[0],
        };
        let logit = extract_first(output)?;
        Ok(sigmoid(logit))
    }
}

impl RerankerPort for RealOnnxReranker {
    fn rerank(
        &self,
        profile_id: &str,
        query: &str,
        candidates: &[(String, String)],
    ) -> EmbeddingResult<Vec<(String, f64)>> {
        if profile_id != self.profile_id {
            return Err(EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            });
        }
        let mut scored: Vec<(String, f64)> = Vec::with_capacity(candidates.len());
        for (id, text) in candidates {
            let score = self.score_pair(query, text)?;
            scored.push((id.clone(), score));
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(scored)
    }
}

/// Logistic squash into `(0, 1)`.
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// The first element of a `logits` output, reading FP32 or FP16 tensors.
///
/// The pinned bge-reranker-v2-m3 export is an FP16 monolith, so its output
/// element type is FLOAT16; FP32 graphs (or a future re-export) read the
/// same way. Any other element type is a refusal, never a reinterpretation.
fn extract_first(value: &DynValue) -> EmbeddingResult<f64> {
    if let Ok((_, data)) = value.try_extract_tensor::<f32>() {
        return data.first().map(|v| f64::from(*v)).ok_or_else(|| {
            EmbeddingError::InvalidArgument {
                field: "logits",
                reason: "the logits output is empty".to_string(),
            }
        });
    }
    if let Ok((_, data)) = value.try_extract_tensor::<half::f16>() {
        return data.first().map(|v| f64::from(v.to_f32())).ok_or_else(|| {
            EmbeddingError::InvalidArgument {
                field: "logits",
                reason: "the logits output is empty".to_string(),
            }
        });
    }
    Err(EmbeddingError::InvalidArgument {
        field: "logits",
        reason: format!(
            "the logits output has element type {:?}; only FP32 and FP16 graphs are read",
            value.data_type()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tokenizer::WhitespaceTokenizer;
    use super::*;

    /// Failure path: without `ORT_LIB_LOCATION` the cross-encoder session
    /// degrades to `MODEL_UNAVAILABLE` — the same honest refusal the
    /// embedding runtime gives, never a lexical stand-in.
    ///
    /// The env var is removed **and restored** (see the runtime module's
    /// note): a persistent terminal's `ORT_LIB_LOCATION` is real deployment
    /// state, and an unrestored removal poisons every later test in the
    /// same process.
    #[test]
    fn load_without_runtime_library_degrades_to_model_unavailable() {
        let saved = std::env::var("ORT_LIB_LOCATION").ok();
        std::env::remove_var("ORT_LIB_LOCATION");
        let result = RealOnnxReranker::load(
            "does-not-exist.onnx",
            "bge-reranker-v2-m3",
            Box::new(WhitespaceTokenizer::default()),
            512,
        );
        if let Some(value) = saved {
            std::env::set_var("ORT_LIB_LOCATION", value);
        }
        assert!(
            matches!(result, Err(EmbeddingError::ModelUnavailable { .. })),
            "expected ModelUnavailable, got {result:?}"
        );
    }

    /// The pair seam the reranker relies on: `HfTokenizer`-style wrapping is
    /// the tokenizer's job; the whitespace fallback still produces distinct
    /// segments with matching lengths.
    #[test]
    fn the_fallback_pair_encoding_keeps_segments_in_sync() {
        let tokenizer = WhitespaceTokenizer::new(64);
        let pair = tokenizer.tokenize_pair("query text", "document text", 64);
        assert_eq!(pair.ids.len(), pair.token_type_ids.len());
        assert_eq!(pair.attention_mask.len(), pair.ids.len());
        assert!(pair.token_type_ids.contains(&0) && pair.token_type_ids.contains(&1));
    }
}
