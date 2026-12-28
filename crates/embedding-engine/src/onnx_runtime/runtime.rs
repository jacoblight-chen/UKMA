//! ONNX Runtime session wrapper (port of the CodeGraph `model2vec` runtime
//! path), plus embedding pooling.
//!
//! Session loading is gated on the `UKMA_ONNX_RUNTIME` environment variable;
//! without it, `OnnxRuntime::load` fails with an [`crate::EmbeddingError`]
//! so embedders degrade to the mock path.

use super::tokenizer::{Tokenizer, WhitespaceTokenizer};
use crate::EmbeddingError;
use crate::EmbeddingResult;
use ort::session::Session;
use ort::value::{DynTensor, Tensor};
use std::sync::Mutex;

/// How a rank-3 hidden-state output `[1, seq, dim]` becomes a single vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pooling {
    /// Mean over the sequence axis (BGE-M3 and most BERT-style models).
    Mean,
    /// Hidden state of the last token (Qwen3-Embedding style).
    LastToken,
    /// Hidden state of the first token / CLS row (BGE-small, Granite ModernBERT).
    Cls,
}

/// A real ONNX Runtime session (feature-gated). The library is loaded at
/// runtime (`load-dynamic`); the model file is opened into an inference
/// session.
pub struct OnnxRuntime {
    session: Mutex<Session>,
    tokenizer: Box<dyn Tokenizer>,
    /// Token id space size (used only to bound the fallback tokenizer).
    #[allow(dead_code)]
    vocab: usize,
    /// How rank-3 hidden states are pooled.
    pooling: Pooling,
    /// Max sequence length passed to the tokenizer.
    max_seq_len: usize,
    /// Declared graph inputs of the ONNX file (name, elem type, static
    /// dims), used to synthesize the `past_key_values` tensors that
    /// KV-cache decoder exports require. Empty when the file could not be
    /// re-parsed (no-cache exports need no synthesis at all).
    input_shapes: Vec<crate::onnx_proto::InputShape>,
}

impl OnnxRuntime {
    /// Resolve the ONNX Runtime library path (deployment-provided).
    fn library_path() -> Option<String> {
        std::env::var("ORT_LIB_LOCATION")
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// The process-wide ONNX Runtime environment (ort allows exactly **one**
    /// per process: a second `build()` fails with "only one environment is
    /// allowed per process", which the runtime maps to `MODEL_UNAVAILABLE`).
    ///
    /// The embedding runtime, the FC-C3 cross-encoder session and the FC-C1
    /// folding-MLP scorer all open sessions through this one environment, so
    /// a process that loads several models shares the environment instead of
    /// the second load failing on ort's one-env rule. The outcome (success
    /// or failure) is cached: the library path is process-stable deployment
    /// state, and a failed first attempt is not retried with different bytes.
    fn shared_environment() -> Option<ort::environment::Environment> {
        static ENVIRONMENT: std::sync::OnceLock<Option<ort::environment::Environment>> =
            std::sync::OnceLock::new();
        ENVIRONMENT
            .get_or_init(|| {
                // `load-dynamic`: load the ONNX Runtime library at runtime.
                let lib = Self::library_path()?;
                ort::init_from(lib).ok()?.build().ok()
            })
            .clone()
    }

    /// Open `model_path` into an inference session against the deployment-
    /// provided ONNX Runtime library (`ORT_LIB_LOCATION`). Shared by the
    /// embedding runtime, the FC-C3 cross-encoder session and the FC-C1
    /// folding-MLP scorer, so all three fail with the same
    /// `MODEL_UNAVAILABLE` when the runtime is absent.
    pub(crate) fn open_session(model_path: &str) -> EmbeddingResult<Session> {
        let env = Self::shared_environment().ok_or_else(|| EmbeddingError::ModelUnavailable {
            profile_id: "onnx".to_string(),
        })?;
        Session::builder(&env)
            .map_err(|_| EmbeddingError::ModelUnavailable {
                profile_id: "onnx".to_string(),
            })?
            .commit_from_file(model_path)
            .map_err(|_| EmbeddingError::ModelUnavailable {
                profile_id: "onnx".to_string(),
            })
    }

    /// Load the ONNX Runtime library and open `model_path` into a session.
    ///
    /// Fails (and therefore degrades) when the library or model file is absent.
    pub fn load(model_path: &str) -> EmbeddingResult<Self> {
        Self::load_with_tokenizer(model_path, Box::new(WhitespaceTokenizer::default()))
    }

    /// Load with a deployment-provided tokenizer (mean pooling, 8192 max
    /// sequence length).
    pub fn load_with_tokenizer(
        model_path: &str,
        tokenizer: Box<dyn Tokenizer>,
    ) -> EmbeddingResult<Self> {
        Self::load_with_config(model_path, tokenizer, Pooling::Mean, 8192)
    }

    /// Load with explicit pooling and sequence-length configuration.
    pub fn load_with_config(
        model_path: &str,
        tokenizer: Box<dyn Tokenizer>,
        pooling: Pooling,
        max_seq_len: usize,
    ) -> EmbeddingResult<Self> {
        let session = Self::open_session(model_path)?;
        // Parse the declared graph inputs so `run_one` can synthesize the
        // `past_key_values` tensors a KV-cache decoder export requires.
        // A parse failure is not fatal: no-cache exports (e.g. BGE-M3)
        // declare only `input_ids`/`attention_mask` and need no synthesis.
        let input_shapes = crate::onnx_proto::read_input_shapes(model_path).unwrap_or_default();
        Ok(Self {
            session: Mutex::new(session),
            tokenizer,
            vocab: 30_000,
            pooling,
            max_seq_len: max_seq_len.max(1),
            input_shapes,
        })
    }

    /// Run one text through the session and normalize the output to `dim`.
    ///
    /// Two input protocols are supported:
    /// * transformer exports declaring `input_ids` (Qwen3 / BGE-M3): the
    ///   `attention_mask`, `token_type_ids`, `position_ids` and
    ///   `cache_position` tensors are synthesized when the graph declares
    ///   them, and `past_key_values` inputs of KV-cache decoder exports are
    ///   synthesized as empty caches (shapes read from the ONNX file); the
    ///   preferred outputs are `last_hidden_state` > `pooler_output` >
    ///   `sentence_embedding`;
    /// * legacy single-`input` exports: one i64 tensor, first output used.
    pub(super) fn run_one(&self, text: &str, dim: usize) -> EmbeddingResult<Vec<f32>> {
        let ids = self.tokenizer.tokenize(text, self.max_seq_len);
        let ids_n = ids.len();
        let n = ids_n.max(1);
        let mut session = self
            .session
            .lock()
            .map_err(|_| EmbeddingError::InvalidArgument {
                field: "session",
                reason: "session lock poisoned".to_string(),
            })?;
        let input_names: Vec<String> = session
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        // Capture the declared output names before `run` (which mutably
        // borrows the session for the duration of the returned outputs).
        let output_names: Vec<String> = session
            .outputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        let (shape, data) = if input_names.iter().any(|s| s == "input_ids") {
            let shape_in = vec![1_i64, n as i64];
            let mut inputs: Vec<(String, DynTensor)> = Vec::new();
            let push_i64 = |inputs: &mut Vec<(String, DynTensor)>,
                            name: &str,
                            data: Vec<i64>|
             -> EmbeddingResult<()> {
                let t = Tensor::<i64>::from_array((shape_in.clone(), data))
                    .map_err(|e| EmbeddingError::InvalidArgument {
                        field: "tensor",
                        reason: e.to_string(),
                    })?
                    .upcast();
                inputs.push((name.to_string(), t));
                Ok(())
            };
            push_i64(&mut inputs, "input_ids", ids.clone())?;
            if input_names.iter().any(|s| s == "attention_mask") {
                push_i64(&mut inputs, "attention_mask", vec![1_i64; n])?;
            }
            if input_names.iter().any(|s| s == "token_type_ids") {
                push_i64(&mut inputs, "token_type_ids", vec![0_i64; n])?;
            }
            if input_names.iter().any(|s| s == "position_ids") {
                push_i64(&mut inputs, "position_ids", (0..n as i64).collect())?;
            }
            // Synthesize any remaining declared inputs so KV-cache decoder
            // exports (`past_key_values.*`) run against an empty cache:
            // static dims keep their value, the batch axis is 1 and the
            // remaining (past-length) axes are 0.
            // Owned copies, so no borrow of `self`/`inputs` escapes the loop.
            let provided: std::collections::HashSet<String> =
                inputs.iter().map(|(nm, _)| nm.clone()).collect();
            // Owned copies (name, elem type, empty-cache shape), so no
            // borrow of `self` escapes the loop.
            let kv_shapes: std::collections::HashMap<String, (u32, Vec<i64>)> = self
                .input_shapes
                .iter()
                .filter(|s| s.name.starts_with("past_key_values"))
                .map(|s| {
                    let dims = s
                        .dims
                        .iter()
                        .enumerate()
                        .map(|(axis, d)| match d {
                            Some(v) if *v > 0 => *v,
                            _ => i64::from(axis == 0),
                        })
                        .collect();
                    (s.name.clone(), (s.elem_type, dims))
                })
                .collect();
            for name in &input_names {
                if provided.contains(name) {
                    continue;
                }
                if name == "cache_position" {
                    push_i64(&mut inputs, name, (0..n as i64).collect())?;
                } else if name.starts_with("past_key_values") {
                    let Some((elem_type, dims)) = kv_shapes.get(name).map(|(e, d)| (*e, d.clone()))
                    else {
                        return Err(EmbeddingError::InvalidArgument {
                            field: "run",
                            reason: format!(
                                "model declares `{name}` but its shape could not be read from the ONNX file"
                            ),
                        });
                    };
                    if elem_type != crate::onnx_proto::TENSOR_FLOAT {
                        return Err(EmbeddingError::InvalidArgument {
                            field: "run",
                            reason: format!(
                                "`{name}` is not a float KV-cache input (ONNX elem type {elem_type})"
                            ),
                        });
                    }
                    let count = dims.iter().product::<i64>().max(0) as usize;
                    let t = Tensor::<f32>::from_array((dims, vec![0.0f32; count]))
                        .map_err(|e| EmbeddingError::InvalidArgument {
                            field: "tensor",
                            reason: e.to_string(),
                        })?
                        .upcast();
                    inputs.push((name.clone(), t));
                } else {
                    return Err(EmbeddingError::InvalidArgument {
                        field: "run",
                        reason: format!(
                            "model declares input `{name}` which this runtime cannot synthesize"
                        ),
                    });
                }
            }
            let outputs = session
                .run(inputs)
                .map_err(|e| EmbeddingError::InvalidArgument {
                    field: "run",
                    reason: e.to_string(),
                })?;
            if output_names.is_empty() {
                return Err(EmbeddingError::InvalidArgument {
                    field: "run",
                    reason: "session declared no outputs".to_string(),
                });
            }
            let out_name = ["last_hidden_state", "pooler_output", "sentence_embedding"]
                .iter()
                .find(|nm| output_names.iter().any(|n| n == *nm))
                .copied()
                .or_else(|| output_names.first().map(|s| s.as_str()))
                .unwrap_or("last_hidden_state");
            let value = match outputs.get(out_name) {
                Some(v) => v,
                None => &outputs[0],
            };
            let (shape, data) =
                value
                    .try_extract_tensor::<f32>()
                    .map_err(|e| EmbeddingError::InvalidArgument {
                        field: "extract",
                        reason: e.to_string(),
                    })?;
            ((*shape).to_vec(), data.to_vec())
        } else {
            // Legacy single-`input` protocol.
            let input =
                Tensor::<i64>::from_array(([1usize, n], ids.into_boxed_slice())).map_err(|e| {
                    EmbeddingError::InvalidArgument {
                        field: "input",
                        reason: e.to_string(),
                    }
                })?;
            let outputs =
                session
                    .run(ort::inputs![input])
                    .map_err(|e| EmbeddingError::InvalidArgument {
                        field: "run",
                        reason: e.to_string(),
                    })?;
            let out = &outputs[0];
            let (shape, data) =
                out.try_extract_tensor::<f32>()
                    .map_err(|e| EmbeddingError::InvalidArgument {
                        field: "extract",
                        reason: e.to_string(),
                    })?;
            ((*shape).to_vec(), data.to_vec())
        };
        Ok(pool_and_normalize(&shape, data, self.pooling, dim))
    }
}

/// Reduce a tensor output to one vector and L2-normalize it to `dim`.
///
/// Rank-3 `[1, seq, d]` outputs are pooled (`Mean` over the sequence axis —/// correct because batch=1 carries no padding —or `LastToken`); rank-2
/// `[1, d]` outputs are used as-is. The result is truncated/zero-padded to
/// `dim` and L2-normalized (zero vectors stay zero).
fn pool_and_normalize(shape: &[i64], data: Vec<f32>, pooling: Pooling, dim: usize) -> Vec<f32> {
    let pooled: Vec<f32> = if shape.len() != 3 {
        data
    } else {
        let seq = shape[1].max(1) as usize;
        let d = shape[2].max(1) as usize;
        let usable = (seq * d).min(data.len());
        let mut out: Vec<f32> = Vec::new();
        let single_row = match pooling {
            Pooling::LastToken => seq.saturating_sub(1),
            Pooling::Cls => 0,
            Pooling::Mean => usize::MAX,
        };
        if single_row != usize::MAX && single_row < seq {
            let start = single_row * d;
            if start < usable {
                let end = (start + d).min(usable);
                for v in data.iter().take(end).skip(start) {
                    out.push(*v);
                }
            }
            if out.len() < d {
                out.resize(d, 0.0);
            }
        } else {
            let mut sums = vec![0.0f32; d];
            for t in 0..seq {
                let start = t * d;
                if start + d > data.len() {
                    break;
                }
                for j in 0..d {
                    sums[j] += data[start + j];
                }
            }
            for x in sums.iter_mut() {
                *x /= seq as f32;
            }
            out = sums;
        }
        out
    };
    let mut vec = vec![0.0f32; dim];
    let n = pooled.len().min(dim);
    vec[..n].copy_from_slice(&pooled[..n]);
    let norm: f32 = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in vec.iter_mut() {
            *value /= norm;
        }
    }
    vec
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: `pool_and_normalize` must return the last-row values for a
    /// rank-3 `[1, seq, d]` tensor (the zero-vector failure mode seen while
    /// porting the Qwen3 KV-cache export must not come back).
    #[test]
    fn pool_last_token_takes_last_row() {
        let data: Vec<f32> = (0..7 * 8).map(|i| i as f32).collect();
        let out = pool_and_normalize(&[1, 7, 8], data, Pooling::LastToken, 8);
        assert_eq!(out.len(), 8);
        // last row = 48..55 (7 rows of 8); L2-normalized it must equal the normalized row
        let row: Vec<f32> = (48..56).map(|i| i as f32).collect();
        let norm: f32 = row.iter().map(|v| v * v).sum::<f32>().sqrt();
        for (got, want) in out.iter().zip(row.iter()) {
            assert!((got - want / norm).abs() < 1e-4);
        }
    }

    /// Failure path: no ONNX Runtime library provisioned (`ORT_LIB_LOCATION`
    /// unset) -> `ModelUnavailable`, so the semantic channel degrades.
    ///
    /// The env var is removed **and restored**: these unit tests run in the
    /// same process as the environment-gated `real_models` integration test
    /// (different binaries, but a leaky test process must not depend on run
    /// order), and a persistent terminal's `ORT_LIB_LOCATION` is real
    /// deployment state — removing it without restoring poisons every later
    /// test in the same process (observed: `real_cross_encoder_reranks…`
    /// failing with `ModelUnavailable` after this test ran first).
    #[test]
    fn load_without_runtime_library_degrades_to_model_unavailable() {
        let saved = std::env::var("ORT_LIB_LOCATION").ok();
        std::env::remove_var("ORT_LIB_LOCATION");
        let result = OnnxRuntime::load("does-not-exist.onnx");
        if let Some(value) = saved {
            std::env::set_var("ORT_LIB_LOCATION", value);
        }
        assert!(
            matches!(result, Err(EmbeddingError::ModelUnavailable { .. })),
            "expected ModelUnavailable"
        );
    }
}
