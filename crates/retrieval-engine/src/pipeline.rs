//! Unified search pipeline (§25.3, P2-T4).
//!
//! Combines BM25 candidates and vector (HNSW) candidates via Reciprocal
//! Rank Fusion, then applies trust/importance re-ranking to produce the
//! final scored result list.
//!
//! Pipeline stages:
//! 1. Tokenize query → BM25 candidate list.
//! 2. Embed query → HNSW vector candidate list.
//! 3. RRF fusion of both ranked lists.
//! 4. Trust/importance re-rank (optional weights per candidate).
//! 5. Final score = fused_score * trust_weight * importance_weight.

use std::collections::BTreeMap;

/// A single search result from the pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineHit {
    /// Candidate id.
    pub id: String,
    /// Final fused + re-ranked score (higher is better).
    pub score: f64,
    /// BM25 rank (0-based), if present in the BM25 channel.
    pub bm25_rank: Option<usize>,
    /// Vector rank (0-based), if present in the vector channel.
    pub vector_rank: Option<usize>,
}

/// Configuration for the search pipeline.
#[derive(Debug, Clone)]
pub struct PipelineConfig {
    /// RRF constant k (default 60, per the original RRF paper).
    pub rrf_k: f64,
    /// Number of candidates to take from each channel before fusion.
    pub channel_top_k: usize,
    /// Final result count.
    pub final_k: usize,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            rrf_k: 60.0,
            channel_top_k: 50,
            final_k: 10,
        }
    }
}

/// The unified search pipeline.
pub struct SearchPipeline {
    config: PipelineConfig,
}

impl SearchPipeline {
    /// Create with default configuration.
    pub fn new() -> Self {
        Self {
            config: PipelineConfig::default(),
        }
    }

    /// Create with custom configuration.
    pub fn with_config(config: PipelineConfig) -> Self {
        Self { config }
    }

    /// Execute the full pipeline.
    ///
    /// - `bm25_candidates`: ranked list of ids from the BM25 channel (best first).
    /// - `vector_candidates`: ranked list of `(id, similarity)` from the vector channel (best first).
    /// - `trust_weights`: optional map of id → trust multiplier (default 1.0).
    /// - `importance_weights`: optional map of id → importance multiplier (default 1.0).
    pub fn execute(
        &self,
        bm25_candidates: &[String],
        vector_candidates: &[(String, f64)],
        trust_weights: Option<&BTreeMap<String, f64>>,
        importance_weights: Option<&BTreeMap<String, f64>>,
    ) -> Vec<PipelineHit> {
        let config = &self.config;

        // Truncate channels to top_k.
        let bm25_truncated: Vec<String> = bm25_candidates
            .iter()
            .take(config.channel_top_k)
            .cloned()
            .collect();
        let vector_truncated: Vec<(String, f64)> = vector_candidates
            .iter()
            .take(config.channel_top_k)
            .cloned()
            .collect();

        // Build RRF input: two channels.
        let bm25_channel = ("bm25".to_string(), bm25_truncated.clone());
        let vector_ids: Vec<String> = vector_truncated.iter().map(|(id, _)| id.clone()).collect();
        let vector_channel = ("vector".to_string(), vector_ids);

        // RRF fusion.
        let fused = crate::rrf(&[bm25_channel, vector_channel]);

        // Build rank lookups.
        let bm25_rank: BTreeMap<&str, usize> = bm25_truncated
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let vector_rank: BTreeMap<&str, usize> = vector_truncated
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (id.as_str(), i))
            .collect();

        // Apply trust/importance re-ranking.
        let mut results: Vec<PipelineHit> = fused
            .into_iter()
            .map(|fused_item| {
                let id_ref = fused_item.id.as_str();
                let trust = trust_weights
                    .and_then(|w| w.get(id_ref))
                    .copied()
                    .unwrap_or(1.0);
                let importance = importance_weights
                    .and_then(|w| w.get(id_ref))
                    .copied()
                    .unwrap_or(1.0);
                let final_score = fused_item.score * trust * importance;
                let bm25_r = bm25_rank.get(id_ref).copied();
                let vector_r = vector_rank.get(id_ref).copied();
                PipelineHit {
                    id: fused_item.id,
                    score: final_score,
                    bm25_rank: bm25_r,
                    vector_rank: vector_r,
                }
            })
            .collect();

        // Sort by final score descending, truncate to final_k.
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        results.truncate(config.final_k);
        results
    }
}

impl Default for SearchPipeline {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_inputs_produce_empty_results() {
        let pipeline = SearchPipeline::new();
        let results = pipeline.execute(&[], &[], None, None);
        assert!(results.is_empty());
    }

    #[test]
    fn single_channel_bm25_only() {
        let pipeline = SearchPipeline::new();
        let bm25 = vec!["a".into(), "b".into(), "c".into()];
        let results = pipeline.execute(&bm25, &[], None, None);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].id, "a");
        assert!(results[0].bm25_rank == Some(0));
        assert!(results[0].vector_rank.is_none());
    }

    #[test]
    fn fusion_boosts_items_present_in_both_channels() {
        let pipeline = SearchPipeline::new();
        // "x" is #1 in both channels → should be top result.
        let bm25 = vec!["x".into(), "a".into(), "b".into()];
        let vector = vec![("x".to_string(), 0.95), ("c".to_string(), 0.8)];
        let results = pipeline.execute(&bm25, &vector, None, None);
        assert_eq!(results[0].id, "x", "item in both channels must rank first");
        assert!(results[0].bm25_rank == Some(0));
        assert!(results[0].vector_rank == Some(0));
    }

    #[test]
    fn trust_weight_scales_the_score() {
        let pipeline = SearchPipeline::new();
        let bm25 = vec!["a".into(), "b".into()];
        let mut trust = BTreeMap::new();
        trust.insert("b".to_string(), 10.0);
        let results = pipeline.execute(&bm25, &[], Some(&trust), None);
        // "b" has a 10x trust boost → should outrank "a".
        assert_eq!(results[0].id, "b");
    }

    #[test]
    fn final_k_limits_result_count() {
        let config = PipelineConfig {
            final_k: 2,
            ..PipelineConfig::default()
        };
        let pipeline = SearchPipeline::with_config(config);
        let bm25: Vec<String> = (0..10).map(|i| format!("v{i}")).collect();
        let results = pipeline.execute(&bm25, &[], None, None);
        assert_eq!(results.len(), 2);
    }
}
