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

/// A pending re-embed job after a profile switch.
#[derive(Debug, Clone)]
pub struct ReembedJob {
    /// The kind whose profile changed.
    pub kind: Kind,
    /// Old profile id.
    pub old_profile: String,
    /// New profile id.
    pub new_profile: String,
    /// Number of items to re-embed.
    pub item_count: usize,
}

/// Manages one HNSW collection per memory kind.
pub struct VectorSpaceManager {
    indexes: BTreeMap<Kind, Hnsw>,
    profiles: BTreeMap<Kind, ModelProfile>,
    embedder: Option<Box<dyn EmbeddingPort>>,
    pending_reembeds: Vec<ReembedJob>,
}

impl VectorSpaceManager {
    /// Create an empty manager.
    pub fn new() -> Self {
        Self {
            indexes: BTreeMap::new(),
            profiles: BTreeMap::new(),
            embedder: None,
            pending_reembeds: Vec::new(),
        }
    }

    /// Attach an embedder (enables `embed_and_index`).
    pub fn with_embedder(mut self, embedder: Box<dyn EmbeddingPort>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Register a profile and create the HNSW index for a kind.
    pub fn register(&mut self, kind: Kind, profile: ModelProfile) -> EmbeddingResult<()> {
        profile.validate()?;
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

    /// Switch the profile for a kind, queuing a re-embed job.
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
        let item_count = self.indexes.get(&kind).map(|idx| idx.len()).unwrap_or(0);
        self.pending_reembeds.push(ReembedJob {
            kind,
            old_profile: old_profile.profile_id.clone(),
            new_profile: new_profile.profile_id.clone(),
            item_count,
        });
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

    /// Pending re-embed jobs (for background processing).
    pub fn pending_reembeds(&self) -> &[ReembedJob] {
        &self.pending_reembeds
    }

    /// Mark a re-embed job as completed (removes it from the queue).
    pub fn complete_reembed(&mut self, job_index: usize) -> Option<ReembedJob> {
        if job_index < self.pending_reembeds.len() {
            Some(self.pending_reembeds.remove(job_index))
        } else {
            None
        }
    }

    /// Number of indexed points in a kind.
    pub fn count(&self, kind: Kind) -> usize {
        self.indexes.get(&kind).map(|idx| idx.len()).unwrap_or(0)
    }

    /// Whether a kind has a registered profile.
    pub fn has_kind(&self, kind: Kind) -> bool {
        self.indexes.contains_key(&kind)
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
    fn profile_switch_queues_reembed_job() {
        let mut manager = VectorSpaceManager::new();
        manager
            .register(Kind::Episodic, test_profile(Kind::Episodic, 64))
            .unwrap();
        manager
            .insert(Kind::Episodic, "ep-1", &[0.1; 64], vec![])
            .unwrap();

        // Switch to a different dimension → triggers re-embed.
        let new_profile = test_profile(Kind::Episodic, 128);
        manager.switch_profile(Kind::Episodic, new_profile).unwrap();
        assert_eq!(manager.pending_reembeds().len(), 1);
        assert_eq!(manager.pending_reembeds()[0].item_count, 1);
        assert_eq!(manager.count(Kind::Episodic), 0, "index was reset");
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
}
