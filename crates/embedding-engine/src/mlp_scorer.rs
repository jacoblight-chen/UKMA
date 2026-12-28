//! Rust-side ONNX consumer for the trained folding MLP (FC-C1).
//!
//! Loads the graph `tools/mlp-train/train_folding_mlp.py` exports
//! reproducibly — 22-d input in the fixed order of
//! `context_engine::folding::Feature::ALL`, `[128, 128]` hidden layers,
//! sigmoid output; graph input `features`, output `importance` — and scores
//! one complete feature vector per call. This is the slot
//! [`context_engine::scorer::BaselineScorer`] names as its replacement:
//! when a deployment provisions the trained weights (
//! `ukma model install folding-mlp --from <dir>`), this consumer fills
//! `model_score`; without them the baseline keeps running.
//!
//! Honesty constraints (mirrored from the completion plan):
//! * The graph's output is already sigmoid-bounded — no re-squash here.
//! * An incomplete or non-finite vector is a refusal, never a zero-filled
//!   score (§22.2: a missing value MUST NOT be coerced to zero).
//! * Training-domain metrics certify the pipeline, not retrieval quality;
//!   promotion above the baseline goes through
//!   `context_engine::scorer::promotion_gate`.

use super::onnx_runtime::runtime::OnnxRuntime;
use crate::EmbeddingError;
use crate::EmbeddingResult;
use ort::session::Session;
use ort::value::{DynValue, Tensor};
use std::sync::Mutex;

/// Input dimension of the folding MLP: the fixed order of
/// `context_engine::folding::Feature::ALL` (§22.2). Kept as a constant here
/// because `embedding-engine` sits below `context-engine`; a mismatch with
/// the domain constant is a compile-time-adjacent contract break the
/// provisioning ledger's digest pins.
pub const FOLDING_MLP_INPUT_DIM: usize = 22;

/// A trained folding-MLP scorer session (feature `onnx`).
pub struct MlpScorer {
    session: Mutex<Session>,
}

impl std::fmt::Debug for MlpScorer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MlpScorer").finish_non_exhaustive()
    }
}

impl MlpScorer {
    /// Open the folding-MLP graph at `model_path`.
    ///
    /// Fails with `MODEL_UNAVAILABLE` when the ONNX Runtime library is
    /// absent (the same honest degradation as the embedding runtime), and
    /// with `INVALID_ARGUMENT` when the graph is not the expected
    /// sequence of `features` → score (a wrong graph is never scored as if
    /// it were right).
    pub fn load(model_path: &str) -> EmbeddingResult<Self> {
        let session = OnnxRuntime::open_session(model_path)?;
        let input_names: Vec<String> = session
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        validate_graph(model_path, &input_names, session.outputs().is_empty())?;
        Ok(Self {
            session: Mutex::new(session),
        })
    }

    /// Score one feature vector; the result is the graph's sigmoid-bounded
    /// importance in `(0, 1)`.
    ///
    /// Refusals (never coerced): a vector whose length is not
    /// [`FOLDING_MLP_INPUT_DIM`], any non-finite component, a poisoned
    /// session lock, or a non-finite model output.
    pub fn score(&self, features: &[f32]) -> EmbeddingResult<f64> {
        validate_features(features)?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| EmbeddingError::InvalidArgument {
                field: "session",
                reason: "session lock poisoned".to_string(),
            })?;
        let tensor =
            Tensor::<f32>::from_array(([1_i64, FOLDING_MLP_INPUT_DIM as i64], features.to_vec()))
                .map_err(|e| EmbeddingError::InvalidArgument {
                field: "features",
                reason: e.to_string(),
            })?;
        let outputs = session
            .run(ort::inputs!["features" => tensor])
            .map_err(|e| EmbeddingError::InvalidArgument {
                field: "run",
                reason: e.to_string(),
            })?;
        let output = match outputs.get("importance") {
            Some(value) => value,
            None => &outputs[0],
        };
        let score = extract_first(output)?;
        if !score.is_finite() || !(0.0..=1.0).contains(&score) {
            return Err(EmbeddingError::InvalidArgument {
                field: "importance",
                reason: format!(
                    "the sigmoid graph produced {score}; a score outside (0, 1) is never \
                     shipped as an importance"
                ),
            });
        }
        Ok(score)
    }
}

/// Validate the feature vector before it reaches the graph (§22.2 contract).
fn validate_features(features: &[f32]) -> EmbeddingResult<()> {
    if features.len() != FOLDING_MLP_INPUT_DIM {
        return Err(EmbeddingError::InvalidArgument {
            field: "features",
            reason: format!(
                "the folding MLP takes exactly {FOLDING_MLP_INPUT_DIM} features (§22.2 fixed \
                 order); got {} — an incomplete vector is refused, never zero-filled",
                features.len()
            ),
        });
    }
    for (index, value) in features.iter().enumerate() {
        if !value.is_finite() {
            return Err(EmbeddingError::InvalidArgument {
                field: "features",
                reason: format!("features[{index}] is not finite"),
            });
        }
    }
    Ok(())
}

/// Validate the loaded graph's declared shape (FC-C1's consumer contract).
fn validate_graph(
    model_path: &str,
    input_names: &[String],
    has_no_outputs: bool,
) -> EmbeddingResult<()> {
    if has_no_outputs {
        return Err(EmbeddingError::InvalidArgument {
            field: "model",
            reason: format!("`{model_path}` declares no outputs; there is no score to read"),
        });
    }
    if !input_names.iter().any(|name| name == "features") {
        return Err(EmbeddingError::InvalidArgument {
            field: "model",
            reason: format!(
                "`{model_path}` declares inputs {input_names:?}; the folding-MLP scorer \
                 requires the `features` input the training export produces"
            ),
        });
    }
    Ok(())
}

/// The first element of the `importance` output, reading FP32 or FP16.
fn extract_first(value: &DynValue) -> EmbeddingResult<f64> {
    if let Ok((_, data)) = value.try_extract_tensor::<f32>() {
        return data.first().copied().map(f64::from).ok_or_else(|| {
            EmbeddingError::InvalidArgument {
                field: "importance",
                reason: "the importance output is empty".to_string(),
            }
        });
    }
    if let Ok((_, data)) = value.try_extract_tensor::<half::f16>() {
        return data.first().map(|v| f64::from(v.to_f32())).ok_or_else(|| {
            EmbeddingError::InvalidArgument {
                field: "importance",
                reason: "the importance output is empty".to_string(),
            }
        });
    }
    Err(EmbeddingError::InvalidArgument {
        field: "importance",
        reason: format!(
            "the importance output has element type {:?}; only FP32 and FP16 graphs are read",
            value.data_type()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dimension constant is the §22.2 contract; changing it silently
    /// would desync the graph, the manifest and the domain.
    #[test]
    fn the_input_dimension_is_the_canonical_feature_count() {
        assert_eq!(FOLDING_MLP_INPUT_DIM, 22);
    }

    /// Negative + failure path: an incomplete or non-finite vector is
    /// refused before the graph ever runs (§22.2).
    #[test]
    fn incomplete_and_non_finite_vectors_are_refused() {
        let complete = vec![0.5f32; FOLDING_MLP_INPUT_DIM];
        assert!(validate_features(&complete).is_ok());
        // One feature short: refused, never zero-filled.
        let short = vec![0.5f32; FOLDING_MLP_INPUT_DIM - 1];
        let error = validate_features(&short).unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        // A NaN inside an otherwise complete vector: refused.
        let mut broken = complete.clone();
        broken[7] = f32::NAN;
        assert!(validate_features(&broken).is_err());
    }

    /// Failure path: a graph that is not the folding-MLP export is named,
    /// not scored as if it were.
    #[test]
    fn a_wrong_graph_is_refused_by_name() {
        let error = validate_graph("wrong.onnx", &["input_ids".to_string()], false).unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        // The expected graph passes.
        assert!(validate_graph("folding.onnx", &["features".to_string()], false).is_ok());
        // An output-less graph is refused too.
        assert!(validate_graph("empty.onnx", &["features".to_string()], true).is_err());
    }

    /// Failure path: without the runtime library the scorer degrades to
    /// `MODEL_UNAVAILABLE` — the baseline keeps running, nothing is faked.
    ///
    /// The env var is removed **and restored** (see the runtime module's
    /// note): an unrestored removal poisons every later test in the same
    /// process.
    #[test]
    fn load_without_runtime_library_degrades_to_model_unavailable() {
        let saved = std::env::var("ORT_LIB_LOCATION").ok();
        std::env::remove_var("ORT_LIB_LOCATION");
        let result = MlpScorer::load("does-not-exist.onnx");
        if let Some(value) = saved {
            std::env::set_var("ORT_LIB_LOCATION", value);
        }
        assert!(
            matches!(result, Err(EmbeddingError::ModelUnavailable { .. })),
            "expected ModelUnavailable, got {result:?}"
        );
    }
}
