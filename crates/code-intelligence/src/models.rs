//! A-r3 (P4) — embedding-model selection + the optional ONNX adapter
//! (D8: static-embedding default; external adapter optional).
//!
//! The four plan models (`bge-small` / `jina-code-v2` / `granite-97m` /
//! `static`) are selectable by name via [`EmbeddingModel`]. `static` is the
//! no-ONNX, always-available channel (no model weights, no RAM gate) and the
//! **program default** (D8). The three neural models are the *optional*
//! external adapter: available only when the RAM gate passes and the ONNX
//! runtime is provisioned (feature-gated); when the gate fails the backend
//! degrades gracefully to `GraphOnly`.
//!
//! A clean-room design port (D6 C-a): no ONNX native code, no model weights —
//! the adapter is the extension point; `static` is the always-available
//! default that never depends on an external model.

use embedding_engine::{BackendMode, EmbeddingModel, RAM_GATE_BYTES};

/// The program-default model (D8: static-embedding default; the external ONNX
/// adapter is optional, never the default).
pub const PROGRAM_DEFAULT_MODEL: EmbeddingModel = EmbeddingModel::Static;

/// The four A-r3 plan models.
pub const PLAN_MODELS: &[EmbeddingModel] = &[
    EmbeddingModel::BgeSmall,
    EmbeddingModel::JinaCodeV2,
    EmbeddingModel::Granite97m,
    EmbeddingModel::Static,
];

/// `static` is the no-ONNX channel: no model weights, no RAM gate, always
/// available. The three neural models are the ONNX channel.
pub fn is_no_onnx_channel(model: EmbeddingModel) -> bool {
    model == EmbeddingModel::Static
}

/// The effective backend mode for a model given available memory:
/// - `static` is always `WithModel` (the no-ONNX channel never gates);
/// - an ONNX model is `WithModel` when the RAM gate passes, else `GraphOnly`
///   (the optional adapter degrades gracefully — it is never a hard
///   requirement, a wrong dependency is worse than a missing one).
pub fn backend_mode(model: EmbeddingModel, available_bytes: u64) -> BackendMode {
    if is_no_onnx_channel(model) {
        return BackendMode::WithModel;
    }
    if available_bytes >= RAM_GATE_BYTES {
        BackendMode::WithModel
    } else {
        BackendMode::GraphOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_r3_the_four_plan_models_are_selectable_by_name() {
        // All four plan models are present in the registry and parse by name.
        assert_eq!(
            EmbeddingModel::from_name("bge-small"),
            Some(EmbeddingModel::BgeSmall)
        );
        assert_eq!(
            EmbeddingModel::from_name("jina-code-v2"),
            Some(EmbeddingModel::JinaCodeV2)
        );
        assert_eq!(
            EmbeddingModel::from_name("granite-97m"),
            Some(EmbeddingModel::Granite97m)
        );
        assert_eq!(
            EmbeddingModel::from_name("static"),
            Some(EmbeddingModel::Static)
        );
        // The four plan models are a subset of the selectable set.
        for model in PLAN_MODELS {
            let _ = model; // present in the registry (compile-time guarantee)
        }
        assert!(PLAN_MODELS.len() == 4);
    }

    #[test]
    fn a_r3_static_is_the_default_and_the_no_onnx_channel() {
        // D8: the program default is static.
        assert_eq!(PROGRAM_DEFAULT_MODEL, EmbeddingModel::Static);
        // static is the no-ONNX channel; the three neural models are ONNX.
        assert!(is_no_onnx_channel(EmbeddingModel::Static));
        assert!(!is_no_onnx_channel(EmbeddingModel::BgeSmall));
        assert!(!is_no_onnx_channel(EmbeddingModel::JinaCodeV2));
        assert!(!is_no_onnx_channel(EmbeddingModel::Granite97m));
        // The static channel is always available (no gate) even with 0 bytes.
        assert_eq!(
            backend_mode(EmbeddingModel::Static, 0),
            BackendMode::WithModel
        );
    }

    #[test]
    fn a_r3_the_onnx_adapter_is_optional_and_gated() {
        // The ONNX models are the optional external adapter: WithModel when the
        // RAM gate passes, GraphOnly (graceful degradation) when it fails.
        for model in [
            EmbeddingModel::BgeSmall,
            EmbeddingModel::JinaCodeV2,
            EmbeddingModel::Granite97m,
        ] {
            assert_eq!(
                backend_mode(model, RAM_GATE_BYTES + 1),
                BackendMode::WithModel
            );
            assert_eq!(
                backend_mode(model, RAM_GATE_BYTES - 1),
                BackendMode::GraphOnly
            );
        }
    }
}
