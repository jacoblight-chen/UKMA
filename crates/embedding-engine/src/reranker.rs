//! The registered reranker-model profiles (§7.4, FMA §5.1).
//!
//! **No reranker model is bundled.** A reranker profile names a deployment
//! provision; when the model is not provisioned the [`crate::RerankerPort`]
//! answers `MODEL_UNAVAILABLE` and the retrieval pipeline keeps the fused
//! ranking — the honest degradation this crate has always used, never a
//! silent lexical stand-in presented as a cross-encoder.

use serde::{Deserialize, Serialize};

/// A registered reranker model profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RerankerModel {
    /// The selectable model name (the provisioning-ledger key, mirroring
    /// [`crate::EmbeddingModel::name`]).
    pub name: &'static str,
    /// The `RerankerPort::rerank` profile id.
    pub profile_id: &'static str,
    /// Whether the model is a true cross-encoder (query and document scored
    /// jointly) rather than a bi-encoder re-score.
    pub cross_encoder: bool,
}

impl RerankerModel {
    /// bge-reranker-v2-m3: multilingual cross-encoder over the BGE-M3 space.
    pub const BGE_RERANKER_V2_M3: Self = Self {
        name: "bge-reranker-v2-m3",
        profile_id: "bge-reranker-v2-m3",
        cross_encoder: true,
    };
}

/// The registered reranker models, in registry order.
pub const RERANKER_MODELS: &[RerankerModel] = &[RerankerModel::BGE_RERANKER_V2_M3];

/// Look up a reranker model by name; `None` when unrecognised.
pub fn from_name(name: &str) -> Option<RerankerModel> {
    RERANKER_MODELS
        .iter()
        .copied()
        .find(|model| model.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_holds_the_bge_reranker_and_parses_by_name() {
        assert_eq!(RERANKER_MODELS.len(), 1);
        let model = from_name("bge-reranker-v2-m3").expect("registered model");
        assert!(model.cross_encoder);
        assert_eq!(model.profile_id, "bge-reranker-v2-m3");
        assert!(from_name("bge-reranker-v2").is_none());
        assert!(from_name("").is_none());
    }

    #[test]
    fn the_profile_id_is_stable_on_the_wire() {
        // The provisioning ledger and the runtime auto-resolve must agree on
        // the same key; renaming it silently is a breaking change.
        assert_eq!(RerankerModel::BGE_RERANKER_V2_M3.name, "bge-reranker-v2-m3");
    }
}
