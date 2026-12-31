//! Multi-vector-space management (§7.4, P2-T3).
//!
//! Each `MemoryKind` (Working, Episodic, Semantic, Procedural) gets its own
//! HNSW collection and embedding profile. The manager handles:
//! - per-kind index creation and lookup;
//! - profile switching with re-embed tracking (background job list);
//! - unified search across kinds with weighted fusion.

use std::collections::BTreeMap;

use crate::{EmbeddingPort, EmbeddingResult, ModelProfile};
use retrieval_engine::hnsw::{Hnsw, HnswConfig, HnswHit};

/// A memory kind identifier (mirrors `memory_domain::MemoryKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Working,
    Episodic,
    Semantic,
    Procedural,
}

impl Kind {
    /// All four kinds.
    pub const ALL: [Kind; 4] = [
        Kind::Working,
        Kind::Episodic,
        Kind::Semantic,
        Kind::Procedural,
    ];

    /// Stable string name for profile ids.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Working => "working",
            Kind::Episodic => "episodic",
            Kind::Semantic => "semantic",
            Kind::Procedural => "procedural",
        }
    }
}

/// Manages one HNSW collection per memory kind.
///
/// **OP-C3 (2026-12-31, `docs/UKMA_L0-L5_Optimization_Plan.md`)**: this type used
/// to keep a `pending_reembeds` queue. It never filled — the product answers a
/// profile change by *re-creating* the index and re-embedding every document
/// (`MemoryIndex::with_vectors` in `memory-domain/service/mod.rs`), never by
/// switching a live space in place — so the queue had no consumer and
/// `pending_reembeds()` / `complete_reembed()` / `has_kind()` were zero-reference
/// API. The queue is gone; `switched_profiles` counts the in-place switches that
/// this type can still be asked to perform (a caller that does so loses the old
/// vectors and must rebuild).
pub struct VectorSpaceManager {
    indexes: BTreeMap<Kind, Hnsw>,
    profiles: BTreeMap<Kind, ModelProfile>,
    embedder: Option<Box<dyn EmbeddingPort>>,
    /// In-place profile switches that discarded vectors (OP-C3). Recorded so the
    /// reset is observable rather than silent; no queue rides on it.
    switched_profiles: u64,
}

impl VectorSpaceManager {
    /// Create an empty manager.
    pub fn new() -> Self {
        Self {
            indexes: BTreeMap::new(),
            profiles: BTreeMap::new(),
            embedder: None,
            switched_profiles: 0,
        }
    }

    /// Attach an embedder (enables `embed_and_index`).
    pub fn with_embedder(mut self, embedder: Box<dyn EmbeddingPort>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Register a profile and create the HNSW index for a kind.
    ///
    /// Re-registering a kind with an **incompatible** profile is not a silent
    /// reset: it goes through [`Self::switch_profile`], which counts the switch
    /// so the discarded vectors stay observable (OP-C3). The caller owns the
    /// re-embed — it rebuilds the index from canonical records, which is what
    /// the product does when the embedder's dimension changes.
    pub fn register(&mut self, kind: Kind, profile: ModelProfile) -> EmbeddingResult<()> {
        profile.validate()?;
        if let Some(existing) = self.profiles.get(&kind) {
            if existing.comparable_with(&profile) {
                // RM-C7: the same vector space is already serving this kind —
                // re-creating the HNSW index here would silently drop every
                // indexed vector (recall to zero, no error). A comparable
                // re-registration is a no-op.
                return Ok(());
            }
            return self.switch_profile(kind, profile);
        }
        let config = HnswConfig::default();
        let index = Hnsw::new(config, profile.metric, profile.dimension).map_err(|e| {
            crate::EmbeddingError::InvalidArgument {
                field: "hnsw_config",
                reason: e,
            }
        })?;
        self.indexes.insert(kind, index);
        self.profiles.insert(kind, profile);
        Ok(())
    }

    /// Switch the profile for a kind, resetting its index.
    ///
    /// The vectors that lived in the old space cannot be reused (a different
    /// vector space means nothing comparable), so the index is replaced with a
    /// fresh one and `switched_profiles` advances. **No re-embed queue is kept**
    /// (OP-C3): the product re-creates the index and re-embeds every document
    /// instead (`MemoryIndex::with_vectors`), so a queue here had no consumer.
    /// A caller of this method owns the rebuild.
    pub fn switch_profile(&mut self, kind: Kind, new_profile: ModelProfile) -> EmbeddingResult<()> {
        new_profile.validate()?;
        let old_profile = self.profiles.get(&kind).cloned().ok_or_else(|| {
            crate::EmbeddingError::UnknownProfile {
                profile_id: format!("{kind:?}"),
            }
        })?;
        if old_profile.comparable_with(&new_profile) {
            return Ok(()); // same vector space — no re-embed needed
        }
        self.switched_profiles += 1;
        // Replace the index with a fresh one for the new profile.
        let config = HnswConfig::default();
        let index = Hnsw::new(config, new_profile.metric, new_profile.dimension).map_err(|e| {
            crate::EmbeddingError::InvalidArgument {
                field: "hnsw_config",
                reason: e,
            }
        })?;
        self.indexes.insert(kind, index);
        self.profiles.insert(kind, new_profile);
        Ok(())
    }

    /// Insert a vector into a kind's index.
    pub fn insert(
        &mut self,
        kind: Kind,
        id: &str,
        vector: &[f32],
        metadata: Vec<(String, String)>,
    ) -> EmbeddingResult<()> {
        let index =
            self.indexes
                .get_mut(&kind)
                .ok_or_else(|| crate::EmbeddingError::UnknownProfile {
                    profile_id: format!("{kind:?}"),
                })?;
        index
            .insert(id, vector, metadata)
            .map_err(|e| crate::EmbeddingError::InvalidArgument {
                field: "insert",
                reason: e,
            })
    }

    /// Delete from a kind's index.
    pub fn delete(&mut self, kind: Kind, id: &str) -> bool {
        self.indexes
            .get_mut(&kind)
            .map(|idx| idx.delete(id))
            .unwrap_or(false)
    }

    /// Search a kind's index.
    pub fn search(
        &self,
        kind: Kind,
        query: &[f32],
        k: usize,
        filter: Option<&[(String, String)]>,
    ) -> EmbeddingResult<Vec<HnswHit>> {
        let index =
            self.indexes
                .get(&kind)
                .ok_or_else(|| crate::EmbeddingError::UnknownProfile {
                    profile_id: format!("{kind:?}"),
                })?;
        index
            .search(query, k, filter)
            .map_err(|e| crate::EmbeddingError::InvalidArgument {
                field: "search",
                reason: e,
            })
    }

    /// The live vector stored for `id` in a kind's index, if present.
    ///
    /// Used by the Matryoshka two-stage retrieval (FC-C2): the fine stage
    /// re-scores the coarse stage's shortlist at full dimension by reading
    /// exactly these vectors, never by re-embedding.
    pub fn vector(&self, kind: Kind, id: &str) -> Option<&[f32]> {
        self.indexes.get(&kind).and_then(|idx| idx.vector(id))
    }

    /// Search all registered kinds and return results grouped by kind.
    pub fn search_all(
        &self,
        query: &[f32],
        k: usize,
    ) -> EmbeddingResult<BTreeMap<Kind, Vec<HnswHit>>> {
        let mut results = BTreeMap::new();
        for kind in Kind::ALL {
            if self.indexes.contains_key(&kind) {
                let hits = self.search(kind, query, k, None)?;
                if !hits.is_empty() {
                    results.insert(kind, hits);
                }
            }
        }
        Ok(results)
    }

    /// Embed text(s) and insert into a kind's index.
    pub fn embed_and_index(
        &mut self,
        kind: Kind,
        id: &str,
        text: &str,
        metadata: Vec<(String, String)>,
    ) -> EmbeddingResult<()> {
        let embedder =
            self.embedder
                .as_ref()
                .ok_or_else(|| crate::EmbeddingError::ModelUnavailable {
                    profile_id: format!("{kind:?}"),
                })?;
        let profile =
            self.profiles
                .get(&kind)
                .ok_or_else(|| crate::EmbeddingError::UnknownProfile {
                    profile_id: format!("{kind:?}"),
                })?;
        let vectors = embedder.embed(&profile.profile_id, &[text.to_string()])?;
        let vector =
            vectors
                .into_iter()
                .next()
                .ok_or_else(|| crate::EmbeddingError::InvalidArgument {
                    field: "embed_result",
                    reason: "empty result".into(),
                })?;
        self.insert(kind, id, &vector, metadata)
    }

    /// Number of indexed points in a kind.
    ///
    /// (OP-C3 removed `pending_reembeds` / `complete_reembed` / `has_kind`: the
    /// re-embed queue never filled because the product re-creates the index on
    /// a profile change — see the type's doc.)
    pub fn count(&self, kind: Kind) -> usize {
        self.indexes.get(&kind).map(|idx| idx.len()).unwrap_or(0)
    }
}

impl Default for VectorSpaceManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HashEmbedder, ModelProfile, PrivacyPolicy};
    use storage_ports::Metric;

    fn test_profile(kind: Kind, dimension: usize) -> ModelProfile {
        ModelProfile {
            profile_id: format!("{}-test-{dimension}", kind.as_str()),
            model_id: "test-model".into(),
            model_revision: "1".into(),
            digest: String::new(),
            tokenizer_revision: "tok-test".into(),
            dimension,
            metric: Metric::Cosine,
            normalization: "l2".into(),
            language_support: vec!["*".into()],
            privacy_policy: PrivacyPolicy::LocalOnly,
        }
    }

    #[test]
    fn register_insert_search_roundtrip() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Semantic, test_profile(Kind::Semantic, 64))
            .unwrap();
        manager = manager.with_embedder(Box::new(HashEmbedder::new(64)));

        manager
            .embed_and_index(Kind::Semantic, "fact-1", "the sky is blue", vec![])
            .unwrap();
        manager
            .embed_and_index(
                Kind::Semantic,
                "fact-2",
                "rust is a systems language",
                vec![],
            )
            .unwrap();

        assert_eq!(manager.count(Kind::Semantic), 2);

        // Search with the hash embedder's output.
        let embedder = HashEmbedder::new(64);
        let vectors = embedder
            .embed("test", &["the sky is blue".to_string()])
            .unwrap();
        let hits = manager
            .search(Kind::Semantic, &vectors[0], 2, None)
            .unwrap();
        assert!(!hits.is_empty());
    }

    #[test]
    fn profile_switch_counts_the_switch_and_resets_the_index() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Episodic, test_profile(Kind::Episodic, 64))
            .unwrap();
        manager
            .insert(Kind::Episodic, "ep-1", &[0.1; 64], vec![])
            .unwrap();

        // Switch to a different dimension → the vectors cannot be reused.
        let new_profile = test_profile(Kind::Episodic, 128);
        manager.switch_profile(Kind::Episodic, new_profile).unwrap();
        assert_eq!(
            manager.switched_profiles, 1,
            "the switch is counted (OP-C3: no queue, the reset stays observable)"
        );
        assert_eq!(manager.count(Kind::Episodic), 0, "index was reset");
    }

    #[test]
    fn a_comparable_switch_counts_nothing() {
        // Negative path: the same vector space needs no reset and no count, so a
        // caller cannot mistake a no-op re-registration for a lost index.
        let mut manager = VectorSpaceManager::new();
        let profile = test_profile(Kind::Episodic, 64);
        manager.register(Kind::Episodic, profile.clone()).unwrap();
        manager
            .insert(Kind::Episodic, "ep-1", &[0.1; 64], vec![])
            .unwrap();
        manager.switch_profile(Kind::Episodic, profile).unwrap();
        assert_eq!(manager.switched_profiles, 0);
        assert_eq!(manager.count(Kind::Episodic), 1, "the vectors survive");
    }

    #[test]
    fn search_all_returns_grouped_results() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Working, test_profile(Kind::Working, 32))
            .unwrap();
        manager
            .register(Kind::Episodic, test_profile(Kind::Episodic, 32))
            .unwrap();
        let w_vec: Vec<f32> = (0..32).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        let e_vec: Vec<f32> = (0..32).map(|i| if i == 1 { 1.0 } else { 0.0 }).collect();
        manager.insert(Kind::Working, "w1", &w_vec, vec![]).unwrap();
        manager
            .insert(Kind::Episodic, "e1", &e_vec, vec![])
            .unwrap();

        let query: Vec<f32> = (0..32).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        let results = manager.search_all(&query, 1).unwrap();
        assert!(results.contains_key(&Kind::Working));
        assert!(results.contains_key(&Kind::Episodic));
    }

    #[test]
    fn re_registering_the_same_profile_keeps_the_indexed_vectors() {
        // RM-C7: a comparable re-registration used to replace the HNSW index
        // with a fresh empty one — every indexed vector vanished with no error
        // (recall to zero). It must now be a no-op.
        let mut manager = VectorSpaceManager::new();
        let profile = test_profile(Kind::Semantic, 8);
        manager.register(Kind::Semantic, profile.clone()).unwrap();
        let vector: Vec<f32> = (0..8).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        manager
            .insert(Kind::Semantic, "v1", &vector, vec![])
            .unwrap();
        assert_eq!(manager.count(Kind::Semantic), 1);

        manager.register(Kind::Semantic, profile).unwrap();
        assert_eq!(
            manager.count(Kind::Semantic),
            1,
            "a comparable re-registration must not drop the indexed vectors"
        );
        assert!(
            manager.switched_profiles == 0,
            "the same vector space needs no re-embed"
        );
        let hits = manager.search(Kind::Semantic, &vector, 1, None).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "v1");
    }

    #[test]
    fn registering_an_invalid_profile_is_refused_before_any_index_change() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Semantic, test_profile(Kind::Semantic, 8))
            .unwrap();
        manager
            .insert(Kind::Semantic, "v1", &[0.1; 8], vec![])
            .unwrap();
        let mut broken = test_profile(Kind::Semantic, 8);
        broken.dimension = 0;
        assert!(manager.register(Kind::Semantic, broken).is_err());
        assert_eq!(
            manager.count(Kind::Semantic),
            1,
            "a refused register leaves the index untouched"
        );
        assert!(
            manager.switched_profiles == 0,
            "a refused register is no switch"
        );
    }

    #[test]
    fn re_registering_with_an_incompatible_profile_counts_a_switch() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Semantic, test_profile(Kind::Semantic, 8))
            .unwrap();
        manager
            .insert(Kind::Semantic, "v1", &[0.1; 8], vec![])
            .unwrap();
        assert_eq!(manager.count(Kind::Semantic), 1);

        // A different dimension is a different vector space: the vectors that
        // lived in the old one are reset, and the switch is counted (OP-C3).
        manager
            .register(Kind::Semantic, test_profile(Kind::Semantic, 16))
            .unwrap();
        assert_eq!(
            manager.switched_profiles, 1,
            "an incompatible register counts a switch"
        );
        assert_eq!(manager.count(Kind::Semantic), 0);
    }
}
