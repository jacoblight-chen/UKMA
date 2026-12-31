//! Streaming batch merge (P3-T5, §7.5).
//!
//! UNWIRED (2026-12-31, OP-C2): no production caller — reached only through
//! `SessionCommitHook`, which is itself test-only. See
//! `docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2.
//!
//! Batches multiple extractions before running merge decisions, reducing
//! redundant LLM calls and enabling cross-extraction deduplication within
//! a single session turn.

use crate::merge_engine::{MergeDecision, MergeEngine, MergeResult};
use crate::react_extractor::ExtractedMemory;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A batch of extractions ready for merge processing.
#[derive(Debug, Clone)]
pub struct ExtractionBatch {
    /// The session this batch belongs to.
    pub session_id: String,
    /// The turn index.
    pub turn_index: u32,
    /// All extractions in this batch.
    pub memories: Vec<ExtractedMemory>,
}

impl ExtractionBatch {
    /// Create a new batch.
    pub fn new(session_id: impl Into<String>, turn_index: u32) -> Self {
        Self {
            session_id: session_id.into(),
            turn_index,
            memories: Vec::new(),
        }
    }

    /// Add an extraction to the batch.
    pub fn push(&mut self, memory: ExtractedMemory) {
        self.memories.push(memory);
    }

    /// Number of items in the batch.
    pub fn len(&self) -> usize {
        self.memories.len()
    }

    /// Whether the batch is empty.
    pub fn is_empty(&self) -> bool {
        self.memories.is_empty()
    }
}

/// Configuration for streaming batch behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchConfig {
    /// Maximum items per batch before forced flush.
    pub max_batch_size: usize,
    /// Milliseconds to wait before auto-flushing a partial batch.
    pub flush_timeout_ms: u64,
    /// Whether to deduplicate within a batch before merge.
    pub intra_batch_dedup: bool,
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self {
            max_batch_size: 10,
            flush_timeout_ms: 5000,
            intra_batch_dedup: true,
        }
    }
}

/// The result of processing a full batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchMergeResult {
    /// Per-item merge results.
    pub results: Vec<MergeResult>,
    /// Total items processed.
    pub total_processed: usize,
    /// Items skipped due to intra-batch deduplication.
    pub deduplicated: usize,
    /// Any warnings.
    pub warnings: Vec<String>,
}

/// The streaming batch merge processor.
pub struct BatchMerger {
    engine: MergeEngine,
    config: BatchConfig,
}

impl BatchMerger {
    /// Create with default configuration.
    pub fn new() -> Self {
        Self {
            engine: MergeEngine::new(),
            config: BatchConfig::default(),
        }
    }

    /// Create with custom configuration.
    pub fn with_config(config: BatchConfig) -> Self {
        Self {
            engine: MergeEngine::new(),
            config,
        }
    }

    /// Process a complete batch: deduplicate internally, then run merge decisions.
    pub fn process_batch(&self, batch: &ExtractionBatch) -> Result<BatchMergeResult, BatchError> {
        let mut warnings = Vec::new();
        let mut to_process = batch.memories.clone();

        // Intra-batch deduplication: if two extractions in the same batch
        // have the same kind and very similar payloads, keep only the one
        // with higher confidence.
        if self.config.intra_batch_dedup && to_process.len() > 1 {
            let mut seen: HashMap<(String, String), usize> = HashMap::new();
            let mut deduped: Vec<ExtractedMemory> = Vec::new();
            for mem in to_process.iter() {
                let key = (
                    format!("{:?}", mem.kind),
                    mem.payload
                        .get("subject")
                        .or_else(|| mem.payload.get("term"))
                        .or_else(|| mem.payload.get("event"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                );
                match seen.get(&key) {
                    Some(idx) => {
                        // Keep the higher-confidence one.
                        if mem.confidence > deduped[*idx].confidence {
                            deduped[*idx] = mem.clone();
                        }
                        warnings.push(format!(
                            "deduplicated {:?} extraction (kept higher confidence)",
                            mem.kind
                        ));
                    }
                    None => {
                        seen.insert(key, deduped.len());
                        deduped.push(mem.clone());
                    }
                }
            }
            let dedup_count = to_process.len() - deduped.len();
            to_process = deduped;
            if dedup_count > 0 {
                warnings.push(format!("removed {dedup_count} intra-batch duplicates"));
            }
            return Ok(BatchMergeResult {
                results: to_process
                    .iter()
                    .map(|m| {
                        // Without existing memories, all are inserts.
                        let decision = MergeDecision::Insert;
                        self.engine
                            .execute(&decision, m, None)
                            .unwrap_or(MergeResult {
                                action: "insert".into(),
                                payload: m.payload.clone(),
                                confidence: m.confidence,
                                merged_from: vec![m.model_id.clone()],
                            })
                    })
                    .collect(),
                total_processed: to_process.len(),
                deduplicated: dedup_count,
                warnings,
            });
        }

        // No dedup or single item: just insert all.
        Ok(BatchMergeResult {
            results: to_process
                .iter()
                .map(|m| {
                    let decision = MergeDecision::Insert;
                    self.engine
                        .execute(&decision, m, None)
                        .unwrap_or(MergeResult {
                            action: "insert".into(),
                            payload: m.payload.clone(),
                            confidence: m.confidence,
                            merged_from: vec![m.model_id.clone()],
                        })
                })
                .collect(),
            total_processed: to_process.len(),
            deduplicated: 0,
            warnings,
        })
    }
}

impl Default for BatchMerger {
    fn default() -> Self {
        Self::new()
    }
}

/// Error type for batch operations.
#[derive(Debug, Clone)]
pub enum BatchError {
    /// The batch exceeded maximum size.
    BatchTooLarge { size: usize, max: usize },
    /// An internal merge error.
    Merge(String),
}

impl std::fmt::Display for BatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BatchTooLarge { size, max } => write!(f, "batch too large: {size} > {max}"),
            Self::Merge(r) => write!(f, "merge error: {r}"),
        }
    }
}

impl std::error::Error for BatchError {}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::domain::MemoryKind;

    #[test]
    fn empty_batch_produces_empty_result() {
        let merger = BatchMerger::new();
        let batch = ExtractionBatch::new("s1", 0);
        let result = merger.process_batch(&batch).unwrap();
        assert_eq!(result.total_processed, 0);
    }

    #[test]
    fn single_item_batch_inserts() {
        let merger = BatchMerger::new();
        let mut batch = ExtractionBatch::new("s1", 0);
        batch.push(ExtractedMemory::new(
            MemoryKind::Semantic,
            serde_json::json!({"subject": "Alice"}),
            0.9,
            0,
            "model-a",
        ));
        let result = merger.process_batch(&batch).unwrap();
        assert_eq!(result.total_processed, 1);
        assert_eq!(result.results[0].action, "insert");
    }

    #[test]
    fn intra_batch_dedup_removes_duplicates() {
        let merger = BatchMerger::new();
        let mut batch = ExtractionBatch::new("s1", 0);
        batch.push(ExtractedMemory::new(
            MemoryKind::Semantic,
            serde_json::json!({"subject": "Alice", "predicate": "wrote"}),
            0.7,
            0,
            "model-a",
        ));
        batch.push(ExtractedMemory::new(
            MemoryKind::Semantic,
            serde_json::json!({"subject": "Alice", "predicate": "wrote"}),
            0.9,
            0,
            "model-b",
        ));
        let result = merger.process_batch(&batch).unwrap();
        assert_eq!(result.deduplicated, 1);
        assert_eq!(result.total_processed, 1);
        // Should keep the higher-confidence one.
        assert_eq!(result.results[0].confidence, 0.9);
    }
}
