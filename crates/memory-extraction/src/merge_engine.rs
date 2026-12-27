//! Merge operation engine (P3-T4, §7.5).
//!
//! Handles the deduplication and merging of newly extracted memories with
//! existing ones. Uses embedding similarity + kind-specific rules to decide
//! whether a new extraction should:
//! - **Insert**: no similar memory exists → create new.
//! - **Update**: high-similarity match found → update the existing memory's
//!   payload with new information (field-level merge).
//! - **Merge**: medium-similarity → combine payloads from both.
//! - **Skip**: near-duplicate → discard the new extraction.

use crate::react_extractor::ExtractedMemory;
use memory_domain::domain::MemoryKind;
use serde::{Deserialize, Serialize};

/// The decision for how to handle a new extraction relative to existing memories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MergeDecision {
    /// No similar memory found — insert as new.
    Insert,
    /// High similarity (> 0.92) — update the existing memory's fields.
    Update { target_id: String },
    /// Medium similarity (0.80–0.92) — merge payloads.
    Merge { target_id: String },
    /// Near-duplicate — skip.
    Skip { target_id: String },
}

/// A record of an existing memory for merge comparison.
#[derive(Debug, Clone)]
pub struct ExistingMemoryRecord {
    /// Stable identifier.
    pub id: String,
    /// Memory kind.
    pub kind: MemoryKind,
    /// The current payload.
    pub payload: serde_json::Value,
    /// Embedding vector (for similarity computation).
    pub embedding: Option<Vec<f32>>,
    /// Current importance score.
    pub importance: f64,
    /// Last updated timestamp (epoch millis).
    pub last_updated_ms: u64,
}

/// Configuration for merge thresholds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeConfig {
    /// Above this cosine similarity → treat as duplicate (skip/update).
    pub update_threshold: f64,
    /// Between merge_threshold and update_threshold → merge.
    pub merge_threshold: f64,
    /// Below this → always insert.
    pub insert_threshold: f64,
    /// Maximum number of existing memories to compare against per extraction.
    pub max_candidates: usize,
}

impl Default for MergeConfig {
    fn default() -> Self {
        Self {
            update_threshold: 0.92,
            merge_threshold: 0.80,
            insert_threshold: 0.50,
            max_candidates: 10,
        }
    }
}

/// The merge engine.
pub struct MergeEngine {
    config: MergeConfig,
}

impl MergeEngine {
    /// Create with default configuration.
    pub fn new() -> Self {
        Self {
            config: MergeConfig::default(),
        }
    }

    /// Create with custom configuration.
    pub fn with_config(config: MergeConfig) -> Self {
        Self { config }
    }

    /// Decide how to handle a new extraction given candidate existing memories.
    pub fn decide(
        &self,
        new: &ExtractedMemory,
        candidates: &[ExistingMemoryRecord],
    ) -> MergeDecision {
        // Only compare same-kind memories.
        let same_kind: Vec<&ExistingMemoryRecord> = candidates
            .iter()
            .filter(|c| c.kind == new.kind)
            .take(self.config.max_candidates)
            .collect();

        if same_kind.is_empty() {
            return MergeDecision::Insert;
        }

        // Find the best-matching candidate by embedding similarity.
        let best = self.find_best_match(new, &same_kind);

        match best {
            Some((similarity, record)) => {
                if similarity >= self.config.update_threshold {
                    MergeDecision::Update {
                        target_id: record.id.clone(),
                    }
                } else if similarity >= self.config.merge_threshold {
                    MergeDecision::Merge {
                        target_id: record.id.clone(),
                    }
                } else if similarity < self.config.insert_threshold {
                    MergeDecision::Insert
                } else {
                    // In the gray zone — default to insert to avoid data loss.
                    MergeDecision::Insert
                }
            }
            None => MergeDecision::Insert,
        }
    }

    /// Execute the merge: produce the resulting payload.
    pub fn execute(
        &self,
        decision: &MergeDecision,
        new: &ExtractedMemory,
        existing: Option<&ExistingMemoryRecord>,
    ) -> Result<MergeResult, MergeError> {
        match decision {
            MergeDecision::Insert => Ok(MergeResult {
                action: "insert".into(),
                payload: new.payload.clone(),
                confidence: new.confidence,
                merged_from: vec![new.model_id.clone()],
            }),
            MergeDecision::Update { target_id } => {
                let existing = existing.ok_or(MergeError::MissingTarget(target_id.clone()))?;
                // Field-level merge: new values override old, but preserve fields not in new.
                let mut merged = existing.payload.clone();
                if let (Some(obj_m), Some(obj_n)) =
                    (merged.as_object_mut(), new.payload.as_object())
                {
                    for (k, v) in obj_n {
                        obj_m.insert(k.clone(), v.clone());
                    }
                }
                // Take the higher confidence.
                let confidence = new.confidence.max(existing.importance);
                Ok(MergeResult {
                    action: "update".into(),
                    payload: merged,
                    confidence,
                    merged_from: vec![existing.id.clone(), new.model_id.clone()],
                })
            }
            MergeDecision::Merge { target_id } => {
                let existing = existing.ok_or(MergeError::MissingTarget(target_id.clone()))?;
                // Deep-merge: combine arrays, override scalars with newer values.
                let merged = deep_merge(&existing.payload, &new.payload);
                // Independent-source merge (§25.4, FMA §10.5):
                // `1 - ∏(1 - cᵢ)`, capped at 0.99. Two independent claims
                // about the same fact raise confidence; the previous average
                // could lower it below either source, which no independent-
                // source formula may do.
                let confidence =
                    memory_domain::merge_confidence(&[new.confidence, existing.importance])
                        .map_err(|error| MergeError::IncompatiblePayloads {
                            reason: format!("merge confidences are invalid: {error}"),
                        })?;
                Ok(MergeResult {
                    action: "merge".into(),
                    payload: merged,
                    confidence,
                    merged_from: vec![existing.id.clone(), new.model_id.clone()],
                })
            }
            MergeDecision::Skip { target_id } => Ok(MergeResult {
                action: "skip".into(),
                payload: serde_json::Value::Null,
                confidence: 0.0,
                merged_from: vec![target_id.clone()],
            }),
        }
    }

    fn find_best_match<'a>(
        &self,
        new: &ExtractedMemory,
        candidates: &'a [&'a ExistingMemoryRecord],
    ) -> Option<(f64, &'a ExistingMemoryRecord)> {
        // If we have embeddings, use cosine similarity.
        // Otherwise, fall back to a simple heuristic (always insert).
        let new_embedding = new.payload.get("embedding")?.as_array()?;
        let new_vec: Vec<f32> = new_embedding
            .iter()
            .filter_map(|v| v.as_f64())
            .map(|v| v as f32)
            .collect();

        let mut best_sim = -1.0f64;
        let mut best_idx: Option<usize> = None;

        for (i, rec) in candidates.iter().enumerate() {
            if let Some(ref emb) = rec.embedding {
                let sim = cosine_similarity(&new_vec, emb);
                if sim > best_sim {
                    best_sim = sim;
                    best_idx = Some(i);
                }
            }
        }

        best_idx.map(|i| (best_sim, candidates[i]))
    }
}

impl Default for MergeEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// The result of a merge operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeResult {
    /// What was done: "insert", "update", "merge", or "skip".
    pub action: String,
    /// The resulting payload.
    pub payload: serde_json::Value,
    /// Combined confidence.
    pub confidence: f64,
    /// IDs of sources that contributed.
    pub merged_from: Vec<String>,
}

/// Error type for merge operations.
#[derive(Debug, Clone)]
pub enum MergeError {
    /// The target memory for update/merge was not provided.
    MissingTarget(String),
    /// Payload shapes are incompatible.
    IncompatiblePayloads { reason: String },
}

impl std::fmt::Display for MergeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingTarget(id) => write!(f, "missing target: {id}"),
            Self::IncompatiblePayloads { reason } => write!(f, "incompatible payloads: {reason}"),
        }
    }
}

impl std::error::Error for MergeError {}

/// Compute cosine similarity between two vectors.
fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let mag_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mag_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if mag_a == 0.0 || mag_b == 0.0 {
        return 0.0;
    }
    (dot / (mag_a * mag_b)) as f64
}

/// Deep-merge two JSON values: objects are merged key-by-key,
/// arrays are concatenated (deduplicated), scalars take the new value.
fn deep_merge(old: &serde_json::Value, new: &serde_json::Value) -> serde_json::Value {
    match (old, new) {
        (serde_json::Value::Object(o), serde_json::Value::Object(n)) => {
            let mut merged = o.clone();
            for (k, v) in n {
                if let Some(existing) = merged.get(k) {
                    merged.insert(k.clone(), deep_merge(existing, v));
                } else {
                    merged.insert(k.clone(), v.clone());
                }
            }
            serde_json::Value::Object(merged)
        }
        (serde_json::Value::Array(o), serde_json::Value::Array(n)) => {
            let mut combined = o.clone();
            for item in n {
                if !combined.contains(item) {
                    combined.push(item.clone());
                }
            }
            serde_json::Value::Array(combined)
        }
        (_, new_val) => new_val.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_extraction(
        kind: MemoryKind,
        payload: serde_json::Value,
        confidence: f64,
    ) -> ExtractedMemory {
        ExtractedMemory::new(kind, payload, confidence, 0, "test-model")
    }

    fn make_existing(
        id: &str,
        kind: MemoryKind,
        payload: serde_json::Value,
    ) -> ExistingMemoryRecord {
        ExistingMemoryRecord {
            id: id.into(),
            kind,
            payload,
            embedding: None,
            importance: 0.7,
            last_updated_ms: 1_000_000,
        }
    }

    #[test]
    fn no_candidates_means_insert() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({"a": 1}), 0.8);
        let decision = engine.decide(&new, &[]);
        assert!(matches!(decision, MergeDecision::Insert));
    }

    #[test]
    fn different_kind_means_insert() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({"a": 1}), 0.8);
        let existing = make_existing("e1", MemoryKind::Procedural, serde_json::json!({"b": 2}));
        let decision = engine.decide(&new, &[existing]);
        assert!(matches!(decision, MergeDecision::Insert));
    }

    #[test]
    fn execute_insert_returns_new_payload() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({"a": 1}), 0.8);
        let result = engine.execute(&MergeDecision::Insert, &new, None).unwrap();
        assert_eq!(result.action, "insert");
        assert_eq!(result.payload, serde_json::json!({"a": 1}));
    }

    #[test]
    fn execute_update_merges_fields() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({"b": 2}), 0.9);
        let existing = make_existing("e1", MemoryKind::Semantic, serde_json::json!({"a": 1}));
        let result = engine
            .execute(
                &MergeDecision::Update {
                    target_id: "e1".into(),
                },
                &new,
                Some(&existing),
            )
            .unwrap();
        assert_eq!(result.action, "update");
        assert_eq!(result.payload, serde_json::json!({"a": 1, "b": 2}));
        assert_eq!(result.confidence, 0.9);
    }

    #[test]
    fn execute_merge_uses_the_independent_source_formula() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({"b": 2}), 0.5);
        let existing = make_existing("e1", MemoryKind::Semantic, serde_json::json!({"a": 1}));
        let result = engine
            .execute(
                &MergeDecision::Merge {
                    target_id: "e1".into(),
                },
                &new,
                Some(&existing),
            )
            .unwrap();
        assert_eq!(result.action, "merge");
        // 1 - (1-0.5)(1-0.7) = 0.85, never the old average (0.6).
        assert!(
            (result.confidence - 0.85).abs() < 1e-12,
            "confidence = {}",
            result.confidence
        );
        // The merge never lowers confidence below either source (0.7 > 0.5,
        // so the stronger source is the binding bound).
        assert!(result.confidence >= 0.7);
    }

    #[test]
    fn execute_merge_refuses_invalid_confidences() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({}), 1.5);
        let existing = make_existing("e1", MemoryKind::Semantic, serde_json::json!({}));
        let error = engine
            .execute(
                &MergeDecision::Merge {
                    target_id: "e1".into(),
                },
                &new,
                Some(&existing),
            )
            .expect_err("confidence above 1 is refused");
        assert!(matches!(error, MergeError::IncompatiblePayloads { .. }));
    }

    #[test]
    fn execute_skip_returns_null() {
        let engine = MergeEngine::new();
        let new = make_extraction(MemoryKind::Semantic, serde_json::json!({}), 0.5);
        let result = engine
            .execute(
                &MergeDecision::Skip {
                    target_id: "e1".into(),
                },
                &new,
                None,
            )
            .unwrap();
        assert_eq!(result.action, "skip");
        assert_eq!(result.confidence, 0.0);
    }

    #[test]
    fn cosine_similarity_identical_vectors() {
        let v = vec![1.0, 0.0, 0.0];
        assert!((cosine_similarity(&v, &v) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_similarity_orthogonal_vectors() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!(cosine_similarity(&a, &b).abs() < 1e-6);
    }

    #[test]
    fn deep_merge_objects() {
        let old = serde_json::json!({"a": 1, "b": 2});
        let new = serde_json::json!({"b": 3, "c": 4});
        let merged = deep_merge(&old, &new);
        assert_eq!(merged, serde_json::json!({"a": 1, "b": 3, "c": 4}));
    }

    #[test]
    fn deep_merge_arrays_deduplicate() {
        let old = serde_json::json!([1, 2, 3]);
        let new = serde_json::json!([3, 4, 5]);
        let merged = deep_merge(&old, &new);
        assert_eq!(merged, serde_json::json!([1, 2, 3, 4, 5]));
    }
}
